#!/bin/bash
# Starts a build for the simulator in a simulated iPhone, looks for errors in
# its log and takes pictures. Run ./scripts/build-ios.sh simulator [demo] first.
# Usage: ./scripts/try-ios.sh [real|demo]
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

variant=${1:-real}
id=app.openflashback
app=target/ios-app/simulator-$variant/Payload/OpenFlashback.app
results=target/ios-app/pictures
mkdir -p "$results"

# The newest iPhone that this Mac has.
device=$(xcrun simctl list devices available --json | python3 -c '
import json, sys
runtimes = json.load(sys.stdin)["devices"]
phones = [phone["udid"] for name, all in sorted(runtimes.items()) if "iOS" in name
          for phone in all if phone["name"].startswith("iPhone")]
print(phones[-1])')
xcrun simctl bootstatus "$device" -b
xcrun simctl uninstall "$device" "$id" || true
xcrun simctl install "$device" "$app"
xcrun simctl launch "$device" "$id"

sleep 4
xcrun simctl io "$device" screenshot "$results/$variant-start.png"
sleep 8
xcrun simctl io "$device" screenshot "$results/$variant.png"
xcrun simctl ui "$device" appearance dark
sleep 3
xcrun simctl io "$device" screenshot "$results/$variant-dark.png"
xcrun simctl ui "$device" appearance light

running=$(xcrun simctl spawn "$device" launchctl list | grep -c "$id" || true)
data=$(xcrun simctl get_app_container "$device" "$id" data)
ls -R "$data/Documents"
log=$(find "$data/Documents/Logs" -type f -name '*.log' | head -n 1)
[ -n "$log" ] || { echo 'The app wrote no log, so it did not start.' >&2; exit 1; }
cat "$log"
[ "$running" -gt 0 ] || { echo 'The app is not running any more.' >&2; exit 1; }
# The Keychain refuses an app without a real signature, so only an iPhone can
# tell whether the key works.
if grep ERROR "$log" | grep -v Keychain; then
    echo 'The app reported an error.' >&2
    exit 1
fi
