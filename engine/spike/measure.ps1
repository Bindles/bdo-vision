$ErrorActionPreference = "Stop"
$env:ORT_DYLIB_PATH = (Resolve-Path ".\models\onnxruntime.dll").Path
$p = Start-Process -FilePath ".\target\release\vision-ocr-spike.exe" `
    -ArgumentList @("models\paddle_rec.onnx", "--bench", "3000") -PassThru
Start-Sleep -Seconds 4
$q = Get-Process -Id $p.Id
"working_set_mb {0:N1} peak_mb {1:N1}" -f ($q.WorkingSet64 / 1MB), ($q.PeakWorkingSet64 / 1MB)
Stop-Process -Id $p.Id -Force
