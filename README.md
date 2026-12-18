<div align="center">
  <img src="extension/icon.png" width="88" height="88" alt="Internet Aura Manager logo">
  <h1>Internet Aura Manager</h1>
  <p><strong>A Windows download manager built in Rust.</strong><br>Resume large files, save public videos and queue downloads from your browser.</p>
  <p>
    <a href="https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Internet-Aura-Manager-Setup.exe"><strong>Install on Windows x64</strong></a>
    &nbsp; · &nbsp; <a href="https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Internet-Aura-Manager-win64.zip">Portable ZIP</a>
    &nbsp; · &nbsp; <a href="#connect-a-browser">Connect your browser</a>
    &nbsp; · &nbsp; <a href="https://github.com/SidXPma/Internet-Aura-manager/releases">All releases</a>
    &nbsp; · &nbsp; <a href="https://sidxpma.github.io/Internet-Aura-manager/">Product site</a>
  </p>
  <p>
    <a href="https://github.com/SidXPma/Internet-Aura-manager/actions/workflows/windows.yml"><img src="https://github.com/SidXPma/Internet-Aura-manager/actions/workflows/windows.yml/badge.svg?branch=main" alt="Windows build"></a>
    <a href="https://github.com/SidXPma/Internet-Aura-manager/releases"><img src="https://img.shields.io/github/v/release/SidXPma/Internet-Aura-manager?color=6355dd&label=Windows" alt="Latest Windows release"></a>
    <a href="https://github.com/SidXPma/Internet-Aura-manager/releases"><img src="https://img.shields.io/github/downloads/SidXPma/Internet-Aura-manager/total?label=GitHub%20downloads" alt="GitHub release downloads"></a>
  </p>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/dark.png">
    <img src="docs/light.png" alt="Light theme with two active downloads, file filters and transfer speeds">
  </picture>
  <p><sub>By Sidhant · Sample queue · <a href="docs/dark.png">Dark theme</a> · <a href="docs/light.png">Light theme</a></sub></p>
</div>


| What you need | What Aura does |
| --- | --- |
| Resume a large file | Uses up to 16 connections and resumes when the server supports it. Verify the result with a SHA-256 checksum. |
| Keep working | Close to the system tray and watch the live graph or floating widget. Get a Windows notification on completion or failure. |
| Recover from an outage | Retry temporary errors and resume eligible transfers after restart. Manually paused jobs stay paused. |
| Save a public video | Shows the available resolutions and frame rates over the player. Combines separate video and audio tracks into an MP4. |
| Queue a batch | Paste multiple links, set a bandwidth limit or schedule a start time. |
| Read offline | Save a page or up to 20 linked pages and their images as a ZIP. |

**How much do extra connections help?** In a [controlled test](docs/Speed.md), a 16 MiB file took 4.05 seconds with one connection and 0.33 seconds with sixteen when each connection had its own speed limit. With one shared limit, both took about two seconds. [See all 19 transfers](docs/speed-results.json).

## Start here

See the [roadmap](TODO.md) for completed work and upcoming features.

