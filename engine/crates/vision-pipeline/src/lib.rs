//! A loot feed frame to exactly-once item events.
//!
//! The frame is the feed panel itself, split into equal horizontal bands. Each
//! band is fingerprinted before OCR, so a still feed costs almost nothing and a
//! scroll costs one recognition pass. Evidence stays in `vision-evidence`: a
//! first frame is a baseline, not loot.

use anyhow::Result;
use image::RgbImage;
use image::imageops::FilterType;
use ort::session::Session;
use ort::value::Tensor;
use std::collections::HashMap;
use std::time::Instant;
use vision_catalog::Catalog;
use vision_core::ItemEvent;
use vision_evidence::{PopupSnapshots, Slots, TextFeedSnapshots};
use vision_frame::{RowCache, fingerprint};
use vision_ocr::{Dictionary, batch_chw, ctc_greedy, normalize_chw};
use vision_receipt::{ParseOptions, is_quantity_line, parse_events};

pub const LINE_HEIGHT: u32 = 48;
pub const LINE_WIDTH: u32 = 480;

/// Most dirty rows in one inference call.
///
/// Measured on the pinned PP-OCRv6-small build: batch 3 peaks at ~113 MB private,
/// batch 4 crosses to ~180 MB, and batch 8 to ~313 MB, while the per-row gain
/// flattens (7.1 ms single, 6.2 ms/row at 3). Three keeps the whole reader inside
/// the original ≤120 MB peak budget; a six-row cold frame is two batches.
pub const MAX_BATCH_ROWS: usize = 3;

/// A feed cannot have more rows than this. Real panels are well under it; the
/// bound stops a mistyped `--rows` from allocating an enormous row cache.
pub const MAX_ROWS: usize = 64;

/// Parsed-row memo entries. A feed has far fewer distinct rows; the bound
/// stops an endless stream of damaged OCR text from growing the map.
const MAX_PARSED_ROWS: usize = 512;

/// Bound the configured row count before any allocation.
pub fn validate_row_count(rows: usize) -> Result<()> {
    anyhow::ensure!(
        (1..=MAX_ROWS).contains(&rows),
        "rows must be between 1 and {MAX_ROWS}"
    );
    Ok(())
}

/// Equal bands need at least one pixel each. A larger `--rows` would produce
/// zero-height bands that are silently resized and recognised as blanks; that
/// wastes a scan and hides the misconfiguration, so it is an error.
pub fn validate_rows(height: u32, rows: usize) -> Result<()> {
    validate_row_count(rows)?;
    anyhow::ensure!(
        height as usize >= rows,
        "frame is {height} px tall; {rows} equal rows would be empty"
    );
    Ok(())
}

/// Which shipped reader produced this panel. Chat needs a receipt sentence;
/// the Item Drop Log prints bare `Item xN` rows and must be chosen explicitly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FeedKind {
    #[default]
    Chat,
    ItemLog,
    RareLog,
}

impl FeedKind {
    fn options(self) -> ParseOptions {
        ParseOptions {
            // The chat feed needs a receipt sentence; both log panels print
            // bare `Item xN` rows.
            bare_items: self != Self::Chat,
            rare_feed: self == Self::RareLog,
            ..Default::default()
        }
    }
}

#[derive(Debug, Default, Clone)]
pub struct FrameOutcome {
    pub events: Vec<ItemEvent>,
    pub ambiguous: bool,
    pub recognized: usize,
    pub resolved: usize,
    /// Receipts beyond the first in a single band. They are not silently lost.
    pub extra_receipts: usize,
    /// Receipts whose item name did not resolve to the catalog. They stay
    /// unknown rather than becoming a nearby name.
    pub abstained: usize,
    /// Canonical name per row, `None` when the row was blank or unreadable.
    pub items: Vec<Option<String>>,
    /// How many row bands the frame was cut into (equal or detected).
    pub bands: usize,
}

/// The pure part of one row: parse, resolve, and count. It depends only on the
/// text, so a cached row costs a hash lookup instead of eighteen regexes and a
/// catalog scan on every frame.
#[derive(Debug, Clone)]
struct RowRead {
    event: Option<ItemEvent>,
    extra_receipts: usize,
    abstained: bool,
}

impl RowRead {
    fn parse(text: &str, kind: FeedKind, catalog: &Catalog) -> Self {
        let parsed = parse_events(text, kind.options());
        let extra_receipts = parsed.len().saturating_sub(1);
        let mut event = parsed.into_iter().next();
        let mut abstained = false;
        if let Some(parsed) = event.take() {
            match catalog.resolve_default(&parsed.item) {
                Some(matched) => {
                    event = Some(ItemEvent {
                        item: matched.name.to_owned(),
                        ..parsed
                    });
                }
                // The receipt was legible but the item is unknown. Keep the
                // row unreadable instead of choosing a nearby name.
                None => abstained = true,
            }
        }
        Self {
            event,
            extra_receipts,
            abstained,
        }
    }
}

