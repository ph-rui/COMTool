# M4-WP1: remote monitor status bar acceptance.
# Runs in session 1 via schtasks (interactive desktop), same pattern as WP7.
# Opens an SSH session to the Linux acceptance host 172.16.66.48:22 with the
# session's monitor flag on, switches to the SSH browser page so the SFTP
# footer toggle is visible, waits for several 2 s samples, then captures the
# main window with the status bar segments.
#
# Capture: per-window PrintWindow composited onto a 1920x1080 canvas.
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
$log = "$OutDir\vm-wp1-log"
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
    W "WP1-FAIL WinCap type not compiled"
    W "WP1-DONE"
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
    W ("WP1-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP1-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp1cfg"
New-Item -ItemType Directory -Force $cfgdir | Out-Null
# SSH session to this Linux host (172.16.66.48); monitor enabled at open.
$config = '{"version":3,"sshSessions":[{"key":"zlgmcu@172.16.66.48:22","host":"172.16.66.48","port":22,"user":"zlgmcu","alias":"zlgmcu","ssh_key":"C:\\Users\\zhangrui\\.ssh\\id_rsa","monitor":true}]}'
[System.IO.File]::WriteAllText("$cfgdir\config.json", $config, (New-Object System.Text.UTF8Encoding $false))
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP1-FAIL missing app exe"; W "WP1-DONE"; exit 0 }

$ENV_KEYS = @(
    "COMTOOL_RS_DEMO_OPEN","COMTOOL_RS_DEMO_SFTP","COMTOOL_AVALONIA_CONFIG_DIR",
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
}

W "phase: cleanup"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Remove-Item "$OutDir\m4-wp1-monitor.png","$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue

W "phase: monitor"
$p = StartApp @{
    "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir
    "COMTOOL_RS_DEMO_OPEN" = "ssh:zlgmcu@172.16.66.48:22"
    "COMTOOL_RS_DEMO_SFTP" = "1"
}
if (-not $p) { W "WP1-FAIL window"; W "WP1-DONE"; exit 0 }
# 2 s pollen interval; wait >3 samples plus SSH/SFTP handshake.
Start-Sleep -Seconds 18
CompositeShot "m4-wp1-monitor" $p
if (Test-Path $appdir\app-stderr.log) {
    W "app-stderr:"
    Get-Content $appdir\app-stderr.log | ForEach-Object { W ("  " + $_) }
}
StopApp $p
W "WP1-DONE"
