//! `vision bench`: the measured cost of the real reader on recorded frames.
//!
//! It answers the questions the rewrite's budgets are written in: what does a
//! dirty row cost, what does a batch save, what does a still frame cost, and
//! where does memory peak. Everything runs through the shipped pipeline, not a
//! copy of it, so the numbers describe the product.

use crate::assets::{environment_from, load_catalog_file};
use crate::replay::{Bands, frame_files};
use crate::stats::Latency;
use anyhow::{Context, Result, bail};
use image::Rgb;
use serde_json::json;
use std::path::PathBuf;
use std::time::Instant;
use vision_catalog::Catalog;
use vision_ocr::Dictionary;
use vision_pipeline::{
    FeedKind, FeedPipeline, LINE_HEIGHT, LINE_WIDTH, MAX_BATCH_ROWS, detect_bands, recognize_lines,
    recognize_lines_with_cap, resize_line, split_rows, timed,
};

pub struct BenchArgs {
    pub frames: PathBuf,
    pub model: PathBuf,
    pub dict: PathBuf,
    pub runtime: Option<PathBuf>,
    pub catalog: Option<PathBuf>,
    pub rows: usize,
    pub bands: Bands,
    pub batch: usize,
    pub runs: usize,
    /// Research override: keep or drop ONNX Runtime's CPU arena so the memory
    /// and speed trade-off is measured, not assumed.
    pub arena: bool,
    /// Research override: let `--batch` exceed the shipped cap so the memory
    /// cliff can be reproduced. Never used by capture or replay.
    pub uncapped: bool,
    /// Print the text each row decodes to, for a model-parity diff.
    pub text: bool,
    pub json: bool,
}

