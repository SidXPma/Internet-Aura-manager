# Security and advanced use

## Security settings

Open **Settings → Security** to configure these options. The source watchlist warns on the listed hostnames and their subdomains. Download details also flag unencrypted HTTP and FTP links. These warnings use local rules. For a trusted SHA-256 published independently of the download, enter it under **Transfer settings** when adding the file. Aura also verifies SHA-256 from HTTP `Repr-Digest` and, on a complete response, `Content-Digest`.

Microsoft Defender scanning runs before file publication. If the scan fails or Defender removes the file, the queue reports a failure. Open Windows Security to review the result. Background cleanup removes stale browser bridge reply files on startup. Removing an unfinished download deletes its partial file.

Privacy mode removes completed queue entries while leaving downloaded files in their folders. Unfinished entries, including failed transfers you can retry, stay in the queue. **Back up settings** saves preferences using Windows DPAPI. **Restore settings** requires the same Windows account and computer. The backup contains preferences and website rules.

## FTPS, SFTP and WebDAV

- Paste an `ftps://server.example/file.zip` URL for implicit TLS with anonymous FTP authentication. Aura uses Windows curl and checks the server certificate. For a private server CA, place its trusted PEM certificate in Aura’s data folder as `ftps-ca.pem`.
- For SFTP, install the Windows OpenSSH Client optional feature. Place independently verified SSH host keys in the data folder’s `known_hosts` file and use an SSH agent, a default OpenSSH identity or a key named `ssh_identity` in that folder. Paste an `sftp://account@server.example/path/file.zip` URL. Aura checks the server key and uses non-interactive authentication. FTPS and SFTP transfer one file per queue entry and restart when resumed.
- Paste a public WebDAV file’s HTTPS URL to download it. Use `--cli webdav-list` with a public HTTPS directory ending in `/` to list direct files. Aura lists files from the same directory with no redirects; authenticated WebDAV mounts and recursive listing are pending.

The default Windows data folder is `%LOCALAPPDATA%\Internet Aura Manager`. With `--portable`, Aura creates `AuraData` beside the executable. Portable mode keeps browser registration with the installed copy.

## Command line and link sharing

```powershell
& ".\Internet Aura Manager.exe" --cli add "https://example.com/file.zip" | Out-String
& ".\Internet Aura Manager.exe" --cli list | Out-String
& ".\Internet Aura Manager.exe" --cli export | Set-Content -Encoding utf8 .\queue-links.json
& ".\Internet Aura Manager.exe" --cli import .\queue-links.json | Out-String
& ".\Internet Aura Manager.exe" --cli webdav-list "https://example.com/dav/" | Out-String
```

Append `--portable` to use the portable queue. Export transfers up to 500 queued or paused links for manual import on another computer. Each URL will be treated as a new request on import. Review shared URLs for private tokens. In download details, **Share QR** encodes an HTTPS URL for another device to scan.

## Local queue API

Enable **Settings → Security → Enable local queue API**. While Aura is open, `api.json` in the data folder contains the current IPv4 loopback endpoint and bearer token. The port and token change when Aura restarts. Keep the credential file private.

```powershell
$auraAccess = Get-Content "$env:LOCALAPPDATA\Internet Aura Manager\api.json" -Raw | ConvertFrom-Json
$auraHeaders = @{ Authorization = "Bearer $($auraAccess.token)" }
Invoke-RestMethod "$($auraAccess.endpoint)/jobs" -Headers $auraHeaders
$auraRequest = @{action="add"; urls=@("https://example.com/file.zip")} | ConvertTo-Json
Invoke-RestMethod "$($auraAccess.endpoint)/queue" -Method Post -Headers $auraHeaders -ContentType "application/json" -Body $auraRequest
```

Send `{"action":"pause","id":"<job-id>"}` or `{"action":"resume","id":"<job-id>"}` to the same queue endpoint. Requests require the token and the listener’s exact host and port. The API listens only on `127.0.0.1`.

## Overnight downloads and shutdown

Choose **Nighttime** in **Transfer settings → Start when** or in a website rule. Jobs can start between 11 PM and 6 AM in Windows local time. A transfer started during that window can finish after 6 AM.

Use **More actions → Shut down after downloads** to arm shutdown for the current session. After the queue completes, Aura counts down for 60 seconds. Use the status banner to cancel. Any unfinished or failed job keeps the computer running.
