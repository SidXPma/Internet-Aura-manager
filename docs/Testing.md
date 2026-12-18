# Internet Aura Manager verification

## Batch 5 browser checks

The [browser harness](../tests/browser-batch.cjs) loads the packaged extension in separate Chrome and Edge profiles. It forwards test requests to the actual Aura executable over native messaging frames, without changing Windows registry entries for the user's browsers. It verifies image selection, folder routing, per-site preferences, connection checks and the floating panel. The extension tests also verify unpacked and store behavior.

The packaged add-on loaded in a temporary Firefox profile. Mozilla's `web-ext lint` reported zero errors and one warning about the minimum Android version for the privacy declaration. This package targets Windows desktop Firefox. Store review and signing are separate from these checks.

## Batch 2 performance checks

The [Windows performance test](../tests/performance.cjs) runs against local HTTP servers with independent validators. It makes a source drop a connection mid-range, checks that both sources are used and compares the saved bytes. It checks selection by response time and confirms a checksum mismatch keeps an inconsistent mirror's output from being published.

The test also verifies disk preflight, queue priority, per-download bandwidth, connection reuse, live reallocation after pausing one of two transfers, and the download's settings dialog. Windows Wi-Fi, metered and power policy decisions have fixture coverage without changing the machine's network or power settings.

## Internet Aura Manager 0.4.0 verification

Windows x64 · Sidhant · December 2026

| Check | Observed result |
| --- | --- |
| Automated checks | 18 Rust tests and 7 extension tests passed. Formatting and Clippy passed with warnings treated as errors. |
| Installer | In a separate data directory, installed, reinstalled, refreshed both browser folders and uninstalled. Checked native host paths, version response, executable bytes and preservation of existing data. The isolated run skips changes to Windows registration and Start menu shortcuts. |
| Updates | Checked the live GitHub endpoint for an installed copy. Unit tests covered newer versions, wrong URLs, checksum mismatch and tampering with staged bytes. |
| Chrome 158 | Loaded an unpacked test copy with Developer mode on, simulated a newer host version, observed the reload to 0.4.0 and checked that the popup connected to the registered host. Chrome disabled the unpacked copy when Developer mode was off. |
| Windows desktop | Registered the tray, hid and restored the manager, confirmed continued transfers, and used the floating widget to pause, resume and add a link. Windows accepted a test notification. Visibility depends on Windows settings. |
| Links and speed | Tested URL drops on both windows, per-file and aggregate graphs, and the review banner with synthetic input. Rust tests covered clipboard link filtering. No live clipboard contents were used. |
| Recovery | The test server returned four 503 responses. Aura moved the transfer back into the queue, retried it automatically and saved the expected file. Paused jobs and older preferences survived restart tests. |
| Acceleration | A 36 MiB range test reached eight parallel streams and matched every byte. All 19 [benchmark downloads](Speed.md) passed SHA-256 comparison. The HTTP suite also checked throttling, server changes, invalid ranges, duplicate names, bandwidth limits and verification failures. |
| Additional protocols | FTP restart and resume, HLS resume and playback, unsupported playlists, ZIP extraction, offline page and site tests passed. |

See the [README](../README.md#build-from-the-source-folder) for commands. Set `AURA_TEST_UPDATES=1` to include the live GitHub version check in the Windows test, and `AURA_TEST_NOTIFICATION=1` to ask Windows to display a test notification. Both checks are optional. The default test uses local transfer fixtures.

## Earlier 0.3.0 verification

Windows x64 · Sidhant · December 2026

| Check | Observed result |
| --- | --- |
| Rust and browser tests | 12 Rust tests and 6 Node tests passed, including range handling, saved state, title safety, quality filtering and browser handoff. |
| Windows desktop | Local files, HTTP fallback, interrupted transfers, bandwidth limiting, retries, hash comparison and duplicate names passed. |
| Chrome 158 | Loaded the exported extension in an isolated profile. The native host returned Connected. The video button toggle, paused player poster, browser popup, direct MP4 and media picker worked. |
| YouTube | The on-page menu listed 144p through 1080p for Blender's Big Buck Bunny. A 360p selection returned a 596.54 second H.264 and AAC file. A separate Best test saved 1920 × 1080 with audio. |
| High resolution | A second public video returned eight resolutions up to 3840 × 2160 at 60 fps. This was a format lookup. No 4K transfer was measured. |
| Other video pages | A local HTML player downloaded as MP4. Pause and restart were checked. A Vimeo page required sign-in and was unavailable. |
| FTP, HLS and reading | Anonymous FTP restart and resume, HLS resume and playback, ZIP extraction, offline page and site tests passed. |
| Optional tools | The PowerShell installer downloaded and verified yt-dlp, FFmpeg and FFprobe in a separate test directory. |

Live results depend on the provider and network. The test account uses no browser login data. Automated browser testing uses a temporary profile. This release was not verified on every site, browser or codec. The executable is unsigned.

See the [README](../README.md) for setup and test commands.
