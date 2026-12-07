//! P0 probe: PP-OCRv6-small through a pinned ONNX Runtime.
//!
//! `--frame` times the component pipeline a real frame would run: fingerprint →
//! recognize only changed rows → decode → receipt → catalog → evidence. Capture
//! is still the missing input, so the rows are pre-cropped fixtures.

use anyhow::{Context, Result};
use image::imageops::FilterType;
use ort::session::Session;
use ort::value::Tensor;
use std::time::Instant;
use vision_catalog::Catalog;
use vision_evidence::TextFeedSnapshots;
use vision_frame::{fingerprint, RowCache};
use vision_ocr::{ctc_greedy, normalize_chw, Dictionary};
use vision_receipt::resolve;

const HEIGHT: u32 = 48;
const WIDTH: u32 = 480;
const ITEM_NAMES: [&str; 6] = [
    "Black Stone",
    "Cron Stone",
    "Memory Fragment",
    "Sharp Black Crystal Shard",
    "Elixir of Demihuman Hunt",
    "Ancient Iron Coin",
];

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let model = args
        .get(1)
        .context("usage: vision-ocr-spike <model.onnx> [--ocr <png> [dict]] [--bench] [--batch n width] [--frame] [--threads n]")?;

    let environment = match std::env::var_os("ORT_DYLIB_PATH") {
        Some(_) => ort::init().with_name("vision-ocr-spike").build()?,
        None => ort::init_from("models/onnxruntime.dll")
            .context("run from engine/spike, run fetch-models.sh, or set ORT_DYLIB_PATH")?
            .with_name("vision-ocr-spike")
            .build()?,
    };
    let mut builder = Session::builder(&environment)?;
    if let Some(threads) = arg_value(&args, "--threads") {
        let threads: usize = threads.parse().context("--threads n")?;
        builder = builder
            .with_intra_threads(threads)
            .map_err(|error| anyhow::anyhow!("{error}"))?;
    }
    let load_start = Instant::now();
    let mut session = builder.commit_from_file(model)?;
    println!("load_ms {:.2}", load_start.elapsed().as_secs_f64() * 1000.0);

    match args.get(2).map(String::as_str) {
        Some("--ocr") => {
            let image = args.get(3).context("--ocr needs a PNG path")?;
            let dict = load_dict(args.get(4).map(String::as_str).unwrap_or("models/dict.txt"))?;
            let mut preprocess = Vec::new();
            let mut loaded = None;
            for _ in 0..3 {
                let start = Instant::now();
                loaded = Some(load_line(image)?);
                preprocess.push(start.elapsed().as_secs_f64() * 1000.0);
            }
            let (shape, data) = loaded.expect("three loads");
            let width = shape[3];

            let mut timings = Vec::new();
            let mut text = String::new();
            let mut decode_ms = 0.0;
            for run in 0..12 {
                let start = Instant::now();
                let input = Tensor::from_array((shape.clone(), data.clone()))?;
                let outputs = session.run(ort::inputs!["x" => input])?;
                timings.push(start.elapsed().as_secs_f64() * 1000.0);
                if run == 0 {
                    let start = Instant::now();
                    text = extract(&outputs, &dict);
                    decode_ms = start.elapsed().as_secs_f64() * 1000.0;
                }
            }
            println!("width {width} dict {}", dict.len());
            println!("text {text:?}");
            println!(
                "preprocess_ms {:.2}-{:.2} inference_p50_ms {:.2} inference_p95_ms {:.2} decode_ms {decode_ms:.2}",
                preprocess.iter().copied().fold(f64::INFINITY, f64::min),
                preprocess.iter().copied().fold(0.0, f64::max),
                percentile(&timings, 0.50),
                percentile(&timings, 0.95)
            );
        }
        Some("--batch") => {
            let count: usize = args.get(3).and_then(|value| value.parse().ok()).unwrap_or(8);
            let width: usize = args.get(4).and_then(|value| value.parse().ok()).unwrap_or(480);
            let shape = vec![count, 3, HEIGHT as usize, width];
            let data = vec![0f32; count * 3 * HEIGHT as usize * width];
            bench(&mut session, &shape, &data, 3, 20, |total| {
                println!(
                    "batch {count} width {width} total_p50_ms {total:.2} per_row_ms {:.2}",
                    total / count as f64
                );
            })?;
        }
        Some("--bench") => {
            let shape = vec![1usize, 3, HEIGHT as usize, 320];
            let data = vec![0f32; 3 * HEIGHT as usize * 320];
            let count: usize = args.get(3).and_then(|value| value.parse().ok()).unwrap_or(30);
            bench(&mut session, &shape, &data, 3, count, |total| {
                println!("bench 48x320 total_p50_ms {total:.2}");
            })?;
        }
        Some("--frame") => {
            let dict = load_dict(args.get(3).map(String::as_str).unwrap_or("models/dict.txt"))?;
            let rows: Vec<Vec<u8>> = (0..6)
                .map(|index| {
                    image::open(format!("models/row-{index}.png"))
                        .map(|image| image.to_rgb8().into_raw())
                        .with_context(|| format!("open models/row-{index}.png"))
                })
                .collect::<Result<_>>()?;
            let catalog = Catalog::from_names(ITEM_NAMES);
            let mut cache = RowCache::new(rows.len());
            let mut tracker = TextFeedSnapshots::new();

            for _ in 0..2 {
                let _ = run_frame(&mut session, &rows, &mut cache, &dict, &catalog, &mut tracker)?;
            }
            cache.clear();
            tracker = TextFeedSnapshots::new();
            let cold = run_frame(&mut session, &rows, &mut cache, &dict, &catalog, &mut tracker)?;
            let mut warm = Vec::new();
            for _ in 0..20 {
                warm.push(run_frame(&mut session, &rows, &mut cache, &dict, &catalog, &mut tracker)?.ms);
            }

            let mut changed = rows.clone();
            let mut one = Vec::new();
            for run in 0..20 {
                // A unique byte guarantees genuinely new pixels every frame.
                changed[2][0] = run as u8;
                one.push(run_frame(&mut session, &changed, &mut cache, &dict, &catalog, &mut tracker)?.ms);
            }

            // A scrolling feed: five known rows move up, one unseen row enters.
            let mut scroll = Vec::new();
            let mut scroll_ocr = 0;
            for run in 0..20 {
                let mut fresh = rows[3].clone();
                fresh[1] = run as u8;
                let scrolled: Vec<Vec<u8>> = rows[1..].iter().cloned().chain([fresh]).collect();
                let result = run_frame(&mut session, &scrolled, &mut cache, &dict, &catalog, &mut tracker)?;
                scroll.push(result.ms);
                scroll_ocr = result.recognized;
            }

            // End-to-end: one baseline frame, then one row replaced by a new item.
            tracker = TextFeedSnapshots::new();
            cache.clear();
            run_frame(&mut session, &rows, &mut cache, &dict, &catalog, &mut tracker)?;
            // Scroll by one so the evidence layer sees a safe overlap; the
            // entering row is the one new event.
            let mut event_rows: Vec<Vec<u8>> = rows[1..].to_vec();
            event_rows.push(
                image::open("models/row-6.png")
                    .context("open models/row-6.png")?
                    .to_rgb8()
                    .into_raw(),
            );
            let event = run_frame(&mut session, &event_rows, &mut cache, &dict, &catalog, &mut tracker)?;
            anyhow::ensure!(event.events == 1, "expected exactly one event, got {}", event.events);
            let (name, quantity) = event.first_event.clone().context("event missing")?;

            println!(
                "frame cold_ms {:.2} cold_ocr {} cold_resolved {} cold_events {} warm_p50_ms {:.2} one_new_p50_ms {:.2} scroll_p50_ms {:.2} scroll_ocr {}",
                cold.ms,
                cold.recognized,
                cold.resolved,
                cold.events,
                percentile(&warm, 0.50),
                percentile(&one, 0.50),
                percentile(&scroll, 0.50),
                scroll_ocr
            );
            println!("event {name} x{quantity} frame_ms {:.2} ocr {}", event.ms, event.recognized);
        }
        other => {
            anyhow::bail!("unknown mode {other:?}; use --ocr, --bench, --batch or --frame");
        }
    }
    Ok(())
}

