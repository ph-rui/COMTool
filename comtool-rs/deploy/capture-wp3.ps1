# M2-WP3 end-to-end: mock Telnet (2323) / TCP echo (2399), open each session,
# capture screenshots. Runs in session 1 via schtasks (interactive desktop).
# ASCII-only + CRLF (PS 5.1 reads BOM-less .ps1 as CP936).
param([string]$OutDir = "D:\Users\zhangrui")
Add-Type -AssemblyName System.Drawing
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Text;
using System.Runtime.InteropServices;
public class SW3 {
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
$log = "$OutDir\vm-wp3-log"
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
    W ("WP3-ERROR " + $_.Exception.GetType().Name + ": " + $_.Exception.Message)
    W "WP3-DONE"
    exit 1
}
$appdir = "C:\Users\zhangrui\COMTool-Rust"
$exe = Join-Path $appdir "comtool-app.exe"
$cfgdir = "$OutDir\wp3cfg"
$telnetLog = "$OutDir\mock-telnet.log"
Set-Location $appdir
W ("session id=" + (Get-Process -Id $PID).SessionId + " user=" + $env:USERNAME + " time=" + (Get-Date -Format "HH:mm:ss"))
if (-not (Test-Path $exe)) { W "WP3-FAIL missing exe"; W "WP3-DONE"; exit 0 }
if (-not (Test-Path "$cfgdir\config.json")) { W "WP3-FAIL missing config"; W "WP3-DONE"; exit 0 }

W "phase: kill stale app"
taskkill /f /im comtool-app.exe 2>$null | Out-Null
Start-Sleep -Seconds 1
W "phase: clean files"
Remove-Item Env:EFRAME_SCREENSHOT_TO -ErrorAction SilentlyContinue
Remove-Item Env:COMTOOL_RS_RENDERER -ErrorAction SilentlyContinue
Remove-Item "$appdir\app-stderr.log","$appdir\app-stdout.log" -ErrorAction SilentlyContinue
Remove-Item $telnetLog -ErrorAction SilentlyContinue
foreach ($n in @("win-wp3-telnet","win-wp3-tcp-client","win-wp3-tcp-server","win-wp3-local","win-wp3-sidebar","win-wp3-dialog-telnet")) {
    Remove-Item "$OutDir\$n.png" -ErrorAction SilentlyContinue
}
Set-Item Env:COMTOOL_AVALONIA_CONFIG_DIR $cfgdir
Remove-Item Env:COMTOOL_RS_DEMO_OPEN -ErrorAction SilentlyContinue
Remove-Item Env:COMTOOL_RS_DEMO_DIALOG -ErrorAction SilentlyContinue

