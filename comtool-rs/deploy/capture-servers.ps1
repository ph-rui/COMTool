# M2-WP2: launch comtool-app.exe with a temporary server config, wait for the
# independent "Servers management" viewport, run external protocol checks
# (triggered by a flag file), then capture full-screen shots with HTTP and
# TFTP rows selected. ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$Renderer = "")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class SW {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, IntPtr extra);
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
    public static void Click(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(120);
        mouse_event(0x0002, 0, 0, 0, IntPtr.Zero);
        System.Threading.Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, IntPtr.Zero);
    }
}
'@
$log = "D:\Users\zhangrui\vm-servers-log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function FullShot([string]$name) {
    $b = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
    $g = [System.Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $g.Dispose()
    $path = "D:\Users\zhangrui\" + $name + ".png"
    $b.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    W ("shot " + $name + " " + $bounds.Width + "x" + $bounds.Height)
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
Remove-Item "D:\Users\zhangrui\win-servers-http.png","D:\Users\zhangrui\win-servers-tftp.png" -ErrorAction SilentlyContinue
Remove-Item "D:\Users\zhangrui\srv-verify-done.flag" -ErrorAction SilentlyContinue

Set-Item Env:COMTOOL_AVALONIA_CONFIG_DIR "D:\Users\zhangrui\srvcfg"
Set-Item Env:COMTOOL_RS_DEMO_SERVERS "http"
Set-Item Env:COMTOOL_RS_DEMO_SERVERS_START "http,ftp,tftp"
if ($Renderer -ne "") { Set-Item Env:COMTOOL_RS_RENDERER $Renderer }
else { Remove-Item Env:COMTOOL_RS_RENDERER -ErrorAction SilentlyContinue }

W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
$proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id)

$main = [IntPtr]::Zero
$child = [IntPtr]::Zero
for ($i = 0; $i -lt 30; $i++) {
    Start-Sleep -Seconds 2
    if ($proc.HasExited) { W ("app exited code=" + $proc.ExitCode + " at t=" + (($i+1)*2) + "s"); break }
    if ($main -eq [IntPtr]::Zero) { $main = [SW]::FindByPid($proc.Id, "COMTool (Rust)") }
    if ($child -eq [IntPtr]::Zero) { $child = [SW]::FindByPid($proc.Id, "Servers management") }
    if ($main -ne [IntPtr]::Zero -and $child -ne [IntPtr]::Zero) {
        W ("windows found at t=" + (($i+1)*2) + "s")
        break
    }
}
if ($main -eq [IntPtr]::Zero -or $child -eq [IntPtr]::Zero) {
    W ("WINDOW-NOT-FOUND main=" + $main + " child=" + $child)
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    W "SERVERS-DONE"
    exit 0
}

# main left, child overlapping center: both windows visible in one screen.
[void][SW]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1024, 700, 0x14)
[void][SW]::SetWindowPos($child, [IntPtr]::Zero, 150, 120, 740, 520, 0x00)
[void][SW]::SetForegroundWindow($child)
Start-Sleep -Seconds 4
$r = New-Object SW+R
[void][SW]::GetWindowRect($child, [ref]$r)
W ("child rect L=" + $r.L + " T=" + $r.T + " W=" + ($r.Rt - $r.L) + " H=" + ($r.B - $r.T))

# Wait for protocol checks (done from another session) before capturing logs.
$flag = "D:\Users\zhangrui\srv-verify-done.flag"
for ($i = 0; $i -lt 90; $i++) {
    if (Test-Path $flag) { break }
    Start-Sleep -Seconds 2
}
$flagSeen = Test-Path $flag
W ("verify flag=" + $flagSeen + " after wait")
Start-Sleep -Seconds 2
FullShot "win-servers-http"

# Click the TFTP row label: client origin + row 0 (26 px per row, 12 px center).
$c = New-Object SW+R
[void][SW]::GetClientRect($child, [ref]$c)
$p = New-Object SW+P
$p.X = 0; $p.Y = 0
[void][SW]::ClientToScreen($child, [ref]$p)
$clickX = $p.X + 120
$clickY = $p.Y + 12
W ("click tftp at " + $clickX + "," + $clickY + " client=" + $p.X + "," + $p.Y)
[void][SW]::SetForegroundWindow($child)
Start-Sleep -Milliseconds 400
[SW]::Click($clickX, $clickY)
Start-Sleep -Seconds 3
FullShot "win-servers-tftp"

if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 80 | ForEach-Object { W $_ }
}
if (Test-Path "$appdir\app-stdout.log") {
    W "--- app-stdout ---"
    Get-Content "$appdir\app-stdout.log" -TotalCount 30 | ForEach-Object { W $_ }
}
W "SERVERS-DONE"
exit 0
