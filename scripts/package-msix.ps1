# Packs the built app as an MSIX for the Microsoft Store (ADR-0013, docs/development.md).
# Needs the Windows SDK and a release build. The defaults are for a local test; a package for the
# Store needs the identity that Partner Center shows for the app. The package is not signed: the
# Store signs it.
[CmdletBinding()]
param (
    [string]$IdentityName = "PaperlessAiDesktop.Dev",
    [string]$Publisher = "CN=PaperlessAiDesktopDev",
    [string]$PublisherDisplayName = "Paperless-AI Desktop Dev",
    [string]$SourceExe
)

$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
$tauri = Join-Path $root "src-tauri"
if (-not $SourceExe) { $SourceExe = Join-Path $tauri "target\release\paperless-ai-desktop.exe" }
if (-not (Test-Path $SourceExe)) { throw "$SourceExe is missing. Run 'npx tauri build --no-bundle' first." }

# The Store refuses a version that starts with 0 and keeps the fourth number for itself. The first
# number is therefore always one higher than the app's: 0.7.0 is 1.7.0.0, and 1.0.0 will be 2.0.0.0.
$version = (Get-Content (Join-Path $tauri "tauri.conf.json") -Raw | ConvertFrom-Json).version
if ($version -notmatch '^(\d+)\.(\d+)\.(\d+)$') { throw "The version $version cannot be used for a package." }
$packageVersion = "$([int]$Matches[1] + 1).$($Matches[2]).$($Matches[3]).0"

$makeappx = Get-ChildItem "${env:ProgramFiles(x86)}\Windows Kits\10\bin\10.*\x64\makeappx.exe" -ErrorAction SilentlyContinue |
    Sort-Object { [version]$_.Directory.Parent.Name } | Select-Object -Last 1
if (-not $makeappx) { throw "makeappx.exe is missing. Install the Windows SDK." }

$out = Join-Path $tauri "target\msix"
$staging = Join-Path $out "package"
if (Test-Path $staging) { Remove-Item $staging -Recurse -Force }
New-Item -ItemType Directory -Force (Join-Path $staging "Assets") | Out-Null
Copy-Item $SourceExe (Join-Path $staging "paperless-ai-desktop.exe")
foreach ($logo in "StoreLogo", "Square44x44Logo", "Square71x71Logo", "Square150x150Logo") {
    Copy-Item (Join-Path $tauri "icons\$logo.png") (Join-Path $staging "Assets")
}

$manifest = [IO.File]::ReadAllText((Join-Path $tauri "msix\AppxManifest.template.xml"))
$values = @{
    IDENTITY_NAME = $IdentityName
    PUBLISHER = $Publisher
    PUBLISHER_DISPLAY_NAME = $PublisherDisplayName
    VERSION = $packageVersion
}
foreach ($name in $values.Keys) {
    $manifest = $manifest.Replace("{{$name}}", [Security.SecurityElement]::Escape($values[$name]))
}
[IO.File]::WriteAllText((Join-Path $staging "AppxManifest.xml"), $manifest)

# Also checks the manifest against its schema.
$package = Join-Path $out "Paperless-AI.Desktop_${version}_x64.msix"
& $makeappx.FullName pack /o /d $staging /p $package
if ($LASTEXITCODE -ne 0) { throw "makeappx failed with exit code $LASTEXITCODE" }
Write-Host "$package (package version $packageVersion, $IdentityName)"
