#!/bin/bash
# Makes target/android/psp-ABI.apk, which can be installed by hand.
#
#   tools/android/build.sh [arm64-v8a|x86_64]
#
# Needs the SDK, with build tools, a platform and the NDK, and a JDK. Set ANDROID_HOME
# and JAVA_HOME if they are not in the usual places. Packages are signed with the key
# in KEYSTORE (password in KEYSTORE_PASSWORD), or with one that is made for tests. An
# installed program can only be updated by one that has the same key. PROFILE=small
# makes a smaller program, which takes longer.
set -euo pipefail
cd "$(dirname "$0")/../.."
abi=${1:-arm64-v8a}
profile=${PROFILE:-release}
case $abi in
    arm64-v8a) target=aarch64-linux-android ;;
    x86_64) target=x86_64-linux-android ;;
    *) echo "Unknown processor: $abi" >&2; exit 1 ;;
esac
sdk=${ANDROID_HOME:-$HOME/Android/Sdk}
newest() { ls -d "$@" | sort -V | tail -1; }
tools=$(newest "$sdk"/build-tools/*)
platform=$(newest "$sdk"/platforms/android-*)/android.jar
ndk=${ANDROID_NDK_HOME:-$(newest "$sdk"/ndk/*)}
bin=$(echo "$ndk"/toolchains/llvm/prebuilt/*/bin)
if [ -n "${JAVA_HOME:-}" ]; then PATH=$JAVA_HOME/bin:$PATH; fi

# The lowest version of Android, as in the manifest.
clang=$bin/${target}28-clang
name=${target//-/_}
export "CC_$name=$clang" "AR_$name=$bin/llvm-ar"
export "CARGO_TARGET_$(echo "$name" | tr a-z A-Z)_LINKER=$clang"
cargo build --locked --profile "$profile" -p android --target "$target"

out=target/android/$abi
rm -rf "$out"
mkdir -p "$out/lib/$abi" "$out/classes"
cp "target/$target/$profile/libpsp_android.so" "$out/lib/$abi/"
javac -nowarn -Xlint:-options -source 11 -target 11 -classpath "$platform" -d "$out/classes" \
    crates/android/java/psp/*.java
"$tools/d8" --release --min-api 28 --lib "$platform" --output "$out" "$out"/classes/psp/*.class
"$tools/aapt2" compile --dir crates/android/res -o "$out/res.zip"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
"$tools/aapt2" link -o "$out/psp.zip" -I "$platform" --manifest crates/android/AndroidManifest.xml \
    --version-code "${VERSION_CODE:-1}" --version-name "$version" "$out/res.zip"
(cd "$out" && zip -q psp.zip classes.dex "lib/$abi/libpsp_android.so")
"$tools/zipalign" -f -P 16 4 "$out/psp.zip" "$out/aligned.apk"

key=${KEYSTORE:-target/android/test.keystore}
export KEYSTORE_PASSWORD=${KEYSTORE_PASSWORD:-android}
if [ -z "${KEYSTORE:-}" ] && [ ! -f "$key" ]; then
    keytool -genkeypair -keystore "$key" -storepass "$KEYSTORE_PASSWORD" -keypass "$KEYSTORE_PASSWORD" \
        -alias psp -keyalg RSA -validity 10000 -dname CN=psp
fi
"$tools/apksigner" sign --ks "$key" --ks-pass env:KEYSTORE_PASSWORD \
    --out "target/android/psp-$abi.apk" "$out/aligned.apk"
ls -l "target/android/psp-$abi.apk"
