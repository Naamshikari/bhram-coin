# Install for the current user, start, replace while running, remove, and
# check that the wallet file is still there. Nothing here needs an
# administrator. Address: any valid one; it belongs to nobody.
$ErrorActionPreference = "Stop"
$setup = (Get-Item "packaging/out/*-setup.exe").FullName
$app = Join-Path $env:LOCALAPPDATA "BHRAM"
$data = Join-Path $env:LOCALAPPDATA "org.bhram.desktop"
$owner = (Get-Content "packaging/windows/address.txt").Trim()
# Never on a computer where somebody uses BHRAM: this test writes stand-in
# files where a real wallet would be, and removes the app at the end.
if ((Test-Path $app) -or (Test-Path $data)) { throw "BHRAM is or was used here ($data). Nothing was touched; run this on an empty computer." }
function Ours { Get-Process -Name "bhram", "bhram-route", "bhram-desktop" -ErrorAction SilentlyContinue }
function Until($what, $seconds, $ok) {
  $end = (Get-Date).AddSeconds($seconds)
  while (-not (& $ok)) { if ((Get-Date) -gt $end) { throw "$what did not happen" }; Start-Sleep -Milliseconds 500 }
  Write-Output "ok  $what"
}
# The app's node answers nobody but the app, so its own log is asked.
function Answers { $l = "$data\node\node.log"; (Test-Path $l) -and ((Get-Content $l -Tail 400) -match "node running") -and (Get-Process -Name bhram -ErrorAction SilentlyContinue) }

$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($setup))
if ($text -match "requireAdministrator|highestAvailable") { throw "the installer asks for an administrator" }
$p = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "the installer ended with $($p.ExitCode)" }
foreach ($f in "bhram-desktop.exe", "bhram.exe", "bhram-route.exe", "uninstall.exe") { if (-not (Test-Path "$app\$f")) { throw "$f is missing" } }
# Kind 2 is a program with a window; 3 would open a black console.
$b = [IO.File]::ReadAllBytes("$app\bhram-desktop.exe"); $pe = [BitConverter]::ToInt32($b, 0x3c)
if ([BitConverter]::ToUInt16($b, $pe + 0x5c) -ne 2) { throw "the app would open a console window" }
Write-Output "ok  installed for this user only"

# A small network of its own, so that the node really runs.
$node = "$data\node"
function Tool { & "$app\bhram.exe" @args; if ($LASTEXITCODE -ne 0) { throw "bhram $($args[0]) failed" } }
New-Item -ItemType Directory -Force $node | Out-Null
Set-Content "$node\votes-for" $owner -NoNewline
# The app's own way on a computer without a key store.
Set-Content "$node\unlock" "0123456789abcdef0123456789abcdef" -NoNewline
Tool init --validator --dir $node --passphrase-file "$node\unlock"
Tool keys card --owner $owner --out "$env:TEMP\card.json" --dir $node --passphrase-file "$node\unlock"
Tool genesis new --card "$env:TEMP\card.json" --out "$node\genesis.bhram" --dir $node
foreach ($f in "wallet.bhram", "guard.json", "wallet-set-aside-1.bhram") { Set-Content "$data\$f" "stand-in" }

Start-Process "$app\bhram-desktop.exe"
Until "the app starts its node" 90 { Answers }
Until "blocks are made" 60 { (Get-ChildItem "$data\node\blocks" -Recurse -File | Measure-Object Length -Sum).Sum -gt 0 }
if ((Get-Process -Name bhram).MainWindowHandle -ne 0) { throw "the node shows a window" }
Start-Process "$app\bhram-desktop.exe"; Start-Sleep 5
if (@(Get-Process -Name "bhram-desktop").Count -ne 1) { throw "a second start opened a second app" }
Write-Output "ok  no console, one app"
# What a person sees, read the way a screen reader does.
try {
  Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
  $seen = ""
  for ($i = 0; $i -lt 40 -and $seen -notmatch "Welcome back"; $i++) {
    Start-Sleep 1
    $w = [Windows.Automation.AutomationElement]::RootElement.FindFirst("Children",
      (New-Object Windows.Automation.PropertyCondition([Windows.Automation.AutomationElement]::NameProperty, "BHRAM")))
    if ($w) { $seen = ($w.FindAll("Descendants", [Windows.Automation.Condition]::TrueCondition) | ForEach-Object { $_.Current.Name } | Where-Object { $_ }) -join " | " }
  }
  Write-Output "the window says: $seen"
} catch { Write-Output "the window could not be read: $_" }
try {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $s = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $i = New-Object Drawing.Bitmap $s.Width, $s.Height
  [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $i.Size)
  $i.Save((Join-Path (Get-Location) "packaging/started.png"))
} catch { Write-Output "no picture: $_" }

# An update arrives while BHRAM runs.
$p = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "installing over a running copy ended with $($p.ExitCode)" }
Until "both programs ended for the update" 30 { -not (Ours) }
Start-Process "$app\bhram-desktop.exe"
Until "the updated app starts its node" 90 { Answers }

# Removed with the box "also delete the downloaded copy" ticked. This
# computer is the only validator, so nothing of its network may go.
Start-Process "$app\uninstall.exe" -ArgumentList "/S", "/DELETEAPPDATA"
Until "BHRAM is removed" 90 { -not (Test-Path "$app\bhram-desktop.exe") -and -not (Test-Path "$app\bhram.exe") }
foreach ($f in "genesis.bhram", "keys.json", "blocks") { if (-not (Test-Path "$node\$f")) { throw "$f of a validator was deleted" } }
Until "nothing keeps running" 30 { -not (Ours) }
foreach ($f in "wallet.bhram", "guard.json", "wallet-set-aside-1.bhram") { if (-not (Test-Path "$data\$f")) { throw "$f was deleted" } }
$listed = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BHRAM"
Until "BHRAM is gone from the list of apps" 60 { -not (Test-Path $listed) }
Write-Output "ok  removed, and the wallet is still there"
