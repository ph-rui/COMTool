# T10 step 1: verify Rust toolchain + configure cargo mirror (rsproxy).
# NOTE: keep this file ASCII-only. Windows PowerShell 5.1 reads BOM-less .ps1
# as ANSI (CP936 on this VM); UTF-8 Chinese comments corrupt the parse.
$log = "D:\Users\zhangrui\vm-rust-setup.log"
Remove-Item $log -ErrorAction SilentlyContinue
function W($m) { Add-Content $log $m; Write-Host $m }

$env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
W ("=== setup " + (Get-Date -Format "HH:mm:ss") + " ===")

$rustupExe = Join-Path $env:USERPROFILE ".cargo\bin\rustup.exe"
if (-not (Test-Path $rustupExe)) {
    W "rustup missing, installing from rsproxy.cn ..."
    $e = "D:\Users\zhangrui\rustup-init.exe"
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
    Invoke-WebRequest -Uri "https://rsproxy.cn/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe" -OutFile $e -UseBasicParsing
    & $e -y --profile minimal --default-toolchain stable 2>&1 | Tee-Object -FilePath $log -Append
    if ($LASTEXITCODE -ne 0) { W "SETUP-FAIL rustup-init"; exit 2 }
    $env:Path = "$env:USERPROFILE\.cargo\bin;" + $env:Path
}

W ("rustup: " + (rustup --version 2>&1))
W ("rustc:  " + (rustc --version 2>&1))
W ("cargo:  " + (cargo --version 2>&1))
W ("toolchains: " + ((rustup toolchain list 2>&1) -join "; "))

# cargo mirror: static.crates.io unreachable from the VM -> rsproxy sparse index
$cfgfile = Join-Path $env:USERPROFILE ".cargo\config.toml"
if (-not (Test-Path $cfgfile)) {
@"
[source.crates-io]
replace-with = "rsproxy-sparse"

[source.rsproxy-sparse]
registry = "sparse+https://rsproxy.cn/index/"

[registries.rsproxy]
index = "https://rsproxy.cn/crates.io-index"

[net]
git-fetch-with-cli = true
"@ | Set-Content -Encoding ASCII $cfgfile
    W "cargo config (rsproxy mirror) written to $cfgfile"
} else {
    W "cargo config exists: " + $cfgfile
}

W "SETUP-DONE"
exit 0
