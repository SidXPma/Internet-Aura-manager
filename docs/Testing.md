# Internet Aura Manager 0.3.0 verification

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
