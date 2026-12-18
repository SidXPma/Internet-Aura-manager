param([string]$OutputDirectory = 'dist')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
function Export-AuraArchive([string]$ArchivePath, [string[]]$Entries, [string]$BasePath) {
    $stream = [IO.File]::Open($ArchivePath, [IO.FileMode]::Create)
    try {
        $archive = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Create)
        try {
            foreach ($entry in $Entries) {
                $file = Join-Path $BasePath $entry
                [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, $file, $entry.Replace('\','/')) | Out-Null
            }
        } finally { $archive.Dispose() }
    } finally { $stream.Dispose() }
}
Push-Location $PSScriptRoot
try {
    & cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed.' }
    $output = Join-Path $PSScriptRoot $OutputDirectory
    New-Item -ItemType Directory -Path $output -Force | Out-Null
    $app = Join-Path $output 'Internet Aura Manager.exe'
    Copy-Item -LiteralPath '.\target\release\aura.exe' -Destination $app -Force
    $installer = Join-Path $output 'Internet-Aura-Manager-Setup.exe'
    Copy-Item -LiteralPath $app -Destination $installer -Force
    $export = Start-Process -FilePath $app -ArgumentList '--export-extensions' -WindowStyle Hidden -Wait -PassThru
    if ($export.ExitCode -ne 0) { throw 'Could not export browser extensions.' }

    $assets = @('manifest.json', 'background.js', 'common.js', 'scan.js', 'video.js', 'popup.js', 'popup.css', 'popup.html', 'icon.png')
    foreach ($browser in @('Chromium','Firefox')) {
        $base = Join-Path $output "Browser\$browser"
        $files = foreach ($asset in $assets) { Join-Path $base $asset }
        Compress-Archive -LiteralPath $files -DestinationPath (Join-Path $output "Aura-$browser.zip") -Force
    }


    # Chrome and Edge take the same store upload. Keep the unpacked key in
    # the ZIP users load locally, and let each store assign its own ID.
    $store = Join-Path $output 'Store'
    $stage = Join-Path $store 'Chromium'
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    foreach ($asset in $assets) {
        Copy-Item -LiteralPath (Join-Path $output "Browser\Chromium\$asset") -Destination $stage -Force
    }
    $storeManifestPath = Join-Path $stage 'manifest.json'
    $storeManifest = Get-Content -LiteralPath $storeManifestPath -Raw -Encoding UTF8 | ConvertFrom-Json
    $storeManifest.PSObject.Properties.Remove('key')
    [IO.File]::WriteAllText($storeManifestPath, ($storeManifest | ConvertTo-Json -Depth 20), [Text.UTF8Encoding]::new($false))
    $storeCommonPath = Join-Path $stage 'common.js'
    $storeCommon = [IO.File]::ReadAllText($storeCommonPath)
    if (!$storeCommon.Contains('const storeBuild = false;')) { throw 'The store package marker is missing.' }
    [IO.File]::WriteAllText($storeCommonPath, $storeCommon.Replace('const storeBuild = false;', 'const storeBuild = true;'), [Text.UTF8Encoding]::new($false))
    Export-AuraArchive (Join-Path $store 'Aura-Chromium-Store.zip') $assets $stage

    Copy-Item -LiteralPath '.\README.md', '.\LICENSE', '.\ui\LICENSE-lucide.txt', '.\Install-VideoTools.ps1', '.\CHANGELOG.md' -Destination $output -Force
    $guide = @('docs/light.png','docs/dark.png','docs/monitor.png','docs/widget.png','docs/extension.png','docs/quality-menu.png','docs/Speed.md','docs/speed-results.json','docs/Testing.md','docs/Logo.md','docs/REA.md','docs/Release.md','docs/BrowserStores.md','docs/BrowserPrivacy.md','docs/Advanced.md','extension/icon.png','ui/LICENSE-lucide.txt')
    $portable = @('Internet Aura Manager.exe','README.md','LICENSE','LICENSE-lucide.txt','Aura-Chromium.zip','Aura-Firefox.zip','Install-VideoTools.ps1','CHANGELOG.md')
    Export-AuraArchive "$output\Internet-Aura-Manager-win64.zip" $portable $output
    $archive = [IO.Compression.ZipFile]::Open("$output\Internet-Aura-Manager-win64.zip", [IO.Compression.ZipArchiveMode]::Update)
    try {
        foreach ($relative in $guide) {
            [IO.Compression.ZipFileExtensions]::CreateEntryFromFile($archive, (Join-Path $PSScriptRoot $relative), $relative) | Out-Null
        }
    } finally { $archive.Dispose() }

    # Package this project alone, even inside a larger checkout.
    $source = @('.gitattributes','CONTRIBUTING.md','TODO.md','.github/workflows/release.yml','.github/ISSUE_TEMPLATE/feature.yml','tests/packages.ps1','.gitignore','.github/workflows/windows.yml','.github/ISSUE_TEMPLATE/bug.yml','README.md','CHANGELOG.md','Cargo.toml','Cargo.lock','build.rs','build.ps1','Install-VideoTools.ps1') + $guide
    $source += @('ui/widget.html','ui/app.js','ui/interface.js','ui/aura.ico','ui/index.html','ui/empty.svg','ui/icons.svg','ui/logo.png','ui/style.css')
    $source += @('LICENSE','.github/release.yml','.github/workflows/audit.yml','.github/workflows/pages.yml','site/index.html','site/site.css','site/showcase.js')
    $source += $assets | Where-Object { $_ -ne 'icon.png' } | ForEach-Object { "extension/$_" }
    $source += Get-ChildItem -LiteralPath src -File -Filter '*.rs' | ForEach-Object { "src/$($_.Name)" }
    $source += Get-ChildItem -LiteralPath tests -File -Filter '*.cjs' | ForEach-Object { "tests/$($_.Name)" }
    Export-AuraArchive "$output\Internet-Aura-Manager-source.zip" $source $PSScriptRoot
    $version = (Get-Content -LiteralPath '.\extension\manifest.json' -Raw | ConvertFrom-Json).version
    $releaseUrl = "https://github.com/SidXPma/Internet-Aura-manager/releases/download/v$version"
    $zipPath = Join-Path $output 'Internet-Aura-Manager-win64.zip'
    $scoop = [ordered]@{
        version = $version
        description = 'Download manager with browser integration and resumable transfers.'
        homepage = 'https://sidxpma.github.io/Internet-Aura-manager/'
        license = 'MIT'
        architecture = @{ '64bit' = @{ url = "$releaseUrl/Internet-Aura-Manager-win64.zip"; hash = (Get-FileHash -LiteralPath $zipPath).Hash.ToLowerInvariant() } }
        bin = @(, @('Internet Aura Manager.exe','aura','--portable'))
        shortcuts = @(, @('Internet Aura Manager.exe','Internet Aura Manager','--portable'))
        persist = 'AuraData'
    }
    $scoopPath = Join-Path $output 'Aura-scoop.json'
    $scoop | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $scoopPath -Encoding ascii
    $wingetPath = Join-Path $output 'Aura-winget.yaml'
    @"
PackageIdentifier: Sidhant.InternetAuraManager
PackageVersion: $version
PackageLocale: en-US
Publisher: Sidhant
PackageName: Internet Aura Manager
License: MIT
ShortDescription: Download manager with browser integration and resumable transfers.
Installers:
  - Architecture: x64
    InstallerType: exe
    Scope: user
    InstallerUrl: $releaseUrl/Internet-Aura-Manager-Setup.exe
    InstallerSha256: $((Get-FileHash -LiteralPath $installer).Hash)
    InstallerSwitches:
      Silent: --no-launch
      SilentWithProgress: --no-launch
ManifestType: singleton
ManifestVersion: 1.6.0
"@ | Set-Content -LiteralPath $wingetPath -Encoding ascii
    $releaseFiles = @($installer, $zipPath, "$output\Internet-Aura-Manager-source.zip", "$output\Aura-Chromium.zip", "$output\Aura-Firefox.zip", $scoopPath, $wingetPath)
    Get-FileHash -LiteralPath $releaseFiles -Algorithm SHA256 | ForEach-Object {
        $_.Hash.ToLowerInvariant() + '  ' + [IO.Path]::GetFileName($_.Path)
    } | Set-Content -LiteralPath "$output\SHA256SUMS.txt" -Encoding ascii
    Get-FileHash -LiteralPath $app, "$output\Internet-Aura-Manager-win64.zip" | Format-List -Property Path, Hash
} finally {
    Pop-Location
}