#[derive(Debug, Default)]
struct RowReads {
    map: HashMap<String, RowRead>,
}

impl RowReads {
    fn get_or_parse(&mut self, text: &str, kind: FeedKind, catalog: &Catalog) -> RowRead {
        if let Some(read) = self.map.get(text) {
            return read.clone();
        }
        let read = RowRead::parse(text, kind, catalog);
        if self.map.len() >= MAX_PARSED_ROWS {
            self.map.clear();
        }
        self.map.insert(text.to_owned(), read.clone());
        read
    }

    fn clear(&mut self) {
        self.map.clear();
    }
}

/// What a repeated scan needs to answer without re-reading rows: the same
/// pixels must produce the same parsed rows and the same tracker transition.
#[derive(Debug, Clone)]
struct ScanMemo {
    slots: Slots,
    extra_receipts: usize,
    abstained: usize,
}

/// Order-sensitive fold of per-band fingerprints. This is the whole-frame
/// identity check: a still panel returns from the memo before any row is
/// looked up or parsed.
fn scan_fingerprint(prints: &[u64]) -> u64 {
    let mut hash = 0x2545_f491_4f6c_dd1d ^ prints.len() as u64;
    for print in prints {
        hash ^= *print;
        hash = hash.rotate_left(23).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    hash ^ (hash >> 32)
}

/// A row to read, either an owned crop or a slice of the full panel. The slice
/// form is zero-copy: only a dirty row is cropped for the recognizer.
enum BandSource<'a> {
    Image(&'a RgbImage),
    Rows(&'a RgbImage, u32, u32),
}

impl BandSource<'_> {
    fn width(&self) -> u32 {
        match self {
            Self::Image(band) => band.width(),
            Self::Rows(frame, _, _) => frame.width(),
        }
    }

    fn height(&self) -> u32 {
        match self {
            Self::Image(band) => band.height(),
            Self::Rows(_, _, height) => *height,
        }
    }

    fn print(&self) -> u64 {
        match self {
            Self::Image(band) => fingerprint(band.as_raw()),
            Self::Rows(frame, top, height) => {
                // Equal rows are full-width, so each band is one contiguous
                // slice of the panel buffer; no crop is allocated to hash it.
                let stride = frame.width() as usize * 3;
                let start = *top as usize * stride;
                let end = start + *height as usize * stride;
                fingerprint(&frame.as_raw()[start..end])
            }
        }
    }

    fn resized(&self, width: u32) -> RgbImage {
        match self {
            Self::Image(band) => resize_line(band, width),
            Self::Rows(frame, top, height) => {
                // Only a dirty row reaches this point, so this is the one crop
                // the panel pays for; a still frame pays none.
                let band = image::imageops::crop_imm(*frame, 0, *top, frame.width(), *height);
                resize_line(&band.to_image(), width)
            }
        }
    }
}

enum Tracker {
    Chat(TextFeedSnapshots),
    Popup(PopupSnapshots),
}

impl Tracker {
    fn for_kind(kind: FeedKind) -> Self {
        match kind {
            FeedKind::Chat => Self::Chat(TextFeedSnapshots::new()),
            // Python uses `PopupSnapshots(record_initial=True)` for both log
            // panels: what is already visible when capture starts is loot, and
            // a visibly empty panel clears the baseline.
            FeedKind::ItemLog | FeedKind::RareLog => Self::Popup(PopupSnapshots::new(true)),
        }
    }

    fn ingest(&mut self, slots: Slots, empty: bool) -> (Vec<ItemEvent>, bool) {
        match self {
            Self::Chat(tracker) => tracker.ingest_slots(slots),
            Self::Popup(tracker) => {
                let rows: Vec<ItemEvent> = slots.into_iter().flatten().collect();
                tracker.ingest(&rows, empty)
            }
        }
    }
}

pub struct FeedPipeline {
    rows: usize,
    width: u32,
    kind: FeedKind,
    catalog: Catalog,
    cache: RowCache,
    reads: RowReads,
    last_scan: Option<(u64, ScanMemo)>,
    /// Last full-frame hash, the band cap, and the ink bands cut from it. A
    /// still panel must not re-scan every pixel to discover the same rows; the
    /// cap is part of the key so a changed limit cannot reuse stale cuts.
    ink_bands: Option<(u64, usize, Vec<RgbImage>)>,
    tracker: Tracker,
}

impl FeedPipeline {
    pub fn new(rows: usize, catalog: Catalog) -> Self {
        Self::with_kind(rows, FeedKind::Chat, catalog)
    }

    pub fn with_kind(rows: usize, kind: FeedKind, catalog: Catalog) -> Self {
        Self::with_width(rows, LINE_WIDTH, kind, catalog)
    }

    pub fn with_width(rows: usize, width: u32, kind: FeedKind, catalog: Catalog) -> Self {
        assert!(rows > 0, "a feed needs at least one row");
        Self {
            rows,
            width,
            kind,
            catalog,
            // Bound the allocation even if a library caller skips the CLI's
            // row-count check; `process` still rejects the invalid count.
            cache: RowCache::new(rows.min(MAX_ROWS)),
            reads: RowReads::default(),
            last_scan: None,
            ink_bands: None,
            tracker: Tracker::for_kind(kind),
        }
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    /// Process one feed panel. The first frame establishes the baseline.
    pub fn process(
        &mut self,
        session: &mut Session,
        dict: &Dictionary,
        feed: &RgbImage,
    ) -> Result<FrameOutcome> {
        self.process_frame(session, dict, feed)
    }

    /// Process a whole panel cut into equal rows without copying those rows.
    ///
    /// Only a dirty row is cropped and resized. A still panel therefore pays
    /// one hash of its pixels, not one allocation and copy per row.
    pub fn process_frame(
        &mut self,
        session: &mut Session,
        dict: &Dictionary,
        feed: &RgbImage,
    ) -> Result<FrameOutcome> {
        validate_rows(feed.height(), self.rows)?;
        let band = feed.height() / self.rows as u32;
        let sources: Vec<BandSource<'_>> = (0..self.rows)
            .map(|index| BandSource::Rows(feed, index as u32 * band, band))
            .collect();
        self.process_sources(session, dict, &sources)
    }

    /// Process bands that the caller cut from the feed (for example the ink
    /// bands that `detect_bands` found), keeping one evidence slot per band.
    pub fn process_bands(
        &mut self,
        session: &mut Session,
        dict: &Dictionary,
        bands: &[RgbImage],
    ) -> Result<FrameOutcome> {
        let sources: Vec<BandSource<'_>> = bands.iter().map(BandSource::Image).collect();
        self.process_sources(session, dict, &sources)
    }

    fn process_sources(
        &mut self,
        session: &mut Session,
        dict: &Dictionary,
        sources: &[BandSource<'_>],
    ) -> Result<FrameOutcome> {
        // An empty band list is not the same as an unreadable row: it means the
        // panel had no visible text. The popup tracker needs that signal to
        // clear its baseline; the chat tracker ignores it.
        let empty = sources.is_empty();
        // An empty scan is evidence; a zero-height band is a caller bug. Reject
        // the latter instead of resizing it and recognising a blank row.
        anyhow::ensure!(
            sources
                .iter()
                .all(|source| source.width() > 0 && source.height() > 0),
            "a scan band has no pixels; equal rows must fit inside the frame"
        );
        self.cache.resize(sources.len());

        // Fingerprint every band first. A consecutive identical scan can
        // answer from the memo without a row lookup, a text parse or a catalog
        // scan; the fingerprint is the only per-frame cost it pays.
        let mut prints = Vec::with_capacity(sources.len());
        for source in sources {
            prints.push(source.print());
        }
        let scan = scan_fingerprint(&prints);
        if let Some((last, memo)) = &self.last_scan
            && *last == scan
        {
            return Ok(Self::replay_scan(
                &mut self.tracker,
                memo,
                empty,
                sources.len(),
            ));
        }

        let mut texts: Vec<Option<String>> = vec![None; sources.len()];
        let mut dirty_slots: Vec<usize> = Vec::new();
        let mut dirty_lines: Vec<RgbImage> = Vec::new();
        for (slot, source) in sources.iter().enumerate() {
            // Fingerprint the source crop, before resizing. A still row must not
            // pay for a resize it will never recognise; the resized pixels are
            // only needed by a row that is actually dirty.
            let print = prints[slot];
            if self.cache.needs_work(slot, print) {
                dirty_slots.push(slot);
                dirty_lines.push(source.resized(self.width));
            } else {
                texts[slot] = Some(
                    self.cache
                        .lookup(slot, print)
                        .unwrap_or_default()
                        .to_owned(),
                );
            }
        }
        // Dirty rows go to the recognizer in its bounded batches; a still frame
        // runs none, and the batch cap keeps the ONNX workspace inside budget.
        let recognized = dirty_lines.len();
        if !dirty_lines.is_empty() {
            let fresh = recognize_lines(session, dict, &dirty_lines)?;
            anyhow::ensure!(
                fresh.len() == dirty_lines.len(),
                "the recognizer returned {} row(s) for {}",
                fresh.len(),
                dirty_lines.len()
            );
            for (slot, text) in dirty_slots.iter().zip(fresh) {
                self.cache.store(*slot, prints[*slot], text.clone());
                texts[*slot] = Some(text);
            }
        }
        let mut texts: Vec<String> = texts.into_iter().map(Option::unwrap_or_default).collect();
        // One notification can wrap its quantity onto the next band.
        merge_wrapped(&mut texts, self.kind.options());

        let mut slots = Vec::with_capacity(texts.len());
        let mut items = Vec::with_capacity(texts.len());
        let mut resolved = 0usize;
        let mut abstained = 0usize;
        let mut extra_receipts = 0usize;
        for text in &texts {
            let read = self.reads.get_or_parse(text, self.kind, &self.catalog);
            extra_receipts += read.extra_receipts;
            abstained += usize::from(read.abstained);
            resolved += usize::from(read.event.is_some());
            items.push(read.event.as_ref().map(|event| event.item.clone()));
            slots.push(read.event);
        }
        let (events, ambiguous) = self.tracker.ingest(slots.clone(), empty);
        self.last_scan = Some((
            scan,
            ScanMemo {
                slots,
                extra_receipts,
                abstained,
            },
        ));
        Ok(FrameOutcome {
            events,
            ambiguous,
            recognized,
            resolved,
            extra_receipts,
            abstained,
            items,
            bands: sources.len(),
        })
    }

    /// Answer a repeated scan from its memo: items, counts and the tracker
    /// transition come from the cached slots, so ambiguity and exactly-once
    /// behaviour are replayed rather than assumed.
    fn replay_scan(
        tracker: &mut Tracker,
        memo: &ScanMemo,
        empty: bool,
        bands: usize,
    ) -> FrameOutcome {
        let (events, ambiguous) = tracker.ingest(memo.slots.clone(), empty);
        FrameOutcome {
            events,
            ambiguous,
            recognized: 0,
            resolved: memo.slots.iter().filter(|slot| slot.is_some()).count(),
            extra_receipts: memo.extra_receipts,
            abstained: memo.abstained,
            items: memo
                .slots
                .iter()
                .map(|slot| slot.as_ref().map(|event| event.item.clone()))
                .collect(),
            bands,
        }
    }

    /// Detect ink bands, then read them. A still panel reuses the bands found
    /// last time: the frame hash proves both the pixels and the row cuts are
    /// equal, so the pixel scan and the crop allocations are skipped.
    pub fn process_ink(
        &mut self,
        session: &mut Session,
        dict: &Dictionary,
        feed: &RgbImage,
        maximum: usize,
    ) -> Result<FrameOutcome> {
        let print = fingerprint(feed.as_raw());
        let reuse = matches!(
            &self.ink_bands,
            Some((last, cap, _)) if *last == print && *cap == maximum
        );
        let bands = if reuse {
            self.ink_bands.take().expect("reuse was checked above").2
        } else {
            detect_bands(feed, maximum)
        };
        let outcome = self.process_bands(session, dict, &bands)?;
        self.ink_bands = Some((print, maximum, bands));
        Ok(outcome)
    }

    /// Forget evidence and cache, e.g. after the feed was hidden for a while.
    pub fn reset(&mut self) {
        self.cache = RowCache::new(self.rows.min(MAX_ROWS));
        self.reads.clear();
        self.last_scan = None;
        self.ink_bands = None;
        self.tracker = Tracker::for_kind(self.kind);
    }
}

fn recognize(session: &mut Session, dict: &Dictionary, line: &RgbImage) -> Result<String> {
    let (width, height) = line.dimensions();
    let data = normalize_chw(line.as_raw(), width as usize, height as usize);
    let shape = vec![1usize, 3, height as usize, width as usize];
    let input = Tensor::from_array((shape, data))?;
    let outputs = session.run(ort::inputs!["x" => input])?;
    // Never cache a blank read because the output type changed: that would turn
    // a runtime failure into a quiet, permanent hole in the evidence.
    let (shape, out) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|error| anyhow::anyhow!("the recognizer returned a non-f32 output: {error}"))?;
    anyhow::ensure!(shape.len() >= 3, "unexpected recognizer output rank");
    Ok(ctc_greedy(out, shape[1] as usize, shape[2] as usize, dict)
        .trim()
        .to_owned())
}

/// Recognise rows, in order, in batches of at most [`MAX_BATCH_ROWS`].
///
/// The batch preserves input order: result `i` belongs to `lines[i]`. Chunking
/// lives here, not at the call site, so no caller can bypass the measured memory
/// cap by passing every dirty row at once. A single row skips the batch tensor
/// entirely, so the common one-new-row frame keeps its single-run cost.
pub fn recognize_lines(
    session: &mut Session,
    dict: &Dictionary,
    lines: &[RgbImage],
) -> Result<Vec<String>> {
    recognize_lines_with_cap(session, dict, lines, MAX_BATCH_ROWS)
}

/// The same recognition with an explicit batch cap, for measurement only.
///
/// The shipped reader always calls [`recognize_lines`]. A larger cap reserves a
/// larger ONNX Runtime workspace (batch 4 ~180 MB, batch 8 ~313 MB on the
/// measured host), so this exists for `vision bench --uncapped`, not for capture.
pub fn recognize_lines_with_cap(
    session: &mut Session,
    dict: &Dictionary,
    lines: &[RgbImage],
    cap: usize,
) -> Result<Vec<String>> {
    anyhow::ensure!(cap >= 1, "a batch cap must be at least one row");
    let mut texts = Vec::with_capacity(lines.len());
    for (start, end) in chunk_bounds(lines.len(), cap) {
        texts.extend(recognize_chunk(session, dict, &lines[start..end])?);
    }
    Ok(texts)
}

/// Every batch slice, in order, with no gap or overlap.
fn chunk_bounds(len: usize, cap: usize) -> Vec<(usize, usize)> {
    (0..len)
        .step_by(cap)
        .map(|start| (start, (start + cap).min(len)))
        .collect()
}

fn recognize_chunk(
    session: &mut Session,
    dict: &Dictionary,
    lines: &[RgbImage],
) -> Result<Vec<String>> {
    if lines.is_empty() {
        return Ok(Vec::new());
    }
    if lines.len() == 1 {
        return Ok(vec![recognize(session, dict, &lines[0])?]);
    }
    let (width, height) = lines[0].dimensions();
    anyhow::ensure!(
        lines
            .iter()
            .all(|line| line.dimensions() == (width, height)),
        "batched rows must share one size"
    );
    let rows: Vec<&[u8]> = lines.iter().map(|line| line.as_raw().as_slice()).collect();
    let data = batch_chw(&rows, width as usize, height as usize);
    let shape = vec![lines.len(), 3, height as usize, width as usize];
    let input = Tensor::from_array((shape, data))?;
    let outputs = session.run(ort::inputs!["x" => input])?;
    let (shape, out) = outputs[0]
        .try_extract_tensor::<f32>()
        .map_err(|error| anyhow::anyhow!("the recognizer returned a non-f32 output: {error}"))?;
    anyhow::ensure!(shape.len() >= 3, "unexpected recognizer output rank");
    anyhow::ensure!(
        shape[0] as usize == lines.len(),
        "the recognizer returned {} row(s) for {}",
        shape[0],
        lines.len()
    );
    let steps = shape[1] as usize;
    let classes = shape[2] as usize;
    let stride = steps * classes;
    Ok((0..lines.len())
        .map(|row| {
            ctc_greedy(&out[row * stride..(row + 1) * stride], steps, classes, dict)
                .trim()
                .to_owned()
        })
        .collect())
}

/// Join a band whose text has no explicit quantity with a following band that
/// is only a quantity. The continuation band is cleared so it cannot also
/// become a single-drop event.
fn merge_wrapped(texts: &mut [String], options: ParseOptions) {
    for index in 0..texts.len().saturating_sub(1) {
        let next = texts[index + 1].trim();
        if next.is_empty() || !is_quantity_line(next) || texts[index].trim().is_empty() {
            continue;
        }
        if parse_events(&texts[index], options)
            .iter()
            .any(|event| event.quantity_explicit)
        {
            continue;
        }
        let continuation = std::mem::take(&mut texts[index + 1]);
        texts[index].push(' ');
        texts[index].push_str(continuation.trim());
    }
}

/// Find text rows by their ink, independent of font size and UI scale.
///
/// The game draws light (or coloured) glyphs on a dark panel. A pixel counts as
/// ink when its luma differs from the frame's background by a clear margin; a
/// row with enough ink is a line. Nearby lines are kept apart, never merged.
/// That makes this usable at any resolution without knowing the row height.
pub fn detect_bands(feed: &RgbImage, maximum: usize) -> Vec<RgbImage> {
    let (width, height) = feed.dimensions();
    if width < 8 || height < 5 || maximum == 0 {
        return Vec::new();
    }
    // Background is the most common luma; text and borders are a minority.
    let background = panel_background(feed);
    let margin = 22i32;
    let minimum_ink = (width / 96).max(4) as usize;
    let mut marked = vec![0usize; height as usize];
    for (y, row) in feed.rows().enumerate() {
        let mut count = 0usize;
        for pixel in row {
            let luma = luma(pixel.0) as i32;
            if (luma - background).abs() > margin {
                count += 1;
            }
        }
        marked[y] = count;
    }

    // Group consecutive ink rows, bridging only the tiny gaps inside one line.
    let mut runs: Vec<(u32, u32)> = Vec::new();
    let mut start: Option<u32> = None;
    let mut empty = 0u32;
    for y in 0..height {
        if marked[y as usize] >= minimum_ink {
            start.get_or_insert(y);
            empty = 0;
        } else if let Some(first) = start {
            empty += 1;
            if empty > 2 {
                let end = y - empty;
                if end > first {
                    runs.push((first, end));
                }
                start = None;
                empty = 0;
            }
        }
    }
    if let Some(first) = start {
        runs.push((first, height));
    }

    // A real text line is taller than a border, and must contain enough ink.
    let mut bands: Vec<RgbImage> = runs
        .into_iter()
        .filter(|(first, last)| last - first >= 5)
        .filter(|(first, last)| {
            let ink: u32 = (*first..*last)
                .map(|y| (marked[y as usize] >= minimum_ink) as u32)
                .sum();
            ink >= 3
        })
        .map(|(first, last)| {
            let top = first.saturating_sub(2);
            let bottom = (last + 2).min(height);
            image::imageops::crop_imm(feed, 0, top, width, bottom - top).to_image()
        })
        .collect();
    if bands.len() > maximum {
        // The newest lines are at the bottom of a scrolling feed.
        bands.drain(..bands.len() - maximum);
    }
    bands
}

/// The panel colour that text is drawn on.
///
/// A small panel is counted exactly. A large one is sampled on a fixed grid:
/// the mode of a few thousand spread pixels is the same background colour, and
/// the frame then pays one luma pass instead of two. Text and borders are a
/// minority by definition, so the sample cannot be dominated by glyphs.
fn panel_background(feed: &RgbImage) -> i32 {
    let total = feed.width() as usize * feed.height() as usize;
    let mut histogram = [0u32; 256];
    let pixels = feed.as_raw();
    let step = (total / 4096).max(1);
    let mut index = 0usize;
    while index < total {
        let base = index * 3;
        histogram[luma([pixels[base], pixels[base + 1], pixels[base + 2]]) as usize] += 1;
        index += step;
    }
    histogram
        .iter()
        .enumerate()
        .max_by_key(|(_, count)| **count)
        .map(|(value, _)| value as i32)
        .unwrap_or(0)
}

fn luma(pixel: [u8; 3]) -> u8 {
    ((u32::from(pixel[0]) * 54 + u32::from(pixel[1]) * 183 + u32::from(pixel[2]) * 19) >> 8) as u8
}

/// Equal bands, top to bottom. A remainder of a few pixels is ignored rather
/// than smeared into the last row.
///
/// `rows` must fit inside the frame ([`validate_rows`]): a larger value yields
/// zero-height bands, which [`FeedPipeline::process_bands`] rejects.
pub fn split_rows(feed: &RgbImage, rows: usize) -> Vec<RgbImage> {
    let (width, height) = feed.dimensions();
    let band = height / rows as u32;
    (0..rows)
        .map(|index| {
            image::imageops::crop_imm(feed, 0, index as u32 * band, width, band).to_image()
        })
        .collect()
}

pub fn resize_line(band: &RgbImage, width: u32) -> RgbImage {
    image::imageops::resize(band, width, LINE_HEIGHT, FilterType::Triangle)
}

/// Timing wrapper used by the CLI and benches.
pub fn timed<T>(run: impl FnOnce() -> T) -> (T, f64) {
    let start = Instant::now();
    let value = run();
    (value, start.elapsed().as_secs_f64() * 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    fn feed(width: u32, height: u32) -> RgbImage {
        RgbImage::from_fn(width, height, |x, y| Rgb([x as u8, y as u8, 0]))
    }

    #[test]
    fn splits_equal_bands_top_to_bottom() {
        let rows = split_rows(&feed(100, 80), 8);
        assert_eq!(rows.len(), 8);
        for row in &rows {
            assert_eq!(row.dimensions(), (100, 10));
        }
        assert_eq!(rows[0].get_pixel(0, 0), &Rgb([0, 0, 0]));
        assert_eq!(rows[7].get_pixel(0, 0), &Rgb([0, 70, 0]));
    }

    #[test]
    fn batch_slices_cover_every_row_exactly_once() {
        for (len, cap) in [
            (0usize, 3usize),
            (1, 3),
            (2, 3),
            (3, 3),
            (4, 3),
            (7, 3),
            (8, 3),
            (6, 8),
        ] {
            let bounds = chunk_bounds(len, cap);
            let mut next = 0usize;
            for (start, end) in &bounds {
                assert_eq!(*start, next, "gap or overlap for {len} rows");
                assert!(end > start);
                assert!(end - start <= cap);
                next = *end;
            }
            assert_eq!(next, len, "rows were dropped for {len}");
        }
    }

    #[test]
    fn equal_rows_cannot_exceed_the_frame() {
        assert!(validate_rows(6, 6).is_ok());
        assert!(validate_rows(6, 1).is_ok());
        assert!(
            validate_rows(6, 7).is_err(),
            "zero-height rows are not rows"
        );
        assert!(validate_rows(6, 0).is_err());
        assert!(validate_rows(0, 1).is_err());
        assert!(validate_row_count(MAX_ROWS).is_ok());
        assert!(validate_row_count(MAX_ROWS + 1).is_err());
        assert!(validate_row_count(0).is_err());
    }

    #[test]
    fn ignores_a_sub_row_remainder() {
        let rows = split_rows(&feed(100, 83), 8);
        assert_eq!(rows.len(), 8);
        assert!(rows.iter().all(|row| row.height() == 10));
    }

    #[test]
    fn resizes_to_the_model_line() {
        let line = resize_line(&feed(100, 10), LINE_WIDTH);
        assert_eq!(line.dimensions(), (LINE_WIDTH, LINE_HEIGHT));
    }

    #[test]
    fn a_still_feed_reuses_every_row() {
        let mut cache = RowCache::new(6);
        let bands = split_rows(&feed(480, 288), 6);
        let prints: Vec<u64> = bands
            .iter()
            .map(|band| fingerprint(resize_line(band, LINE_WIDTH).as_raw()))
            .collect();
        for (slot, print) in prints.iter().enumerate() {
            cache.store(slot, *print, format!("row {slot}"));
        }
        for (slot, print) in prints.iter().enumerate() {
            assert!(!cache.needs_work(slot, *print), "row {slot}");
        }
    }

    #[test]
    fn a_scrolled_feed_reuses_moved_rows() {
        let mut cache = RowCache::new(6);
        let bands = split_rows(&feed(480, 288), 6);
        let prints: Vec<u64> = bands
            .iter()
            .map(|band| fingerprint(resize_line(band, LINE_WIDTH).as_raw()))
            .collect();
        for (slot, print) in prints.iter().enumerate() {
            cache.store(slot, *print, format!("row {slot}"));
        }
        // Five known rows move up; one new row enters at the bottom.
        let mut moved = prints[1..].to_vec();
        moved.push(0xdead_beef);
        let work = moved
            .iter()
            .enumerate()
            .filter(|(slot, print)| cache.needs_work(*slot, **print))
            .count();
        assert_eq!(work, 1);
    }

    #[test]
    fn a_wrapped_quantity_joins_its_receipt() {
        let mut texts = vec![
            "You have obtained [Milk]".to_owned(),
            "x 2".to_owned(),
            "You have obtained [Black Stone] x 5".to_owned(),
            "x 3".to_owned(),
        ];
        merge_wrapped(&mut texts, FeedKind::Chat.options());
        assert_eq!(texts[0], "You have obtained [Milk] x 2");
        assert!(texts[1].is_empty(), "the continuation is consumed");
        assert_eq!(
            texts[2], "You have obtained [Black Stone] x 5",
            "an explicit count is never overwritten"
        );
        assert_eq!(texts[3], "x 3", "left alone when the previous has a count");
    }

    #[test]
    fn both_log_panels_allow_bare_rows() {
        assert!(!FeedKind::Chat.options().bare_items);
        assert!(FeedKind::ItemLog.options().bare_items);
        assert!(FeedKind::RareLog.options().bare_items);
        assert!(!FeedKind::ItemLog.options().rare_feed);
        assert!(FeedKind::RareLog.options().rare_feed);
        assert_eq!(FeedKind::default(), FeedKind::Chat);
    }

    #[test]
    fn a_rare_log_bare_row_is_a_rare_drop() {
        let parsed = parse_events("Potato x3", FeedKind::RareLog.options());
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].item, "Potato");
        assert_eq!(parsed[0].quantity, 3);
        assert_eq!(parsed[0].kind, vision_core::EventKind::RareDrop);
    }

    #[test]
    fn the_item_log_counts_its_first_visible_rows_and_clears_on_empty() {
        let event = |item: &str| ItemEvent::new(item, 1, vision_core::EventKind::Drop);
        let mut tracker = Tracker::for_kind(FeedKind::ItemLog);
        let first = vec![Some(event("Milk")), Some(event("Beer"))];
        assert_eq!(tracker.ingest(first.clone(), false).0.len(), 2);
        assert_eq!(tracker.ingest(first, false).0, Vec::new(), "stable panel");
        let replaced = vec![Some(event("Milk")), Some(event("Cron Stone"))];
        assert_eq!(
            tracker.ingest(replaced.clone(), false).0,
            vec![event("Cron Stone")]
        );
        assert_eq!(tracker.ingest(Vec::new(), true).0, Vec::new());
        assert_eq!(tracker.ingest(replaced.clone(), false).0, Vec::new());
        assert_eq!(tracker.ingest(Vec::new(), true).0, Vec::new());
        assert_eq!(tracker.ingest(Vec::new(), true).0, Vec::new());
        let again = vec![Some(event("Milk")), Some(event("Beer"))];
        assert_eq!(
            tracker.ingest(again, false).0.len(),
            2,
            "two empty scans clear"
        );
    }

    #[test]
    fn the_chat_pipeline_does_not_use_the_popup_tracker() {
        let event = || ItemEvent::new("Milk", 1, vision_core::EventKind::Drop);
        let mut tracker = Tracker::for_kind(FeedKind::Chat);
        assert_eq!(tracker.ingest(vec![Some(event())], false).0, Vec::new());
        assert_eq!(tracker.ingest(vec![Some(event())], false).0, Vec::new());
    }

    #[test]
    fn outcome_defaults_to_no_items() {
        let outcome = FrameOutcome::default();
        assert!(outcome.items.is_empty());
        assert!(!outcome.ambiguous);
        assert_eq!(outcome.extra_receipts, 0);
        assert_eq!(outcome.abstained, 0);
        assert_eq!(outcome.bands, 0);
    }

    #[test]
    fn ink_bands_find_text_lines_without_a_row_height() {
        let mut feed = RgbImage::from_pixel(320, 160, Rgb([18, 16, 22]));
        for (top, bottom) in [(24u32, 40u32), (70, 86), (118, 134)] {
            for y in top..bottom {
                for x in 18..300 {
                    if (x / 3) % 3 != 0 {
                        feed.put_pixel(x, y, Rgb([232, 228, 220]));
                    }
                }
            }
        }
        let bands = detect_bands(&feed, 16);
        assert_eq!(bands.len(), 3, "one band per text line");
        for band in &bands {
            assert_eq!(band.width(), 320);
            assert!(
                band.height() >= 12 && band.height() <= 22,
                "{}",
                band.height()
            );
        }
    }

    #[test]
    fn ink_bands_ignore_an_empty_panel() {
        let feed = RgbImage::from_pixel(320, 160, Rgb([18, 16, 22]));
        assert!(detect_bands(&feed, 16).is_empty());
        assert!(detect_bands(&RgbImage::new(0, 0), 16).is_empty());
    }

    #[test]
    fn ink_bands_keep_the_newest_when_capped() {
        let mut feed = RgbImage::from_pixel(200, 240, Rgb([0, 0, 0]));
        for index in 0..6u32 {
            let top = 10 + index * 36;
            for y in top..top + 14 {
                for x in 10..190 {
                    feed.put_pixel(x, y, Rgb([255, 255, 255]));
                }
            }
        }
        let bands = detect_bands(&feed, 2);
        assert_eq!(bands.len(), 2);
        assert!(bands[1].height() >= 14);
    }

    #[test]
    fn reset_starts_a_new_baseline() {
        let catalog = Catalog::from_names(["Black Stone"]);
        let mut pipeline = FeedPipeline::new(6, catalog);
        pipeline.reset();
        assert_eq!(pipeline.rows(), 6);
    }

    #[test]
    fn parsed_rows_are_memoized_but_stay_exact() {
        let catalog = Catalog::from_names(["Black Stone"]);
        let mut reads = RowReads::default();
        let first = reads.get_or_parse(
            "You have obtained [Black Stone] x 10",
            FeedKind::Chat,
            &catalog,
        );
        let second = reads.get_or_parse(
            "You have obtained [Black Stone] x 10",
            FeedKind::Chat,
            &catalog,
        );
        assert_eq!(
            first.event.as_ref().map(|event| event.item.as_str()),
            Some("Black Stone")
        );
        assert_eq!(first.event.as_ref().map(|event| event.quantity), Some(10));
        assert_eq!(second.event, first.event);
        assert!(!first.abstained);
        assert_eq!(reads.map.len(), 1);

        let unknown =
            reads.get_or_parse("You have obtained [Unlisted] x 2", FeedKind::Chat, &catalog);
        assert!(unknown.event.is_none());
        assert!(unknown.abstained, "an unknown name must abstain, not guess");
        assert_eq!(reads.map.len(), 2);
    }

    #[test]
    fn the_scan_fold_is_order_sensitive() {
        assert_eq!(scan_fingerprint(&[1, 2]), scan_fingerprint(&[1, 2]));
        assert_ne!(scan_fingerprint(&[1, 2]), scan_fingerprint(&[2, 1]));
        assert_ne!(scan_fingerprint(&[]), scan_fingerprint(&[0]));
    }

    #[test]
    fn the_memo_replays_the_tracker_without_recounting() {
        let catalog = Catalog::from_names(["Black Stone"]);
        let mut pipeline = FeedPipeline::new(3, catalog);
        let event = ItemEvent::new("Black Stone", 1, vision_core::EventKind::Drop);
        let first = vec![Some(event.clone()), Some(event.clone()), Some(event)];
        let (events, ambiguous) = pipeline.tracker.ingest(first.clone(), false);
        assert!(events.is_empty(), "the first frame is a baseline");
        assert!(!ambiguous);
        let memo = ScanMemo {
            slots: first,
            extra_receipts: 0,
            abstained: 0,
        };
        let outcome = FeedPipeline::replay_scan(&mut pipeline.tracker, &memo, false, 3);
        assert!(outcome.events.is_empty(), "a repeated scan is not new loot");
        assert!(!outcome.ambiguous);
        assert_eq!(outcome.recognized, 0);
        assert_eq!(outcome.resolved, 3);
        assert_eq!(outcome.items, vec![Some("Black Stone".to_owned()); 3]);
        assert_eq!(outcome.bands, 3);
    }

    #[test]
    fn in_place_rows_hash_and_resize_exactly_like_their_crops() {
        let feed = feed(100, 60);
        let rows = split_rows(&feed, 3);
        for (index, crop) in rows.iter().enumerate() {
            let source = BandSource::Rows(&feed, index as u32 * 20, 20);
            assert_eq!(source.print(), fingerprint(crop.as_raw()));
            assert_eq!(source.resized(48).as_raw(), resize_line(crop, 48).as_raw());
        }
    }
}
