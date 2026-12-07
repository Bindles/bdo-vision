//! Real-model regression for the batched recognition path.
//!
//! The 21 MB recognizer is gitignored, so this test is `#[ignore]`d by default.
//! Run it on a development checkout that has the pinned assets:
//!
//! ```bash
//! cargo test -p vision-cli --test model_batch -- --ignored
//! ```

use std::path::Path;
use vision_ocr::Dictionary;
use vision_pipeline::{LINE_WIDTH, recognize_lines, resize_line, split_rows};

#[test]
#[ignore = "requires the gitignored PP-OCRv6 assets in engine/spike/models"]
fn batching_preserves_text_and_order() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let models = root.join("spike/models");
    let model = models.join("paddle_rec.onnx");
    let dict_path = models.join("dict.txt");
    let runtime = models.join("onnxruntime.dll");
    let frame = root.join("spike/chat-frames/frame-001.png");
    for path in [&model, &dict_path, &runtime, &frame] {
        assert!(path.is_file(), "missing test asset: {}", path.display());
    }

    let environment = ort::init_from(&runtime)
        .expect("load ONNX Runtime")
        .with_name("bdo-vision-batch-test")
        .build()
        .expect("build ONNX Runtime environment");
    let mut session = ort::session::Session::builder(&environment)
        .expect("session builder")
        .commit_from_file(&model)
        .expect("load model");
    let dict =
        Dictionary::from_lines(&std::fs::read_to_string(&dict_path).expect("read dictionary"));
    let feed = image::open(&frame).expect("open frame").to_rgb8();
    let lines: Vec<_> = split_rows(&feed, 6)
        .iter()
        .map(|band| resize_line(band, LINE_WIDTH))
        .collect();

    let mut single = Vec::with_capacity(lines.len());
    for line in &lines {
        let text = recognize_lines(&mut session, &dict, std::slice::from_ref(line))
            .expect("single-row recognition");
        single.push(text[0].clone());
    }
    let batch = recognize_lines(&mut session, &dict, &lines).expect("batched recognition");

    assert_eq!(
        batch, single,
        "a batch must decode exactly the same text as one call per row, in order"
    );
    assert!(
        single.iter().any(|text| !text.trim().is_empty()),
        "the fixture produced no text; the comparison proved nothing"
    );
}
