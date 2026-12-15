# Release notes

Internet Aura Manager by Sidhant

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
