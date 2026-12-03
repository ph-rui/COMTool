# Interactive-session screenshot with diagnostics (run via scheduled task in user console session).
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936; non-ASCII can corrupt parsing).
# Only comtool-app.exe is killed; COMTool.App.exe (user C# TUI) is never touched.
param([string]$Tag = "diag")

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W32 {
    [DllImport("user32.dll")] public static extern IntPtr FindWindow(string c, string n);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    public static IntPtr ByPid(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p;
            GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(256);
                GetWindowText(h, sb, 256);
                if (sb.Length > 0) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static System.Collections.Generic.List<string> All() {
        var list = new System.Collections.Generic.List<string>();
        EnumWindows((h, l) => {
            var sb = new StringBuilder(256);
            GetWindowText(h, sb, 256);
            if (sb.Length > 0) {
                uint pid;
                GetWindowThreadProcessId(h, out pid);
                list.Add((IsWindowVisible(h) ? "V " : "H ") + "pid=" + pid + " " + sb.ToString());
            }
            return true;
        }, IntPtr.Zero);
        return list;
    }
}
'@
$log = "D:\Users\zhangrui\vm-rust-shot-interactive.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue

function Sample-Proc([int]$id) {
    try {
        $p = Get-Process -Id $id -ErrorAction Stop
        return ("cpu=" + [math]::Round($p.CPU, 2) + "s threads=" + $p.Threads.Count + " ws=" + [math]::Round($p.WorkingSet64 / 1MB, 1) + "MB")
    } catch { return "process gone" }
}

W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " tag=" + $Tag)
$env:COMTOOL_RS_RENDERER = "wgpu"
$env:COMTOOL_RS_DEMO_OPEN = "local"
$cfg = "D:\Users\zhangrui\comtool-rs\shot-local-config.json"
Remove-Item $cfg -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stdout.log","$appdir\app-stderr.log" -ErrorAction SilentlyContinue
$proc = Start-Process -FilePath $exe -ArgumentList @("--config", $cfg) -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id + " renderer=wgpu open=local cfg=" + $cfg)

$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 45; $i++) {
    Start-Sleep -Seconds 2
    $hwnd = [W32]::ByPid($proc.Id)
    if ($hwnd -ne [IntPtr]::Zero) {
        W ("window found by pid at t=" + (($i + 1) * 2) + "s")
        break
    }
    if ($proc.HasExited) {
        W ("app exited code=" + $proc.ExitCode + " at t=" + (($i + 1) * 2) + "s")
        break
    }
    if ($i -eq 4)  { W ("t=10s " + (Sample-Proc $proc.Id)) }
    if ($i -eq 14) {
        W ("t=30s " + (Sample-Proc $proc.Id))
        $win = [WEnum]::All()
        W ("windows at t=30s: count=" + $win.Count)
        $win | Select-Object -First 25 | ForEach-Object { W $_ }
    }
    if ($i -eq 29) {
        W ("t=60s " + (Sample-Proc $proc.Id))
        $win = [WEnum]::All()
        W ("windows at t=60s: count=" + $win.Count)
        $win | Select-Object -First 25 | ForEach-Object { W $_ }
    }
}

if ($hwnd -ne [IntPtr]::Zero) {
    [void][W32]::ShowWindow($hwnd, 9)
    [void][W32]::SetForegroundWindow($hwnd)
    Start-Sleep -Seconds 4
    $r = New-Object W32+R
    [void][W32]::GetWindowRect($hwnd, [ref]$r)
    $w = $r.Rt - $r.L
    $h = $r.B - $r.T
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size($w, $h)))
    $g.Dispose()
    $out = Join-Path $appdir "comtool-rust-shot.png"
    $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    W ("SHOT-OK-INTERACTIVE {0}x{1} -> {2}" -f $w, $h, $out)
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    exit 0
}

if (-not $proc.HasExited) {
    W ("final state: " + (Sample-Proc $proc.Id))
    $win = [WEnum]::All()
    W ("all windows: count=" + $win.Count)
    $win | Select-Object -First 30 | ForEach-Object { W $_ }
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
}
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 60 | ForEach-Object { W $_ }
}
if (Test-Path "$appdir\app-stdout.log") {
    W "--- app-stdout ---"
    Get-Content "$appdir\app-stdout.log" -TotalCount 20 | ForEach-Object { W $_ }
}
W "SHOT-FAIL-INTERACTIVE-2"
exit 2
