<#
.SYNOPSIS
  Builds the Rust app's installer and every file a GitHub release of it needs (rust/RELEASE-PLAN.md).
  Uploads nothing: the CI job (.github/workflows/rust-release.yml) does that, to a draft, when the
  repository has the signing secret; without it the files are uploaded by hand.

.DESCRIPTION
  The version comes from rust/app/Cargo.toml.

  -Channel beta   (a version like 3.0.0-beta.1) The preview identity: "Battery Hub (Rust)", installed
                  beside the Electron app, bronze logo and "Rust" tag. rust\dist gets:
                    Battery-Hub-<version>.exe   the installer
                    latest.json                 for the betas' own updater (Tauri)
                    SHA256SUMS.txt, notes.md
                  notes.md (the release text) is rust\release-notes\<version>.md when there is one.
                  No latest.yml: the Electron app's updater must not move anyone to a beta.

  -Channel final  (a plain version like 3.0.0) The final identity (tauri.final.conf.json): "Battery Hub",
                  which replaces the Electron app. The same asset names as the Electron releases:
                    Battery-Hub-Update-<version>.exe     the installer (Tauri NSIS)
                    Battery-Hub-Installer-<version>.exe  the branded installer (installer\BatteryHubInstaller.cs) around it
                    latest.yml                           moves the Electron app's updater to the installer above
                    latest.json                          the Rust app's own updates from then on
                    SHA256SUMS.txt, notes.md

  The updater signature needs the private key: TAURI_SIGNING_PRIVATE_KEY (its text, or the path to
  the key file), or -KeyFile <path>. TAURI_SIGNING_PRIVATE_KEY_PASSWORD only if the key has one.

.EXAMPLE
  .\rust\scripts\release.ps1 -Channel beta -KeyFile E:\battery-hub-secrets\battery-hub-updater.key
