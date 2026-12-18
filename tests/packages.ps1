param([string]$OutputDirectory = 'dist')
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression.FileSystem
Push-Location (Split-Path -Parent $PSScriptRoot)
try {
    $manifest = Get-Content extension/manifest.json -Encoding utf8 -Raw | ConvertFrom-Json
    $metadata = cargo metadata --locked --no-deps --format-version 1 | ConvertFrom-Json
    if ($LASTEXITCODE -or $metadata.packages[0].version -ne $manifest.version) { throw 'Package versions differ.' }
    $expected = @('Internet-Aura-Manager-Setup.exe','Internet-Aura-Manager-win64.zip','Internet-Aura-Manager-source.zip','Aura-Chromium.zip','Aura-Firefox.zip')
    $sums = Get-Content -LiteralPath (Join-Path $OutputDirectory 'SHA256SUMS.txt')
    if ($sums.Count -ne $expected.Count) { throw 'Wrong number of checksums.' }
    foreach ($name in $expected) {
        $digest = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $OutputDirectory $name)).Hash.ToLowerInvariant()
        if ($sums -cnotcontains "$digest  $name") { throw "Checksum mismatch for $name" }
    }
    $app = (Get-FileHash -LiteralPath (Join-Path $OutputDirectory 'Internet Aura Manager.exe')).Hash
    if ($app -ne (Get-FileHash -LiteralPath (Join-Path $OutputDirectory 'Internet-Aura-Manager-Setup.exe')).Hash) { throw 'Installer binary differs from application.' }
    $archives = @{
        'Internet-Aura-Manager-win64' = @('Internet Aura Manager.exe','README.md','Install-VideoTools.ps1','Aura-Chromium.zip','Aura-Firefox.zip')
        'Internet-Aura-Manager-source' = @('Cargo.toml','Cargo.lock','src/main.rs','src/setup.rs','src/native.rs','src/updates.rs','src/widget.rs','ui/widget.html','tests/packages.ps1','build.ps1','.github/workflows/windows.yml','.github/workflows/release.yml')
        'Aura-Chromium' = @('manifest.json','background.js','common.js','scan.js','popup.html','popup.js','popup.css','icon.png','video.js')
        'Aura-Firefox' = @('manifest.json','background.js','common.js','scan.js','popup.html','popup.js','popup.css','icon.png','video.js')
    }
    $store = [IO.Compression.ZipFile]::OpenRead((Resolve-Path -LiteralPath (Join-Path $OutputDirectory 'Store/Aura-Chromium-Store.zip')).Path)
    try {
        $reader = [IO.StreamReader]::new($store.GetEntry('manifest.json').Open())
        try { $upload = $reader.ReadToEnd() | ConvertFrom-Json } finally { $reader.Dispose() }
        if ($upload.key -or $upload.version -ne $manifest.version) { throw 'Unexpected store manifest.' }
        foreach ($name in $archives['Aura-Chromium']) {
            if (!$store.GetEntry($name)) { throw "Missing $name in store upload." }
        }
        $reader = [IO.StreamReader]::new($store.GetEntry('common.js').Open())
        try {
            if (!$reader.ReadToEnd().Contains('const storeBuild = true;')) { throw 'Missing store restrictions.' }
        } finally { $reader.Dispose() }
        Write-Host 'Verified Chromium store upload'
    } finally { $store.Dispose() }
    foreach ($entry in $archives.GetEnumerator()) {
        $file = (Resolve-Path -LiteralPath (Join-Path $OutputDirectory ($entry.Key + '.zip'))).Path
        $zip = [IO.Compression.ZipFile]::OpenRead($file)
        try {
            $files = @($zip.Entries | ForEach-Object { $_.FullName.Replace('\','/') })
            foreach ($required in $entry.Value) {
                if ($files -cnotcontains $required) { throw "Missing $required from $file" }
            }
            if ($files -match '(^|/)(\.git|\.lab|target|node_modules|\.env|queue\.json)(/|$)') { throw "Unexpected local files in $file" }
            if ($entry.Key -eq 'Internet-Aura-Manager-source' -and ($files -match '\.exe$')) { throw 'Executable in source archive.' }
            Write-Host "Verified $($entry.Key) with $($files.Count) entries"
        } finally { $zip.Dispose() }
    }
} finally { Pop-Location }