struct FrameResult {
    recognized: usize,
    resolved: usize,
    events: usize,
    first_event: Option<(String, u32)>,
    ms: f64,
}

fn run_frame(
    session: &mut Session,
    rows: &[Vec<u8>],
    cache: &mut RowCache,
    dict: &Dictionary,
    catalog: &Catalog,
    tracker: &mut TextFeedSnapshots,
) -> Result<FrameResult> {
    let start = Instant::now();
    let mut recognized = 0usize;
    let mut resolved = 0usize;
    let mut slots = Vec::with_capacity(rows.len());
    for (slot, row) in rows.iter().enumerate() {
        let print = fingerprint(row);
        let text = if cache.needs_work(slot, print) {
            let data = normalize_chw(row, WIDTH as usize, HEIGHT as usize);
            let shape = vec![1usize, 3, HEIGHT as usize, WIDTH as usize];
            let input = Tensor::from_array((shape, data))?;
            let outputs = session.run(ort::inputs!["x" => input])?;
            let text = extract(&outputs, dict);
            cache.store(slot, print, text.clone());
            recognized += 1;
            text
        } else {
            cache.lookup(slot, print).unwrap_or_default().to_owned()
        };
        slots.push(resolve(&text, catalog).inspect(|_| resolved += 1));
    }
    let (fresh, _ambiguous) = tracker.ingest_slots(slots);
    Ok(FrameResult {
        recognized,
        resolved,
        events: fresh.len(),
        first_event: fresh.first().map(|event| (event.item.clone(), event.quantity)),
        ms: start.elapsed().as_secs_f64() * 1000.0,
    })
}

