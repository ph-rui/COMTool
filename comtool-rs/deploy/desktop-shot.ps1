# Read-only desktop capture for diagnostics. Runs in the user's console session
# via scheduled task. Does NOT launch or kill any process, does NOT touch windows.
# ASCII-only file (PS 5.1 reads BOM-less .ps1 as CP936; non-ASCII can corrupt parsing).
param()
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
$log = "D:\Users\zhangrui\vm-desktop-shot.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }

W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))

Get-CimInstance Win32_Process -Filter "Name='comtool-app.exe' OR Name='COMTool.App.exe'" | ForEach-Object {
    W ("proc: " + $_.Name + " pid=" + $_.ProcessId + " session=" + $_.SessionId + " cmd=" + $_.CommandLine)
}

$win = [WEnum]::All()
W ("windows count=" + $win.Count)
$win | Select-Object -First 40 | ForEach-Object { W ("  " + $_) }

$hwnd = [WEnum]::FindWindow($null, "COMTool (Rust)")
if ($hwnd -ne [IntPtr]::Zero) {
    $r = New-Object WEnum+R
    [void][WEnum]::GetWindowRect($hwnd, [ref]$r)
    W ("COMTool (Rust) window: rect=" + $r.L + "," + $r.T + " size=" + ($r.Rt - $r.L) + "x" + ($r.B - $r.T))
} else {
    W "COMTool (Rust) window NOT found"
}

$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
$bmp = New-Object System.Drawing.Bitmap($bounds.Width, $bounds.Height)
$g = [System.Drawing.Graphics]::FromImage($bmp)
$g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
$g.Dispose()
$out = "D:\Users\zhangrui\vm-desktop-shot.png"
$bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
$bmp.Dispose()
W ("captured " + $bounds.Width + "x" + $bounds.Height + " -> " + $out)
W "DESKTOP-SHOT-DONE"
exit 0