W "phase: start mock jobs"
# --- mock Telnet server: handshake, login, password, welcome ---
$telnetJob = Start-Job -ArgumentList $telnetLog -ScriptBlock {
    param($logPath)
    function L($m) { [System.IO.File]::AppendAllText($logPath, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
    try {
        $listener = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 2323)
        $listener.Start()
        $client = $listener.AcceptTcpClient()
        $stream = $client.GetStream()
        $stream.ReadTimeout = 30000
        $buf = New-Object byte[] 12
        $got = 0
        while ($got -lt 12) {
            $n = $stream.Read($buf, $got, 12 - $got)
            if ($n -le 0) { break }
            $got += $n
        }
        $hex = (($buf[0..($got - 1)]) | ForEach-Object { $_.ToString("X2") }) -join " "
        if ($hex -eq "FF FB 18 FF FB 1F FF FB 03 FF FD 03") { L "HANDSHAKE OK" } else { L ("HANDSHAKE BAD " + $hex) }
        $ascii = [System.Text.Encoding]::ASCII
        function Send($s) {
            $b = $ascii.GetBytes($s)
            $stream.Write($b, 0, $b.Length)
            $stream.Flush()
        }
        Send "login: "
        $rd = New-Object System.IO.StreamReader($stream, $ascii)
        $user = $rd.ReadLine()
        L ("user " + $user)
        Send ($user + "`r`n")
        Send "Password: "
        $pass = $rd.ReadLine()
        L ("pass " + $pass)
        Send "`r`nWelcome to mock telnet`r`n"
        Start-Sleep -Seconds 600
    } catch {
        L ("TELNET-MOCK-ERROR " + $_.Exception.Message)
    }
}

# --- TCP echo server on 2399 (banner + echo) ---
$echoJob = Start-Job -ScriptBlock {
    try {
        $listener = New-Object System.Net.Sockets.TcpListener([System.Net.IPAddress]::Loopback, 2399)
        $listener.Start()
        while ($true) {
            $client = $listener.AcceptTcpClient()
            $stream = $client.GetStream()
            $stream.ReadTimeout = 60000
            $banner = [System.Text.Encoding]::ASCII.GetBytes("TCP-ECHO-OK`r`n")
            $stream.Write($banner, 0, $banner.Length)
            $stream.Flush()
            $buf = New-Object byte[] 4096
            while ($true) {
                $n = $stream.Read($buf, 0, $buf.Length)
                if ($n -le 0) { break }
                $stream.Write($buf, 0, $n)
                $stream.Flush()
            }
        }
    } catch {
    }
}
W "phase: jobs started"
Start-Sleep -Seconds 1

function StartApp([hashtable]$EnvVars) {
    taskkill /f /im comtool-app.exe 2>$null | Out-Null
    Start-Sleep -Milliseconds 500
    Remove-Item Env:COMTOOL_RS_DEMO_OPEN -ErrorAction SilentlyContinue
    Remove-Item Env:COMTOOL_RS_DEMO_DIALOG -ErrorAction SilentlyContinue
    foreach ($k in $EnvVars.Keys) { Set-Item "Env:$k" $EnvVars[$k] }
    $p = Start-Process -FilePath $exe -WorkingDirectory $appdir -PassThru `
        -RedirectStandardOutput "$appdir\app-stdout.log" -RedirectStandardError "$appdir\app-stderr.log"
    $main = [IntPtr]::Zero
    for ($i = 0; $i -lt 24; $i++) {
        Start-Sleep -Milliseconds 500
        if ($p.HasExited) { W ("app exited code=" + $p.ExitCode); break }
        $main = [SW3]::FindByPid($p.Id, "COMTool (Rust)")
        if ($main -ne [IntPtr]::Zero) { break }
    }
    if ($main -eq [IntPtr]::Zero) {
        W "WINDOW-NOT-FOUND"
        if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
        return $null
    }
    [void][SW3]::ShowWindow($main, 3)
    [void][SW3]::SetWindowPos($main, [IntPtr]::Zero, 0, 0, 1920, 1040, 0x14)
    [void][SW3]::SetForegroundWindow($main)
    return $p
}

function StopApp($p) {
    if ($p -and -not $p.HasExited) { Stop-Process -Id $p.Id -Force -ErrorAction SilentlyContinue }
    Start-Sleep -Seconds 1
}

W "phase: telnet shot"
# 1) Telnet with auto-login
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "telnet:telnet:root@127.0.0.1:2323" }
if ($p) { Start-Sleep -Seconds 6; FullShot "win-wp3-telnet"; StopApp $p } else { W "WP3-FAIL telnet window" }

W "phase: tcp client shot"
# 2) TCP client
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "tcp:tcp:client:127.0.0.1:2399" }
if ($p) { Start-Sleep -Seconds 5; FullShot "win-wp3-tcp-client"; StopApp $p } else { W "WP3-FAIL tcp client window" }

W "phase: tcp server shot"
# 3) TCP server + one external client
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "tcp:tcp:server:2398" }
if ($p) {
    $tcpClientLog = "$OutDir\tcp-client.log"
    Remove-Item $tcpClientLog -ErrorAction SilentlyContinue
    $clientJob = Start-Job -ArgumentList $tcpClientLog -ScriptBlock {
        param($logPath)
        function L($m) { [System.IO.File]::AppendAllText($logPath, "$m`n", (New-Object System.Text.UTF8Encoding $false)) }
        try {
            $c = New-Object System.Net.Sockets.TcpClient
            $c.Connect("127.0.0.1", 2398)
            L ("connected " + (Get-Date -Format "HH:mm:ss"))
            $s = $c.GetStream()
            $b = [System.Text.Encoding]::ASCII.GetBytes("CLIENT-1`r`n")
            $s.Write($b, 0, $b.Length)
            $s.Flush()
            Start-Sleep -Seconds 600
        } catch {
            L ("TCP-CLIENT-ERROR " + $_.Exception.Message)
        }
    }
    Start-Sleep -Seconds 15
    FullShot "win-wp3-tcp-server"
    Start-Sleep -Seconds 6
    FullShot "win-wp3-tcp-server-late"
    Stop-Job $clientJob -ErrorAction SilentlyContinue
    Remove-Job $clientJob -Force -ErrorAction SilentlyContinue
    if (Test-Path $tcpClientLog) {
        W "--- tcp-client ---"
        Get-Content $tcpClientLog | ForEach-Object { W $_ }
    } else {
        W "--- tcp-client: no log ---"
    }
    StopApp $p
} else { W "WP3-FAIL tcp server window" }

W "phase: local shot"
# 4) Local terminal
$p = StartApp @{ "COMTOOL_RS_DEMO_OPEN" = "local" }
if ($p) { Start-Sleep -Seconds 6; FullShot "win-wp3-local"; StopApp $p } else { W "WP3-FAIL local window" }

W "phase: sidebar shot"
# 5) Sidebar with 4 groups (no session open)
$p = StartApp @{}
if ($p) { Start-Sleep -Seconds 3; FullShot "win-wp3-sidebar"; StopApp $p } else { W "WP3-FAIL sidebar window" }

W "phase: dialog shot"
# 6) New-session dialog, Telnet panel
$p = StartApp @{ "COMTOOL_RS_DEMO_DIALOG" = "telnet" }
if ($p) { Start-Sleep -Seconds 3; FullShot "win-wp3-dialog-telnet"; StopApp $p } else { W "WP3-FAIL dialog window" }

Stop-Job $telnetJob -ErrorAction SilentlyContinue
Stop-Job $echoJob -ErrorAction SilentlyContinue
Remove-Job $telnetJob -Force -ErrorAction SilentlyContinue
Remove-Job $echoJob -Force -ErrorAction SilentlyContinue
if (Test-Path $telnetLog) {
    W "--- mock-telnet ---"
    Get-Content $telnetLog | ForEach-Object { W $_ }
}
if (Test-Path "$appdir\app-stderr.log") {
    W "--- app-stderr ---"
    Get-Content "$appdir\app-stderr.log" -TotalCount 40 | ForEach-Object { W $_ }
}
W "WP3-DONE"
exit 0
