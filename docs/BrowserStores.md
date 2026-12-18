# Browser extension distribution

## Store uploads

Run `./build.ps1` on Windows. Chrome Web Store and Edge Add-ons accept `dist/Store/Aura-Chromium-Store.zip`. The upload leaves out the unpacked development key and limits the Chromium store build to direct files, images and offline reading. It excludes YouTube download handoff, video-page extraction, HLS and DASH handoff. Review the policy before submission. [Chrome Web Store troubleshooting guide](https://developer.chrome.com/docs/webstore/troubleshooting/) Use `dist/Aura-Firefox.zip` for the Mozilla submission. It preserves the registered Gecko ID `manager@internetaura.local`. The [browser privacy notice](BrowserPrivacy.md) describes what the extension reads and shares.

- **Chrome Web Store** requires a registered developer account and a submission from its dashboard. Use the public item ID shown in the dashboard for the Windows bridge. [Chrome publishing guide](https://developer.chrome.com/docs/webstore/publish)
- **Firefox Add-ons** accepts the Firefox ZIP for validation and signing. Use the listed distribution option for a public Firefox listing. [Mozilla submission guide](https://extensionworkshop.com/documentation/publish/submitting-an-add-on/)
- **Microsoft Edge Add-ons** accepts the Chromium store ZIP through Partner Center. Use the published extension ID assigned to the Edge listing. [Edge publishing guide](https://learn.microsoft.com/en-us/microsoft-edge/extensions/publish/publish-extension)

After the Chromium stores assign their IDs, set `AURA_CHROME_STORE_ID` and `AURA_EDGE_STORE_ID` in the Windows build environment and rebuild. For official releases, set the same names as GitHub Actions repository variables so future builds preserve the bridge IDs. These 32-character IDs are public. The built app adds only those IDs and the existing unpacked ID to the native host manifest. Verify the store-installed extension connects with the rebuilt installer before promoting that channel. Firefox already has a fixed ID. Supply the privacy notice and source repository URL in the submissions. Keep browser-supplied updates enabled for store builds.

The Windows build produces and tests the upload files. Creating public listings and signing the add-ons require the publisher accounts and store review.

## Safari

The Safari extension requires an Apple app bundle and a macOS native messaging implementation. Safari sends native messages to the extension in its containing Apple app. The current Aura bridge and installer are Windows implementations. A Safari build needs a macOS companion before it can send downloads to Aura. [Apple Safari Web Extensions documentation](https://developer.apple.com/documentation/safariservices/safari-web-extensions)
