# Building

Pushing this folder to GitHub is enough: `.github/workflows/build.yml` tests and builds all five platforms. The results are under Actions, and a tag such as `v1.0.0` makes a draft release.

By hand you need [Rust](https://rustup.rs) and Node 22. Always build the interface first:

```sh
npm ci && npm run ui
```

## Desktop

```sh
cd app && npx tauri build
```

- **Windows**: needs the Visual Studio C++ build tools. Result: an installer in `app/target/release/bundle/nsis`. It adds a firewall rule, so it asks for administrator rights. `hamsaye.exe` also runs without installing.
- **Windows, from Linux**: `apt install mingw-w64 nsis`, `rustup target add x86_64-pc-windows-gnu`, then `npx tauri build --target x86_64-pc-windows-gnu --bundles nsis`.
- **Linux**: `apt install libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf`. Result: deb, rpm and AppImage.
- **macOS**: needs Xcode. The app is signed ad hoc; to give it to others without a warning, set `signingIdentity` in `app/tauri.conf.json` to your Developer ID and notarise it.

## Android

Needs the Android SDK, the NDK and JDK 17.

```sh
export ANDROID_NDK_HOME=...
mobile/android/build-engine.sh
cd mobile/android && ./gradlew assembleRelease
```

Without `mobile/android/keystore.properties` (storeFile, storePassword, keyAlias, keyPassword) the package is signed with the test key: fine for trying, but later versions must be signed with the same key to install over it. Make your own key before giving the app to people.

The GitHub workflow signs with the key in the repository secrets `ANDROID_KEYSTORE_BASE64` (the keystore file, in base64) and `ANDROID_KEYSTORE_PASSWORD`; the key is called `hamsaye` in it. Without them a tag does not build. For every new version, raise `versionCode` and `versionName` in `mobile/android/app/build.gradle.kts`, or phones refuse the update.

## iOS

Needs a Mac with Xcode and `brew install xcodegen`.

```sh
cd mobile/ios && xcodegen && open Hamsaye.xcodeproj
```

Choose your team under Signing and run. Installing on iPhones needs an Apple developer account.

## A computer that is always on

`cargo build --release -p hamsaye-node`, then `hamsaye-node --setup "Office"`. It keeps public rooms, carries sealed messages, and gives newcomers the history of rooms. `--help` lists the options.

## Tests

```sh
cargo test -p hamsaye-core        # engine: several real engines over real sockets
cargo build -p hamsaye-node && cd e2e && npm i && npx playwright install chromium && npm test   # needs ffmpeg
```
