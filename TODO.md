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

- [ ] Chrome Web Store
- [ ] Firefox Add-ons
- [ ] Microsoft Edge Add-ons
- [ ] Safari extension
- [ ] Floating media panel
- [ ] Download all page images
- [ ] Batch selection
- [ ] Per-site settings
- [ ] Destination picker
- [ ] Troubleshooting wizard

## 6. Security & Privacy

- [ ] Defender scanning
- [ ] Automatic checksum verification
- [ ] Signed application and installer
- [ ] Source reputation warnings
- [ ] History-free privacy mode
- [ ] Temporary file cleanup
- [ ] Encrypted settings backups
- [ ] Dependency auditing

## 7. Advanced Features

- [ ] Torrents and magnet links
- [ ] SFTP and FTPS
- [ ] WebDAV
- [ ] Google Drive and OneDrive
- [ ] Remote management
- [ ] Android companion
- [ ] QR link sharing
- [ ] Queue synchronization
- [ ] CLI
- [ ] Local REST API
- [ ] Plugin architecture
- [ ] Shutdown after downloads
- [ ] Nighttime scheduling
- [ ] Portable mode
- [ ] Linux and macOS

## 8. GitHub Growth

- [ ] Animated demo
- [ ] Product website
- [ ] Interactive showcase
- [ ] Performance comparisons
- [ ] Winget and Scoop
- [ ] Public roadmap
- [ ] Feature voting
- [ ] Contributor recognition
- [ ] Automated changelogs
- [ ] Download badges
- [ ] Open-source license
- [ ] GitHub Discussions
- [ ] Localization contributions
- [ ] Public beta
- [ ] Regular releases