Download [Windows Setup](https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Internet-Aura-Manager-Setup.exe) and [SHA256SUMS.txt](https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/SHA256SUMS.txt) from the same [release](https://github.com/SidXPma/Internet-Aura-manager/releases). The installer and portable app are unsigned. Both need Windows x64 and Microsoft Edge WebView2. If you use v0.3.0, exit the old version and run Setup once. Installed v0.4.0 copies can check for an update under **Settings → Updates** and apply it on exit. Your saved queue and settings carry over. Older partial HTTP downloads may restart once because source identity validation changed.

<details>
<summary>Verify the download in PowerShell</summary>

Run this from the folder containing both files.

```powershell
$file = 'Internet-Aura-Manager-Setup.exe'
$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $file).Hash
if ((Get-Content SHA256SUMS.txt) -notcontains "$hash  $file") { throw 'Checksum mismatch' }
```

</details>

1. Run **Internet-Aura-Manager-Setup.exe**. It installs for your account, adds a Start menu shortcut, registers the browser bridge and opens the [browser setup guide](#connect-a-browser). For a portable copy, extract the [Windows ZIP](https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Internet-Aura-Manager-win64.zip) and open **Internet Aura Manager.exe**.
2. Use **Add download**, press **Ctrl+V** anywhere outside a text field, or drop a link on the window. Paste several links on separate lines to create a batch. Duplicate URLs in a single paste are combined.
3. Choose a folder. Expand **Schedule & verification** for a local start time or an optional SHA-256 checksum. Keep the manager running in the window or tray for timed downloads. Overdue jobs run the next time it opens.
4. Select a row for progress, live segment activity, retry details and source. A folder button reveals the saved file in Explorer. Removing a paused job discards its partial file. Clearing completed history keeps the files.
5. Open **Settings** for simultaneous files, connections per file, bandwidth and theme. The sun or moon button switches themes instantly. Press **Ctrl+F** to search or **Ctrl+N** to add links.

## Stay in control

<p align="center">
  <img src="docs/monitor.png" width="410" alt="Transfer speed chart with current, average and peak speeds">
  &nbsp;&nbsp;
  <img src="docs/widget.png" width="302" alt="Floating widget with pause, restore and Add link controls">
  <br><sub>Example data in the speed monitor and floating widget</sub>
</p>

- Click the speed in the footer for a 60-second graph. Select an active download to see its own history. Samples stay in memory.
- Click the small window icon by the theme button to open the floating widget. Drag its title to move it. Drop a link on **Add link** or **Add download** and review the destination.
- Closing the manager keeps transfers running when the tray is available. Right-click the tray icon to pause, resume, add a link or exit. **More actions → Exit** also quits. Change this behavior and Windows notifications under **Settings → Desktop**.
- **Detect copied links** is off by default. When enabled, the app checks new plain text locally for a single HTTP, HTTPS or anonymous FTP URL. It offers the hostname for 25 seconds. Only confirming a download adds it to your queue.

## Updates

Installed copies check this repository's latest stable release daily while running. **Settings → Updates** lets you disable automatic checks or check immediately. Aura compares GitHub's asset digests and the release checksums, then applies the verified update on **Exit**. This depends on the integrity of the GitHub release. The app has no independent code-signing certificate. Portable copies require a manual replacement.

The app refreshes its browser folders during updates. From v0.4.0 the extension checks the local bridge on browser startup and every six hours, then requests a reload for a newer version. Load the app-managed folder for this to work. [Keep Developer mode enabled in Chrome](https://github.com/chromium/chromium/blob/main/extensions/browser/disable_reason.h#L57-L59) while using an unpacked extension. After upgrading from v0.3.0, reload the extension manually once. Approve any new permissions in the browser and refresh open video tabs. Separate ZIP copies require manual replacement. Firefox temporary installs still need reloading after a browser restart.

To uninstall, use **Exit**, open Windows **Installed apps**, select Internet Aura Manager and choose **Uninstall**. Your downloads, preferences, saved queue and optional video tools remain on disk. Remove the extension separately in each browser.

## Video downloads

1. For public video pages, install [Node.js LTS](https://nodejs.org/) in the default Windows location. Run `./Install-VideoTools.ps1` in PowerShell from the extracted [portable ZIP](https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Internet-Aura-Manager-win64.zip) or [source folder](Install-VideoTools.ps1). It downloads [yt-dlp](https://github.com/yt-dlp/yt-dlp/releases) and [FFmpeg with FFprobe](https://www.gyan.dev/ffmpeg/builds/), checks each download against its publisher's SHA-256 and installs the tools under `%LOCALAPPDATA%\Internet Aura Manager\Tools`. Run the script again to update them. These tools are distributed separately under their own licenses.
2. Paste a public video page and choose **Video or audio page**. Use **Check quality** to see resolutions, frame rates, HDR and approximate transfer sizes where the source reports enough information. **Best available** has no fixed resolution cap. In Auto mode, Aura recognizes YouTube videos and direct DASH manifests. Use **Original file** to save a DASH manifest itself.
3. Open **Video and audio options** to choose MP4, MKV, WebM, MP3, FLAC, WAV or AAC (.m4a). Enter language codes for audio and subtitles. MP4 and MKV can keep multiple audio tracks and embed subtitles. Separate captions, metadata and thumbnails are included in a ZIP with the media when requested.
4. Enter the start and end in seconds for a clip. Clip support and cut accuracy depend on the source and its keyframes. For a public HLS broadcast, set a **Live recording length** from 5 to 14,400 seconds. Aura records up to that duration from the live stream. Clip, audio-language and caption options depend on the recording mode.
5. Paste a public YouTube playlist or channel and click **Load YouTube playlist or channel**. Review up to 100 entries, clear any selections you do not want, and click **Use selected links** to queue the videos individually.
6. Select a completed media file and click **Preview**. Playback depends on the installed WebView2 codecs. For ZIPs, extract the media first.
7. With the browser extension loaded, refresh the video page. Use **Download this video** or the quality check in the toolbar. For advanced media options, use the desktop Add dialog.

<p align="center">
  <img src="docs/quality-menu.png" width="248" alt="YouTube resolution picker from 144p to 1080p">
  &nbsp;&nbsp;
  <img src="docs/extension.png" width="320" alt="Connected browser popup with download controls">
</p>

Use the feature for media you have permission to download. Availability depends on the site, region and video. Private, sign-in-only and DRM-protected content are unsupported. Live recording currently requires an accessible HLS stream with video and audio in one rendition. An old YouTube download saved as a web page can be retried with **Download again**.

## Connect a browser

Setup registers the native host for your Windows account. **You choose which browsers to connect.** For a portable copy, click **Browser extension → Enable browser bridge**. The app exports both extension folders under `%LOCALAPPDATA%\Internet Aura Manager\Browser`. Open **Browser extension** to find them. If you move the portable executable, enable the bridge again from the new copy.

| Browser | Installation |
| --- | --- |
| Google Chrome | Open `chrome://extensions`, enable **Developer mode** and leave it on, choose **Load unpacked**, and select the **Chromium** folder containing manifest.json. |
| Microsoft Edge | Open `edge://extensions`, enable **Developer mode** and load the same **Chromium** folder. |
| Brave and other compatible Chromium browsers | Open the browser’s extension manager and load the **Chromium** folder. The browser must support unpacked Manifest V3 extensions and a compatible Windows native messaging host. |
| Firefox 140+ | Open `about:debugging#/runtime/this-firefox`, select **Load Temporary Add-on**, then choose **Firefox/manifest.json**. Repeat after restarting Firefox. Permanent installation on a regular Firefox release requires [Mozilla signing](https://extensionworkshop.com/documentation/publish/signing-and-distribution-overview/). The included Firefox ZIP is unsigned. |

Pin the extension and look for **Connected**. Right-click a link, image or media element to send it. **Page links** lists up to 500 URLs from the current tab. **Find media** checks visible media sources, page metadata and media URLs in the current page's resource timing entries. If a player loads its playlist on demand, start playback first. Pick the links you want and click **Send to manager**. The media and links scans run on request. To display **Download this video**, the extension also watches for visible players in HTTP and HTTPS pages and frames. The toolbar toggle hides that button. The quality lookup contacts the video site only after a click. Reload existing tabs after installing or refreshing the extension. Browser settings pages and inaccessible frames are outside its reach.

**Automatic handoff** is optional and off by default. The browser pauses an eligible download until the Windows app saves the queue entry. The extension requests a browser resume if handoff fails. Once accepted, a later transfer error appears in the app. Use the browser directly for downloads that depend on sign-in, form submissions, expiring session state, or protected streaming players. The extension does not transfer cookies or credentials. It skips private-window downloads for automatic handoff.

To disconnect, use **Disable bridge** and remove the add-on from each browser. Disable the bridge before deleting the executable.

### Browser workflows

- **Find media** and **On-page panel** list direct media links exposed by the current page. The floating panel stays open while you work in the tab. Play the media first if the page loads links on demand. Site access and browser restrictions determine which tabs can be scanned.
- **Page images** selects up to 500 discoverable HTTP or HTTPS images from the current page. Use the filter and checkboxes to review the batch. Only **Send to manager** submits it.
- **Settings for this site** overrides the video button and automatic handoff for the current hostname. **Destination** offers Windows folders and folders configured in Aura website rules. **Aura default** uses the queue's destination and applicable website rule.
- **Connection help** checks Windows, the desktop bridge and site access. Browser listings require separate store publication. See the [browser store guide](docs/BrowserStores.md) and [privacy notice](docs/BrowserPrivacy.md).

## Additional download types

In **Add download**, choose a format in **Save as**.

- **Auto** downloads files directly. HTTP and HTTPS paths ending in `.m3u8` are treated as HLS recordings. Choose **Original file** to keep the playlist itself, or **HLS recording** when the playlist URL lacks the extension.
- **HLS recording** saves finished, unencrypted, same-origin playlists. A master playlist selects the highest-bandwidth combined rendition. Up to four parts download together and are written in order. Unchanged playlists resume at the last complete part. MPEG-TS stays in a .ts file, fragmented MP4 becomes .mp4, and supported packed audio stays .aac or .mp3. Use automatic naming to match the output. Each segment is limited to 32 MiB. Live streams, encryption, separate audio/video tracks, discontinuities, cross-origin segments and conversions that require remuxing are unsupported.
- **Offline page** and **Offline site** produce a ZIP. Extract it and open **index.html**. A site copy follows up to two levels of same-origin links, up to 20 pages. It rewrites saved links and includes up to 150 PNG, JPEG, WebP and GIF images, subject to a 100 MiB input budget. The reading layout omits scripts, interactive controls and original styling. Some links still point online. Pages requiring JavaScript, authentication or a redirect to another origin may be incomplete. Use the final public page address. Offline jobs restart on resume. The browser popup also offers **Offline ZIP**.
- For public **FTP**, paste an `ftp://` file link into the desktop app. It uses anonymous passive FTP and resumes when the server supports size, modification time and restart offsets. For TLS, verified SSH file downloads or public WebDAV directory listings, see the [advanced guide](docs/Advanced.md#ftps-sftp-and-webdav).

## Transfer performance

- Open **Transfer settings** when adding a download to set its queue priority and speed limit in KiB/s. You can change both from an existing row. A high-priority job gets the next available slot ahead of lower-priority waiting jobs. Active transfers are left running. The native engine applies per-file and shared limits together. External video tools receive the lower limit when they start.
- Add alternate HTTP or HTTPS URLs for the same file and enter its published SHA-256. Aura probes them, prefers the fastest compatible response for a single connection and distributes ranges across compatible sources when several connections are available. Each source has its own range validator. Aura discards an unavailable source during the attempt and checks the entire file before publishing it. If the checksum fails, review the URLs and checksum before retrying.
- **Settings → Performance** shows Windows network and power hints. On Wi-Fi, Aura can share up to 12 range connections across jobs instead of 16. The metered and battery-saver options use fewer connections and start one job at a time while active. These options limit parallel activity. A bandwidth limit is separate. Wi-Fi is detected from the Windows IPv4 route and can be obscured by a VPN or proxy. Metered detection uses the Windows connectivity cost API, available on Windows 10 version 2004 and later. [Microsoft documentation](https://learn.microsoft.com/en-us/windows/win32/api/netioapi/nf-netioapi-getnetworkconnectivityhint)
- Low-memory mode limits simultaneous files, uses smaller checksum buffers and reads one HLS segment at a time for new jobs. The application reuses idle HTTP connections and keeps a bounded cache of clients for same-origin media and offline pages.
- Aura preflights available disk space for known HTTP file sizes. Ranged downloads reserve their output before workers start where the destination supports allocation. Unknown-length files grow as data arrives.

## Transfer behavior and storage

- The default queue runs three files at once with up to eight connections each. The maximum is eight files and sixteen connections per file. Extra connections only help if the server and network allow them.
- The app probes for byte ranges. With a valid size and a strong ETag or Last-Modified value it reuses saved offsets and splits the largest remaining range as workers become free. Unsupported or inconsistent range responses fall back to one stream. Files without a usable validator restart from the beginning on resume.
- Adaptive acceleration starts eligible large range downloads with up to four connections and tries higher counts up to your maximum. It scales back if extra streams add little speed or your bandwidth cap drops. Turn it off under **Settings → Downloads** to use a fixed maximum on the next transfer.
- On exit, active downloads return to the queue for the next launch when recovery is enabled. Manually paused downloads stay paused. After three immediate retries, selected temporary errors get delayed retries starting at 15 seconds, leaving a slot for other files. Pausing stops recovery. HTTP 429 and 503 reduce concurrency and respect Retry-After. Waits above an hour require rescheduling.
- A temporary `.aura-<id>.part` file lives in the chosen folder. A completed download is published after length and optional checksum checks. Existing files are preserved by adding a numbered suffix. Files from the download queue are never launched automatically.
- Settings and queue history are saved locally in `%LOCALAPPDATA%\Internet Aura Manager\queue.json`. Entries include full URLs, which may contain private query parameters. Clear completed history or remove individual jobs to remove them from the queue.
- The browser packages target compatible Windows desktop browsers. There is no Safari or mobile package. Protected streaming and sign-in-dependent downloads should be handled in the browser.

## Security and advanced tools

Use **Settings → Security** for optional Defender scans, completed-history cleanup, a source watchlist, encrypted backups and the local queue API. The [advanced guide](docs/Advanced.md) covers the CLI, QR sharing, nighttime scheduling, portable mode and shutdown after downloads.

To install in portable mode with Scoop, use the [release manifest](https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Aura-scoop.json). The [WinGet manifest](https://github.com/SidXPma/Internet-Aura-manager/releases/latest/download/Aura-winget.yaml) is available for local manifest installation.

## Build from the source folder

Use Windows x64, a current Rust MSVC toolchain (tested with 1.89), Visual Studio C++ build tools, Windows SDK and WebView2. Run `./build.ps1` in PowerShell to create the installer, portable app, exported extension folders, browser ZIPs and Windows ZIP in `dist`. Building does not register anything with your browser.

```powershell
./build.ps1
./tests/packages.ps1
cargo test --release --locked
cargo clippy --release --locked --all-targets -- -D warnings
node --test tests/extension.cjs
npm.cmd install --prefix .lab --ignore-scripts --no-audit --no-fund playwright-core@1.66.0
$env:NODE_PATH = (Resolve-Path .lab/node_modules).Path
$env:AURA_EXE = (Resolve-Path 'dist/Internet Aura Manager.exe').Path
node tests/setup.cjs
node tests/browser-batch.cjs
node tests/windows.cjs
node tests/desktop.cjs
node tests/media.cjs
node tests/performance.cjs
node tests/speed.cjs
```

The media test uses the installed video tools to generate fixtures and verify the downloaded files. Set `AURA_TEST_YOUTUBE_COLLECTION` to a public YouTube playlist or channel URL to include the live collection test. The desktop tests use local fixtures, separate app data directories under `.lab`, and a temporary WebView2 debugging port. They create test files and screenshots in that directory. The extension unit tests use mock browser events. To run the media, FTP and offline tests, use `node tests/protocols.cjs` with Python 3, FFmpeg and FFprobe available on PATH. The FFMPEG and FFPROBE environment variables can also point to those test tools.

With the Chrome bridge registered to a copy installed under `%LOCALAPPDATA%\Programs\Internet Aura Manager`, run `node tests/chrome-video.cjs` for the optional live Chrome test. It uses a temporary profile and downloads a public test video. See [test results](docs/Testing.md) and [release notes](CHANGELOG.md).

## Roadmap

See the [feature checklist](TODO.md) for the planned batches.

## Queue rules and recovery

- Aura categorizes files by extension and cleans up URL and server filenames. The search field matches names, links, folders and descriptions. Use filters such as `host:example.com type:archives status:complete`.
- The queue skips matching downloads that are already listed or still on disk. Choose **Download again** or enable **Allow another copy** for an intentional duplicate.
- **Website rules** set default folders, priorities, speed limits, scheduling conditions and ZIP extraction. Rules match the hostname and its subdomains. The most specific rule wins.
- In **Transfer settings**, choose a start time and optionally wait for an unmetered connection or an idle Aura queue. The unmetered option waits until Windows reports an unrestricted connection. **Start next** overrides the wait for the selected transfer.
- For direct HTTP or HTTPS files, add a stable **Refresh URL** to try when the original link returns HTTP 401, 403 or 410. For a failed or paused transfer, **Repair download** checks the saved checkpoint. You can also enter a replacement direct link. Range data is reused only when the source identity and size still match.
- Opt-in ZIP extraction keeps the verified archive and saves entries in a new sibling directory. It rejects unsafe paths, encrypted content and special file entries. Limits are 4,096 entries and 4 GiB of expanded data.
- Time-to-completion estimates use recent transfer speed and appear for active downloads with a known size.

## Interface preferences

**Settings → Appearance** includes Solid, Glass, OLED black and Windows 11 Mica, plus custom accents, compact rows, dashboard cards, keyboard shortcuts and English or Spanish labels. Mica uses the Windows backdrop when available and otherwise falls back to Glass. Some diagnostic messages remain in English. [Microsoft backdrop documentation](https://learn.microsoft.com/en-us/windows/win32/api/dwmapi/ne-dwmapi-dwm_systembackdrop_type)

Use **Ctrl+K** to open the command palette. **Statistics** summarizes the saved queue and the last seven days. Select a range in a download's details to inspect its progress and offsets. The app follows Windows contrast and reduced-motion preferences.

## Feedback

[Report a bug](https://github.com/SidXPma/Internet-Aura-manager/issues/new?template=bug.yml) · [Request a feature](https://github.com/SidXPma/Internet-Aura-manager/issues/new?template=feature.yml) · [Contributing](CONTRIBUTING.md)

Include a public example and your Windows and browser versions. Keep personal paths, private links and queue files out of public issues.

## Credits

Designed and developed by **Sidhant**. The [logo notes](docs/Logo.md) cover the app artwork. The original interface uses [Lucide](https://lucide.dev/) icons. See [LICENSE-lucide.txt](ui/LICENSE-lucide.txt) for attribution. The source repository includes the reference investigation in docs/REA.md.