pub fn run(args: BenchArgs) -> Result<()> {
    let runs = args.runs.clamp(1, 1_000);
    // Measure what ships by default; --uncapped exists only to reproduce the
    // measured memory cliff that justifies the cap.
    let batch = if args.uncapped {
        eprintln!("warning: --uncapped can reserve hundreds of megabytes; research only");
        args.batch.clamp(1, 32)
    } else {
        args.batch.clamp(1, MAX_BATCH_ROWS)
    };
    let research_cap = args.uncapped.then_some(batch);
    let files = frame_files(&args.frames)?;
    let frame_path = &files[0];
    let frame = image::open(frame_path)
        .with_context(|| format!("open frame {}", frame_path.display()))?
        .to_rgb8();
    if args.bands == Bands::Equal {
        vision_pipeline::validate_rows(frame.height(), args.rows)?;
    }
    let bands = match args.bands {
        Bands::Equal => split_rows(&frame, args.rows),
        Bands::Ink => detect_bands(&frame, 24),
    };
    if bands.is_empty() {
        bail!(
            "no text rows in {}; try --bands equal --rows N",
            frame_path.display()
        );
    }
    let catalog = match &args.catalog {
        Some(path) => load_catalog_file(path)?,
        None => Catalog::bundled(),
    };
    let catalog_len = catalog.len();
    let environment = environment_from(args.runtime.as_deref())?;
    let tuning = crate::assets::SessionTuning {
        cpu_arena: args.arena,
    };
    let load_start = Instant::now();
    let mut session = crate::assets::session_with(&environment, &args.model, tuning)?;
    let load_ms = load_start.elapsed().as_secs_f64() * 1000.0;
    let memory_after_load = vision_capture::windows::memory_snapshot();
    let dict = Dictionary::from_lines(
        &std::fs::read_to_string(&args.dict)
            .with_context(|| format!("read dictionary {}", args.dict.display()))?,
    );

    // Resize is paid once per dirty band and is invisible in a single-row
    // number. Measure it over the whole frame so a resize change is provable.
    let mut resize_samples = Vec::with_capacity(runs);
    let mut lines: Vec<image::RgbImage> = Vec::with_capacity(bands.len());
    for _ in 0..runs {
        let start = Instant::now();
        lines = bands
            .iter()
            .map(|band| resize_line(band, LINE_WIDTH))
            .collect();
        resize_samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let resize_all = Latency::from(&resize_samples);
    let batch_rows = batch.min(lines.len());

    // The first single-row call pays lazy kernel/allocator costs. Timing enough
    // runs makes its p50 steady-state while the memory sample below still shows
    // a single-row workspace, before any batch is warmed.
    let mut single = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let fresh = recognize_lines(&mut session, &dict, &lines[..1])?;
        anyhow::ensure!(
            fresh.len() == 1,
            "one-row recognizer returned {}",
            fresh.len()
        );
        single.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let single = Latency::from(&single);
    let memory_after_single = vision_capture::windows::memory_snapshot();

    // Warm only the batch size the pipeline actually sends, or the measurement
    // would enjoy a larger workspace than the product ever uses.
    let _ = recognize_rows(&mut session, &dict, &lines[..batch_rows], research_cap)?;

    // Prove the optimization is only cheaper, not different: the batch must
    // decode exactly what a single-row call decodes, in input order.
    let mut single_texts = Vec::with_capacity(batch_rows);
    for line in &lines[..batch_rows] {
        single_texts.push(
            recognize_rows(
                &mut session,
                &dict,
                std::slice::from_ref(line),
                research_cap,
            )?[0]
                .clone(),
        );
    }
    let batch_probe = recognize_rows(&mut session, &dict, &lines[..batch_rows], research_cap)?;
    // `--json` promises exactly one object, so row text becomes a field there
    // instead of loose lines before the report.
    let row_texts = if args.text {
        Some(recognize_rows(&mut session, &dict, &lines, research_cap)?)
    } else {
        None
    };
    if let Some(texts) = row_texts.as_deref().filter(|_| !args.json) {
        for (index, text) in texts.iter().enumerate() {
            println!("row {index}: {text:?}");
        }
    }
    anyhow::ensure!(
        batch_probe == single_texts,
        "batched recognition differs from single-row recognition: {batch_probe:?} != {single_texts:?}"
    );
    let mut batch_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        let fresh = recognize_rows(&mut session, &dict, &lines[..batch_rows], research_cap)?;
        anyhow::ensure!(
            fresh.len() == batch_rows,
            "{} row batch returned {}",
            batch_rows,
            fresh.len()
        );
        batch_samples.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    let batch_total = Latency::from(&batch_samples);
    let memory_after_batch = vision_capture::windows::memory_snapshot();

    let mut pipeline = FeedPipeline::with_kind(args.rows, FeedKind::ItemLog, catalog);
    pipeline.reset();
    let _ = pipeline.process_bands(&mut session, &dict, &bands)?;

    let mut cold_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        pipeline.reset();
        let (outcome, ms) = timed(|| pipeline.process_bands(&mut session, &dict, &bands));
        cold_samples.push(ms);
        outcome?;
    }
    let cold = Latency::from(&cold_samples);

    let mut warm_samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let (outcome, ms) = timed(|| pipeline.process_bands(&mut session, &dict, &bands));
        warm_samples.push(ms);
        outcome?;
    }
    let warm = Latency::from(&warm_samples);

    // A changed pixel in one row is the common live frame: exactly one OCR.
    let mut changed = bands.clone();
    let last = changed.len() - 1;
    anyhow::ensure!(
        changed[last].width() > 0 && changed[last].height() > 0,
        "the last band is empty; refusing to mutate it"
    );
    let mut one_samples = Vec::with_capacity(runs);
    for run in 0..runs {
        let shade = (run % 255) as u8;
        changed[last].put_pixel(0, 0, Rgb([shade, 0, 0]));
        let (outcome, ms) = timed(|| pipeline.process_bands(&mut session, &dict, &changed));
        let outcome = outcome?;
        anyhow::ensure!(
            outcome.recognized <= 1,
            "one changed pixel caused {} recognitions",
            outcome.recognized
        );
        one_samples.push(ms);
    }
    let one_new = Latency::from(&one_samples);

    let memory = vision_capture::windows::memory_snapshot();
    let frame_name = frame_path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();

    if args.json {
        println!(
            "{}",
            json!({
                "bench": {
                    "frame": frame_name,
                    "frames": files.len(),
                    "rows": args.rows,
                    "bands": bands.len(),
                    "batch": batch_rows,
                    "runs": runs,
                    "model_load_ms": load_ms,
                    "dict": dict.len(),
                    "catalog": catalog_len,
                    "batch_agrees_with_single": true,
                    "uncapped": args.uncapped,
                    "cpu_arena": args.arena,
                },
                "single_row_ms": single,
                "batch_ms": { "rows": batch_rows, "total": batch_total, "per_row": batch_total.p50 / batch_rows as f64 },
                "frame_ms": {
                    "cold": cold,
                    "warm": warm,
                    "one_new": one_new,
                },
                "resize_ms": resize_all,
                "row_text": row_texts,
                "memory": memory.map(|value| json!({
                    "after_model_load_private_bytes": memory_after_load.map(|m| m.private_bytes),
                    "after_single_row_private_bytes": memory_after_single.map(|m| m.private_bytes),
                    "after_batch_private_bytes": memory_after_batch.map(|m| m.private_bytes),
                    "private_bytes": value.private_bytes,
                    "peak_private_bytes": value.peak_private_bytes,
                    "working_set": value.working_set,
                    "peak_working_set": value.peak_working_set,
                })),
            })
        );
        return Ok(());
    }

    println!(
        "bench: {} · {} bands · batch {} · {} run(s) · model load {:.1} ms",
        frame_name,
        bands.len(),
        batch_rows,
        runs,
        load_ms
    );
    println!(
        "single row   p50 {:.2} ms · p95 {:.2} ms",
        single.p50, single.p95
    );
    println!(
        "batch {batch_rows:<2}    p50 {:.2} ms · per row {:.2} ms · matches single-row text",
        batch_total.p50,
        batch_total.p50 / batch_rows as f64
    );
    println!(
        "frame cold   p50 {:.2} ms · p95 {:.2} ms · all {} rows",
        cold.p50,
        cold.p95,
        bands.len()
    );
    println!("frame warm   p50 {:.3} ms (nothing changed)", warm.p50);
    println!(
        "resize       p50 {:.2} ms · {} bands → {LINE_WIDTH}×{LINE_HEIGHT}",
        resize_all.p50,
        bands.len()
    );
    println!(
        "one new row  p50 {:.2} ms · p95 {:.2} ms",
        one_new.p50, one_new.p95
    );
    match memory {
        Some(value) => {
            println!(
                "memory       private: model {} → rows {} → batch {} → frames {} · peak {}",
                memory_after_load
                    .map(|m| human_bytes(m.private_bytes))
                    .unwrap_or_else(|| "?".to_owned()),
                memory_after_single
                    .map(|m| human_bytes(m.private_bytes))
                    .unwrap_or_else(|| "?".to_owned()),
                memory_after_batch
                    .map(|m| human_bytes(m.private_bytes))
                    .unwrap_or_else(|| "?".to_owned()),
                human_bytes(value.private_bytes),
                human_bytes(value.peak_private_bytes)
            );
            println!(
                "             working set {} · peak working set {}",
                human_bytes(value.working_set),
                human_bytes(value.peak_working_set)
            );
        }
        None => println!("memory       unavailable on this system"),
    }
    Ok(())
}

fn recognize_rows(
    session: &mut ort::session::Session,
    dict: &Dictionary,
    lines: &[image::RgbImage],
    research_cap: Option<usize>,
) -> Result<Vec<String>> {
    match research_cap {
        Some(cap) => recognize_lines_with_cap(session, dict, lines, cap),
        None => recognize_lines(session, dict, lines),
    }
}

fn human_bytes(bytes: u64) -> String {
    let size = bytes as f64;
    if size >= 1024.0 * 1024.0 {
        format!("{:.1} MB", size / (1024.0 * 1024.0))
    } else {
        format!("{:.0} KB", size / 1024.0)
    }
}
