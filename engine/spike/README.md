# P0 OCR spike

Answers one question before P1 commits: **can PP-OCRv6-small run in-process on
this machine, with a pinned runtime, at the claimed cost and accuracy?**

## Run

```bash
bash fetch-models.sh                 # pinned, checksummed; models/ is gitignored
cargo run --release -- models/paddle_rec.onnx --ocr models/fixture-tight.png models/dict.txt
cargo run --release -- models/paddle_rec.onnx --bench
cargo run --release -- models/paddle_rec.onnx --batch 8 480
```

`fetch-models.sh` downloads Paddle's official `inference.onnx` (21.2 MB), its
`inference.yml` dictionary source, the RapidAI mirror (for comparison), and the
ORT 1.31 DLL from NuGet, verifying every SHA-256. It then prepares the dictionary
and both fixtures. Nothing here is packaged or published.

## Measured (release, this machine)

| Measurement | Result |
| --- | ---: |
| Tight real row, 48×480 | **5.3–5.7 ms p50, 5.7–6.3 p95** (six runs) |
| Preprocess (resize + normalize) | 0.1–2.1 ms (0.1 warm, 2.1 first read cold) |
| CTC decode (40 × 18,710) | 0.69–0.95 ms |
| **Full row path** | **≈ 5.9–8.1 ms** |
| Loose row, 48×320 | 3.87–4.10 ms p50 — but two characters lost |
| Model load, once | 72.9 ms |
| Batch of 8 rows, 48×480 | 34.9 ms total (4.36 ms/row) |
| Working set, model loaded (not private) | 69.1 MB |
| Read of the real row at 480 | `"Elixir of Demihuman Hunt x 4"` — exact |

Preprocess and decode are timed separately; the full row path includes both. The
resize filter here is `image`'s triangle; P1 must pin Paddle's cv2 bilinear with
a parity fixture before trusting it on more crops.

## Runtime finding

Windows ships `C:\Windows\System32\onnxruntime.dll` **1.17**, which supports ONNX
IR up to 9. The RapidAI PP-OCRv6 export is **IR 10**, so `load-dynamic` picks up
the system DLL and refuses the model. Paddle's official export is IR ≤ 9 and
loads on both. The release must vendor ORT 1.31+ and the model, and must never
rely on the system DLL.

Width is an accuracy lever, not only a speed dial: the same row at 48×320 lost
`r` and `human`. The reader must crop the text band tightly enough that glyphs
fill the 48 px height.
