# M2-WP5 end-to-end: SFTP file browser against 172.16.66.48 (local sshd).
# Scenarios: browser, upload, uploaded, conflict, download, image, text,
# permissions, properties, cancel. Runs in session 1 via schtasks.
# Capture: per-window PrintWindow composited onto a 1920x1080 canvas
# (works while the session desktop is covered by the lock screen;
# full-screen CopyFromScreen would only capture the lock screen).
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
$log = "$OutDir\vm-wp5-log"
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
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr h, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int cmd);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    public struct Win { public IntPtr H; public string Title; public R Rect; }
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
                var t = new StringBuilder(256);
                GetWindowText(h, t, 256);
                list.Add(new Win { H = h, Title = t.ToString(), Rect = r });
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
    function DrawOne($g, $w, $tmp) {
        Remove-Item $tmp -ErrorAction SilentlyContinue
        $detail = ""
        [WinCap]::SavePng($w.H, $tmp, [ref]$detail) | Out-Null
        if (-not (Test-Path $tmp)) { W ("  win skip [" + $w.Title + "]: " + $detail); return }
        $bytes = [System.IO.File]::ReadAllBytes($tmp)
        $stream = New-Object System.IO.MemoryStream(,$bytes)
        $img = [System.Drawing.Image]::FromStream($stream)
        $x = $w.Rect.L; $y = $w.Rect.T
        if ($x -lt 0) { $x = 0 }
        if ($y -lt 0) { $y = 0 }
        $g.DrawImage($img, $x, $y)
        $img.Dispose(); $stream.Dispose()
        W ("  win drawn [" + $w.Title + "] at " + $x + "," + $y + " (" + $detail + ")")
    }
    # main window first, titled child viewports on top; skip titleless helpers
    foreach ($w in $wins) { if ($w.Title -eq "COMTool (Rust)") { DrawOne $g $w "$OutDir\.wincap-tmp.png" } }
    foreach ($w in $wins) { if ($w.Title -ne "COMTool (Rust)" -and $w.Title.Length -gt 0) { DrawOne $g $w "$OutDir\.wincap-tmp.png" } }
    $g.Dispose()
    $path = "$OutDir\" + $name + ".png"
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    W ("shot " + $name + " windows=" + $wins.Count)
}

