# Interaction capture for M2-WP1: click session rows and open the row context
# menu with synthetic mouse input, capturing the full screen after each step.
# Only comtool-app.exe is started/stopped; config.json is never saved.
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$Tag = "click")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W3 {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint dx, uint dy, uint data, IntPtr extra);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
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
        mouse_event(0x0002, 0, 0, 0, IntPtr.Zero);  // LEFTDOWN
        System.Threading.Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, IntPtr.Zero);  // LEFTUP
    }
    public static void RightClick(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(120);
        mouse_event(0x0008, 0, 0, 0, IntPtr.Zero);  // RIGHTDOWN
        System.Threading.Thread.Sleep(60);
        mouse_event(0x0010, 0, 0, 0, IntPtr.Zero);  // RIGHTUP
    }
}
'@
$log = "D:\Users\zhangrui\vm-app2-" + $Tag + "-log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function FullShot([string]$name) {
    $b = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
    $g = [System.Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $g.Dispose()
    $b.Save("D:\Users\zhangrui\vm-app2-" + $script:Tag + "-" + $name + ".png", [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    W ("shot " + $name)
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
Remove-Item Env:COMTOOL_RS_DEMO_DIALOG -ErrorAction SilentlyContinue
Remove-Item Env:COMTOOL_RS_DEMO_REMOVE -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
Remove-Item ("D:\Users\zhangrui\vm-app2-" + $Tag + "-*") -ErrorAction SilentlyContinue

W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME)
$proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id)

$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 20; $i++) {
    Start-Sleep -Seconds 2
    if ($proc.HasExited) { W ("app exited code=" + $proc.ExitCode); break }
    $hwnd = [W3]::FindByPid($proc.Id, "COMTool (Rust)")
    if ($hwnd -ne [IntPtr]::Zero) { break }
}
if ($hwnd -eq [IntPtr]::Zero) { W "WINDOW-NOT-FOUND"; W "APP2-DONE"; exit 0 }

# fixed geometry so row coordinates are stable: window at (60,40) 1024x640
[void][W3]::SetWindowPos($hwnd, [IntPtr]::Zero, 60, 40, 1024, 640, 0x14)
[void][W3]::SetForegroundWindow($hwnd)
Start-Sleep -Seconds 3

# Row y offsets inside the window (outer rect): serial group header ~84, COM84 ~119,
# COM99 ~157, COM194 ~195, ... step 38. Click x=120 (name column).
$rowCom84 = 40 + 120
$rowCom99 = 40 + 158
$colName  = 60 + 90

# 1) click COM84 -> connect attempt + tab
[W3]::Click($colName, $rowCom84)
Start-Sleep -Seconds 6
FullShot "click1"
# 2) click COM84 again -> second tab
[W3]::Click($colName, $rowCom84)
Start-Sleep -Seconds 6
FullShot "click2"
# 3) right-click COM99 -> row context menu (capture immediately and again later)
[W3]::RightClick($colName, $rowCom99)
Start-Sleep -Milliseconds 600
FullShot "menu1"
Start-Sleep -Seconds 2
FullShot "menu2"

if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "APP2-DONE"
exit 0
