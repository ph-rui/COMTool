# T10 step 4: launch the app and capture the rendered window.
# Primary: wgpu + FindWindow + System.Drawing CopyFromScreen (window region).
# Fallback: glow + EFRAME_SCREENSHOT_TO (eframe saves a PNG after 2 frames and exits).
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936; non-ASCII can corrupt parsing).
# Only comtool-app.exe is killed; COMTool.App.exe (user C# TUI) is never touched.
param([string]$Renderer = "wgpu")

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
}
public class WEnum {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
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
$log = "D:\Users\zhangrui\vm-rust-shot.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) {
    [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false))
    Write-Host $m
}
function Dump-ProcLogs([string]$tag) {
    foreach ($f in @("$appdir\app-stdout.log", "$appdir\app-stderr.log")) {
        if (Test-Path $f) {
            W ("--- $tag : " + (Split-Path $f -Leaf) + " (" + (Get-Item $f).Length + " bytes) ---")
            Get-Content $f -TotalCount 60 | ForEach-Object { W $_ }
        }
    }
}
function Dump-Windows([string]$tag) {
    W ("--- $tag : windows in this session ---")
    [WEnum]::All() | Select-Object -First 30 | ForEach-Object { W $_ }
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue

function TryWindowShot([string]$rend) {
    $env:COMTOOL_RS_RENDERER = $rend
    Remove-Item "$appdir\app-stdout.log","$appdir\app-stderr.log" -ErrorAction SilentlyContinue
    $proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
        -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
    W ("launched pid=" + $proc.Id + " renderer=" + $rend)
    $hwnd = [IntPtr]::Zero
    for ($i = 0; $i -lt 8; $i++) {
        Start-Sleep -Seconds 5
        if ($proc.HasExited) {
            W ("app exited early, code=" + $proc.ExitCode)
            break
        }
        $hwnd = [W32]::FindWindow($null, "COMTool (Rust)")
        if ($hwnd -ne [IntPtr]::Zero) { break }
    }
    if ($hwnd -eq [IntPtr]::Zero) {
        if (-not $proc.HasExited) {
            W ("app still alive pid=" + $proc.Id + " (window invisible to this session?)")
        }
        Dump-ProcLogs "no-window($rend)"
        Dump-Windows "no-window($rend)"
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        W ("window not found for renderer " + $rend)
        return $false
    }
    [void][W32]::ShowWindow($hwnd, 9)
    [void][W32]::SetForegroundWindow($hwnd)
    Start-Sleep -Seconds 3
    $r = New-Object W32+R
    [void][W32]::GetWindowRect($hwnd, [ref]$r)
    $w = $r.Rt - $r.L
    $h = $r.B - $r.T
    if ($w -le 0 -or $h -le 0) {
        Dump-ProcLogs "bad-rect($rend)"
        Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
        W ("bad window rect for renderer " + $rend)
        return $false
    }
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size($w, $h)))
    $g.Dispose()
    $out = Join-Path $appdir "comtool-rust-shot.png"
    $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    W ("SHOT-OK {0}x{1} renderer={2} -> {3}" -f $w, $h, $rend, $out)
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    return $true
}

if (-not (TryWindowShot $Renderer)) {
    W "primary failed; fallback: glow + EFRAME_SCREENSHOT_TO"
    $out2 = Join-Path $appdir "comtool-rust-shot-glow.png"
    Remove-Item $out2 -ErrorAction SilentlyContinue
    $env:COMTOOL_RS_RENDERER = "glow"
    $env:EFRAME_SCREENSHOT_TO = $out2
    Remove-Item "$appdir\app-stdout.log","$appdir\app-stderr.log" -ErrorAction SilentlyContinue
    $proc2 = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
        -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
    $exited = $proc2.WaitForExit(90000)
    if (-not $exited) {
        W "glow fallback: app did not exit in 90s, killing"
        $proc2.Kill()
    } else {
        W ("glow fallback: app exited, code=" + $proc2.ExitCode)
    }
    if (Test-Path $out2) {
        Copy-Item $out2 (Join-Path $appdir "comtool-rust-shot.png") -Force
        W ("SHOT-OK glow-screenshot -> " + $out2)
        exit 0
    }
    Dump-ProcLogs "glow-fallback"
    Dump-Windows "glow-fallback"
    W "SHOT-FAIL (wgpu window + glow EFRAME_SCREENSHOT_TO both failed)"
    exit 2
}
exit 0
