#!/usr/bin/env bash
# Fetch every P0 asset into engine/spike/models (gitignored). Pinned + verified.
# Nothing here ships: the release vendors its own checksummed copy.
set -euo pipefail
cd "$(dirname "$0")"
mkdir -p models

sha() {
  python -c "import hashlib,sys;print(hashlib.sha256(open(sys.argv[1],'rb').read()).hexdigest())" "$1"
}

fetch() {
  url=$1 out=$2 want=$3
  if [ ! -f "$out" ]; then
    echo "downloading $(basename "$out")"
    curl -fL --retry 3 -o "$out" "$url"
  fi
  actual=$(sha "$out")
  [ "$actual" = "$want" ] || { echo "CHECKSUM MISMATCH $out"; echo " want $want"; echo " got  $actual"; exit 1; }
  echo "ok $out"
}

PADDLE=https://huggingface.co/PaddlePaddle/PP-OCRv6_small_rec_onnx/resolve/main
fetch "$PADDLE/inference.onnx" models/paddle_rec.onnx \
  5435fd747c9e0efe15a96d0b378d5bd157e9492ed8fd80edf08f30d02fa24634
fetch "$PADDLE/inference.yml" models/inference.yml \
  ab078671bb49f06228eadccd34f1bb501e157f7a047095ffb943ba81512c77d1
fetch "https://huggingface.co/haotruong-hitlab/pp-ocrv6-small-onnx/resolve/main/PP-OCRv6_rec_small.onnx" \
  models/PP-OCRv6_rec_small.onnx 6f327246b50388f3c176ae304bd95767ea6dc0c9ae92153ef8cbe210b3c14884

# ONNX Runtime 1.31: Windows' system DLL is 1.17 and rejects IR-10 exports.
if [ ! -f models/onnxruntime.dll ]; then
  echo "downloading Microsoft.ML.OnnxRuntime 1.31.0 (159 MB)"
  curl -fL --retry 3 -o models/ort.nupkg \
    "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.31.0/microsoft.ml.onnxruntime.1.31.0.nupkg"
  python - <<'PY'
import shutil, zipfile
with zipfile.ZipFile("models/ort.nupkg") as package:
    with package.open("runtimes/win-x64/native/onnxruntime.dll") as source, open("models/onnxruntime.dll", "wb") as target:
        shutil.copyfileobj(source, target)
PY
  rm models/ort.nupkg
fi
actual=$(sha models/onnxruntime.dll)
[ "$actual" = "0c42dc4e278f0968fdf9ebf1b1e54a74c657a9942e70803e453c91993451cf4c" ] \
  || { echo "CHECKSUM MISMATCH models/onnxruntime.dll"; exit 1; }
echo "ok models/onnxruntime.dll"

python prepare_assets.py
