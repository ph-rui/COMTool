# T10 step 3: headless selftest on the VM.
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936; non-ASCII can corrupt parsing).
# No pty on Windows: smoke selftest uses the direct Term write path.
# raw4 pixel selftest uses system fonts (Consolas + Microsoft YaHei) and prints geometry.
Remove-Item "D:\Users\zhangrui\vm-rust-selftest.log" -ErrorAction SilentlyContinue
$log = "D:\Users\zhangrui\vm-rust-selftest.log"
function W($m) {
    [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false))
    Write-Host $m
}
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
if (-not (Test-Path $exe)) { W "SELFTEST-FAIL missing $exe"; exit 3 }
Set-Location $appdir

# kill only comtool-app.exe; never touch COMTool.App.exe (user C# TUI)
taskkill /f /im comtool-app.exe 2>$null | Out-Null

W "=== selftest-smoke ==="
& $exe --selftest-smoke 2>&1 | ForEach-Object { W $_ }
W ("smoke rc=" + $LASTEXITCODE)

W "=== selftest-replay-raw4 ==="
& $exe --selftest-replay-raw4 2>&1 | ForEach-Object { W $_ }
W ("raw4 rc=" + $LASTEXITCODE)

W "SELFTEST-DONE"
exit 0
