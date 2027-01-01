# Paint

A cross-platform painting program in Rust, inspired by Paint Shop Pro 7. The
same code runs on the desktop and in the browser.

## Run

    cargo run --release -- picture.png      # desktop, files are optional
    cd crates/app && trunk serve --release  # browser, http://127.0.0.1:8080

The browser version needs `rustup target add wasm32-unknown-unknown` and
[Trunk](https://trunkrs.dev). `trunk build --release` writes a static site to
`crates/app/dist`.

### For Windows

To build `paint.exe` on Linux:

    rustup target add x86_64-pc-windows-gnu
    sudo apt install gcc-mingw-w64-x86-64
    cargo build --release -p app --target x86_64-pc-windows-gnu

The result, `target/x86_64-pc-windows-gnu/release/paint.exe`, is a single file
that needs no installation. The commands above should also work on Windows
itself, but only the build on Linux has been tried.

### For macOS

`cargo run --release` needs Apple's command line tools. `tools/macos/bundle.sh`
turns the program into `Paint.app`. The published app is not registered with Apple,
so macOS refuses to open the download at first. This allows it:

    xattr -dr com.apple.quarantine Paint.app

### Version information

Help > About shows the git commit and the versions of the interface libraries.
`crates/app/build.rs` collects them during the build. After `git init`, touch
that file once, so that the next build notices the repository.

### For Android

For Android 9 or newer on ARM processors, used with a mouse and a keyboard, as on
a tablet with a desktop mode. It needs the Android SDK with its NDK, and Java:

    rustup target add aarch64-linux-android
    tools/android/build.sh
    adb install -r target/android/paint-arm64-v8a.apk

Or copy the package to the device and open it there. Android then asks whether
programs from this source may be installed. `tools/android/build.sh x86_64` is for
the emulator. Android starts the program anew when it has closed it in the
background, so save before leaving it for long.

### Smaller files

`--profile small` instead of `--release` makes the program about 30 %
smaller, but takes several times as long to build. The result is in
`target/small`, or `target/x86_64-pc-windows-gnu/small`.

### Formats and settings

It opens and saves PNG, JPEG, WebP, HEIF (HEVC), AVIF and BMP. HEVC is covered
by patents, which may matter to whoever distributes the program.

The gradients, patterns and textures that come with it are its own. The boxes
below the colours can also load gradients of Paint Shop Pro (`.jgd`) and
Photoshop (`.grd`), and images as patterns or textures. On the desktop, they can
add whole folders, such as those of an installed Paint Shop Pro.

Edit > Preferences changes how the interface looks and behaves. The settings and
gradients of your own are kept in the data folder of the user (on Linux
`~/.local/share/paint`, on Windows `%APPDATA%\Paint\data`), or by the browser.

## Layout

- `crates/engine`: pixels, layers, selections, brushes, effects, undo and file
  formats. No interface code, no GPU. `codec.rs` reads and writes files, and
  `text.rs` turns text into pixels. `material.rs` paints with gradients, patterns
  and textures, and `tiles.rs` makes those that come with the program. Every
  effect is described by one `Filter` in `src/effects`; menus, dialogs, the effect
  browser and tests follow from it.
- `tools/psp`: runs effects in the original program, to compare with ours.
- `crates/app`: the interface (egui on wgpu). `actions.rs` holds everything that
  menus and shortcuts can do, `canvas.rs` the tools, `panel.rs` the panel on the
  right, `materials.rs` its boxes for styles and textures, `preferences.rs` what
  the interface looks like, `icons.txt` the pictures in the menus,
  `tools.rs` the tools' names, keys and options,
  `text.rs` the options and fonts of the Text tool, and `platform.rs` whatever
  differs between desktop and browser. In the browser, a worker that runs the same
  program compresses HEIF and AVIF.
- `crates/android`: what starts the program on Android, with the part that has to be
  in Java. `android.rs` in `crates/app` is its counterpart.
- `crates/app/fonts`: the Liberation fonts, for the browser version only, which
  cannot see the fonts of the computer. Their licence is in the same folder.

## Test

    cargo test
    SCREENSHOTS=/some/dir cargo test -p app   # also saves pictures of the interface
    cargo run --release -p engine --example bench

## Publish

`.github/workflows/ci.yaml` runs the tests for every commit and pull request on
GitHub. Commits on the main branch also replace the programs for Linux,
Windows, macOS and Android in the release "latest", and the browser version on
GitHub Pages. For the latter, choose Settings > Pages > Source: GitHub Actions once.

Android only replaces an installed program by one with the same key. Make one, keep
it safe, and store it in the secrets `ANDROID_KEYSTORE` (the output of
`base64 -w0 paint.keystore`) and `ANDROID_KEYSTORE_PASSWORD`:

    keytool -genkeypair -keystore paint.keystore -alias paint -keyalg RSA \
        -validity 10000 -dname CN=Paint

Without them, every build has a new key, and the old version has to be uninstalled
first.

## Compare with Paint Shop Pro 7

Each folder in `crates/engine/tests/psp` holds an input image and what the
original program makes of it. `cargo test -p engine --test psp -- --nocapture`
shows how far our effects are off, and `PSP_DUMP=DIR` saves ours. The folders
`precise`, `colors` and `geometry` have to match; `defaults` is for effects that
only imitate the look of the original.

To add a case, add a line to `jobs.txt` in one of them (output name, which is the
effect and its settings, then menu command and input fields), and run

    tools/psp/run.sh crates/engine/tests/psp/precise

It needs Paint Shop Pro 7 under Wine, Xvfb and `i686-w64-mingw32-gcc`. A `?` at
the end of a line lists the input fields of that dialog.
