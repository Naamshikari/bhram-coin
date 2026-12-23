# Tries BHRAM's Tor and Nym on the real networks, on Windows.
# Right-click, "Run with PowerShell", or:
#   powershell -ExecutionPolicy Bypass -File crates\bhram-privnet\real-networks.ps1
# Needs Rust (rustup.rs) with the Visual Studio C++ tools. Builds first
# (about half an hour, 5 GB in $env:CARGO_TARGET_DIR or this folder's
# "target"), then runs about 10 minutes. No money and no wallet is used.
# The result is also in real-networks.txt beside this file.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
$report = Join-Path $PSScriptRoot "real-networks.txt"
# Windows may have no assembler for one of the TLS parts.
$env:AWS_LC_SYS_PREBUILT_NASM = "1"
$out = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $PSScriptRoot "target" }
cargo build --locked --release --bin bhram-route
if ($LASTEXITCODE -ne 0) { throw "the build failed; the lines above say why" }
$exe = Join-Path $out "release\bhram-route.exe"
"bhram-route, $([math]::Round((Get-Item $exe).Length / 1MB)) MB, $(Get-Date -Format s)" | Tee-Object $report
$bad = 0
foreach ($way in "tor", "nym") {
  # Standard error is shown as it is; it is not a failure in itself.
  $ErrorActionPreference = "Continue"
  & $exe check $way 2>&1 | ForEach-Object { "$_" } | Tee-Object $report -Append
  if ($LASTEXITCODE -ne 0) { $bad++ }
  $ErrorActionPreference = "Stop"
}
Write-Host "`nThe result is in $report"
exit $bad
