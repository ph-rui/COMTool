# EFRAME_SCREENSHOT_TO window-content capture (works even when the desktop
# is locked; no CopyFromScreen, no window manipulation).
# Launches comtool-app.exe with glow + EFRAME_SCREENSHOT_TO; eframe saves the
# window framebuffer after 2 passes and exits. Only comtool-app.exe touched.
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$Tag = "default", [string]$Dialog = "", [string]$Remove = "")
$log = "D:\Users\zhangrui\vm-app3-" + $Tag + "-log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
$shot = "D:\Users\zhangrui\vm-app3-" + $Tag + ".png"
Remove-Item $shot -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue

# glow backend: wgpu has no EFRAME_SCREENSHOT_TO support in eframe 0.37;
# the locked session 1 desktop still has a live display, so GL 2.0+ is available.
$env:COMTOOL_RS_RENDERER = "glow"
$env:EFRAME_SCREENSHOT_TO = $shot
if ($Dialog -ne "") { Set-Item Env:COMTOOL_RS_DEMO_DIALOG $Dialog } else { Remove-Item Env:COMTOOL_RS_DEMO_DIALOG -ErrorAction SilentlyContinue }
if ($Remove -ne "") { Set-Item Env:COMTOOL_RS_DEMO_REMOVE $Remove } else { Remove-Item Env:COMTOOL_RS_DEMO_REMOVE -ErrorAction SilentlyContinue }

W ("session id=" + (Get-Process -Id $PID).SessionId + " tag=" + $Tag + " time=" + (Get-Date -Format "HH:mm:ss"))
$proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id)
$ok = $proc.WaitForExit(120000)
if (-not $ok) { $proc.Kill(); W "TIMEOUT 120s" }
W ("app exited code=" + $proc.ExitCode)
if (Test-Path $shot) { W ("SHOT-OK bytes=" + (Get-Item $shot).Length) } else { W "SHOT-MISSING" }
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 30 | ForEach-Object { W $_ }
}
W "APP3-DONE"
exit 0
