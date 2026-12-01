# M2-WP5 end-to-end: SFTP file browser against 172.16.66.48 (local sshd).
# Scenarios: browser, upload, uploaded, conflict, download, image, text,
# permissions, properties, cancel. Runs in session 1 via schtasks.
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class SW5 {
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
$log = "$OutDir\vm-wp5-log"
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
    W ("WP5-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP5-DONE"
    exit 1
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp5cfg"
$inDir = "$OutDir\wp5-in"
$outDir = "$OutDir\wp5-out"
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
        $main = [SW5]::FindByPid($p.Id, "COMTool (Rust)")
        if ($main -ne [IntPtr]::Zero) { break }
    }
    if ($main -eq [IntPtr]::Zero) {
        W "WINDOW-NOT-FOUND"
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        return $null
    }
    [void][SW5]::ShowWindow($main, 3)
    [void][SW5]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1920, 1040, 0x14)
    [void][SW5]::SetForegroundWindow($main)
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
    FullShot $name
    # 截图后等传输落定（文件达到完整大小）再杀进程，保证可校验。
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
Remove-Item -Recurse -Force $outDir -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $outDir | Out-Null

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
Shot "win-wp5-upload" 7 $env

# 3. uploaded: same file again (remote now has it), auto-overwrite, done by shot time
W "phase: uploaded"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\big.bin"
$env["COMTOOL_RS_SFTP_CONFLICT"] = "Overwrite"
Shot "win-wp5-uploaded" 14 $env

# 4. conflict: remote already has conflict.txt, panel must stay open
W "phase: conflict"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\conflict.txt"
Shot "win-wp5-conflict" 10 $env

# 5. download: remote big.bin to local wp5-out, throttled, catch progress
W "phase: download"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_DOWNLOAD"] = "/home/zlgmcu/comtool-sftp-test/big.bin|" + $outDir + "\big.bin"
$env["COMTOOL_RS_SFTP_THROTTLE_KBPS"] = "256"
Shot "win-wp5-download" 7 $env "$outDir\big.bin" 2097152

# 6. image viewer
W "phase: image"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_VIEW"] = "/home/zlgmcu/comtool-sftp-test/photo.png"
Shot "win-wp5-image" 12 $env

# 7. text viewer
W "phase: text"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_VIEW"] = "/home/zlgmcu/comtool-sftp-test/hello.txt"
Shot "win-wp5-text" 12 $env

# 8. permissions window preset to 600
W "phase: permissions"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_CHMOD"] = "/home/zlgmcu/comtool-sftp-test/hello.txt|600"
Shot "win-wp5-permissions" 12 $env

# 9. properties window
W "phase: properties"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_PROPS"] = "/home/zlgmcu/comtool-sftp-test/photo.png"
Shot "win-wp5-properties" 12 $env

# 10. cancel: overwrite big.bin, auto-cancel 2 s in; partial file must be removed
W "phase: cancel"
$env = BaseEnv
$env["COMTOOL_RS_SFTP_UPLOAD"] = "$inDir\big.bin"
$env["COMTOOL_RS_SFTP_CONFLICT"] = "Overwrite"
$env["COMTOOL_RS_SFTP_THROTTLE_KBPS"] = "128"
$env["COMTOOL_RS_SFTP_CANCEL_AFTER_MS"] = "2000"
Shot "win-wp5-cancel" 14 $env

if (Test-Path "$outDir\big.bin") {
    W ("downloaded hash: " + (Get-FileHash (Join-Path $outDir "big.bin") -Algorithm SHA256).Hash)
} else { W "WP5-FAIL download missing local file" }
W ("upload src hash: " + (Get-FileHash (Join-Path $inDir "big.bin") -Algorithm SHA256).Hash)
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP5-DONE"
exit 0
