//! Starts the program on Android. `tools/android/build.sh` makes the package.
#![cfg(target_os = "android")]

#[unsafe(no_mangle)]
fn android_main(activity: app::android::AndroidApp) {
    app::android::main(activity);
}
