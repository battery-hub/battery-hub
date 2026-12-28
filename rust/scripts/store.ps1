<#
.SYNOPSIS
  Packs the Rust app as the Microsoft Store package (MSIX), into rust\dist-store. Sends nothing.

.DESCRIPTION
  Run it after release.ps1 -Channel final: it packs the program that built (the package holds the same
  one as the installer; app\src\msix.rs finds out by itself that it runs from a package).

    Battery-Hub-Store-<version>.msix        the file for Partner Center. Unsigned: the Store signs it.
    Battery-Hub-Store-<version>-TEST.msix   with -TestPfx: the same package, signed with a test
                                            certificate, to try in Windows Sandbox. Never upload it.

  The identity comes from packaging\store\identity.js, the pictures from packaging\store\appx, the
  manifest from rust\store\AppxManifest.xml. Needs the Windows SDK (makepri, makeappx, signtool).

.EXAMPLE
  .\rust\scripts\store.ps1
#>
param(
  # The built program; else the one in the cargo target folder.
  [string]$Exe,
  # A test certificate (its subject is the package's publisher), to make the TEST copy too.
  [string]$TestPfx,
  [string]$TestPassword = ''
)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..\..')).Path
$out = Join-Path $root 'rust\dist-store'
$utf8 = New-Object System.Text.UTF8Encoding($false)

$version = (Select-String -Path (Join-Path $root 'rust\app\Cargo.toml') -Pattern '^version = "(.+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if ($version -notmatch '^\d+\.\d+\.\d+$') { throw "The Store takes a plain version (like 3.0.0); rust\app\Cargo.toml has $version." }

if (-not $Exe) {
  $targetDir = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { Join-Path $root 'rust\target' }
  $Exe = Join-Path $targetDir 'release\Battery Hub.exe'
}
if (-not (Test-Path $Exe)) { throw "No $Exe. Build it first: rust\scripts\release.ps1 -Channel final" }
$built = (Get-Item $Exe).VersionInfo
if ($built.ProductName -ne 'Battery Hub' -or $built.ProductVersion -ne $version) {
  throw "$Exe is '$($built.ProductName)' $($built.ProductVersion), not the final Battery Hub $version."
}

$sdk = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin" -Directory -Filter '10.*' | Sort-Object { [version]$_.Name } -Descending |
  ForEach-Object { Join-Path $_.FullName 'x64' } | Where-Object { Test-Path (Join-Path $_ 'makeappx.exe') } | Select-Object -First 1
if (-not $sdk) { throw 'makeappx.exe not found: install the Windows SDK.' }
function Invoke-Sdk([string]$Tool, [string[]]$ToolArgs) {
  $said = & (Join-Path $sdk $Tool) @ToolArgs
  if ($LASTEXITCODE -ne 0) { $said | Write-Host; throw "$Tool failed ($LASTEXITCODE)" }
}

# ---- the package's files ----
if (Test-Path $out) { Remove-Item -Recurse -Force $out }
$stage = Join-Path $out 'package'
New-Item -ItemType Directory -Force "$stage\app", "$stage\assets" | Out-Null
Copy-Item $Exe "$stage\app\Battery Hub.exe"
Copy-Item (Join-Path $root 'packaging\store\appx\*.png') "$stage\assets"
# What Settings > Help > Check for problems compares the files with (the installer writes the same list).
$hash = (Get-FileHash "$stage\app\Battery Hub.exe" -Algorithm SHA256).Hash.ToLower()
[IO.File]::WriteAllText("$stage\app\package-manifest.json", "{`"version`":`"$version`",`"files`":{`"Battery Hub.exe`":`"$hash`"}}", $utf8)

$identity = [IO.File]::ReadAllText((Join-Path $root 'packaging\store\identity.js'), $utf8)
$manifest = [IO.File]::ReadAllText((Join-Path $root 'rust\store\AppxManifest.xml'), $utf8).Replace('${version}', $version)
foreach ($key in 'identityName', 'publisher', 'publisherDisplayName', 'displayName') {
  $value = [regex]::Match($identity, "(?m)^\s*${key}:\s*'([^']+)'").Groups[1].Value
  if (-not $value) { throw "packaging\store\identity.js has no $key" }
  $manifest = $manifest.Replace('${' + $key + '}', [Security.SecurityElement]::Escape($value))
}
# The comment is for the template, and holds the placeholder's own sign.
$manifest = $manifest -replace '(?s)<!--.*?-->\s*', ''
if ($manifest.Contains('${')) { throw 'rust\store\AppxManifest.xml still has a value to fill in' }
[IO.File]::WriteAllText("$stage\AppxManifest.xml", $manifest, $utf8)

# resources.pri: how Windows finds the picture for each scale and size. One file: without <packaging>,
# which would split it into packages by language and scale.
$pri = Join-Path $out 'priconfig.xml'
Invoke-Sdk 'makepri.exe' @('createconfig', '/cf', $pri, '/dq', 'en-US', '/pv', '10.0.0', '/o')
[IO.File]::WriteAllText($pri, ([IO.File]::ReadAllText($pri) -replace '(?s)<packaging>.*?</packaging>', ''), $utf8)
Invoke-Sdk 'makepri.exe' @('new', '/pr', $stage, '/cf', $pri, '/mn', "$stage\AppxManifest.xml", '/of', "$stage\resources.pri", '/o')

# ---- pack ----
$msix = Join-Path $out "Battery-Hub-Store-$version.msix"
Invoke-Sdk 'makeappx.exe' @('pack', '/o', '/h', 'SHA256', '/d', $stage, '/p', $msix)
if ($TestPfx) {
  $test = Join-Path $out "Battery-Hub-Store-$version-TEST.msix"
  Copy-Item $msix $test
  Invoke-Sdk 'signtool.exe' @('sign', '/fd', 'SHA256', '/f', (Resolve-Path $TestPfx).Path, '/p', $TestPassword, $test)
}
Remove-Item -Recurse -Force $stage, $pri

Get-ChildItem $out -File | ForEach-Object { '{0,-44} {1,12:N0} bytes  {2}' -f $_.Name, $_.Length, (Get-FileHash $_.FullName).Hash.ToLower() }
