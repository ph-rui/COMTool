# Rust local-terminal screenshot: launches comtool-app with DEMO_OPEN=local so a
# local cmd.exe terminal (with text) opens on first frame. Captures window by PID.
# ASCII-only (PS 5.1 / CP936). Only kills the PID it launched itself.
param([string]$Tag = "rustlocal")

Add-Type -AssemblyName System.Drawing
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W32 {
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
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(256);
                GetWindowText(h, sb, 256);
                if (sb.Length > 0) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@
$log = "D:\Users\zhangrui\shot-$Tag.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir

# fresh isolated config so we never touch the real one
$cfg = "D:\Users\zhangrui\comtool-rs\shot-local-config.json"
Remove-Item $cfg -ErrorAction SilentlyContinue

$env:COMTOOL_RS_RENDERER = "wgpu"
$env:COMTOOL_RS_DEMO_OPEN = "local"

Remove-Item "$appdir\app-stdout.log","$appdir\app-stderr.log" -ErrorAction SilentlyContinue
$proc = Start-Process -FilePath $exe -ArgumentList @("--config", $cfg) -WorkingDirectory $appdir -PassThru
W ("session=" + (Get-Process -Id $PID).SessionId + " tag=" + $Tag + " pid=" + $proc.Id)

$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 40; $i++) {
    Start-Sleep -Milliseconds 1000
    $hwnd = [W32]::ByPid($proc.Id)
    if ($hwnd -ne [IntPtr]::Zero) { W ("window at t=" + ($i + 1) + "s"); break }
    if ($proc.HasExited) { W ("exited code=" + $proc.ExitCode + " t=" + ($i + 1) + "s"); break }
}

if ($hwnd -ne [IntPtr]::Zero) {
    [void][W32]::ShowWindow($hwnd, 9)
    [void][W32]::SetForegroundWindow($hwnd)
    Start-Sleep -Seconds 6   # let cmd.exe banner + prompt + first frame render
    $r = New-Object W32+R
    [void][W32]::GetWindowRect($hwnd, [ref]$r)
    $w = $r.Rt - $r.L; $h = $r.B - $r.T
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size($w, $h)))
    $g.Dispose()
    $out = "D:\Users\zhangrui\shot-$Tag.png"
    $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    W ("SHOT-OK $w x $h -> $out")
} else {
    W "SHOT-FAIL no-window"
}
Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "DONE"
exit 0