#>
param(
  [ValidateSet('beta', 'final')][string]$Channel = 'beta',
  [string]$KeyFile,
  # When given (CI passes the pushed tag), it must be v<version>.
  [string]$Tag,
  # Package an installer built before, without building again.
  [switch]$NoBuild,
  # Build the installer unsigned and stop there: CI builds without the key in reach.
  [switch]$BuildOnly,
  # Sign the installer now (one built with -BuildOnly).
  [switch]$Sign,
  # -Channel final: how many of the Electron app's users are offered the update, in percent
  # (electron-updater's stagingPercentage; each copy keeps its own place in the line).
  [ValidateRange(1, 100)][int]$Rollout = 100,
  [string]$Repo = 'battery-hub/battery-hub'
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$app = Join-Path $root 'rust\app'
$dist = Join-Path $root 'rust\dist'

$version = (Select-String -Path (Join-Path $app 'Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
$prerelease = $version.Contains('-')
if ($Channel -eq 'beta' -and -not $prerelease) { throw "A beta needs a pre-release version (like 3.0.0-beta.1); rust\app\Cargo.toml has $version." }
if ($Channel -eq 'final' -and $prerelease) { throw "The final release needs a plain version (like 3.0.0); rust\app\Cargo.toml has $version." }
if ($Tag -and $Tag -ne "v$version") { throw "The tag $Tag doesn't match the version in rust\app\Cargo.toml (expected v$version)." }
$tag = "v$version"

if ($KeyFile) { $env:TAURI_SIGNING_PRIVATE_KEY = (Resolve-Path $KeyFile).Path }
if (-not $BuildOnly -and -not $env:TAURI_SIGNING_PRIVATE_KEY) { throw 'Set TAURI_SIGNING_PRIVATE_KEY (or pass -KeyFile): the update has to be signed.' }

$targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'rust\target' }
$nsisDir = Join-Path $targetDir 'release\bundle\nsis'

# The Tauri command line: the installed one, else the npm package.
function Invoke-Tauri([string[]]$TauriArgs) {
  if (Get-Command cargo-tauri -ErrorAction SilentlyContinue) { & cargo tauri @TauriArgs } else { & npx --yes '@tauri-apps/cli@2.13.0' @TauriArgs }
  if ($LASTEXITCODE -ne 0) { throw "tauri $($TauriArgs[0]) failed ($LASTEXITCODE)" }
}

# ---- build ----
if (-not $NoBuild) {
  $tauriArgs = @('build', '--ci')
  if ($Channel -eq 'final') { $tauriArgs += @('--config', 'tauri.final.conf.json') }
  if ($BuildOnly) {
    # In a file: quotes in an argument don't survive Windows PowerShell.
    $unsigned = Join-Path ([IO.Path]::GetTempPath()) 'battery-hub-unsigned.json'
    [IO.File]::WriteAllText($unsigned, '{"bundle":{"createUpdaterArtifacts":false}}')
    $tauriArgs += @('--config', $unsigned)
  }
  $tauriArgs += @('--', '--locked')
  if (Test-Path $nsisDir) { Remove-Item -Recurse -Force $nsisDir }
  Push-Location $app
  try {
    Invoke-Tauri $tauriArgs
  } finally { Pop-Location }
}

# By product name too: a beta build ("Battery Hub (Rust)_...") and a final one ("Battery Hub_...")
# of the same version can both be there (with -NoBuild), and only the channel's own will do.
$product = if ($Channel -eq 'beta') { 'Battery Hub (Rust)' } else { 'Battery Hub' }
$setup = @(Get-ChildItem $nsisDir -File -ErrorAction SilentlyContinue | Where-Object Name -eq "${product}_${version}_x64-setup.exe")
if ($setup.Count -ne 1) { throw "No $Channel installer for $version in $nsisDir (expected ${product}_${version}_x64-setup.exe)" }
$setup = $setup[0]
if ($BuildOnly) { "Built, not signed: $($setup.FullName)"; return }
$sig = "$($setup.FullName).sig"
if ($Sign) {
  # The key is read from the environment (its text, or the path to its file).
  if (Test-Path $env:TAURI_SIGNING_PRIVATE_KEY -ErrorAction SilentlyContinue) {
    $env:TAURI_SIGNING_PRIVATE_KEY = [IO.File]::ReadAllText((Resolve-Path $env:TAURI_SIGNING_PRIVATE_KEY).Path).Trim()
  }
  Invoke-Tauri @('signer', 'sign', $setup.FullName)
}
if (-not (Test-Path $sig)) { throw "No updater signature beside $($setup.Name): is TAURI_SIGNING_PRIVATE_KEY right?" }

# The key must be the one the copies that will get this update check against. The betas and 3.0.0 are
# signed with the first key (tauri.conf.json), as the betas check it; 3.0.0 carries the second key
# (tauri.final.conf.json), so everything after it is signed with that one (RELEASE-PLAN.md, review R6).
function Get-KeyId([string]$Minisign) {
  $line = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($Minisign.Trim())).Split("`n")[1].Trim()
  [BitConverter]::ToString([Convert]::FromBase64String($line), 2, 8)
}
$keyConfig = if ($Channel -eq 'beta' -or $version -eq '3.0.0') { 'tauri.conf.json' } else { 'tauri.final.conf.json' }
$pubkey = (Get-Content -Raw (Join-Path $app $keyConfig) | ConvertFrom-Json).plugins.updater.pubkey
if ((Get-KeyId (Get-Content -Raw $sig)) -ne (Get-KeyId $pubkey)) {
  throw "$($setup.Name) is signed with the wrong key: $version needs the one whose public key is in rust\app\$keyConfig."
}

# ---- the release's files ----
if (Test-Path $dist) { Remove-Item -Recurse -Force $dist }
New-Item -ItemType Directory -Force $dist | Out-Null

$setupName = if ($Channel -eq 'beta') { "Battery-Hub-$version.exe" } else { "Battery-Hub-Update-$version.exe" }
$setupPath = Join-Path $dist $setupName
Copy-Item $setup.FullName $setupPath
$now = [DateTime]::UtcNow
$utf8 = New-Object System.Text.UTF8Encoding($false)

# latest.json: Tauri's updater. The signature covers the file and, inside it, the version.
$manifest = [ordered]@{
  version   = $version
  notes     = "Battery Hub $version"
  pub_date  = $now.ToString("yyyy-MM-ddTHH:mm:ssZ")
  platforms = [ordered]@{
    'windows-x86_64' = [ordered]@{
      signature = (Get-Content -Raw $sig).Trim()
      url       = "https://github.com/$Repo/releases/download/$tag/$setupName"
    }
  }
}
[IO.File]::WriteAllText((Join-Path $dist 'latest.json'), ($manifest | ConvertTo-Json -Depth 5), $utf8)

if ($Channel -eq 'final') {
  # latest.yml: what electron-updater reads at /releases/latest. It checks the download against
  # sha512 (base64) and size, then runs it with --updated /S (on quit) or --updated --force-run.
  $sha = [Security.Cryptography.SHA512]::Create()
  $stream = [IO.File]::OpenRead($setupPath)
  try { $sha512 = [Convert]::ToBase64String($sha.ComputeHash($stream)) } finally { $stream.Dispose() }
  $size = (Get-Item $setupPath).Length
  $yml = @(
    "version: $version",
    'files:',
    "  - url: $setupName",
    "    sha512: $sha512",
    "    size: $size",
    "path: $setupName",
    "sha512: $sha512",
    "releaseDate: '$($now.ToString("yyyy-MM-ddTHH:mm:ss.fffZ"))'"
  )
  if ($Rollout -lt 100) { $yml += "stagingPercentage: $Rollout" }
  $yml = $yml -join "`n"
  [IO.File]::WriteAllText((Join-Path $dist 'latest.yml'), "$yml`n", $utf8)

  # The branded installer around it, as scripts/build-installer.js makes it for the Electron app.
  $framework = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
  $wpf = Join-Path $framework 'WPF'
  $wrapper = Join-Path $dist "Battery-Hub-Installer-$version.exe"
  $cscArgs = @(
    '/nologo', '/optimize+', '/target:winexe', "/out:$wrapper",
    "/win32icon:$(Join-Path $root 'assets\icon.ico')",
    "/win32manifest:$(Join-Path $root 'installer\app.manifest')",
    "/resource:$(Join-Path $root 'assets\icon.png'),art.png"
  )
  foreach ($dll in 'PresentationFramework', 'PresentationCore', 'WindowsBase') { $cscArgs += "/reference:$(Join-Path $wpf "$dll.dll")" }
  $cscArgs += "/reference:$(Join-Path $framework 'System.Xaml.dll')"
  $cscArgs += "/resource:$setupPath,payload.exe"
  $cscArgs += (Join-Path $root 'installer\BatteryHubInstaller.cs')
  & (Join-Path $framework 'csc.exe') @cscArgs
  if ($LASTEXITCODE -ne 0) { throw "csc failed ($LASTEXITCODE)" }
}

# SHA256SUMS.txt: the apps aren't code-signed, so the sums are how people check a download.
$sums = Get-ChildItem $dist -Filter *.exe | Sort-Object Name | ForEach-Object {
  "$((Get-FileHash $_.FullName -Algorithm SHA256).Hash.ToLower())  $($_.Name)"
}
[IO.File]::WriteAllText((Join-Path $dist 'SHA256SUMS.txt'), (($sums -join "`n") + "`n"), [Text.Encoding]::ASCII)

# notes.md: the draft's text, to edit before publishing. rust\release-notes\<version>.md when there is
# one (its <!-- --> comments left out), else a general text.
$notesFile = Join-Path $root "rust\release-notes\$version.md"
$notes = if (Test-Path $notesFile) {
  $written = [IO.File]::ReadAllText($notesFile, $utf8) -replace '(?s)<!--.*?-->\s*', ''
  if ($written -match 'TODO') { Write-Warning "rust\release-notes\$version.md still has a TODO: finish it before publishing." }
  $written.Trim() + "`n"
} elseif ($Channel -eq 'beta') {
  @"
**Beta of the new Battery Hub, rebuilt in Rust.** It installs **beside** the current app (as "Battery Hub (Rust)", with a bronze logo), so nothing is replaced: you can go back at any time.

- Download **$setupName** below and run it. Windows may warn that the app isn't signed (the same as the current app): More info > Run anyway. The SHA-256 is in SHA256SUMS.txt.
- On its first start it copies your devices, names, alert levels and history from the current app. The current app's own settings stay as they were.
- **Close the current Battery Hub while you try it** (it asks): two apps reading the same devices at once can make them stop answering.
- It updates itself to the next beta, and in the end to the release.
- Found a problem? Settings > Help > Check for problems, then report it from there.
"@
} else {
  @"
**Battery Hub ${version}: the app rebuilt in Rust.** Much smaller and lighter, with the same devices and the same look.

- Updating from the app moves you over by itself: your devices, names, alert levels and history come along, and the old app is removed. Its settings folder stays, so the previous version can still be installed again.
- New install: **Battery-Hub-Installer-$version.exe**. The SHA-256 sums are in SHA256SUMS.txt.
"@
}
[IO.File]::WriteAllText((Join-Path $dist 'notes.md'), $notes.Replace("`r`n", "`n"), $utf8)

Get-ChildItem $dist | ForEach-Object { '{0,-40} {1,12:N0} bytes' -f $_.Name, $_.Length }
