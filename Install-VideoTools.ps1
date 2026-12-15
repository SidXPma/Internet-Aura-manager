# Internet Aura Manager by Sidhant. Optional Windows x64 video tools.
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$tools = Join-Path $env:LOCALAPPDATA 'Internet Aura Manager\Tools'
$work = Join-Path ([System.IO.Path]::GetTempPath()) ('aura-tools-' + [guid]::NewGuid().ToString('N'))
New-Item -Path $work -ItemType Directory | Out-Null

function Get-AuraVerifiedFile([string]$Url, [string]$Sha256, [string]$Path) {
    if ($Sha256 -notmatch '^[0-9a-f]{64}$' -or !$Url.StartsWith('https://')) { throw 'Invalid release metadata.' }
    & curl.exe --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --retry 2 --max-time 600 --output $Path $Url
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash -ne $Sha256) {
        throw "Download or checksum verification failed for $Url"
    }
}

try {
    Write-Host 'Downloading and checking the Windows x64 video tools...'
    $release = Invoke-RestMethod -Uri 'https://api.github.com/repos/yt-dlp/yt-dlp/releases/latest'
    $asset = $release.assets | Where-Object name -eq 'yt-dlp.exe'
    if ($asset.browser_download_url -notlike 'https://github.com/yt-dlp/yt-dlp/releases/download/*') { throw 'Missing yt-dlp release.' }
    Get-AuraVerifiedFile $asset.browser_download_url ($asset.digest -replace '^sha256:','') "$work\yt-dlp.exe"
    $source = 'https://www.gyan.dev/ffmpeg/builds/ffmpeg-release-essentials.zip'
    $hash = (& curl.exe --fail --silent --show-error --location --proto '=https' --proto-redir '=https' --max-time 30 "$source.sha256" | Select-Object -First 1).Split(' ')[0]
    Get-AuraVerifiedFile $source $hash "$work\ffmpeg.zip"
    Add-Type -AssemblyName System.IO.Compression.FileSystem
    $archive = [IO.Compression.ZipFile]::OpenRead("$work\ffmpeg.zip")
    try {
        foreach ($name in 'ffmpeg.exe','ffprobe.exe') {
            $entry = @($archive.Entries | Where-Object FullName -like "*/bin/$name")
            if ($entry.Count -ne 1) { throw "Missing $name" }
            [IO.Compression.ZipFileExtensions]::ExtractToFile($entry[0], "$work\$name")
        }
    } finally { $archive.Dispose() }
    New-Item -ItemType Directory -Path $tools -Force | Out-Null
    foreach ($name in 'yt-dlp.exe','ffmpeg.exe','ffprobe.exe') {
        Copy-Item -LiteralPath "$work\$name" -Destination $tools -Force
        Get-FileHash -LiteralPath "$tools\$name" -Algorithm SHA256 | Format-List Path,Hash
    }
    if (!(Test-Path -LiteralPath "$env:ProgramFiles\nodejs\node.exe")) {
        Write-Warning 'For YouTube support install Node.js LTS from https://nodejs.org/ in the default Windows location.'
    }
    Write-Host 'Video tools installed. You can retry the download in Internet Aura Manager.'
} finally {
    # Clean up only the four temporary files created by this run.
    foreach ($name in 'yt-dlp.exe','ffmpeg.exe','ffprobe.exe','ffmpeg.zip') {
        $temporary = Join-Path $work $name
        if (Test-Path -LiteralPath $temporary -PathType Leaf) { Remove-Item -LiteralPath $temporary }
    }
    [IO.Directory]::Delete($work, $false)
}
