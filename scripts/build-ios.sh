#!/bin/bash
# Builds the iPhone app and lists what is inside. Needs a Mac with Xcode, or
# GitHub, see docs/IOS.md.
#   ./scripts/build-ios.sh                 unsigned, for an iPhone
#   ./scripts/build-ios.sh simulator       for the simulator
#   ./scripts/build-ios.sh simulator demo  the same with a simulated camera
#
# For an iPhone it needs target/LICENSES-ios.txt, made by
#   ./scripts/licenses.ps1 target/LICENSES-ios.txt -IPhone
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

LICENSES=target/LICENSES-ios.txt

say() { printf '\n== %s\n' "$*"; }
die() { printf '\nStopped: %s\n' "$*" >&2; exit 1; }

kind=${1:-iphone}
case $kind in
    iphone) target=aarch64-apple-ios platform=iPhoneOS ;;
    simulator) target=aarch64-apple-ios-sim platform=iPhoneSimulator ;;
    *) die "there is no build called $kind" ;;
esac
variant=${2:-real}
case $variant in
    real) features= ;;
    demo) features=demo ;;
    *) die "there is no variant called $variant" ;;
esac
[ "$kind" = simulator ] || [ "$variant" = real ] || die 'the simulated camera is only for the simulator'
[ "$kind" = simulator ] || [ -s "$LICENSES" ] || die "$LICENSES is missing"

say 'Rust'
# The same as MinimumOSVersion in Info.plist.
export IPHONEOS_DEPLOYMENT_TARGET=16.0 CARGO_INCREMENTAL=0
cargo build --release --locked -p app-ios --features "$features" --target "$target"

say 'App'
output=target/ios-app/$kind-$variant
app=$output/Payload/OpenFlashback.app
rm -rf "$output"
mkdir -p "$app"
install -m 755 "target/$target/release/openflashback-ios" "$app/"
cp ios/Info.plist ios/AppIcon60x60@2x.png ios/AppIcon60x60@3x.png "$app/"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
plutil -replace CFBundleShortVersionString -string "$version" "$app/Info.plist"
plutil -replace CFBundleVersion -string "$version" "$app/Info.plist"
plutil -replace CFBundleSupportedPlatforms -json "[\"$platform\"]" "$app/Info.plist"
plutil -convert binary1 "$app/Info.plist"
printf 'APPL????' > "$app/PkgInfo"

if [ "$kind" = simulator ]; then
    codesign --force --sign - "$app"
    echo "Ready: $app"
    exit
fi

cp "$LICENSES" "$app/LICENSES.txt"
ipa=target/OpenFlashback-$version-ios-unsigned.ipa
rm -f "$ipa"
(cd "$output" && zip -qry "../../../$ipa" Payload)

say 'Checks'
file "$app/openflashback-ios" | grep -q 'Mach-O 64-bit executable arm64' || die 'the program is not for an iPhone'
contents=$(unzip -Z1 "$ipa")
if grep -iE '\.(dat|cube|dng|jks|p12|mobileprovision)$|/filters/' <<<"$contents"; then
    die 'these files must not be in the app'
fi
unzip -v "$ipa"
echo "Ready: $ipa ($(stat -f %z "$ipa") bytes)"
