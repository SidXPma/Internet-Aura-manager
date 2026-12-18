# Internet Aura Manager by Sidhant. Runs the application's video tool updater.
[CmdletBinding()]
param([switch]$Portable)
$ErrorActionPreference = 'Stop'
$choices = @(
    (Join-Path $PSScriptRoot 'Internet Aura Manager.exe'),
    (Join-Path $PSScriptRoot 'target\release\aura.exe'),
    (Join-Path $env:LOCALAPPDATA 'Programs\Internet Aura Manager\Internet Aura Manager.exe')
)
$app = $choices | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
if (!$app) { throw 'Install Internet Aura Manager or run build.ps1 first.' }
$arguments = @('--refresh-video-tools')
if ($Portable) { $arguments += '--portable' }
& $app @arguments | Out-Host
if ($LASTEXITCODE -ne 0) { throw 'Video tools could not be updated.' }
