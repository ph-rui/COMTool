# End-to-end remove flow: click COM99 row (open tab) -> right-click -> remove menu item
# -> confirm dialog -> Remove. Captures each step. Config changes are reverted
# by the caller (config.json is snapshotted before the run).
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$Tag = "rm")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W5 {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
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
        System.Threading.Thread.Sleep(150);
        mouse_event(0x0002, 0, 0, 0, IntPtr.Zero);
        System.Threading.Thread.Sleep(60);
        mouse_event(0x0004, 0, 0, 0, IntPtr.Zero);
    }
    public static void RightClick(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(150);
        mouse_event(0x0008, 0, 0, 0, IntPtr.Zero);
        System.Threading.Thread.Sleep(60);
        mouse_event(0x0010, 0, 0, 0, IntPtr.Zero);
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

$proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id + " session=" + (Get-Process -Id $PID).SessionId)
$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 20; $i++) {
    Start-Sleep -Seconds 2
    if ($proc.HasExited) { W ("app exited code=" + $proc.ExitCode); break }
    $hwnd = [W5]::FindByPid($proc.Id, "COMTool (Rust)")
    if ($hwnd -ne [IntPtr]::Zero) { break }
}
if ($hwnd -eq [IntPtr]::Zero) { W "WINDOW-NOT-FOUND"; W "APP2-DONE"; exit 0 }
[void][W5]::SetWindowPos($hwnd, [IntPtr]::Zero, 60, 40, 1024, 640, 0x14)
[void][W5]::SetForegroundWindow($hwnd)
Start-Sleep -Seconds 3

# geometry (window at 60,40): COM99 row at window (90,158), menu remove item
# at window (135,224), confirm dialog Remove button at window (392,374).
[W5]::Click(60 + 90, 40 + 158)
Start-Sleep -Seconds 5
FullShot "opened"
[W5]::RightClick(60 + 90, 40 + 158)
Start-Sleep -Milliseconds 700
[W5]::Click(60 + 135, 40 + 224)
Start-Sleep -Seconds 2
FullShot "confirm"
[W5]::Click(60 + 392, 40 + 374)
Start-Sleep -Seconds 3
FullShot "removed"

if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "APP2-DONE"
exit 0
