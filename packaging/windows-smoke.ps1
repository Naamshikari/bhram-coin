# Install for the current user, start, replace while running, remove, and
# check that the wallet file is still there. Nothing here needs an
# administrator. Address: any valid one; it belongs to nobody.
$ErrorActionPreference = "Stop"
$setup = (Get-Item "packaging/out/*-setup.exe").FullName
$app = Join-Path $env:LOCALAPPDATA "BHRAM Chronofold"
$data = Join-Path $env:LOCALAPPDATA "org.bhram.desktop"
$owner = (Get-Content "packaging/windows/address.txt").Trim()
# Never on a computer where somebody uses BHRAM: this test writes stand-in
# files where a real wallet would be, and removes the app at the end.
if ((Test-Path $app) -or (Test-Path $data)) { throw "BHRAM is or was used here ($data). Nothing was touched; run this on an empty computer." }
# By place: another program may use the same names.
function Ours($name = "*") { Get-Process -Name "bhram", "bhram-route", "bhram-desktop" -ErrorAction SilentlyContinue | Where-Object { $_.Name -like $name -and $_.Path -like "$app\*" } }
function Until($what, $seconds, $ok) {
  $end = (Get-Date).AddSeconds($seconds)
  while (-not (& $ok)) { if ((Get-Date) -gt $end) { throw "$what did not happen" }; Start-Sleep -Milliseconds 500 }
  Write-Output "ok  $what"
}
# The app's node answers nobody but the app, so its own log is asked.
function Answers { $l = "$data\node\node.log"; (Test-Path $l) -and ((Get-Content $l -Tail 400) -match "node running") -and (Ours "bhram") }

$text = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($setup))
if ($text -match "requireAdministrator|highestAvailable") { throw "the installer asks for an administrator" }
# Another program whose name differs only in upper and lower case. If this
# computer really has one, it is left alone and not even looked into.
$other = Join-Path $env:LOCALAPPDATA "Bhram"
$stands = -not (Test-Path $other)
$theirs = "bhram.exe", "uninstall.exe", "keys.txt"
if ($stands) { New-Item -ItemType Directory $other | Out-Null; foreach ($f in $theirs) { Set-Content "$other\$f" "a stranger's $f" -NoNewline } }
function Same($dir, $when) { foreach ($f in $theirs) { if (-not (Test-Path "$dir\$f") -or (Get-Content "$dir\$f" -Raw) -ne "a stranger's $f") { throw "$f of another program in $dir was changed or deleted: $when" } } }
function Neighbour($when) { if ($stands) { Same $other $when } }

# A folder with something in it that is not ours is refused.
New-Item -ItemType Directory $app | Out-Null
foreach ($f in $theirs) { Set-Content "$app\$f" "a stranger's $f" -NoNewline }
$p = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 2) { throw "installing over another program ended with $($p.ExitCode), not with a refusal" }
Same $app "refused install"
if (@(Get-ChildItem $app).Count -ne $theirs.Count) { throw "the refused installer left files" }
Remove-Item $app -Recurse
Write-Output "ok  another program's folder is refused and untouched"

$p = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "the installer ended with $($p.ExitCode)" }
Neighbour "install"
# Something of somebody else beside our files.
New-Item -ItemType Directory "$app\theirs" | Out-Null
$beside = "$app\their-notes.txt", "$app\theirs\more.txt"
foreach ($f in $beside) { Set-Content $f "not ours" }
function Beside($when) { foreach ($f in $beside) { if (-not (Test-Path $f)) { throw "$f was deleted: $when" } } }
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
if ((Ours "bhram").MainWindowHandle -ne 0) { throw "the node shows a window" }
Start-Process "$app\bhram-desktop.exe"; Start-Sleep 5
if (@(Ours "bhram-desktop").Count -ne 1) { throw "a second start opened a second app" }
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
Beside "update"; Neighbour "update"
Start-Process "$app\bhram-desktop.exe"
Until "the updated app starts its node" 90 { Answers }

# Removed with the box "also delete the downloaded copy" ticked. This
# computer is the only validator, so nothing of its network may go.
Start-Process "$app\uninstall.exe" -ArgumentList "/S", "/DELETEAPPDATA"
Until "BHRAM is removed" 90 { -not (Test-Path "$app\bhram-desktop.exe") -and -not (Test-Path "$app\bhram.exe") }
foreach ($f in "genesis.bhram", "keys.json", "blocks") { if (-not (Test-Path "$node\$f")) { throw "$f of a validator was deleted" } }
Until "nothing keeps running" 30 { -not (Ours) }
foreach ($f in "wallet.bhram", "guard.json", "wallet-set-aside-1.bhram") { if (-not (Test-Path "$data\$f")) { throw "$f was deleted" } }
$listed = "HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\BHRAM Chronofold"
Until "BHRAM is gone from the list of apps" 60 { -not (Test-Path $listed) }
Beside "uninstall"; Neighbour "uninstall"
# What is left there by others does not stop us from coming back.
$p = Start-Process $setup -ArgumentList "/S" -Wait -PassThru
if ($p.ExitCode -ne 0) { throw "installing again ended with $($p.ExitCode)" }
Start-Process "$app\uninstall.exe" -ArgumentList "/S"
Until "BHRAM is removed again" 90 { -not (Test-Path "$app\bhram-desktop.exe") -and -not (Test-Path "$app\uninstall.exe") }
Beside "second uninstall"
Remove-Item $app -Recurse
if ($stands) { Neighbour "the end"; Remove-Item $other -Recurse }
Write-Output "ok  removed, the wallet and everything of others are still there"
