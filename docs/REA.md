# Reference investigation

On 15 December 2026, I used the [morluto/rea](https://github.com/morluto/rea) CLI from the npm package `rea-agents@7.1.0` with Node 24.24.0. I downloaded [the trial installer](https://download.internetdownloadmanager.com/idman643build20.exe) linked from the [official IDM download page](https://www.internetdownloadmanager.com/download.html) into a temporary directory. Windows reported a valid Authenticode signature from Tonec Inc. I did not execute the installer.

| Observation | Result |
| --- | --- |
| File | idman643build20.exe, 12,334,264 bytes |
| SHA-256 | `7ae9a65a10d26633eda1a4215ef11cb5dcefdca6af6b6ac5cd99831edd34e3bd` |
| REA desktop inspection | Native image candidate, PE machine 332 (x86) |
| REA resource inspection | PE32, three icons, one dialog, one icon group, one version entry and one manifest |

The two REA commands, with the installer alone in the vendor folder, were

```powershell
rea inspect-desktop-application vendor --json
rea inspect-pe-resources vendor/idman643build20.exe --json --detail complete
```

These observations describe the installer. No installed IDM process or internal transfer code was examined. The reference for the behavior was [IDM’s description of dynamic segmentation, resume, scheduling and browser integration](https://www.internetdownloadmanager.com/features2.html). The Windows client, interface, transfer engine and browser extension in this repository are independent implementations. No vendor code or artwork is packaged.

## What the implementation checks

- An idle worker takes an available interval or splits the largest active unwritten interval. Each worker checks the current end before each write. The Rust tests exercise the split boundary.
- The downloader checks the returned byte interval and file size. A changed validator discards previous progress. A server that ignores ranges or returns a malformed range triggers a sequential transfer.
- The desktop integration test runs the compiled Windows executable with a local fixture. It pauses, exits, reopens, resumes, verifies previously saved offsets and compares final bytes. It also covers the single-stream fallback, redirects, retries, a 404, files without a declared length, a zero-byte file, filename collisions, UTF-8 filenames, timing, speed limits and checksum acceptance and rejection.
- A live HTTPS check fetched the same vendor package through the desktop application and verified both its SHA-256 and byte equality to the separately obtained reference.
- A clean Chromium test profile exercised a real unpacked extension, native messaging, manual download, automatic handoff and cold launch. A temporary Firefox 155.0.1 add-on exercised native messaging and a real file transfer. The Firefox test copy included a temporary launch hook to open and submit the popup. Only the normal popup is distributed. The isolated registration was disabled after testing.
- Tests of refusal and host-unavailable behavior use simulated browser APIs. The app acknowledges a request when it has saved the queue entry. A later HTTP error remains visible in the desktop app.

## Additional release checks for 0.2.0

- The packaged extension passed manual transfer, automatic handoff, MP4 and HLS discovery, and offline page requests in separate Chromium, Google Chrome, Microsoft Edge and Brave test profiles. Firefox 155.0.1 passed a manual native transfer using a temporary add-on. The browser tests used disposable profiles and left the bridge disabled.
- The protocol integration test generated eight seconds of H.264 video and AAC audio. Both the MPEG-TS and fragmented MP4 downloads decoded successfully. The MPEG-TS test paused after four completed segments and verified no repeat request for the first one. Encrypted and live playlists failed as expected.
- A local anonymous FTP fixture interrupted both test files. One resumed at byte 65,536 with EPSV and REST. The other used PASV and restarted when the server declined REST. Both files matched the originals.
- The offline site test saved three linked pages and one shared image. An offline browser verified image rendering and followed both local links. The page-only ZIP contained one page and the image.
- See [speed measurements](Speed.md) for the release binary hash, timing data and behavior under HTTP throttling.

Browser integration follows the native messaging interfaces described by [Chrome](https://developer.chrome.com/docs/extensions/develop/concepts/native-messaging), [Edge](https://learn.microsoft.com/en-us/microsoft-edge/extensions/developer-guide/native-messaging) and [Mozilla](https://developer.mozilla.org/en-US/docs/Mozilla/Add-ons/WebExtensions/Native_messaging).
