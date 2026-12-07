//! PP-OCRv6 post-processing, with no ONNX Runtime dependency.
//!
//! The recognizer maps `0` to blank, `1..=dict.len()` to dictionary entries, and
//! the final class to a space. Input is RGB, height 48, `value / 127.5 - 1`,
//! planar CHW — the exact preprocessing the P0 spike verified.

/// Character dictionary, one entry per line (the Paddle `character_dict`).
#[derive(Debug, Default, Clone)]
pub struct Dictionary {
    entries: Vec<String>,
}

impl Dictionary {
    pub fn from_lines(raw: &str) -> Self {
        Self {
            entries: raw.lines().map(str::to_owned).collect(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Dictionary entry for a class index (1-based; class 0 is blank).
    pub fn entry(&self, class: usize) -> Option<&str> {
        class
            .checked_sub(1)
            .and_then(|index| self.entries.get(index))
            .map(String::as_str)
    }
}

/// Greedy CTC: argmax per step, collapse repeats, drop blanks.
pub fn ctc_greedy(logits: &[f32], steps: usize, classes: usize, dict: &Dictionary) -> String {
    debug_assert_eq!(logits.len(), steps * classes);
    let mut text = String::new();
    let mut previous = 0usize;
    for step in 0..steps {
        let row = &logits[step * classes..(step + 1) * classes];
        let mut best = 0usize;
        for (index, value) in row.iter().enumerate() {
            if *value > row[best] {
                best = index;
            }
        }
        if best != 0 && best != previous {
            if let Some(entry) = dict.entry(best) {
                text.push_str(entry);
            } else if best == classes - 1 {
                text.push(' ');
            }
        }
        previous = best;
    }
    text
}

/// RGB pixels in, planar CHW floats in `[-1, 1]` out.
pub fn normalize_chw(rgb: &[u8], width: usize, height: usize) -> Vec<f32> {
    let mut data = vec![0f32; 3 * width * height];
    normalize_chw_into(rgb, width, height, &mut data);
    data
}

/// Normalize one RGB buffer into a caller-owned CHW slice.
///
/// The batched path writes every row straight into one tensor, so a frame of
/// dirty rows does not allocate one temporary per row.
pub fn normalize_chw_into(rgb: &[u8], width: usize, height: usize, out: &mut [f32]) {
    assert_eq!(rgb.len(), width * height * 3, "RGB buffer size");
    assert_eq!(out.len(), 3 * width * height, "CHW buffer size");
    let plane = width * height;
    for pixel in 0..plane {
        for channel in 0..3 {
            out[channel * plane + pixel] = f32::from(rgb[pixel * 3 + channel]) / 127.5 - 1.0;
        }
    }
}

/// Stack equally sized RGB rows into one NCHW batch, in order.
///
/// Row `index` occupies `data[index * 3 * width * height ..]`; row-major order
/// is part of the contract because a batch result is decoded per row.
pub fn batch_chw(rows: &[&[u8]], width: usize, height: usize) -> Vec<f32> {
    let row_len = 3 * width * height;
    let mut data = vec![0f32; rows.len() * row_len];
    for (index, row) in rows.iter().enumerate() {
        normalize_chw_into(
            row,
            width,
            height,
            &mut data[index * row_len..(index + 1) * row_len],
        );
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    fn argmax_rows(rows: &[[f32; 4]]) -> Vec<f32> {
        rows.iter().flatten().copied().collect()
    }

    #[test]
    fn ctc_collapses_repeats_and_drops_blanks() {
        let dict = Dictionary::from_lines("A\nB\n");
        let logits = argmax_rows(&[
            [0.0, 9.0, 0.0, 0.0],
            [0.0, 9.0, 0.0, 0.0],
            [9.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 9.0, 0.0],
            [0.0, 0.0, 0.0, 9.0],
        ]);
        assert_eq!(ctc_greedy(&logits, 5, 4, &dict), "AB ");
    }

    #[test]
    fn ctc_keeps_a_repeat_separated_by_a_blank() {
        let dict = Dictionary::from_lines("A\nB\n");
        let logits = argmax_rows(&[
            [0.0, 9.0, 0.0, 0.0],
            [9.0, 0.0, 0.0, 0.0],
            [0.0, 9.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ]);
        assert_eq!(ctc_greedy(&logits, 4, 4, &dict), "AA");
    }

    #[test]
    fn blank_only_is_empty() {
        let dict = Dictionary::from_lines("A\nB\n");
        let logits = argmax_rows(&[[9.0, 0.0, 0.0, 0.0], [9.0, 0.0, 0.0, 0.0]]);
        assert_eq!(ctc_greedy(&logits, 2, 4, &dict), "");
    }

    #[test]
    fn normalization_matches_paddle() {
        let white = normalize_chw(&[255, 255, 255], 1, 1);
        assert_eq!(white, vec![1.0, 1.0, 1.0]);
        let black = normalize_chw(&[0, 0, 0], 1, 1);
        assert_eq!(black, vec![-1.0, -1.0, -1.0]);
        let mid = normalize_chw(&[127, 127, 127], 1, 1);
        assert!((mid[0] + 0.003_921_6).abs() < 1e-6);
    }

    #[test]
    fn planes_are_channel_major() {
        let data = normalize_chw(&[255, 0, 0, 0, 255, 0], 2, 1);
        // R=[1,-1], G=[-1,1], B=[-1,-1]
        assert_eq!(data, vec![1.0, -1.0, -1.0, 1.0, -1.0, -1.0]);
    }

    #[test]
    fn a_batch_keeps_each_row_in_its_own_slice() {
        // Row 0 red, row 1 green, row 2 blue: a swapped batch would be visible.
        let red = [255u8, 0, 0];
        let green = [0u8, 255, 0];
        let blue = [0u8, 0, 255];
        let rows: [&[u8]; 3] = [&red, &green, &blue];
        let data = batch_chw(&rows, 1, 1);
        assert_eq!(data.len(), 9);
        assert_eq!(&data[0..3], &[1.0, -1.0, -1.0], "red");
        assert_eq!(&data[3..6], &[-1.0, 1.0, -1.0], "green");
        assert_eq!(&data[6..9], &[-1.0, -1.0, 1.0], "blue");
        assert!(batch_chw(&[], 1, 1).is_empty());
    }

    #[test]
    fn the_in_place_normalizer_matches_the_allocating_one() {
        let rgb = [255u8, 128, 0, 7, 200, 42];
        let expected = normalize_chw(&rgb, 2, 1);
        let mut actual = vec![0f32; 6];
        normalize_chw_into(&rgb, 2, 1, &mut actual);
        assert_eq!(actual, expected);
    }

    #[test]
    fn dictionary_indexing_is_one_based() {
        let dict = Dictionary::from_lines("A\nB\n");
        assert_eq!(dict.len(), 2);
        assert_eq!(dict.entry(0), None, "class 0 is blank");
        assert_eq!(dict.entry(1), Some("A"));
        assert_eq!(dict.entry(3), None);
    }
}
