# M3-WP7: SSH/SFTP server and Telnet server windows.
# Runs in session 1 via schtasks (interactive desktop), same pattern as WP6.
#
# Phase ssh:    start app with demo hooks, wait for the SSH port, signal
#               WP7-SSH-READY, then keep the app alive until the deploy script
#               has driven a real SFTP client against port 2222 and written
#               the hold file. The shot is taken afterwards so the log pane
#               contains the authentication and sftp session lines.
# Phase telnet: start app again, wait for port 23, send one line through a
#               TcpClient and shoot while the connection is still open.
#
# Capture: per-window PrintWindow composited onto a 1920x1080 canvas.
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
$log = "$OutDir\vm-wp7-log"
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
    W "WP7-FAIL WinCap type not compiled"
    W "WP7-DONE"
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
    W ("WP7-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP7-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp7cfg"
New-Item -ItemType Directory -Force $cfgdir | Out-Null
$config = '{"version":3,"servers":{"ssh":{"port":2222},"telnet":{"port":23}}}'
[System.IO.File]::WriteAllText("$cfgdir\config.json", $config, (New-Object System.Text.UTF8Encoding $false))
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP7-FAIL missing app exe"; W "WP7-DONE"; exit 0 }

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
    Start-Sleep -Seconds 1
}

# Any visible non-console window whose title differs from the main window is a
# top-level egui viewport such as the server management window.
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

function TestPort([int]$port) {
    $c = New-Object System.Net.Sockets.TcpClient
    try {
        $iar = $c.BeginConnect("127.0.0.1", $port, $null, $null)
        if (-not $iar.AsyncWaitHandle.WaitOne(300)) { return $false }
        $c.EndConnect($iar)
        return $true
    } catch { return $false } finally { $c.Close() }
}

function WaitPort([int]$port, [int]$timeoutSec) {
    $deadline = (Get-Date).AddSeconds($timeoutSec)
    while ((Get-Date) -lt $deadline) {
        if (TestPort $port) { return $true }
        Start-Sleep -Milliseconds 300
    }
    return $false
}

W "phase: cleanup"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Remove-Item "$OutDir\wp7-ssh.png","$OutDir\wp7-telnet.png","$OutDir\wp7-hold-done" -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue

# 1. SSH/SFTP: start, wait for port 2222, hand over to the external client.
W "phase: ssh"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir
    "COMTOOL_RS_DEMO_SERVERS" = "ssh"
    "COMTOOL_RS_DEMO_SERVERS_START" = "ssh,telnet"
}
if (-not $p) { W "WP7-FAIL ssh window"; W "WP7-DONE"; exit 0 }
if (-not (WaitViewport $p 30)) { W "WP7-FAIL servers window timeout: ssh"; StopApp $p; W "WP7-DONE"; exit 0 }
if (-not (WaitPort 2222 30)) { W "WP7-FAIL ssh port 2222 not listening"; CompositeShot "wp7-ssh" $p; StopApp $p; W "WP7-DONE"; exit 0 }
W "WP7-SSH-READY"
$hold = "$OutDir\wp7-hold-done"
$deadline = (Get-Date).AddSeconds(180)
while (-not (Test-Path $hold) -and (Get-Date) -lt $deadline) {
    if ($p.HasExited) { break }
    Start-Sleep -Milliseconds 500
}
if (-not (Test-Path $hold)) {
    W "WP7-FAIL ssh hold timeout"
    CompositeShot "wp7-ssh" $p
    StopApp $p
    W "WP7-DONE"
    exit 0
}
W "hold received"
Start-Sleep -Seconds 2
CompositeShot "wp7-ssh" $p
StopApp $p

# 2. Telnet: echo one line, shoot while the client is still connected.
W "phase: telnet"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir
    "COMTOOL_RS_DEMO_SERVERS" = "telnet"
    "COMTOOL_RS_DEMO_SERVERS_START" = "telnet"
}
if (-not $p) { W "WP7-FAIL telnet window"; W "WP7-DONE"; exit 0 }
if (-not (WaitViewport $p 30)) { W "WP7-FAIL servers window timeout: telnet"; StopApp $p; W "WP7-DONE"; exit 0 }
if (-not (WaitPort 23 30)) { W "WP7-FAIL telnet port 23 not listening"; CompositeShot "wp7-telnet" $p; StopApp $p; W "WP7-DONE"; exit 0 }
Start-Sleep -Milliseconds 500
$client = New-Object System.Net.Sockets.TcpClient
try {
    $client.Connect("127.0.0.1", 23)
    $stream = $client.GetStream()
    $bytes = [System.Text.Encoding]::ASCII.GetBytes("hello wp7`r`n")
    $stream.Write($bytes, 0, $bytes.Length)
    $stream.Flush()
    Start-Sleep -Seconds 1
    CompositeShot "wp7-telnet" $p
} catch {
    W ("WP7-FAIL telnet client: " + $_.Exception.Message)
    if (-not $p.HasExited) { CompositeShot "wp7-telnet" $p }
} finally {
    $client.Close()
}
Start-Sleep -Milliseconds 500
StopApp $p

if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP7-DONE"
exit 0
