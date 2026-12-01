# M2-WP4 end-to-end: ZMODEM over TCP loopback with examples/peer.exe.
# Scenarios: receive, send, cancel. Runs in session 1 via schtasks.
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class SW4 {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    public static IntPtr FindByPid(uint wantPid, string title) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint pid;
            GetWindowThreadProcessId(h, out pid);
            if (pid == wantPid) {
                var sb = new StringBuilder(256);
                GetWindowText(h, sb, 256);
                if (sb.ToString() == title && IsWindowVisible(h)) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
}
'@
$log = "$OutDir\vm-wp4-log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) {
    [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false))
    Write-Host $m
}
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function FullShot([string]$name) {
    $b = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
    $g = [System.Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $g.Dispose()
    $path = "$OutDir\" + $name + ".png"
    $b.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    W ("shot " + $name + " " + $bounds.Width + "x" + $bounds.Height)
}

trap {
    W ("WP4-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP4-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$srcdir = "$OutDir\comtool-rs"
$peerExe = "$srcdir\target\release\examples\peer.exe"
$cfgdir = "$OutDir\wp4cfg"
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP4-FAIL missing app exe"; W "WP4-DONE"; exit 0 }
if (-not (Test-Path $peerExe)) { W "WP4-FAIL missing peer exe"; W "WP4-DONE"; exit 0 }
if (-not (Test-Path "$cfgdir\config.json")) { W "WP4-FAIL missing config"; W "WP4-DONE"; exit 0 }

function NewRandomFile([string]$path, [int]$length) {
    $bytes = New-Object byte[] $length
    $rng = [System.Security.Cryptography.RandomNumberGenerator]::Create()
    $rng.GetBytes($bytes)
    $rng.Dispose()
    [System.IO.File]::WriteAllBytes($path, $bytes)
}

function WaitFile([string]$path, [int]$length, [int]$timeoutMs) {
    $deadline = (Get-Date).AddMilliseconds($timeoutMs)
    while ((Get-Date) -lt $deadline) {
        if (Test-Path $path) {
            if ($length -le 0 -or (Get-Item $path).Length -eq $length) { return $true }
        }
        Start-Sleep -Milliseconds 300
    }
    return (Test-Path $path)
}

function StartPeer([string]$tag, [string[]]$peerArgs) {
    $err = "$OutDir\peer-$tag.log"
    Remove-Item $err -ErrorAction SilentlyContinue
    $p = Start-Process -FilePath $peerExe -ArgumentList $peerArgs -PassThru -WindowStyle Hidden -RedirectStandardError $err -RedirectStandardOutput "$OutDir\peer-$tag.out"
    Start-Sleep -Milliseconds 1500
    return $p
}

function StopPeer($p) {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
}

function PeerExit($p) {
    if (-not $p) { return "none" }
    $p.Refresh()
    if (-not $p.HasExited) { return "running" }
    $p.WaitForExit()
    if ($null -eq $p.ExitCode) { return "unknown" }
    return [string]$p.ExitCode
}

function StartApp([hashtable]$EnvVars) {
    taskkill /f /im comtool-app.exe 2>$null | Out-Null
    Start-Sleep -Milliseconds 500
    foreach ($k in @("COMTOOL_RS_DEMO_OPEN","COMTOOL_RS_DEMO_DIALOG","COMTOOL_RS_ZMODEM_SEND","COMTOOL_RS_ZMODEM_SAVE_DIR","COMTOOL_RS_ZMODEM_CANCEL_AFTER_MS")) {
        Remove-Item ("Env:" + $k) -ErrorAction SilentlyContinue
    }
    foreach ($k in $EnvVars.Keys) { Set-Item ("Env:$k") $EnvVars[$k] }
    $p = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
    $main = [IntPtr]::Zero
    for ($i = 0; $i -lt 24; $i++) {
        Start-Sleep -Milliseconds 500
        if ($p.HasExited) { W ("app exited code=" + $p.ExitCode); break }
        $main = [SW4]::FindByPid($p.Id, "COMTool (Rust)")
        if ($main -ne [IntPtr]::Zero) { break }
    }
    if ($main -eq [IntPtr]::Zero) {
        W "WINDOW-NOT-FOUND"
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        return $null
    }
    [void][SW4]::ShowWindow($main, 3)
    [void][SW4]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1920, 1040, 0x14)
    [void][SW4]::SetForegroundWindow($main)
    return $p
}

function StopApp($p) {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 1
}

W "phase: cleanup"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Remove-Item Env:COMTOOL_RS_RENDERER -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
foreach ($n in @("win-wp4-receive","win-wp4-received","win-wp4-send","win-wp4-sent","win-wp4-cancel")) {
    Remove-Item "$OutDir\$n.png" -ErrorAction SilentlyContinue
}
Set-Item Env:COMTOOL_AVALONIA_CONFIG_DIR $cfgdir

W "phase: prepare files"
$srcDir = "$OutDir\zmodem-in"
New-Item -ItemType Directory -Force $srcDir | Out-Null
$src = "$srcDir\src.bin"
if (-not (Test-Path $src) -or (Get-Item $src).Length -ne 524288) { NewRandomFile $src 524288 }
$big = "$srcDir\big.bin"
if (-not (Test-Path $big) -or (Get-Item $big).Length -ne 4194304) { NewRandomFile $big 4194304 }
W ("src: " + (Get-FileHash $src -Algorithm SHA256).Hash)
W ("big: " + (Get-FileHash $big -Algorithm SHA256).Hash)

# --- receive: peer sends, app saves into zmodem-out ---
W "phase: receive"
$rxOut = "$OutDir\zmodem-out"
Remove-Item -Recurse -Force $rxOut -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $rxOut | Out-Null
$peer = StartPeer "rx" @("--listen","127.0.0.1:2401","--mode","send","--file",$src,"--delay-ms","30")
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "tcp:tcp:client:127.0.0.1:2401"; "COMTOOL_RS_ZMODEM_SAVE_DIR" = $rxOut }
if ($p) {
    Start-Sleep -Seconds 3
    FullShot "win-wp4-receive"
    $exited = $peer.WaitForExit(120000)
    if (-not $exited) { W "WP4-FAIL receive peer timeout" }
    $got = "$rxOut\src.bin"
    [void](WaitFile $got 524288 20000)
    Start-Sleep -Seconds 2
    FullShot "win-wp4-received"
    if (Test-Path $got) {
        $h = (Get-FileHash $got -Algorithm SHA256).Hash
        W ("received hash: " + $h)
        if ($h -eq (Get-FileHash $src -Algorithm SHA256).Hash) { W "HASH-OK receive" } else { W "WP4-FAIL receive hash" }
    } else { W "WP4-FAIL receive missing file" }
    StopApp $p
} else { W "WP4-FAIL receive window" }
W ("peer-rx exit=" + (PeerExit $peer))
StopPeer $peer

# --- send: app sends, peer receives into zmodem-peer-out ---
W "phase: send"
$txOut = "$OutDir\zmodem-peer-out"
Remove-Item -Recurse -Force $txOut -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $txOut | Out-Null
$peer = StartPeer "tx" @("--listen","127.0.0.1:2402","--mode","receive","--out",$txOut,"--delay-ms","20")
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "tcp:tcp:client:127.0.0.1:2402"; "COMTOOL_RS_ZMODEM_SEND" = $src }
if ($p) {
    Start-Sleep -Seconds 3
    FullShot "win-wp4-send"
    $exited = $peer.WaitForExit(120000)
    if (-not $exited) { W "WP4-FAIL send peer timeout" }
    $got = "$txOut\src.bin"
    [void](WaitFile $got 524288 20000)
    Start-Sleep -Seconds 2
    FullShot "win-wp4-sent"
    if (Test-Path $got) {
        $h = (Get-FileHash $got -Algorithm SHA256).Hash
        W ("sent-back hash: " + $h)
        if ($h -eq (Get-FileHash $src -Algorithm SHA256).Hash) { W "HASH-OK send" } else { W "WP4-FAIL send hash" }
    } else { W "WP4-FAIL send missing file" }
    StopApp $p
} else { W "WP4-FAIL send window" }
W ("peer-tx exit=" + (PeerExit $peer))
StopPeer $peer

