#!/bin/sh
# Makes Paint Shop Portable.app out of programs for one or more processors. Runs on macOS.
#
#   tools/macos/bundle.sh PROGRAM... FOLDER
#
# The environment variable ID can set the identifier of the app.
set -eu
for folder; do :; done
app="$folder/Paint Shop Portable.app/Contents"
count=$(($# - 1))
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$(dirname "$0")/../../Cargo.toml" | head -1)
mkdir -p "$app/MacOS"

i=0
for program; do
    i=$((i + 1))
    if [ $i = 1 ]; then set --; fi
    if [ $i -le $count ]; then set -- "$@" "$program"; fi
done
lipo -create "$@" -output "$app/MacOS/psp"

cat >"$app/Info.plist" <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key><string>Paint Shop Portable</string>
    <key>CFBundleExecutable</key><string>psp</string>
    <key>CFBundleIdentifier</key><string>${ID:-local.psp}</string>
    <key>CFBundlePackageType</key><string>APPL</string>
    <key>CFBundleShortVersionString</key><string>$version</string>
    <key>CFBundleVersion</key><string>$version</string>
    <key>LSMinimumSystemVersion</key><string>${MACOSX_DEPLOYMENT_TARGET:-11.0}</string>
    <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
END
# Without an account at Apple, but enough for Apple processors to run it.
codesign --force --sign - "$folder/Paint Shop Portable.app"
