# Checks every proof on Windows. Fetches Lean 4.20.0 (about 400 MB) into .lake\ on the first run; installs nothing.
#   powershell -ExecutionPolicy Bypass -File check.ps1
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot
$dir = Join-Path $PSScriptRoot '.lake\lean-4.20.0-windows'
if (-not (Test-Path "$dir\bin\lake.exe")) {
  New-Item -ItemType Directory -Force .lake | Out-Null
  $ProgressPreference = 'SilentlyContinue'
  Invoke-WebRequest 'https://github.com/leanprover/lean4/releases/download/v4.20.0/lean-4.20.0-windows.zip' -OutFile .lake\lean.zip
  Expand-Archive .lake\lean.zip .lake -Force
  Remove-Item .lake\lean.zip
}
$env:PATH = "$dir\bin;$env:PATH"
if (Test-Path .lake\build) { Remove-Item -Recurse -Force .lake\build }
lake build
if ($LASTEXITCODE -ne 0) { throw 'A PROOF FAILED' }
$out = (lake env lean Check.lean) -join "`n"
if ($LASTEXITCODE -ne 0) { throw 'CHECK FAILED' }
$out
$found = [regex]::Matches($out, 'depends on axioms:\s*\[([^\]]*)\]')
$free = [regex]::Matches($out, 'does not depend on any axioms').Count
if (($found.Count + $free) -ne 55) { throw 'a result is missing' }
foreach ($m in $found) { foreach ($a in $m.Groups[1].Value -split ',\s*') { if ($a.Trim() -notin 'propext','Classical.choice','Quot.sound') { throw "GAP OR FOREIGN AXIOM: $a" } } }
'ALL PROOFS CHECKED'
