# M4-WP5 calibration 7: insert sleep step via dialog, export warning.
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
$log = "$OutDir\vm-m4wp5-log"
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
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
    public struct Win { public IntPtr H; public string Title; public string Class; public R Rect; }
    public static IntPtr MainHandle(uint pid) {
        IntPtr found = IntPtr.Zero;
        EnumWindows((h, l) => {
            uint p2; GetWindowThreadProcessId(h, out p2);
            if (p2 == pid) {
                var t = new StringBuilder(256); GetWindowText(h, t, 256);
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
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void keybd_event(byte vk, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void mouse_event(uint f, uint dx, uint dy, uint d, UIntPtr e);
    // 主窗口 PrintWindow 位图含 DWM 不可见边框：外框位于 (-8,-8)，
    // 位图坐标 = 屏幕坐标 + (8,8)，故点击位图坐标时需减去偏移。
    public static int Ox = 0;
    public static int Oy = 0;
    public static void Click(int x, int y) {
        SetCursorPos(x - Ox, y - Oy);
        System.Threading.Thread.Sleep(80);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(80);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(200);
    }
    public static void Combo(byte a, byte b) {
        keybd_event(a, 0, 0, UIntPtr.Zero);
        keybd_event(b, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(120);
        keybd_event(b, 0, 2, UIntPtr.Zero);
        keybd_event(a, 0, 2, UIntPtr.Zero);
        System.Threading.Thread.Sleep(300);
    }
    public static void Key(byte vk) {
        keybd_event(vk, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(80);
        keybd_event(vk, 0, 2, UIntPtr.Zero);
        System.Threading.Thread.Sleep(250);
    }
    public static void ClickRaw(int x, int y) {
        SetCursorPos(x, y);
        System.Threading.Thread.Sleep(80);
        mouse_event(0x0002, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(80);
        mouse_event(0x0004, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(200);
    }
    public static void RightClick(int x, int y) {
        SetCursorPos(x - Ox, y - Oy);
        System.Threading.Thread.Sleep(80);
        mouse_event(0x0008, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(80);
        mouse_event(0x0010, 0, 0, 0, UIntPtr.Zero);
        System.Threading.Thread.Sleep(250);
    }
}
'@
$ct = Add-Type -PassThru -TypeDefinition $capDef -ReferencedAssemblies "System.Drawing" 2>&1
foreach ($item in $ct) { W ("Add-Type: " + $item) }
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
    W ("WP5-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP5-DONE"
    exit 1
}

Add-Type -AssemblyName System.Windows.Forms
$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp5cfg"
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))

$ENV_KEYS = @("COMTOOL_RS_DEMO_OPEN","COMTOOL_AVALONIA_CONFIG_DIR","COMTOOL_RS_RENDERER")
function StartApp([hashtable]$EnvVars) {
    taskkill /f /im comtool-app.exe 2>$null | Out-Null
    Start-Sleep -Milliseconds 400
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
    if ($main -eq [IntPtr]::Zero) { W "WINDOW-NOT-FOUND"; return $null }
    [void][WinCap]::ShowWindow($main, 3)
    [void][WinCap]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1920, 1040, 4)
    [void][WinCap]::SetForegroundWindow($main)
    Start-Sleep -Milliseconds 800
    return $p
}
function StopApp($p) { if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }; Start-Sleep -Milliseconds 500 }


function SendLine([string]$text) {
    Set-Clipboard -Value $text
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait("^v")
    Start-Sleep -Milliseconds 200
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
    Start-Sleep -Milliseconds 400
}
function PasteText([string]$text) {
    Set-Clipboard -Value $text
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait("^a")
    Start-Sleep -Milliseconds 120
    [System.Windows.Forms.SendKeys]::SendWait("^v")
    Start-Sleep -Milliseconds 300
}
$script:fail = 0
function Check([string]$name, [bool]$ok, [string]$detail) {
    if ($ok) { W ("PASS " + $name + " " + $detail) }
    else { W ("FAIL " + $name + " " + $detail); $script:fail++ }
}
function ReadCfg() {
    return ([System.IO.File]::ReadAllText("$cfgdir\config.json") | ConvertFrom-Json)
}
function StepKinds($m) {
    $k = @()
    if ($m -and $m.steps) { foreach ($s in $m.steps) { $k += $s.kind } }
    return ($k -join ",")
}
function WaitFileDialog([int]$timeoutMs) {
    $deadline = (Get-Date).AddMilliseconds($timeoutMs)
    while ((Get-Date) -lt $deadline) {
        foreach ($w in [WinCap]::VisibleWins($p.Id)) {
            $rw = $w.Rect.Rt - $w.Rect.L
            $rh = $w.Rect.B - $w.Rect.T
            if ($w.Title -ne "COMTool (Rust)" -and $rw -gt 600 -and $rh -gt 400) { return $w }
        }
        Start-Sleep -Milliseconds 250
    }
    return $null
}
function AppMenuMacro([int]$itemY) {
    [WinCap]::Click(20, 46)
    Start-Sleep -Milliseconds 500
    [WinCap]::Click(60, 168)
    Start-Sleep -Milliseconds 600
    [WinCap]::Click(165, $itemY)
    Start-Sleep -Milliseconds 900
}

taskkill /f /im comtool-app.exe 2>$null | Out-Null
$cfgdir = "$OutDir\wp5cfg"
Remove-Item -Recurse -Force $cfgdir -ErrorAction SilentlyContinue
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))

# ---- 1. 录制 echo hi + Enter，命名 demo ----
$p = StartApp @{ "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir; "COMTOOL_RS_DEMO_OPEN" = "local" }
if (-not $p) { W "WP5-FAIL window"; W "WP5-DONE"; exit 0 }
Start-Sleep -Seconds 2
[WinCap]::Click(27, 128)
Start-Sleep -Milliseconds 400
[WinCap]::Click(800, 400)
Start-Sleep -Milliseconds 200
[WinCap]::Click(100, 101)
Start-Sleep -Milliseconds 400
[WinCap]::Click(800, 400)
Start-Sleep -Milliseconds 200
SendLine "echo hi"
Start-Sleep -Milliseconds 300
[WinCap]::Click(1875, 79)
Start-Sleep -Milliseconds 800
PasteText "demo"
CompositeShot "m4-wp5-naming" $p
[WinCap]::Click(1055, 581)
Start-Sleep -Milliseconds 800
$cfg = ReadCfg
$m = $cfg.macros[0]
Check "record-macro-exists" ($null -ne $m -and $m.name -eq "demo") ("name=" + $m.name)
Check "record-steps" ($m -and (StepKinds $m) -eq "text,key") ("kinds=" + (StepKinds $m))
Check "record-text" ($m -and $m.steps[0].text -eq "echo hi") ("text=" + $m.steps[0].text)
Check "record-return" ($m -and $m.steps[1].key -eq "RETURN") ("key=" + $m.steps[1].key)

# ---- 2. 右键菜单 9 项（截图证据） ----
[WinCap]::RightClick(120, 148)
Start-Sleep -Milliseconds 600
CompositeShot "m4-wp5-menu" $p

# ---- 3. 宏编辑器 ----
[WinCap]::Click(175, 187)
Start-Sleep -Milliseconds 800
CompositeShot "m4-wp5-editor" $p
[WinCap]::Click(1199, 472)
Start-Sleep -Milliseconds 600

# ---- 4. Ctrl+Space 弹层（新会话，终端行干净） ----
StopApp $p
$p = StartApp @{ "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir; "COMTOOL_RS_DEMO_OPEN" = "local" }
if (-not $p) { W "WP5-FAIL window-popup"; W "WP5-DONE"; exit 0 }
Start-Sleep -Seconds 2
[WinCap]::Click(27, 128)
Start-Sleep -Milliseconds 400
[WinCap]::Click(800, 400)
Start-Sleep -Milliseconds 300
[WinCap]::Combo(0x11, 0x20)
Start-Sleep -Milliseconds 700
CompositeShot "m4-wp5-popup" $p
[WinCap]::Key(0x28)
Start-Sleep -Milliseconds 200
[WinCap]::Key(0x1B)
Start-Sleep -Milliseconds 400

# ---- 5. F5 热键回放（写入热键后重启，应用菜单点击验证） ----
StopApp $p
$cfg = ReadCfg
$cfg.macros[0].hotkey = "F5"
[System.IO.File]::WriteAllText("$cfgdir\config.json", ($cfg | ConvertTo-Json -Depth 20), (New-Object System.Text.UTF8Encoding $false))
$p = StartApp @{ "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir; "COMTOOL_RS_DEMO_OPEN" = "local" }
if (-not $p) { W "WP5-FAIL window2"; W "WP5-DONE"; exit 0 }
Start-Sleep -Seconds 2
[WinCap]::Click(27, 128)
Start-Sleep -Milliseconds 400
$cfg = ReadCfg
Check "hotkey-seeded" ($cfg.macros[0].hotkey -eq "F5") ("hotkey=" + $cfg.macros[0].hotkey)
CompositeShot "m4-wp5-macros" $p
[WinCap]::Click(800, 400)
Start-Sleep -Milliseconds 200
[System.Windows.Forms.SendKeys]::SendWait("{F5}")
Start-Sleep -Milliseconds 2500
CompositeShot "m4-wp5-f5" $p

# ---- 6. 录制横幅 ----
[WinCap]::Click(100, 101)
Start-Sleep -Milliseconds 500
[WinCap]::Click(800, 400)
Start-Sleep -Milliseconds 200
SendLine "echo banner"
Start-Sleep -Milliseconds 800
CompositeShot "m4-wp5-recording" $p
[WinCap]::Click(1875, 79)
Start-Sleep -Milliseconds 800
[WinCap]::Click(1139, 581)
Start-Sleep -Milliseconds 700
$cfg = ReadCfg
Check "recording-cancelled" ($cfg.macros.Count -eq 1) ("count=" + $cfg.macros.Count)

function WaitChildWindow([int]$timeoutMs) {
    $deadline = (Get-Date).AddMilliseconds($timeoutMs)
    while ((Get-Date) -lt $deadline) {
        $best = $null
        $bestArea = 0
        foreach ($w in [WinCap]::VisibleWins($p.Id)) {
            $width = $w.Rect.Rt - $w.Rect.L
            $height = $w.Rect.B - $w.Rect.T
            if ($w.Title -ne "COMTool (Rust)" -and $width -gt 300 -and $height -gt 200) {
                $area = $width * $height
                if ($area -gt $bestArea) { $best = $w; $bestArea = $area }
            }
        }
        if ($best) { return $best }
        Start-Sleep -Milliseconds 250
    }
    return $null
}
function FillDialog([string]$path) {
    $dlg = WaitChildWindow 8000
    if (-not $dlg) { W "NO-FILE-DIALOG"; return $false }
    W ("dialog [" + $dlg.Title + "] " + $dlg.Rect.L + "," + $dlg.Rect.T + " " + ($dlg.Rect.Rt - $dlg.Rect.L) + "x" + ($dlg.Rect.B - $dlg.Rect.T))
    [void][WinCap]::SetForegroundWindow($dlg.H)
    Start-Sleep -Milliseconds 500
    PasteText $path
    Start-Sleep -Milliseconds 400
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
    Start-Sleep -Milliseconds 2000
    return $true
}

# ---- 7. 导出：应用菜单 宏 → 导出宏...（警告 → 是 → 原生另存为） ----
StopApp $p
$p = StartApp @{ "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir; "COMTOOL_RS_DEMO_OPEN" = "local" }
if (-not $p) { W "WP5-FAIL window3"; W "WP5-DONE"; exit 0 }
Start-Sleep -Seconds 2
[WinCap]::Click(27, 128)
Start-Sleep -Milliseconds 400
$exp = "$OutDir\wp5-export.mxtmacros"
Remove-Item $exp -ErrorAction SilentlyContinue
AppMenuMacro 258
CompositeShot "m4-wp5-export-warning" $p
[WinCap]::Click(1054, 598)
Start-Sleep -Milliseconds 1500
$dlg = WaitFileDialog 10000
if ($dlg) {
    W ("save-dialog " + $dlg.Title + " " + $dlg.Rect.L + "," + $dlg.Rect.T)
    [WinCap]::ClickRaw(($dlg.Rect.L + 470), ($dlg.Rect.T + 434))
    Start-Sleep -Milliseconds 300
    PasteText $exp
    Start-Sleep -Milliseconds 400
    [WinCap]::ClickRaw(($dlg.Rect.L + 790), ($dlg.Rect.T + 501))
    Start-Sleep -Milliseconds 1500
} else { W "export-dialog-missing" }
$exists = Test-Path $exp
Check "export-file" $exists ("path=" + $exp)
if ($exists) {
    $text = [System.IO.File]::ReadAllText($exp)
    Check "export-content" ($text -like "*demo*") ("len=" + $text.Length)
    $cfg = ReadCfg
    Check "export-kept-memory" ($cfg.macros.Count -eq 1) ("count=" + $cfg.macros.Count)
}
StopApp $p

# ---- 8. 导入：同名宏追加 (imported) ----
$p = StartApp @{ "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir; "COMTOOL_RS_DEMO_OPEN" = "local" }
if (-not $p) { W "WP5-FAIL window4"; W "WP5-DONE"; exit 0 }
Start-Sleep -Seconds 2
[WinCap]::Click(27, 128)
Start-Sleep -Milliseconds 400
AppMenuMacro 234
$dlg = WaitFileDialog 10000
if ($dlg) {
    W ("open-dialog " + $dlg.Title + " " + $dlg.Rect.L + "," + $dlg.Rect.T)
    [WinCap]::ClickRaw(($dlg.Rect.L + 470), ($dlg.Rect.T + 473))
    Start-Sleep -Milliseconds 300
    PasteText $exp
    Start-Sleep -Milliseconds 400
    [WinCap]::ClickRaw(($dlg.Rect.L + 790), ($dlg.Rect.T + 501))
    Start-Sleep -Milliseconds 1500
} else { W "import-dialog-missing" }
$cfg = ReadCfg
$names = @()
foreach ($mm in $cfg.macros) { $names += $mm.name }
Check "import-added" ($names -contains "demo (imported)") ("names=" + ($names -join "|"))
$imp = $cfg.macros | Where-Object { $_.name -eq "demo (imported)" }
Check "import-steps" ($imp -and (StepKinds $imp) -eq "text,key") ("kinds=" + (StepKinds $imp))
StopApp $p

# ---- 9. 重启后截图：两个宏并存 ----
$p = StartApp @{ "COMTOOL_AVALONIA_CONFIG_DIR" = $cfgdir; "COMTOOL_RS_DEMO_OPEN" = "local" }
if ($p) {
    Start-Sleep -Seconds 2
    [WinCap]::Click(27, 128)
    Start-Sleep -Milliseconds 500
    CompositeShot "m4-wp5-imported" $p
}

W ("WP5-SUMMARY fail=" + $script:fail)
W "WP5-DONE"
