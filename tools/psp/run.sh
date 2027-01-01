#!/bin/bash
# Records what the original Paint Shop Pro 7 makes of an image.
#
#   tools/psp/run.sh [DIR]
#
# DIR contains input.bmp and jobs.txt, whose lines are
# "NAME COMMAND [CONTROL=VALUE ...]". Each one creates NAME.bmp. Without DIR, all
# folders in crates/engine/tests/psp are done, which takes several minutes.
#
# Needs Wine, Xvfb and i686-w64-mingw32-gcc. Everything happens on a virtual
# display. Set PSP to the Windows path of psp.exe if it is not in the usual place.
set -e
here=$(dirname "$(realpath "$0")")
if [ -z "$1" ]; then
    for dir in "$here"/../../crates/engine/tests/psp/*/; do "$0" "$dir"; done
    exit
fi
dir=$(realpath "$1")
psp=${PSP:-'C:\Program Files (x86)\Jasc Software Inc\Paint Shop Pro 7\psp.exe'}
wine=$(command -v wine wine-stable | head -1)
tmp=$(mktemp -d)
Xvfb -displayfd 3 -screen 0 1024x768x24 3>"$tmp/display" 2>/dev/null &
xvfb=$!
trap 'kill $xvfb; rm -r "$tmp"' EXIT
until [ -s "$tmp/display" ]; do kill -0 $xvfb; sleep .1; done
export DISPLAY=:$(cat "$tmp/display") WINEDEBUG=-all
unset WAYLAND_DISPLAY

i686-w64-mingw32-gcc -O1 -Wall -o "$tmp/driver.exe" "$here/driver.c"
cp "$dir/input.bmp" "$tmp/work.bmp"
while read -r name rest; do
    [ -n "$name" ] && printf '%s %s\n' "$(winepath -w "$tmp")\\$name.bmp" "$rest"
done <"$dir/jobs.txt" >"$tmp/jobs.txt"
w=$(winepath -w "$tmp")
"$wine" explorer /desktop=psp,1024x768 "$w\\driver.exe" "$psp" "$w\\work.bmp" "$w\\jobs.txt" "$w\\log.txt" \
    >/dev/null 2>&1 &
for _ in $(seq 1200); do
    grep -q '^done' "$tmp/log.txt" 2>/dev/null && break
    sleep .25
done
cat "$tmp/log.txt"
if ! grep -q '^done' "$tmp/log.txt" || grep -q '^failed' "$tmp/log.txt"; then exit 1; fi
while read -r name _; do
    if [ -n "$name" ]; then cp "$tmp/$name.bmp" "$dir/"; fi
done <"$dir/jobs.txt"
