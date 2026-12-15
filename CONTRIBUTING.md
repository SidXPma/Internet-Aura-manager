# Contributing to Internet Aura Manager

For a reproducible bug, use the [bug report form](https://github.com/SidXPma/Internet-Aura-manager/issues/new?template=bug.yml). Include the app and browser versions, a public example or a local test case, the steps you took and what you expected. Remove private URLs, personal paths and account details.

For a feature request, describe what you are trying to download and how you would use the change. A small example helps explain the workflow.

## Testing a change

1. Follow the [Windows setup](README.md#build-from-the-source-folder). Keep the application and browser extension versions in sync.
2. Run `cargo fmt --check`, `cargo clippy --release --locked --all-targets -- -D warnings`, `cargo test --release --locked` and `node --test tests/extension.cjs`.
3. Run `./build.ps1` and `./tests/packages.ps1`. For changes to the desktop app, run the relevant integration tests in the README. Include a screenshot in both themes for visual changes.
4. Open a pull request describing the problem, change and test results. Keep browser profiles, local queues, signed links, tool binaries and generated builds out of the diff.

## Maintainer release process

The Windows workflow builds and verifies the packages for a commit on `main`. After it passes, push a matching version tag for that exact commit. The release workflow retrieves that successful build, checks all SHA-256 values and publishes the files with the notes in `docs/Release.md`. Keep the links in the notes aligned with the tag. A failed release can be retried from the same tag.