trap {
    W ("WP5-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP5-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp5cfg"
$inDir = "$OutDir\wp5-in"
$dlDir = "$OutDir\wp5-out"
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP5-FAIL missing app exe"; W "WP5-DONE"; exit 0 }
if (-not (Test-Path "$cfgdir\config.json")) { W "WP5-FAIL missing config"; W "WP5-DONE"; exit 0 }
if (-not (Test-Path "$inDir\big.bin")) { W "WP5-FAIL missing wp5-in/big.bin"; W "WP5-DONE"; exit 0 }
if (-not (Test-Path "$inDir\conflict.txt")) { W "WP5-FAIL missing wp5-in/conflict.txt"; W "WP5-DONE"; exit 0 }

$ENV_KEYS = @(
    "COMTOOL_RS_DEMO_OPEN","COMTOOL_RS_DEMO_DIALOG","COMTOOL_RS_DEMO_SFTP",
    "COMTOOL_RS_SFTP_PATH","COMTOOL_RS_SFTP_UPLOAD","COMTOOL_RS_SFTP_DOWNLOAD",
    "COMTOOL_RS_SFTP_VIEW","COMTOOL_RS_SFTP_PROPS","COMTOOL_RS_SFTP_CHMOD",
    "COMTOOL_RS_SFTP_SELECT","COMTOOL_RS_SFTP_CONFLICT",
    "COMTOOL_RS_SFTP_THROTTLE_KBPS","COMTOOL_RS_SFTP_CANCEL_AFTER_MS",
    "COMTOOL_AVALONIA_CONFIG_DIR"
)

function StartApp([hashtable]$EnvVars) {
    taskkill /f /im comtool-app.exe 2>$null | Out-Null
    Start-Sleep -Milliseconds 500
    foreach ($k in $ENV_KEYS) { Remove-Item ("Env:" + $k) -ErrorAction SilentlyContinue }
    foreach ($k in $EnvVars.Keys) { Set-Item ("Env:" + $k) $EnvVars[$k] }
    $p = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
    $main = [IntPtr]::Zero
    for ($i = 0; $i -lt 24; $i++) {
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

function BaseEnv() {
    @{
        "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir
        "COMTOOL_RS_DEMO_OPEN" = "ssh:zlgmcu@172.16.66.48:22"
        "COMTOOL_RS_DEMO_SFTP" = "1"
        "COMTOOL_RS_SFTP_PATH" = "/home/zlgmcu/comtool-sftp-test"
    }
}

function Shot([string]$name, [int]$waitSec, [hashtable]$env, [string]$doneFile = "", [long]$doneSize = 0) {
    $p = StartApp $env
    if (-not $p) { W ("WP5-FAIL " + $name + " window"); return }
    Start-Sleep -Seconds $waitSec
    if ($p.HasExited) { W ("WP5-FAIL " + $name + " app exited code=" + $p.ExitCode); return }
    CompositeShot $name $p
    # After the shot, wait for the transfer to finish (file reaches full
    # size) before killing the app, so the result can be verified.
    if ($doneFile) {
        $deadline = (Get-Date).AddSeconds(60)
        while ((Get-Date) -lt $deadline) {
            if ((Test-Path $doneFile) -and ((Get-Item $doneFile).Length -eq $doneSize)) { break }
            if ($p.HasExited) { break }
            Start-Sleep -Milliseconds 300
        }
        if ((Test-Path $doneFile) -and ((Get-Item $doneFile).Length -eq $doneSize)) {
            W ("done-file " + $doneFile + " OK")
        } else {
            W ("WP5-FAIL done-file timeout: " + $doneFile)
        }
    }
    StopApp $p
}

W "phase: cleanup"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
foreach ($n in @("win-wp5-browser","win-wp5-upload","win-wp5-uploaded","win-wp5-conflict","win-wp5-download","win-wp5-image","win-wp5-text","win-wp5-permissions","win-wp5-properties","win-wp5-cancel")) {
    Remove-Item "$OutDir\$n.png" -ErrorAction SilentlyContinue
}
Remove-Item -Recurse -Force $dlDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dlDir | Out-Null

# 1. browser: list with one row selected
W "phase: browser"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_SELECT"] = "/home/zlgmcu/comtool-sftp-test/photo.png"
Shot "win-wp5-browser" 14 $env

# 2. upload: 2 MiB throttled, catch the progress bar mid-transfer
# (remote big.bin already exists from tree prep, auto-overwrite)
W "phase: upload"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\big.bin"
$env["COMTOOL_RS_SFTP_THROTTLE_KBPS"] = "256"
$env["COMTOOL_RS_SFTP_CONFLICT"] = "Overwrite"
Shot "win-wp5-upload" 8 $env

# 3. uploaded: same file again (remote now has it), auto-overwrite, done by shot time
W "phase: uploaded"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\big.bin"
$env["COMTOOL_RS_SFTP_CONFLICT"] = "Overwrite"
Shot "win-wp5-uploaded" 16 $env

# 4. conflict: remote already has conflict.txt, panel must stay open
W "phase: conflict"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\conflict.txt"
Shot "win-wp5-conflict" 12 $env

# 5. download: remote big.bin to local wp5-out, throttled, catch progress
W "phase: download"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_DOWNLOAD"] = "/home/zlgmcu/comtool-sftp-test/big.bin|" + $dlDir + "\big.bin"
$env["COMTOOL_RS_SFTP_THROTTLE_KBPS"] = "256"
Shot "win-wp5-download" 8 $env "$dlDir\big.bin" 2097152

# 6. image viewer
W "phase: image"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_VIEW"] = "/home/zlgmcu/comtool-sftp-test/photo.png"
Shot "win-wp5-image" 14 $env

# 7. text viewer
W "phase: text"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_VIEW"] = "/home/zlgmcu/comtool-sftp-test/hello.txt"
Shot "win-wp5-text" 14 $env

# 8. permissions window preset to 600
W "phase: permissions"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_CHMOD"] = "/home/zlgmcu/comtool-sftp-test/hello.txt|600"
Shot "win-wp5-permissions" 14 $env

# 9. properties window
W "phase: properties"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_PROPS"] = "/home/zlgmcu/comtool-sftp-test/photo.png"
Shot "win-wp5-properties" 14 $env

# 10. cancel: overwrite big.bin, auto-cancel 2 s in; partial file must be removed
W "phase: cancel"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\big.bin"
$env["COMTOOL_RS_SFTP_CONFLICT"] = "Overwrite"
$env["COMTOOL_RS_SFTP_THROTTLE_KBPS"] = "128"
$env["COMTOOL_RS_SFTP_CANCEL_AFTER_MS"] = "2000"
Shot "win-wp5-cancel" 16 $env

if (Test-Path "$dlDir\big.bin") {
    W ("downloaded hash: " + (Get-FileHash (Join-Path $dlDir "big.bin") -Algorithm SHA256).Hash)
} else { W "WP5-FAIL download missing local file" }
W ("upload src hash: " + (Get-FileHash (Join-Path $inDir "big.bin") -Algorithm SHA256).Hash)
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP5-DONE"
exit 0
