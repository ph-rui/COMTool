# M3-WP8: Cron server + NFS/VNC placeholder rows + Iperf server.
# Runs in session 1 via schtasks (interactive desktop), same pattern as WP7.
#
# Phase cron:  config opts into startWithApp; wait until the cron command has
#              written wp8-cron-ok.txt, then shoot the Cron panel with the
#              execution lines in the log pane.
# Phase nfs:   start the placeholder row, shoot the NFS panel and its log line.
# Phase vnc:   same for the VNC panel (URL uses the VM LAN address).
# Phase iperf: start the bundled iperf3 server on 5201, signal WP8-IPERF-READY,
#              keep the app alive while the deploy script drives a real client,
#              then shoot after the client summary has been logged.
#
# Capture: per-window PrintWindow composited onto a 1920x1080 canvas.
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
$log = "$OutDir\vm-wp8-log"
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
    W "WP8-FAIL WinCap type not compiled"
    W "WP8-DONE"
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
    W ("WP8-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP8-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgCron = "$OutDir\wp8cfg-cron"
$cfgCommon = "$OutDir\wp8cfg-common"
New-Item -ItemType Directory -Force $cfgCron | Out-Null
New-Item -ItemType Directory -Force $cfgCommon | Out-Null
$cronConfig = '{"version":3,"servers":{"cron":{"cronExpression":"* * * * *","command":"echo wp8-cron-ok> D:\\Users\\zhangrui\\wp8-cron-ok.txt","startWithApp":true},"iperf":{"port":5201}}}'
$commonConfig = '{"version":3,"servers":{"iperf":{"port":5201}}}'
[System.IO.File]::WriteAllText("$cfgCron\config.json", $cronConfig, (New-Object System.Text.UTF8Encoding $false))
[System.IO.File]::WriteAllText("$cfgCommon\config.json", $commonConfig, (New-Object System.Text.UTF8Encoding $false))
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP8-FAIL missing app exe"; W "WP8-DONE"; exit 0 }

$ENV_KEYS = @(
    "COMTOOL_RS_DEMO_SERVERS","COMTOOL_RS_DEMO_SERVERS_START","COMTOOL_AVALONIA_CONFIG_DIR",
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
    Start-Sleep -Milliseconds 500
    taskkill /f /im iperf3.exe 2>$null | Out-Null
    Start-Sleep -Seconds 1
}

function ViewportCount($proc) {
    $n = 0
    foreach ($w in [WinCap]::VisibleWins($proc.Id)) {
        if ($w.Title -ne "COMTool (Rust)" -and $w.Title.Length -gt 0 -and $w.Class -ne "ConsoleWindowClass") { $n++ }
    }
    return $n
}

function WaitViewport($proc, [int]$timeoutSec) {
    $deadline = (Get-Date).AddSeconds($timeoutSec)
    while ((Get-Date) -lt $deadline) {
        if ($proc.HasExited) { return $false }
        if ((ViewportCount $proc) -gt 0) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

# iperf3 counts every accepted TCP connection as a test; a bare connect/close
# probe would log "unable to receive cookie" and consume test #1. Ask the OS
# for the listening state instead of connecting.
function WaitListen([int]$port, [int]$timeoutSec) {
    $deadline = (Get-Date).AddSeconds($timeoutSec)
    while ((Get-Date) -lt $deadline) {
        try {
            $conn = Get-NetTCPConnection -LocalPort $port -State Listen -ErrorAction Stop
            if ($conn) { return $true }
        } catch { }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

W "phase: cleanup"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
taskkill /f /im iperf3.exe 2>$null | Out-Null
Remove-Item "$OutDir\wp8-cron.png","$OutDir\wp8-nfs.png","$OutDir\wp8-vnc.png","$OutDir\wp8-iperf.png","$OutDir\wp8-hold-done","$OutDir\wp8-cron-ok.txt" -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue

# 1. Cron: startWithApp fires at the next minute boundary; wait for the file.
W "phase: cron"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgCron
    "COMTOOL_RS_DEMO_SERVERS" = "cron"
}
if (-not $p) { W "WP8-FAIL cron window"; W "WP8-DONE"; exit 0 }
if (-not (WaitViewport $p 30)) { W "WP8-FAIL servers window timeout: cron"; StopApp $p; W "WP8-DONE"; exit 0 }
$cronFile = "$OutDir\wp8-cron-ok.txt"
$deadline = (Get-Date).AddSeconds(150)
while (-not (Test-Path $cronFile) -and (Get-Date) -lt $deadline) {
    if ($p.HasExited) { break }
    Start-Sleep -Milliseconds 500
}
if (-not (Test-Path $cronFile)) {
    W "WP8-FAIL cron command did not run"
    CompositeShot "wp8-cron" $p
    StopApp $p
    W "WP8-DONE"
    exit 0
}
W ("cron file: " + (Get-Content $cronFile -Raw).Trim())
Start-Sleep -Seconds 2
CompositeShot "wp8-cron" $p
StopApp $p

# 2. NFS placeholder row.
W "phase: nfs"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgCommon
    "COMTOOL_RS_DEMO_SERVERS" = "nfs"
    "COMTOOL_RS_DEMO_SERVERS_START" = "nfs"
}
if (-not $p) { W "WP8-FAIL nfs window"; W "WP8-DONE"; exit 0 }
if (-not (WaitViewport $p 30)) { W "WP8-FAIL servers window timeout: nfs"; StopApp $p; W "WP8-DONE"; exit 0 }
Start-Sleep -Seconds 1
CompositeShot "wp8-nfs" $p
StopApp $p

# 3. VNC placeholder row.
W "phase: vnc"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgCommon
    "COMTOOL_RS_DEMO_SERVERS" = "vnc"
    "COMTOOL_RS_DEMO_SERVERS_START" = "vnc"
}
if (-not $p) { W "WP8-FAIL vnc window"; W "WP8-DONE"; exit 0 }
if (-not (WaitViewport $p 30)) { W "WP8-FAIL servers window timeout: vnc"; StopApp $p; W "WP8-DONE"; exit 0 }
Start-Sleep -Seconds 1
CompositeShot "wp8-vnc" $p
StopApp $p

# 4. Iperf: bundled iperf3 server on 5201; external client driven by deploy script.
W "phase: iperf"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgCommon
    "COMTOOL_RS_DEMO_SERVERS" = "iperf"
    "COMTOOL_RS_DEMO_SERVERS_START" = "iperf"
}
if (-not $p) { W "WP8-FAIL iperf window"; W "WP8-DONE"; exit 0 }
if (-not (WaitViewport $p 30)) { W "WP8-FAIL servers window timeout: iperf"; StopApp $p; W "WP8-DONE"; exit 0 }
if (-not (WaitListen 5201 30)) {
    W "WP8-FAIL iperf port 5201 not listening (iperf3 binary missing?)"
    CompositeShot "wp8-iperf" $p
    StopApp $p
    W "WP8-DONE"
    exit 0
}
W "WP8-IPERF-READY"
$hold = "$OutDir\wp8-hold-done"
$deadline = (Get-Date).AddSeconds(180)
while (-not (Test-Path $hold) -and (Get-Date) -lt $deadline) {
    if ($p.HasExited) { break }
    Start-Sleep -Milliseconds 500
}
if (-not (Test-Path $hold)) {
    W "WP8-FAIL iperf hold timeout"
    CompositeShot "wp8-iperf" $p
    StopApp $p
    W "WP8-DONE"
    exit 0
}
W "hold received"
Start-Sleep -Seconds 2
CompositeShot "wp8-iperf" $p
StopApp $p

if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP8-DONE"
exit 0
