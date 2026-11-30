# Launch comtool-app.exe in the user session, capture rendering evidence, then kill it.
# Only comtool-app.exe is started/killed. COMTool.App.exe is never touched.
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936; non-ASCII can corrupt parsing).
param([string]$Renderer = "wgpu")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class WEnum {
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr FindWindow(string c, string n);
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    public static System.Collections.Generic.List<string> All() {
        var list = new System.Collections.Generic.List<string>();
        EnumWindows((h, l) => {
            var sb = new StringBuilder(256);
            GetWindowText(h, sb, 256);
            if (sb.Length > 0) {
                uint pid;
                GetWindowThreadProcessId(h, out pid);
                list.Add((IsWindowVisible(h) ? "V " : "H ") + "pid=" + pid + " " + sb.ToString());
            }
            return true;
        }, IntPtr.Zero);
        return list;
    }
}
'@
$log = "D:\Users\zhangrui\vm-app-shot.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
Set-Location $appdir
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
Remove-Item "D:\Users\zhangrui\vm-app-shot-*.png" -ErrorAction SilentlyContinue

$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
function FullShot([string]$tag) {
    $b = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
    $g = [System.Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $g.Dispose()
    $b.Save("D:\Users\zhangrui\vm-app-shot-" + $tag + ".png", [System.Drawing.Imaging.ImageFormat]::Png)
    $b.Dispose()
    W ("fullshot " + $tag + " " + $bounds.Width + "x" + $bounds.Height)
}

$env:COMTOOL_RS_RENDERER = $Renderer
$proc = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
    -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
W ("launched pid=" + $proc.Id + " renderer=" + $Renderer)

$found = $false
for ($i = 0; $i -lt 15; $i++) {
    Start-Sleep -Seconds 3
    if ($proc.HasExited) {
        W ("app exited code=" + $proc.ExitCode + " at t=" + (($i + 1) * 3) + "s")
        break
    }
    $hwnd = [WEnum]::FindWindow($null, "COMTool (Rust)")
    if ($i -eq 2) {
        $w = [WEnum]::All()
        W ("t=9s windows count=" + $w.Count)
        $w | Select-Object -First 60 | ForEach-Object { W ("  " + $_) }
        FullShot "t09"
    }
    if ($hwnd -ne [IntPtr]::Zero) {
        $found = $true
        W ("window found at t=" + (($i + 1) * 3) + "s")
        Start-Sleep -Seconds 3
        $r = New-Object WEnum+R
        [void][WEnum]::GetWindowRect($hwnd, [ref]$r)
        $ww = $r.Rt - $r.L
        $hh = $r.B - $r.T
        $bmp = New-Object System.Drawing.Bitmap($ww, $hh)
        $g2 = [System.Drawing.Graphics]::FromImage($bmp)
        $g2.CopyFromScreen($r.L, $r.T, 0, 0, (New-Object System.Drawing.Size($ww, $hh)))
        $g2.Dispose()
        $bmp.Save("D:\Users\zhangrui\vm-app-shot-win.png", [System.Drawing.Imaging.ImageFormat]::Png)
        $bmp.Dispose()
        W ("window shot " + $ww + "x" + $hh + " at " + $r.L + "," + $r.T)
        break
    }
}
if (-not $found -and -not $proc.HasExited) {
    $w = [WEnum]::All()
    W ("t=45s windows count=" + $w.Count)
    $w | Select-Object -First 60 | ForEach-Object { W ("  " + $_) }
    FullShot "t45"
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
}
if (-not $proc.HasExited) { Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
if (Test-Path "$appdir\app-stdout.log") {
    W "--- app-stdout ---"
    Get-Content "$appdir\app-stdout.log" -TotalCount 20 | ForEach-Object { W $_ }
}
W "APP-SHOT-DONE"
exit 0
