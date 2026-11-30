# Launch comtool-app.exe, then resize and maximize its window, capturing the
# full screen at each state. Only comtool-app.exe is started/killed.
# Renderer: app default is wgpu (verified in session 0, M1 T10); pass -Renderer
# glow to override. COMTOOL_RS_RENDERER is set on the app process only.
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936; non-ASCII can corrupt parsing).
param([string]$Tag = "", [string]$Dialog = "", [string]$Remove = "", [string]$Renderer = "")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W2 {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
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
$tagpart = if ($Tag) { $Tag + "-" } else { "" }
$prefix = "vm-app2-" + $tagpart
$log = "D:\Users\zhangrui\" + $prefix + "log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function FullShot([string]$tag) {
    $b = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
    $g = [System.Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $g.Dispose()
    $b.Save("D:\Users\zhangrui\" + $prefix + $tag + ".png", [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    W ("fullshot " + $tag + " " + $bounds.Width + "x" + $bounds.Height)
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
Remove-Item ("D:\Users\zhangrui\" + $prefix + "*") -ErrorAction SilentlyContinue
if ($Dialog -ne "") { Set-Item Env:COMTOOL_RS_DEMO_DIALOG $Dialog } else { Remove-Item Env:COMTOOL_RS_DEMO_DIALOG -ErrorAction SilentlyContinue }
if ($Remove -ne "") { Set-Item Env:COMTOOL_RS_DEMO_REMOVE $Remove } else { Remove-Item Env:COMTOOL_RS_DEMO_REMOVE -ErrorAction SilentlyContinue }
if ($Renderer -ne "") { Set-Item Env:COMTOOL_RS_RENDERER $Renderer }
else { Remove-Item Env:COMTOOL_RS_RENDERER -ErrorAction SilentlyContinue }

W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
$proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id)

$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 20; $i++) {
    Start-Sleep -Seconds 2
    if ($proc.HasExited) { W ("app exited code=" + $proc.ExitCode + " at t=" + (($i+1)*2) + "s"); break }
    $hwnd = [W2]::FindByPid($proc.Id, "COMTool (Rust)")
    if ($hwnd -ne [IntPtr]::Zero) { W ("window found at t=" + (($i+1)*2) + "s"); break }
}
if ($hwnd -eq [IntPtr]::Zero) {
    if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
    W "WINDOW-NOT-FOUND"
    W "APP2-DONE"
    exit 0
}

$r = New-Object W2+R
[void][W2]::GetWindowRect($hwnd, [ref]$r)
W ("initial rect: L=" + $r.L + " T=" + $r.T + " W=" + ($r.Rt - $r.L) + " H=" + ($r.B - $r.T))
Start-Sleep -Seconds 3
FullShot "initial"

# state 2: fixed size 1024x640 at (60,40); SWP_NOZORDER|SWP_NOACTIVATE = 0x14
[void][W2]::SetWindowPos($hwnd, [IntPtr]::Zero, 60, 40, 1024, 640, 0x14)
Start-Sleep -Seconds 5
[void][W2]::GetWindowRect($hwnd, [ref]$r)
W ("resized rect: L=" + $r.L + " T=" + $r.T + " W=" + ($r.Rt - $r.L) + " H=" + ($r.B - $r.T))
FullShot "resized"

# state 3: maximize (SW_MAXIMIZE = 3)
[void][W2]::ShowWindow($hwnd, 3)
Start-Sleep -Seconds 5
[void][W2]::GetWindowRect($hwnd, [ref]$r)
W ("maximized rect: L=" + $r.L + " T=" + $r.T + " W=" + ($r.Rt - $r.L) + " H=" + ($r.B - $r.T))
FullShot "maximized"

if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 60 | ForEach-Object { W $_ }
}
if (Test-Path "$appdir\app-stdout.log") {
    W "--- app-stdout ---"
    Get-Content "$appdir\app-stdout.log" -TotalCount 30 | ForEach-Object { W $_ }
}
W "APP2-DONE"
exit 0
