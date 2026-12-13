# Releasing HuaBridge

`.github/workflows/release.yml` builds the macOS desktop DMG and CLI bundle, and the Linux desktop
AppImage and CLI zip, from a version tag, then creates a **draft** GitHub Release with a
`SHA256SUMS` file. Nothing is published automatically: review the draft, then publish it.

Every build is **unsigned and not notarized**. The macOS app is ad-hoc signed for local use, so open
the DMG, drag `HuaBridge.app` to `/Applications`, then open it once with right-click (or
Control-click) → **Open**. Alternatively remove the quarantine attribute:
`xattr -d com.apple.quarantine /Applications/HuaBridge.app`.
The workflow never needs a secret beyond `GITHUB_TOKEN`.

## Before the tag

1. Bump the version in the four places that are still separate:

   - `Cargo.toml` under `[workspace.package]`;
   - `apps/desktop/src-tauri/tauri.conf.json` (`version` and the window `userAgent`);
   - `apps/desktop/ui/package.json`;
   - `apps/cli/Info.plist` (`CFBundleShortVersionString` for the CLI bundle).

   Refresh `Cargo.lock` and `apps/desktop/ui/package-lock.json` if the bump changed them.

2. If dependency locks changed, regenerate the notices:

   ```sh
   scripts/third-party-notices.sh
   ```

3. Run the offline gate and merge the change through a pull request:

   ```sh
   scripts/check.sh
   ```

4. Tag the merge commit on `main` with the same version:

   ```sh
   git checkout main
   git pull
   git tag vX.Y.Z
   git push origin vX.Y.Z
   ```

The tag must match `v*` (`v0.1.0`, `v1.2.3`). Pushing it starts the release workflow. A manual
`workflow_dispatch` on a branch builds and uploads the artifacts, naming them with the version in
`Cargo.toml`, but does not create a release.

## Prereleases

A tag whose version carries a suffix, such as `v0.1.0-alpha.1`, creates a draft that is also marked
**prerelease**. A prerelease never becomes the repository's "latest" release, so the README's
download link keeps pointing at the last stable one. The workflow derives the marker from the tag
name: a hyphen in `github.ref_name` sets `prerelease: true`, so `v1.0.0-rc.1` counts and `v1.0.0`
does not. The version still has to satisfy the `X.Y.Z[-suffix]` shape that
`scripts/package-linux.sh` and `scripts/package-macos.sh` accept.

## Review the draft

Open the repository's **Releases** page and select the draft. The workflow uploads:

| Asset | Contents |
|---|---|
| `huabridge-macos_<version>.dmg` | The macOS desktop app in a DMG: open it and drag `HuaBridge.app` to Applications. |
| `huabridge-cli-macos_<version>.zip` | `target/HuaBridge.app`, the CLI bundle with the Bluetooth helper. |
| `huabridge-linux_<version>.AppImage` | The Linux desktop AppImage, built on Ubuntu 22.04 so its glibc is the floor. |
| `huabridge-cli-linux_<version>.zip` | The Linux CLI with its licences and notices. |
| `SHA256SUMS` | SHA-256 checksums for every asset above. |

Check the asset list and the generated notes, state that the builds are unsigned, and keep the
release as a draft until a download has been smoke-tested. Then press **Publish release**. Publishing
makes it the latest release and the target of the README's download link, unless it is a prerelease,
which never takes the "latest" slot.

If the draft is wrong, delete the draft and the tag, fix the problem on a branch, and tag the new
merge commit. Never move or re-create a tag that has already been published.

## What the workflow builds

