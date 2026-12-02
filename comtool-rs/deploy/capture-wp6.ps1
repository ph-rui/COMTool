# M3-WP6: network scanner and port scanner windows.
# Runs in session 1 via schtasks (interactive desktop).
# Two runs: network scan of 172.16.66.1-254, port scan of 172.16.66.48:1-1000.
# The app opens the scan window and starts it from the COMTOOL_RS_DEMO_*
# hook; the shot is taken once the window is up and results have settled.
# Capture: per-window PrintWindow composited onto a 1920x1080 canvas
# (works while the session desktop is covered by the lock screen).
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
$log = "$OutDir\vm-wp6-log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) {
    [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false))
    Write-Host $m
}
$capDef = @'
using System;
using System.IO;
using System.Text;
using System.Drawing;
using System.Runtime.InteropServices;
public class WinCap {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern int GetClassName(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    public struct Win { public IntPtr H; public string Title; public string Class; public R Rect; }
    public static IntPtr MainHandle(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p2;
            GetWindowThreadProcessId(h, out p2);
            if (p2 == pid) {
                var t = new StringBuilder(256);
                GetWindowText(h, t, 256);
                if (t.ToString() == "COMTool (Rust)" && IsWindowVisible(h)) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static System.Collections.Generic.List<Win> VisibleWins(uint pid) {
        var list = new System.Collections.Generic.List<Win>();
        EnumWindows((h, l) => {
            uint p2; GetWindowThreadProcessId(h, out p2);
            if (p2 == pid && IsWindowVisible(h)) {
                R r; GetWindowRect(h, out r);
                var t = new StringBuilder(256); GetWindowText(h, t, 256);
                var c = new StringBuilder(128); GetClassName(h, c, 128);
                list.Add(new Win { H = h, Title = t.ToString(), Class = c.ToString(), Rect = r });
            }
            return true;
        }, IntPtr.Zero);
        return list;
    }
    public static bool SavePng(IntPtr h, string path, out string detail) {
        detail = "";
        R r;
        if (!GetWindowRect(h, out r)) { detail = "GetWindowRect failed"; return false; }
        int w = r.Rt - r.L, ht = r.B - r.T;
        if (w <= 0 || ht <= 0) { detail = "empty rect"; return false; }
        if (w > 3200) w = 3200; if (ht > 2200) ht = 2200;
        var bmp = new Bitmap(w, ht, System.Drawing.Imaging.PixelFormat.Format32bppArgb);
        try {
            using (var g = Graphics.FromImage(bmp)) {
                g.Clear(System.Drawing.Color.Magenta);
                IntPtr hdc = g.GetHdc();
                PrintWindow(h, hdc, 2);
                g.ReleaseHdc(hdc);
            }
            bmp.Save(path, System.Drawing.Imaging.ImageFormat.Png);
            detail = "ok " + w + "x" + ht;
            return true;
        } catch (Exception ex) {
            detail = "ex: " + ex.Message;
            return false;
        } finally {
            bmp.Dispose();
        }
    }
}
'@
$ct = Add-Type -PassThru -TypeDefinition $capDef -ReferencedAssemblies "System.Drawing" 2>&1
foreach ($item in $ct) { W ("Add-Type: " + $item) }
if (-not (($ct | ForEach-Object { "$_" }) -contains "WinCap")) {
    W "WP5-FAIL WinCap type not compiled"
    W "WP5-DONE"
    exit 1
}

function CompositeShot([string]$name, $proc) {
    $bmp = New-Object System.Drawing.Bitmap(1920, 1080)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.Clear([System.Drawing.Color]::FromArgb(24, 26, 32))
    $wins = [WinCap]::VisibleWins($proc.Id)
    function DrawAt($g, $w, $tmp, [int]$x, [int]$y) {
        Remove-Item $tmp -ErrorAction SilentlyContinue
        $detail = ""
        [WinCap]::SavePng($w.H, $tmp, [ref]$detail) | Out-Null
        if (-not (Test-Path $tmp)) { W ("  win skip [" + $w.Title + "]: " + $detail); return }
        $bytes = [System.IO.File]::ReadAllBytes($tmp)
        $stream = New-Object System.IO.MemoryStream(,$bytes)
        $img = [System.Drawing.Image]::FromStream($stream)
        $g.DrawImage($img, $x, $y)
        $img.Dispose(); $stream.Dispose()
        W ("  win drawn [" + $w.Title + "] at " + $x + "," + $y + " (" + $detail + ")")
    }
    # main window fills the canvas; titled child viewports centered on top.
    # Console windows (never present in production, see windows_subsystem) and
    # titleless helper windows (winit event target etc.) are skipped.
    foreach ($w in $wins) { if ($w.Title -eq "COMTool (Rust)") { DrawAt $g $w "$OutDir\.wincap-tmp.png" 0 0 } }
    foreach ($w in $wins) {
        if ($w.Title -ne "COMTool (Rust)" -and $w.Title.Length -gt 0 -and $w.Class -ne "ConsoleWindowClass") {
            $rw = $w.Rect.Rt - $w.Rect.L
            $rh = $w.Rect.B - $w.Rect.T
            $x = [int](1920 - $rw) / 2
            $y = [int](1080 - $rh) / 2
            if ($x -lt 0) { $x = 0 }
            if ($y -lt 0) { $y = 0 }
            DrawAt $g $w "$OutDir\.wincap-tmp.png" $x $y
        }
    }
    $g.Dispose()
    $path = "$OutDir\" + $name + ".png"
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    W ("shot " + $name + " windows=" + $wins.Count)
}

trap {
    W ("WP6-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP6-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp6cfg"
New-Item -ItemType Directory -Force $cfgdir | Out-Null
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP6-FAIL missing app exe"; W "WP6-DONE"; exit 0 }

$ENV_KEYS = @(
    "COMTOOL_RS_DEMO_NETSCAN","COMTOOL_RS_DEMO_PORTSCAN","COMTOOL_AVALONIA_CONFIG_DIR",
    "COMTOOL_RS_RENDERER"
)

function StartApp([hashtable]$EnvVars) {
    taskkill /f /im comtool-app.exe 2>$null | Out-Null
    Start-Sleep -Milliseconds 500
    foreach ($k in $ENV_KEYS) { Remove-Item ("Env:" + $k) -ErrorAction SilentlyContinue }
    foreach ($k in $EnvVars.Keys) { Set-Item ("Env:" + $k) $EnvVars[$k] }
    $p = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
    $main = [IntPtr]::Zero
    for ($i = 0; $i -lt 40; $i++) {
        Start-Sleep -Milliseconds 500
        if ($p.HasExited) { W ("app exited code=" + $p.ExitCode); break }
        $main = [WinCap]::MainHandle($p.Id)
        if ($main -ne [IntPtr]::Zero) { break }
    }
    if ($main -eq [IntPtr]::Zero) {
        W "WINDOW-NOT-FOUND"
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        return $null
    }
    [void][WinCap]::ShowWindow($main, 3)
    [void][WinCap]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1920, 1040, 4)
    return $p
}

function StopApp($p) {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 1
}

# The scan viewport title is Chinese, so identify it structurally:
# any visible non-console window whose title is not the main window title.
function ScanWindowCount($proc) {
    $n = 0
    foreach ($w in [WinCap]::VisibleWins($proc.Id)) {
        if ($w.Title -ne "COMTool (Rust)" -and $w.Title.Length -gt 0 -and $w.Class -ne "ConsoleWindowClass") { $n++ }
    }
    return $n
}

function WaitScanWindow($proc, [int]$timeoutSec) {
    $deadline = (Get-Date).AddSeconds($timeoutSec)
    while ((Get-Date) -lt $deadline) {
        if ($proc.HasExited) { return $false }
        if ((ScanWindowCount $proc) -gt 0) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

function Shot([string]$name, [hashtable]$env, [int]$settleSec) {
    $t0 = Get-Date
    $p = StartApp $env
    if (-not $p) { W ("WP6-FAIL " + $name + " window"); return }
    if (-not (WaitScanWindow $p 30)) {
        W ("WP6-FAIL scan window timeout: " + $name)
        StopApp $p
        return
    }
    W ("scan window " + $name + " ready after " + [int]((Get-Date) - $t0).TotalSeconds + "s")
    Start-Sleep -Seconds $settleSec
    if ($p.HasExited) { W ("WP6-FAIL " + $name + " app exited code=" + $p.ExitCode); return }
    CompositeShot $name $p
    StopApp $p
}

W "phase: cleanup"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Remove-Item "$OutDir\wp6-netscan.png","$OutDir\wp6-portscan.png" -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue

# 1. network scanner: local /24 with the seven service probes
W "phase: netscan"
$env = @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir
    "COMTOOL_RS_DEMO_NETSCAN" = "172.16.66.1-254"
}
Shot "wp6-netscan" $env 20

# 2. port scanner: the Linux dev box, 1-1000 (22/111/139/445 expected)
W "phase: portscan"
$env = @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir
    "COMTOOL_RS_DEMO_PORTSCAN" = "172.16.66.48:1-1000"
}
Shot "wp6-portscan" $env 10

if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP6-DONE"
exit 0
