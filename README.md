# Paint Shop Portable

A cross-platform Paint Shop Pro 7 inspired painting program

Settings are kept in `~/.local/share/psp`, `%APPDATA%\psp\data`, or in browser.

## Build

| For | Needs | Command | Result |
| --- | --- | --- | --- |
| Linux, macOS | | `cargo build --release` | `target/release/psp` |
| Windows, from Linux | target `x86_64-pc-windows-gnu`, `gcc-mingw-w64-x86-64` | `cargo build --release -p app --target x86_64-pc-windows-gnu` | `target/x86_64-pc-windows-gnu/release/psp.exe` |
| macOS app | the build above, on macOS | `tools/macos/bundle.sh target/release/psp .` | `Paint Shop Portable.app` |
| Android 9+ | target `aarch64-linux-android`, SDK, NDK, Java | `tools/android/build.sh` | `target/android/psp-arm64-v8a.apk` |
| Browser | target `wasm32-unknown-unknown`, Trunk | `cd crates/app && trunk build --release` (or `trunk serve`) | `crates/app/dist` |

