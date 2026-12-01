# T10 step 2: native release build on the VM + deploy the exe.
# ASCII-only file (PS 5.1 / CP936 safe). Source expected at D:\Users\zhangrui\comtool-rs.
$log = "D:\Users\zhangrui\vm-rust-build.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { Add-Content $log $m; Write-Host $m }

$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
$src = "D:\Users\zhangrui\comtool-rs"

if (-not (Test-Path "$src\Cargo.toml")) {
    W "BUILD-FAIL source missing: $src"
    exit 3
}
$cargoProc = Get-Process cargo -ErrorAction SilentlyContinue
if ($cargoProc) {
    W ("BUILD-FAIL cargo already running (pid " + ($cargoProc.Id -join ",") + ")")
    exit 5
}

# MSVC linker (link.exe) is not on PATH in an SSH session; load vcvars64 first.
$vcvars = $null
$vswhere = "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe"
if (Test-Path $vswhere) {
    $vsroot = (& $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null | Select-Object -First 1)
    if ($vsroot) {
        $c = Join-Path $vsroot "VC\Auxiliary\Build\vcvars64.bat"
        if (Test-Path $c) { $vcvars = $c }
    }
}
if (-not $vcvars) {
    foreach ($p in @(
        "C:\Program Files\Microsoft Visual Studio\2022\BuildTools\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Community\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files\Microsoft Visual Studio\2022\Professional\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files (x86)\Microsoft Visual Studio\2019\BuildTools\VC\Auxiliary\Build\vcvars64.bat",
        "C:\Program Files (x86)\Microsoft Visual Studio\2019\Community\VC\Auxiliary\Build\vcvars64.bat")) {
        if (Test-Path $p) { $vcvars = $p; break }
    }
}
if (-not $vcvars) { W "BUILD-FAIL vcvars64.bat not found"; exit 4 }

Set-Location $src
$t0 = Get-Date
W ("build start " + (Get-Date -Format "HH:mm:ss"))
W ("cargo:  " + (cargo --version 2>&1))
W ("rustc:  " + (rustc --version 2>&1))
W ("vcvars: $vcvars")

# russh -> aws-lc-rs -> aws-lc-sys needs NASM on Windows x86_64; the VM has none.
# The crate ships prebuilt MSVC .obj files; allow them to skip NASM (no Linux impact).
$env:AWS_LC_SYS_PREBUILT_NASM = "1"
W "AWS_LC_SYS_PREBUILT_NASM=1 (skip NASM, use bundled .obj)"

cmd /c "call `"$vcvars`" && cargo build --release 2>&1" | Tee-Object -FilePath $log -Append
$rc = $LASTEXITCODE
$wall = (Get-Date) - $t0
W ("build wall: {0}m{1}s rc={2}" -f $wall.Minutes, $wall.Seconds, $rc)

if ($rc -eq 0) {
    # WP4 verification peer: examples/peer.exe built in the same release profile.
    cmd /c "call `"$vcvars`" && cargo build --release -p comtool-zmodem --example peer 2>&1" | Tee-Object -FilePath $log -Append
    $rcPeer = $LASTEXITCODE
    if ($rcPeer -eq 0 -and (Test-Path "$src\target\release\examples\peer.exe")) {
        W ("peer: " + (Get-Item "$src\target\release\examples\peer.exe").Length + " bytes")
        W "PEER-DONE"
    } else {
        W ("BUILD-FAIL peer example rc=" + $rcPeer)
        exit 1
    }
    $deploy = "C:\Users\zhangrui\COMTool-Rust"
    New-Item -ItemType Directory -Force -Path $deploy | Out-Null
    Copy-Item "$src\target\release\comtool-app.exe" $deploy -Force
    W ("deployed: " + (Get-Item "$deploy\comtool-app.exe").Length + " bytes")
    W "BUILD-DONE"
    exit 0
} else {
    W "BUILD-FAIL"
    exit 1
}