- **macOS (`macos-15`).** `scripts/package-macos.sh` runs `scripts/relaunch-desktop.sh --build-only`
  and `scripts/build-cli-app.sh`, so the desktop bundle and the CLI bundle with the Swift Bluetooth
  helper are built the same way CI's "macOS desktop bundle (unsigned)" job builds them. It then puts
  `HuaBridge.app` in `huabridge-macos_<version>.dmg` with an Applications symlink and volume name
  `HuaBridge`, using `hdiutil create -format UDZO` (not Tauri's dmg bundler) and `hdiutil verify`, and
  zips the CLI bundle with `ditto` so modes and symlinks survive.
- **Linux (`ubuntu-22.04`).** `scripts/package-linux.sh` runs `npm ci` and the Tauri build to make
  the desktop app, then builds the CLI and packages `huabridge-linux_<version>.AppImage` and
  `huabridge-cli-linux_<version>.zip` with its licences and notices. 22.04 is the oldest base system
  a release supports, so its glibc is the floor every AppImage user needs.
  `scripts/smoke-appimage.sh` then starts the AppImage under Xvfb and runs the zipped CLI's
  `--sim default --json probe` in a clean Ubuntu 22.04 container with runtime libraries only. The
  CLI binary has the same unverified BlueZ/RFCOMM live transport as a local build.

The Windows CLI is not part of a release. It still builds from source, and CI's "Windows Rust
gates" job keeps the workspace compiling there.

## Package locally

The same scripts the workflow calls produce the files under `dist/` at the repository root:

```sh
scripts/package-macos.sh <version>   # macOS host: DMG and CLI zip
scripts/package-linux.sh <version>   # Linux host: AppImage and CLI zip
```

Both take the version the tag would carry, without its leading `v`, and build the bundles
themselves.

## What the bundles carry

- `Contents/Resources/LICENSE` — AGPL-3.0-or-later.
- `Contents/Resources/NOTICE.md` — copyright, the reference-client derivation, no-affiliation and
  the no-warranty text.
- `Contents/Resources/THIRD_PARTY_NOTICES.md` — generated by `scripts/third-party-notices.sh`.
- `Contents/Resources/LICENSES/` — the license family texts and the shipped npm texts.

The desktop config lists these under `bundle.resources`; `scripts/build-cli-app.sh` copies the same
files into the CLI bundle. The About screen reads `THIRD_PARTY_NOTICES.md` from the resource
directory through a Tauri command; do not move or rename it without updating `NOTICE.md` and the
About screen.

## A signed, notarized release (future)

A Developer ID release needs an Apple Developer account and a **Developer ID Application**
certificate in the login keychain (or a base64 `.p12` supplied to CI). Tauri reads the identity from
the environment; none of it belongs in `tauri.conf.json` or a committed file.

1. **Signing identity.** Set `APPLE_SIGNING_IDENTITY` to the certificate's common name, for example
   `Developer ID Application: Example Name (TEAMID1234)`. For a CI runner, import the certificate
   from `APPLE_CERTIFICATE` (base64 `.p12`) with `APPLE_CERTIFICATE_PASSWORD`.
2. **Notarization credentials.** Set either `APPLE_ID`, `APPLE_PASSWORD` (an app-specific password)
   and `APPLE_TEAM_ID`, or an App Store Connect API key through `APPLE_API_ISSUER`,
   `APPLE_API_KEY` and `APPLE_API_KEY_PATH`. Keep them in the CI secret store.
3. **Build both bundles.** The release workflow currently builds ad-hoc only. For a signed build:

   ```sh
   scripts/build-cli-app.sh
   ( cd apps/desktop/src-tauri && ../../ui/node_modules/.bin/tauri build \
       --config tauri.bundle.conf.json --bundles app )
   ```

   Tauri signs the main binary and the bundled `huabridge-bt-helper` sidecar with the same identity,
   then submits the `.app` for notarization and staples the ticket when the credentials are present.
   Put the result in a DMG the way `scripts/package-macos.sh` does (`hdiutil create -format UDZO`
   with an Applications symlink); do not use Tauri's dmg bundler.
4. **Verify before publishing.**

   ```sh
   codesign --verify --deep --strict --verbose=2 target/release/bundle/macos/HuaBridge.app
   spctl --assess --type execute --verbose=4 target/release/bundle/macos/HuaBridge.app
   xcrun stapler validate target/release/bundle/macos/HuaBridge.app
   ```

5. **Test the signed bundle on a clean Mac account.** The Bluetooth helper is a separate process;
   confirm one read-only command still reaches the watch with the hardened runtime on. If macOS
   refuses the helper, add a focused `entitlements.plist` and a `bundle.macOS.entitlements` entry —
   do not disable the hardened runtime for a release to work around it.

The CLI bundle (`scripts/build-cli-app.sh`) stays ad-hoc signed; distributing it separately needs the
same Developer ID and notarization steps applied to `target/HuaBridge.app`.

## Icons and branding

`branding/icon.svg` is the source of truth for the app icon: an off-white tile, an ink-green watch
and a yellow ring with a centre dot. `branding/mark.svg` is the tile-free version used by the desktop
sidebar and the site header, where the case takes `currentColor` so it reads in both themes.

The files under `apps/desktop/src-tauri/icons/` are generated, not hand-edited. Render the SVG to a
1024×1024 PNG with transparent corners, then let the Tauri CLI in `apps/desktop/ui` produce the set:

```sh
(cd apps/desktop/src-tauri && ../ui/node_modules/.bin/tauri icon path/to/icon-1024.png)
```

`tauri.conf.json` lists the six files the bundles use (`32x32.png`, `64x64.png`, `128x128.png`,
`128x128@2x.png`, `icon.icns`, `icon.ico`); the macOS app icon is `icons/icon.icns` and Tauri ships
it inside `HuaBridge.app`. The CLI bundle carries no icon.

`branding/social-preview.svg` is the 1280×640 GitHub social preview card; render it to
`branding/social-preview.png` and upload that file manually under the repository's
**Settings → Social preview**, because GitHub has no API for it.
