# First whole run on Windows: everything of the chain, node and wallet,
# then random networks. Each step writes its own log; a failed step does
# not stop the next one, but the job ends red.
$ErrorActionPreference = 'Continue'
$bad = @()
function Step($name, [scriptblock]$what) {
  $t = Get-Date
  "=== $name"
  & $what 2>&1 | ForEach-Object { "$_" } | Tee-Object "results/$name.txt" | Select-String -Pattern '^test result|FAILED|panicked|^error|Running|Finished'
  $code = $LASTEXITCODE
  $m = [math]::Round(((Get-Date) - $t).TotalMinutes, 1)
  $line = "$name : exit $code, $m min"
  $line; $line | Add-Content results/summary.txt
  if ($code -ne 0) { $script:bad += $name }
}
rustc --version | Tee-Object results/summary.txt
Get-CimInstance Win32_Processor | Select-Object Name, NumberOfCores, NumberOfLogicalProcessors | Out-String | Add-Content results/summary.txt
Step 'build'     { cargo build --locked --release --workspace --tests }
Step 'chain'     { cargo test --locked --release -p bhram-core -p bhram-script -p bhram-ledger -p bhram-consensus -p bhram-zones }
Step 'private'   { cargo test --locked --release -p bhram-private -p bhram-verify2 }
Step 'offline'   { cargo test --locked --release -p bhram-offline -p bhram-island -p bhram-programs -p bhram-vm }
Step 'node'      { cargo test --locked --release -p bhram-node -p bhram-net -p bhram-rpc -p bhram-store }
Step 'wallet'    { cargo test --locked --release -p bhram-wallet -p bhram-cli }
Step 'sim'       { cargo test --locked --release -p bhram-sim }
Step 'years'     { cargo test --locked --release -p bhram-ledger -- --ignored }
Get-Content results/summary.txt
if ($bad.Count) { "RED: $($bad -join ', ')"; exit 1 }