# --- cancel: slow 4 MiB receive, auto-cancel after 2.5 s ---
W "phase: cancel"
$cancelOut = "$OutDir\zmodem-cancel-out"
Remove-Item -Recurse -Force $cancelOut -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $cancelOut | Out-Null
$peer = StartPeer "cancel" @("--listen","127.0.0.1:2403","--mode","send","--file",$big,"--delay-ms","100")
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "tcp:tcp:client:127.0.0.1:2403"; "COMTOOL_RS_ZMODEM_SAVE_DIR" = $cancelOut; "COMTOOL_RS_ZMODEM_CANCEL_AFTER_MS" = "2500" }
if ($p) {
    Start-Sleep -Seconds 4
    FullShot "win-wp4-cancel"
    $exited = $peer.WaitForExit(30000)
    $cancelLog = "$OutDir\peer-cancel.log"
    $cancelText = ""
    for ($i = 0; $i -lt 40; $i++) {
        if (Test-Path $cancelLog) { $cancelText = Get-Content $cancelLog -Raw }
        if ($cancelText -match "cancelled the transfer") { break }
        if (-not $peer.HasExited) { Start-Sleep -Milliseconds 250 } else { break }
    }
    W ("cancel peer log: " + ($cancelText -replace "`r`n", " | "))
    if ($cancelText -match "cancelled the transfer") {
        W "CANCEL-ABORT-OK"
    } elseif ($exited) {
        W "WP4-FAIL cancel peer did not report cancellation"
    } else {
        W "WP4-FAIL cancel peer still running"
        StopPeer $peer
    }
    StopApp $p
} else { W "WP4-FAIL cancel window" }
StopPeer $peer

if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP4-DONE"
exit 0
