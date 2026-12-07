# Interactive-session screenshot for UI-fix acceptance (session 1).
# ASCII-only (PS 5.1 reads BOM-less .ps1 as CP936).
# Params (all optional):
#   -Tag      output/log name suffix (default: shot)
#   -EnvVars  ';'-separated KEY=VALUE pairs exported before launch
#   -Cfg      config.json path to pass via --config (empty = app default)
#   -Settle   seconds to wait after window appears (default 4)
#   -Exe      explicit exe path (default: <appdir>\comtool-app.exe); used to
#             test a fresh build while the deployed exe is locked by a running app
#   -Title    if set, capture the top-level window with this exact title
#             (instead of the first window of the launched PID)
#   -MoveTo   "x,y": move the captured window before the settle delay. Some
#             egui child viewports open low enough to sit under the taskbar,
#             which CopyFromScreen would capture over the window edge.
# Launches comtool-app.exe, finds its window by PID, captures, kills that PID only.
param(
    [string]$Tag = "shot",
    [string]$EnvVars = "",
    [string]$Cfg = "",
    [int]$Settle = 4,
    [string]$Title = "",
    [string]$MoveTo = "",
    [string]$Size = "",
    [string]$Find = "",
    [string]$ShiftRightClick = "",
    [string]$Click = "",
    [string]$Clicks = "",
    [string]$Drag = "",
    [string]$Paste = "",
    [string]$Hold = "",
    [switch]$Enter,
    [int]$PreDelay = 0,
    [switch]$NoIme,
    [switch]$Zmodem,
    [string]$Exe = ""
)

Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class W32 {
    [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Rt, B; }
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr h, out R r);
    [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref P p);
    [StructLayout(LayoutKind.Sequential)] public struct P { public int X, Y; }
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int n);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr after, int x, int y, int cx, int cy, uint flags);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint d, uint d2, uint d3, UIntPtr e);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("imm32.dll")] public static extern IntPtr ImmAssociateContext(IntPtr hWnd, IntPtr hIMC);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lp, IntPtr l);
    public delegate bool EnumWindowsProc(IntPtr h, IntPtr l);
    [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr h, StringBuilder s, int n);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr h);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, out uint pid);
    public static IntPtr ByTitleContains(string sub) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (!IsWindowVisible(h)) return true;
            var sb = new StringBuilder(256);
            GetWindowText(h, sb, 256);
            if (sb.Length > 0 && sb.ToString().IndexOf(sub, StringComparison.OrdinalIgnoreCase) >= 0) {
                found = h; return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static IntPtr ByPid(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p == pid && IsWindowVisible(h)) {
                var sb = new StringBuilder(256);
                GetWindowText(h, sb, 256);
                if (sb.Length > 0) { found = h; return false; }
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }

    /// <summary>该进程内标题包含给定文本的顶层窗口（避免命中同名 C# 窗口）。</summary>
    public static IntPtr ByPidTitleContains(uint pid, string sub) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p; GetWindowThreadProcessId(h, out p);
            if (p != pid || !IsWindowVisible(h)) return true;
            var sb = new StringBuilder(256);
            GetWindowText(h, sb, 256);
            if (sb.Length > 0 && sb.ToString().IndexOf(sub, StringComparison.OrdinalIgnoreCase) >= 0) {
                found = h; return false;
            }
            return true;
        }, IntPtr.Zero);
        return found;
    }
    public static void LClick(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(250);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(80);
        mouse_event(0x4, 0, 0, 0, UIntPtr.Zero);
    }
    public static void MouseDown(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(150);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero);
    }
    public static void MouseUp() {
        mouse_event(0x4, 0, 0, 0, UIntPtr.Zero);
    }
    public static void EnterKey() {
        keybd_event(0x0D, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
        keybd_event(0x0D, 0, 2, UIntPtr.Zero);
    }
    public static void DblClick(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(250);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
        mouse_event(0x4, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(70);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
        mouse_event(0x4, 0, 0, 0, UIntPtr.Zero);
    }
    public static void Drag(int x1, int y1, int x2, int y2) {
        SetCursorPos(x1, y1); System.Threading.Thread.Sleep(250);
        mouse_event(0x2, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(120);
        for (int i = 1; i <= 10; i++) {
            SetCursorPos(x1 + (x2 - x1) * i / 10, y1 + (y2 - y1) * i / 10);
            System.Threading.Thread.Sleep(30);
        }
        mouse_event(0x4, 0, 0, 0, UIntPtr.Zero);
    }
    public static void RClick(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(250);
        mouse_event(0x8, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(80);
        mouse_event(0x10, 0, 0, 0, UIntPtr.Zero);
    }
    public static void ShiftRClick(int x, int y) {
        SetCursorPos(x, y); System.Threading.Thread.Sleep(250);
        keybd_event(0x10, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
        mouse_event(0x8, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(80);
        mouse_event(0x10, 0, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(40);
        keybd_event(0x10, 0, 2, UIntPtr.Zero);
    }
    public static void CtrlShiftF() {
        keybd_event(0x11, 0, 0, UIntPtr.Zero);
        keybd_event(0x10, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(80);
        keybd_event(0x46, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(80);
        keybd_event(0x46, 0, 2, UIntPtr.Zero);
        keybd_event(0x10, 0, 2, UIntPtr.Zero);
        keybd_event(0x11, 0, 2, UIntPtr.Zero);
    }
    public static void CtrlV() {
        keybd_event(0x11, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
        keybd_event(0x56, 0, 0, UIntPtr.Zero); System.Threading.Thread.Sleep(60);
        keybd_event(0x56, 0, 2, UIntPtr.Zero);
        keybd_event(0x11, 0, 2, UIntPtr.Zero);
    }
}
'@
$log = "D:\Users\zhangrui\shot-$Tag.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
try {
    W ("start tag=$Tag env='$EnvVars' cfg='$Cfg' settle=$Settle")
} catch {
    # fallback to %TEMP% if the log dir is not writable
    $log = $env:TEMP + "\shot-$Tag.log"
    function W($m) { [System.IO.File]::AppendAllText($log, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
    W ("start(tag=$Tag) err=$($_.Exception.Message)")
}

$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = if ($Exe) { $Exe } else { Join-Path $appdir "comtool-app.exe" }
Set-Location $appdir
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue
# Remove demo/render env from previous runs, then apply requested ones
foreach ($k in "COMTOOL_RS_DEMO_OPEN","COMTOOL_RS_DEMO_ABOUT","COMTOOL_RS_DEMO_MACRO_EDIT","COMTOOL_RS_DEMO_SFTP","COMTOOL_RS_DEMO_SERVERS","COMTOOL_RS_DEMO_TERM_FONT","COMTOOL_RS_DEMO_TERM_SETTINGS","COMTOOL_RS_DEMO_SSH_PASSWORD","COMTOOL_RS_DEMO_SSH_LOGIN","COMTOOL_RS_RENDERER") {
    Remove-Item "Env:$k" -ErrorAction SilentlyContinue
}
$env:COMTOOL_RS_RENDERER = "wgpu"
if ($EnvVars) {
    foreach ($kv in ($EnvVars -split ';')) {
        $eq = $kv.IndexOf('=')
        if ($eq -gt 0) {
            $k = $kv.Substring(0, $eq)
            $v = $kv.Substring($eq + 1)
            Set-Item "Env:$k" $v
            W ("set env $k = $v")
        }
    }
}

# PS 5.1: -ArgumentList with an empty array throws a parameter-validation
# error, so use splatting and only add ArgumentList when needed.
# NOTE: keep this file ASCII-only (PS 5.1 reads BOM-less .ps1 as CP936).
$sp = @{
    FilePath = $exe
    WorkingDirectory = $appdir
    PassThru = $true
    RedirectStandardOutput = "$appdir\app-stdout.log"
    RedirectStandardError = "$appdir\app-stderr.log"
}
if ($Cfg) {
    # Keep $Cfg: the app reads it at startup; the driver re-uploads it fresh each run.
    $sp.ArgumentList = @("--config", $Cfg)
}
Remove-Item "$appdir\app-stdout.log","$appdir\app-stderr.log" -ErrorAction SilentlyContinue
# Optional: loopback ZMODEM sender (same peer used by capture-wp4). The app
# connects through COMTOOL_RS_DEMO_OPEN=tcp:tcp:client:127.0.0.1:2409.
$peer = $null
if ($Zmodem) {
    $peer = Start-Process -FilePath "D:\Users\zhangrui\comtool-rs\target\release\examples\peer.exe" -ArgumentList @("--listen","127.0.0.1:2409","--mode","send","--file","D:\Users\zhangrui\zmodem-in\big.bin","--delay-ms","100") -PassThru -WindowStyle Hidden -RedirectStandardError "D:\Users\zhangrui\peer-shot.err" -RedirectStandardOutput "D:\Users\zhangrui\peer-shot.out"
    Start-Sleep -Seconds 1
    W ("peer pid=" + $peer.Id)
}
$proc = Start-Process @sp
W ("session=" + (Get-Process -Id $PID).SessionId + " tag=$Tag pid=" + $proc.Id)

$hwnd = [IntPtr]::Zero
for ($i = 0; $i -lt 60; $i++) {
    Start-Sleep -Seconds 1
    if ($Title) { $hwnd = [W32]::ByPidTitleContains([uint32]$proc.Id, $Title) } else { $hwnd = [W32]::ByPid($proc.Id) }
    if ($hwnd -ne [IntPtr]::Zero) { W ("window found t=$($i+1)s title='$Title'"); break }
    if ($proc.HasExited) { W ("app exited code=" + $proc.ExitCode + " t=$($i+1)s"); break }
}
if ($hwnd -ne [IntPtr]::Zero) {
    [void][W32]::ShowWindow($hwnd, 9)
    [void][W32]::SetForegroundWindow($hwnd)
    # -MoveTo / -Size describe the CLIENT area, not the window rect. A borderless
    # winit window still reports a 1px extended frame on the left/top, so sizing
    # and sampling by GetWindowRect would shift the captured content by 1px.
    $wr0 = New-Object W32+R
    $cr0 = New-Object W32+R
    [void][W32]::GetWindowRect($hwnd, [ref]$wr0)
    [void][W32]::GetClientRect($hwnd, [ref]$cr0)
    $frameW = ($wr0.Rt - $wr0.L) - ($cr0.Rt - $cr0.L)
    $frameH = ($wr0.B - $wr0.T) - ($cr0.B - $cr0.T)
    W ("frame dx=$frameW dy=$frameH client-offset=" + $cr0.L + "," + $cr0.T)
    $wantX = $null; $wantY = $null; $wantW = $null; $wantH = $null
    if ($MoveTo) {
        $parts = $MoveTo.Split(',')
        if ($parts.Length -eq 2) { $wantX = [int]$parts[0]; $wantY = [int]$parts[1] }
    }
    if ($Size) {
        $parts = $Size.Split(',')
        if ($parts.Length -eq 2) { $wantW = [int]$parts[0]; $wantH = [int]$parts[1] }
    }
    if ($null -ne $wantX -or $null -ne $wantW) {
        $flags = 0x0
        $sx = 0; $sy = 0; $sw = 0; $sh = 0
        if ($null -ne $wantX) {
            $sx = $wantX - $cr0.L
            $sy = $wantY - $cr0.T
        } else {
            $sx = $wr0.L; $sy = $wr0.T
            $flags = $flags -bor 0x2  # SWP_NOMOVE
        }
        if ($null -ne $wantW) {
            $sw = $wantW + $frameW
            $sh = $wantH + $frameH
        } else {
            $sw = $wr0.Rt - $wr0.L; $sh = $wr0.B - $wr0.T
            $flags = $flags -bor 0x1  # SWP_NOSIZE
        }
        $flags = $flags -bor 0x4      # SWP_NOZORDER
        [void][W32]::SetWindowPos($hwnd, [IntPtr]::Zero, $sx, $sy, $sw, $sh, $flags)
        W ("client target pos=" + $wantX + "," + $wantY + " size=" + $wantW + "x" + $wantH + " -> win " + $sx + "," + $sy + " " + $sw + "x" + $sh)
        Start-Sleep -Milliseconds 300
        function LogRects($label) {
            $wr1 = New-Object W32+R
            $cr1 = New-Object W32+R
            $pt1 = New-Object W32+P
            [void][W32]::GetWindowRect($hwnd, [ref]$wr1)
            [void][W32]::GetClientRect($hwnd, [ref]$cr1)
            [void][W32]::ClientToScreen($hwnd, [ref]$pt1)
            W ($label + ": win=" + $wr1.L + "," + $wr1.T + " " + ($wr1.Rt - $wr1.L) + "x" + ($wr1.B - $wr1.T) + " client=" + ($cr1.Rt - $cr1.L) + "x" + ($cr1.B - $cr1.T) + " origin=" + $pt1.X + "," + $pt1.Y)
        }
        LogRects "after"
    }
    # SetForegroundWindow can fail while another app owns the foreground lock;
    # temporarily make our window topmost so CopyFromScreen never captures an
    # overlapping window. HWND_TOPMOST=-1, SWP_NOSIZE|SWP_NOMOVE=3.
    [void][W32]::SetWindowPos($hwnd, [IntPtr](-1), 0, 0, 0, 0, 3)
    # Park the pointer outside the window so hover states and tooltips do not
    # leak into acceptance screenshots.
    [void][W32]::SetCursorPos(5, 5)
    if ($NoIme) {
        # Detach the IME so the candidate window and its composition text do not
        # leak into acceptance screenshots or the terminal buffer.
        [void][W32]::ImmAssociateContext($hwnd, [IntPtr]::Zero)
        W "ime detached"
    }
    Start-Sleep -Seconds $Settle
    # Optional: open the terminal find bar and paste a query. The Sogou IME
    # grabs Ctrl+Shift, so detach the IME context first and use the clipboard.
    if ($Find) {
        $fr = New-Object W32+R
        [void][W32]::GetWindowRect($hwnd, [ref]$fr)
        # Click inside the terminal pane, right of the sidebar, at any window size.
        $fx = $fr.L + [int](($fr.Rt - $fr.L) * 0.72)
        $fy = $fr.T + [int](($fr.B - $fr.T) * 0.55)
        [W32]::LClick($fx, $fy)
        W ("find click ${fx},${fy}")
        Start-Sleep -Milliseconds 400
        [void][W32]::ImmAssociateContext($hwnd, [IntPtr]::Zero)
        [W32]::CtrlShiftF()
        Start-Sleep -Seconds 1
        [System.Windows.Forms.Clipboard]::SetText($Find)
        Start-Sleep -Milliseconds 200
        [W32]::CtrlV()
        Start-Sleep -Seconds 1
        [void][W32]::SetCursorPos(5, 5)
        W ("find query: $Find")
    }
    if ($PreDelay -gt 0) {
        Start-Sleep -Seconds $PreDelay
        W ("pre-delay " + $PreDelay + "s")
    }
    if ($Click) {
        $parts = $Click.Split(',')
        if ($parts.Length -ge 2) {
            $pt3 = New-Object W32+P
            [void][W32]::ClientToScreen($hwnd, [ref]$pt3)
            $kx = $pt3.X + [int]$parts[0]
            $ky = $pt3.Y + [int]$parts[1]
            $count = 1
            if ($parts.Length -ge 3) { $count = [int]$parts[2] }
            if ($count -ge 2) {
                [W32]::DblClick($kx, $ky)
            } else {
                [W32]::LClick($kx, $ky)
            }
            W ("click ${kx},${ky} count=$count")
            Start-Sleep -Milliseconds 700
            [void][W32]::SetCursorPos(5, 5)
            Start-Sleep -Seconds 1
        }
    }
    if ($Drag) {
        $parts = $Drag.Split(',')
        if ($parts.Length -eq 4) {
            $before = New-Object W32+R
            [void][W32]::GetWindowRect($hwnd, [ref]$before)
            $pt4 = New-Object W32+P
            [void][W32]::ClientToScreen($hwnd, [ref]$pt4)
            $dx1 = $pt4.X + [int]$parts[0]
            $dy1 = $pt4.Y + [int]$parts[1]
            $dx2 = $pt4.X + [int]$parts[2]
            $dy2 = $pt4.Y + [int]$parts[3]
            [W32]::Drag($dx1, $dy1, $dx2, $dy2)
            W ("drag ${dx1},${dy1} -> ${dx2},${dy2}")
            Start-Sleep -Milliseconds 600
            $after = New-Object W32+R
            [void][W32]::GetWindowRect($hwnd, [ref]$after)
            W ("window rect before drag L=" + $before.L + " T=" + $before.T + " after L=" + $after.L + " T=" + $after.T)
            [void][W32]::SetCursorPos(5, 5)
        }
    }
    if ($ShiftRightClick) {
        if ($NoIme) { [void][W32]::ImmAssociateContext($hwnd, [IntPtr]::Zero) }
        $parts = $ShiftRightClick.Split(',')
        if ($parts.Length -eq 2) {
            $sr = New-Object W32+R
            [void][W32]::GetWindowRect($hwnd, [ref]$sr)
            $pt2 = New-Object W32+P
            [void][W32]::ClientToScreen($hwnd, [ref]$pt2)
            $cx = $pt2.X + [int]$parts[0]
            $cy = $pt2.Y + [int]$parts[1]
            [W32]::ShiftRClick($cx, $cy)
            W ("shift+right click ${cx},${cy}")
            Start-Sleep -Milliseconds 900
            [void][W32]::SetCursorPos(5, 5)
            Start-Sleep -Seconds 1
        }
    }
    # Sequence of client-coordinate clicks, ';'-separated. Plain "x,y" is a
    # left click; "r:x,y" / "sr:x,y" are right / shift+right clicks. Used to
    # walk menus and submenus before the capture.
    if ($Clicks) {
        $org2 = New-Object W32+P
        [void][W32]::ClientToScreen($hwnd, [ref]$org2)
        foreach ($item in $Clicks.Split(';')) {
            if (-not $item) { continue }
            $tok = $item
            $kind = "l"
            if ($tok.StartsWith("sr:")) { $kind = "sr"; $tok = $tok.Substring(3) }
            elseif ($tok.StartsWith("r:")) { $kind = "r"; $tok = $tok.Substring(2) }
            $pp = $tok.Split(',')
            if ($pp.Length -lt 2) { continue }
            $mx = $org2.X + [int]$pp[0]
            $my = $org2.Y + [int]$pp[1]
            if ($kind -eq "sr") {
                [W32]::ShiftRClick($mx, $my)
            } elseif ($kind -eq "r") {
                [W32]::RClick($mx, $my)
            } else {
                [W32]::LClick($mx, $my)
            }
            W ("clicks $kind ${mx},${my}")
            Start-Sleep -Milliseconds 600
        }
        [void][W32]::SetCursorPos(5, 5)
        Start-Sleep -Seconds 1
    }
    if ($Paste) {
        # Focus the already-focused text field and paste via the clipboard
        # (IME-independent); used to screenshot a filled password field.
        [void][W32]::SetForegroundWindow($hwnd)
        Start-Sleep -Milliseconds 300
        [System.Windows.Forms.Clipboard]::SetText($Paste)
        Start-Sleep -Milliseconds 200
        [W32]::CtrlV()
        Start-Sleep -Milliseconds 800
        [void][W32]::SetForegroundWindow($hwnd)
        Start-Sleep -Milliseconds 300
        [void][W32]::SetCursorPos(5, 5)
        W ("paste length=" + $Paste.Length)
    }
    if ($Enter) {
        [void][W32]::SetForegroundWindow($hwnd)
        [W32]::EnterKey()
        W 'enter'
        Start-Sleep -Seconds 3
    }
    if ($Hold) {
        # Press-hold on a client coordinate: used to verify the scrollbar's
        # 350ms delay + continuous line stepping (T38).
        $parts = $Hold.Split(',')
        if ($parts.Length -eq 3) {
            $horg = New-Object W32+P
            [void][W32]::ClientToScreen($hwnd, [ref]$horg)
            $hx = $horg.X + [int]$parts[0]
            $hy = $horg.Y + [int]$parts[1]
            [W32]::MouseDown($hx, $hy)
            W ("hold ${hx},${hy} " + $parts[2] + "ms")
            Start-Sleep -Milliseconds ([int]$parts[2])
            [W32]::MouseUp()
            Start-Sleep -Milliseconds 400
            [void][W32]::SetCursorPos(5, 5)
        }
    }
    Start-Sleep -Seconds $Settle
    # Capture the CLIENT area only: the borderless window's 1px extended frame
    # is not part of the app surface and must not appear in acceptance images.
    $cr = New-Object W32+R
    [void][W32]::GetClientRect($hwnd, [ref]$cr)
    $org = New-Object W32+P
    [void][W32]::ClientToScreen($hwnd, [ref]$org)
    $w = $cr.Rt - $cr.L; $h = $cr.B - $cr.T
    # winit keeps the drop shadow of borderless windows by shifting the client
    # area down 1px in WM_NCCALCSIZE (top+=1, bottom+=1), so the last client row
    # falls outside the window rect and cannot be sampled from the screen. Grab
    # h-1 rows and repeat the last row; that row is inside BodyGrid's 10px
    # bottom margin and is a single solid color, so the padded row is identical.
    $bmp = New-Object System.Drawing.Bitmap($w, $h)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($org.X, $org.Y, 0, 0, (New-Object System.Drawing.Size($w, ($h - 1))))
    $g.Dispose()
    $lastRow = $bmp.Clone((New-Object System.Drawing.Rectangle(0, ($h - 2), $w, 1)), $bmp.PixelFormat)
    $g2 = [System.Drawing.Graphics]::FromImage($bmp)
    $g2.DrawImageUnscaled($lastRow, 0, ($h - 1))
    $g2.Dispose()
    $lastRow.Dispose()
    # HWND_NOTOPMOST=-2, SWP_NOSIZE|SWP_NOMOVE=3.
    [void][W32]::SetWindowPos($hwnd, [IntPtr](-2), 0, 0, 0, 0, 3)
    $out = "D:\Users\zhangrui\shot-$Tag.png"
    Remove-Item $out -ErrorAction SilentlyContinue
    $bmp.Save($out, [System.Drawing.Imaging.ImageFormat]::Png)
    $bmp.Dispose()
    W ("SHOT-OK ${w}x${h} -> $out")
} else {
    W "SHOT-FAIL no-window"
}
Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
if ($peer -and -not $peer.HasExited) { Stop-Process -Id $peer.Id -Force -ErrorAction SilentlyContinue }
if (Test-Path "$appdir\app-stderr.log") {
    Get-Content "$appdir\app-stderr.log" -TotalCount 20 | ForEach-Object { W ("stderr: $_") }
}
W "DONE"
exit 0
