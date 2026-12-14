"""Quantize the PP-OCRv6 recognizer for a measured speed/memory comparison.

This is research tooling, not a release step. Dynamic int8 quantization changes
the model, so the output text must be re-read on a labelled corpus before any
accuracy claim. `vision bench --text` prints the per-row text for a parity diff.
On the 8 Dec 2026 fixtures the quantized model changed `x` to `×`, dropped one
separator and failed the bench batch/single equality guard, so it was rejected.

Requires: py -3 -m pip install onnxruntime onnx

Usage:
  py -3 scripts/quantize_ocr.py engine/spike/models/paddle_rec.onnx \\
      engine/spike/models/paddle_rec_int8.onnx
"""
import argparse
from pathlib import Path

try:
    from onnxruntime.quantization import QuantType, quantize_dynamic
except ImportError as error:  # pragma: no cover - dependency guard
    raise SystemExit(
        "onnxruntime is not installed; run: py -3 -m pip install onnxruntime onnx"
    ) from error


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    if not args.source.is_file():
        parser.error(f"model not found: {args.source}")
    quantize_dynamic(
        args.source,
        args.target,
        weight_type=QuantType.QInt8,
        per_channel=True,
        reduce_range=False,
        extra_options={"EnableSubgraph": True, "MatMulConstBOnly": False},
    )
    before = args.source.stat().st_size
    after = args.target.stat().st_size
    print(
        f"wrote {args.target} · {before / 1048576:.1f} MB -> "
        f"{after / 1048576:.1f} MB ({100 * after / before:.0f} %)"
    )


if __name__ == "__main__":
    main()
