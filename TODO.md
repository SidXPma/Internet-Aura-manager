# Internet Aura Manager roadmap

Work proceeds one batch at a time. Store listings, code signing, licensing and public publishing require their own accounts, credentials or decisions.

## 1. Video & Media

- [x] 4K, 8K, HDR and 60/120 FPS where available
- [x] Quality picker with estimated file sizes
- [x] MP3, FLAC, WAV and AAC extraction
- [x] Public YouTube playlists and channels (up to 100 entries per import)
- [x] Multiple subtitle languages
- [x] Automatic subtitle embedding
- [x] Trim by time before downloading
- [x] Video format conversion
- [x] Thumbnail and metadata downloads
- [x] Built-in preview
- [x] Broader public, unprotected media support with direct DASH manifests
- [x] Public livestream recording for combined HLS renditions
- [x] Select one or more audio languages

Coverage depends on the source formats and installed WebView2 codecs. The Windows integration test generates local media and can also verify a public YouTube collection.

## 2. Performance

- [x] Dynamic connection allocation
- [x] Per-download bandwidth limits
- [x] Connection pooling
- [x] Automatic selection among supplied mirrors
- [x] Multi-source HTTP downloads with SHA-256 verification
- [x] Network-aware speed optimization
- [x] Priorities
- [x] Windows Wi-Fi route and metered network detection
- [x] Disk space allocation
- [x] Low-memory and battery-saving modes

The Windows performance test checks mirror selection, failover, checksums, disk preflight, priorities, bandwidth and connection allocation. See [transfer performance](README.md#transfer-performance) for scope and settings.

## 3. Smart Features

- [x] Automatic categorization
- [x] Filename cleanup
- [x] Duplicate detection
- [x] Expired HTTP link refresh using a configured URL
- [x] History search
- [x] Per-website rules
- [x] Network-aware scheduling
- [x] Opt-in ZIP extraction
- [x] Broken download repair
- [x] Completion predictions

## 4. UI & Experience

- [x] Glass and Windows 11 Mica themes
- [x] OLED black theme
- [x] Accent colors
- [x] Animations and transitions
- [x] Compact and detailed views
- [x] Interactive segment visualization
- [x] Customizable dashboard
- [x] Statistics and analytics
- [x] Ctrl+K command palette
- [x] Custom shortcuts
- [x] English and Spanish interface labels
- [x] Accessibility

Batch 3 and 4 workflows run in the existing Windows desktop harness. Mica uses the native Windows backdrop when available. Spanish covers the main interface and controls, with some help text and diagnostics in English.

## 5. Browser Integration

- [ ] Chrome Web Store publication. Upload ZIP prepared. Requires a registered publisher account, assigned extension ID and review.
- [ ] Firefox Add-ons publication. ZIP prepared and linted. Requires a publisher account and Mozilla signing and review.
- [ ] Microsoft Edge Add-ons publication. Upload ZIP prepared. Requires Partner Center, assigned extension ID and review.
- [ ] Safari extension. Requires a macOS companion and Apple packaging.
- [x] Floating media panel
- [x] Download all discoverable HTTP and HTTPS page images
- [x] Batch selection
- [x] Per-site settings
- [x] Destination picker
- [x] Troubleshooting wizard

See the [store packaging guide](docs/BrowserStores.md). Chrome and Edge workflows passed with isolated profiles and the Windows app. The Firefox package passed lint with an Android warning. The Aura bridge targets Windows desktop browsers.

## 6. Security & Privacy

- [x] Opt-in Defender scanning before publication
- [x] Automatic SHA-256 verification from HTTP digest headers
- [ ] Signed application and installer. Requires a trusted code-signing identity.
- [x] Local source watchlist and unencrypted-source warnings
- [x] Privacy mode for completed history
- [x] Stale browser bridge reply cleanup and partial cleanup on removal
- [x] Encrypted settings backups for the current Windows account
- [x] RustSec dependency audit workflow

## 7. Advanced Features

- [ ] Torrents and magnet links
- [x] Single-file SFTP and implicit FTPS
- [x] Public HTTPS WebDAV file listing and downloads
- [ ] Google Drive and OneDrive account integration
- [ ] Remote management beyond localhost
- [ ] Android companion
- [x] QR link sharing
- [ ] Continuous queue synchronization. Manual link export and import are available.
- [x] CLI
- [x] Authenticated loopback REST API
- [ ] Plugin architecture
- [x] Shutdown after downloads with a cancelable countdown
- [x] Nighttime scheduling
- [x] Portable mode with adjacent data folder
- [ ] Linux and macOS

## 8. GitHub Growth

- [x] Animated screenshot demo
- [x] Product website and deployment workflow
- [x] Interactive showcase
- [x] Reproducible performance comparisons
- [x] Local WinGet and direct Scoop manifests. Central catalog listings are pending.
- [x] Public roadmap
- [x] Feature voting through GitHub Discussions
- [x] Contributor recognition
- [x] Automated GitHub changelogs
- [x] Download badges
- [x] MIT license
- [x] GitHub Discussions
- [x] Localization contribution guide
- [x] Prerelease workflow and beta testing guide
- [x] Repeatable, verified GitHub Releases