fn extract(outputs: &ort::session::SessionOutputs<'_>, dict: &Dictionary) -> String {
    let Ok((shape, out)) = outputs[0].try_extract_tensor::<f32>() else {
        return String::new();
    };
    ctc_greedy(out, shape[1] as usize, shape[2] as usize, dict).trim().to_owned()
}

fn load_dict(path: &str) -> Result<Dictionary> {
    Ok(Dictionary::from_lines(
        &std::fs::read_to_string(path).with_context(|| format!("read {path}"))?,
    ))
}

fn arg_value<'a>(args: &'a [String], flag: &str) -> Option<&'a String> {
    args.iter().position(|arg| arg == flag).and_then(|index| args.get(index + 1))
}

fn bench(
    session: &mut Session,
    shape: &[usize],
    data: &[f32],
    warmup: usize,
    runs: usize,
    report: impl FnOnce(f64),
) -> Result<()> {
    for _ in 0..warmup {
        let input = Tensor::from_array((shape.to_vec(), data.to_vec()))?;
        session.run(ort::inputs!["x" => input])?;
    }
    let mut timings = Vec::new();
    for _ in 0..runs {
        let start = Instant::now();
        let input = Tensor::from_array((shape.to_vec(), data.to_vec()))?;
        session.run(ort::inputs!["x" => input])?;
        timings.push(start.elapsed().as_secs_f64() * 1000.0);
    }
    report(percentile(&timings, 0.50));
    Ok(())
}

/// RGB, height 48, proportional width, `value / 127.5 - 1`, NCHW.
fn load_line(path: &str) -> Result<(Vec<usize>, Vec<f32>)> {
    let source = image::open(path)
        .with_context(|| format!("open {path}"))?
        .to_rgb8();
    let (width, height) = source.dimensions();
    let target_width = ((HEIGHT as f32 * width as f32 / height as f32).round() as u32).max(8);
    let resized = image::imageops::resize(&source, target_width, HEIGHT, FilterType::Triangle);
    let data = normalize_chw(resized.as_raw(), target_width as usize, HEIGHT as usize);
    Ok((vec![1, 3, HEIGHT as usize, target_width as usize], data))
}

fn percentile(values: &[f64], fraction: f64) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index]
}
