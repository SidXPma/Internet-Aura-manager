# Release notes

Internet Aura Manager by Sidhant

## 0.7.1

- Windows Setup prepares video tools in the background, including Deno for public YouTube videos. Aura downloads the tools from their publishers and verifies their SHA-256 checksums.
- Missing tools install on the first video request, including in portable mode. Use Settings → Updates to refresh the tools or retry setup after going offline.

## 0.7.0

- Verify server-provided SHA-256 digests before publishing direct HTTP downloads. Enable Microsoft Defender scanning for new transfers in Settings.
- Add a source watchlist, encrypted Windows settings backups and a privacy mode that removes completed download history.
- Update ZIP handling to zip 9.10 after the dependency audit flagged the previous version.
- Add an opt-in authenticated local queue API, a CLI, QR link sharing, overnight scheduling and an optional shutdown countdown.
- Download individual FTPS and SFTP files with Windows curl and OpenSSH. Keep portable settings and queues beside the executable with `--portable`.
- Publish a product showcase, open the community Discussions and release the source under the MIT License.

## 0.6.0

- Select and download images in batches from the browser extension, including images loaded as you scroll.
- Open the floating media panel to review and send media links from the current page.
- Set per-site preferences for automatic handoff and on-page media controls.
- Choose your default download folder, a Windows folder, or a destination configured in website rules.
- Diagnose browser permissions, desktop bridge connectivity and on-page controls from the extension popup.

## 0.5.0

- Added video quality estimates, HDR and high-frame-rate options, audio extraction, format conversion, multiple audio and subtitle tracks, clips, previews, YouTube collection imports and recording for compatible public HLS streams.
- Added per-download bandwidth caps, queue priorities, shared connection allocation, pooled HTTP connections, checksum-verified mirrors and Windows network and power controls.
- Added duplicate handling, website rules, conditional scheduling, expired-link refresh, download repair and opt-in ZIP extraction.
- Added Glass, Mica and OLED styles, accent colors, compact rows, a dashboard, statistics, a segment inspector, the command palette and rebindable shortcuts. The main interface is available in English and Spanish.
- Existing queue entries and settings carry over. Partial HTTP files saved with older source validators may need to restart once.

## 0.4.0

- Install for the current Windows user with a Start menu shortcut, browser bridge and uninstaller. The portable ZIP remains available.
- Installed copies check GitHub daily and apply verified updates on exit. The app refreshes extension files and the unpacked extension checks the local bridge for updates.
- Watch the last minute of transfer speeds per file or across the queue. View current, average and peak rates.
- Adjust parallel HTTP requests automatically as throughput changes. Free a queue slot during longer recovery waits and restore interrupted transfers on restart.
- Keep downloads running in the tray. Use a floating widget to pause, resume, restore the window or drop a new link.
- Review dropped links and optionally detect copied URLs. Windows can notify you when transfers finish or fail.

### Moving from 0.3.0

Exit the old version, run Setup, then reload the app-managed extension once in your browser. The installer is unsigned. The browser still controls installation and permissions. Clipboard monitoring starts off. Use **More actions → Exit** to quit completely.

## 0.3.0

- Added a video button to Chrome and compatible desktop browsers. Open the menu to see available resolutions, video dimensions and frame rates.
- Added public YouTube links, Shorts, and an explicit Video page mode for other supported sites. Best selects the highest available resolution. The app verifies the MP4 video and audio tracks before publishing.
- Added a video tools installer with SHA-256 checks. Video tools run locally and use no browser sign-in data.
- Refreshed the light and dark themes, app icon, progress indicators, and browser popup.
- Added a Chrome integration test with a temporary browser profile and an isolated download folder.

### Updating

Close the earlier version and replace the executable. Install video tools if needed. Refresh the browser bridge and reload the extension. Reload open video tabs. Existing downloads stay in place. For old YouTube jobs that saved an HTML page, choose **Download again**.

### Known limits

Live broadcasts, private videos, DRM, and sites that require a signed-in player are unsupported. Video page jobs restart when resumed. A successful format lookup does not guarantee every stream remains available. High-resolution playback depends on your installed codecs.

## 0.2.0

Added FTP, unencrypted HLS recordings, offline reading ZIPs, and adaptive transfer concurrency.

## 0.1.0

Added resumable file transfers, a persistent queue, scheduling, checksum verification, and browser handoff.
