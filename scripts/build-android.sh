#!/usr/bin/env bash
# Builds the Android app and lists what is inside. Usage: ./scripts/build-android.sh
# Runs on Linux and needs, as described in docs/ANDROID.md:
#   JAVA_HOME          JDK 17 or later
#   ANDROID_HOME       Android SDK with platform 36 and build tools 36.1.0
#   ANDROID_NDK_HOME   Android NDK
#   cargo-ndk          cargo install cargo-ndk --version 4.1.2 --locked
# Downloads Gradle once into GRADLE_USER_HOME (default ~/.gradle), and Gradle
# gets Google's Android plugin itself.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."

GRADLE=9.6.0
GRADLE_SHA256=bbaeb2fef8710818cf0e261201dab964c572f92b942812df0c3620d62a529a01
BUILD_TOOLS=36.1.0
PLATFORM=android-36
LIBRARY=lib/arm64-v8a/libopenflashback_android.so

say() { printf '\n== %s\n' "$*"; }
die() { printf '\nStopped: %s\n' "$*" >&2; exit 1; }

for name in JAVA_HOME ANDROID_HOME ANDROID_NDK_HOME; do
    [ -d "${!name:-}" ] || die "$name is not set to a folder"
done
command -v cargo-ndk >/dev/null || die 'cargo-ndk is missing'
tools=$ANDROID_HOME/build-tools/$BUILD_TOOLS
[ -d "$tools" ] || die "the build tools $BUILD_TOOLS are missing"
# Slint compiles a little Java. It would look for the platform in
# ANDROID_PLATFORM, but cargo-ndk puts the oldest supported version there.
export ANDROID_JAR=$ANDROID_HOME/platforms/$PLATFORM/android.jar ANDROID_BUILD_TOOLS_VERSION=$BUILD_TOOLS
[ -f "$ANDROID_JAR" ] || die "the platform $PLATFORM is missing"

export GRADLE_USER_HOME=${GRADLE_USER_HOME:-$HOME/.gradle}
gradle=$GRADLE_USER_HOME/openflashback/gradle-$GRADLE/bin/gradle
if [ ! -x "$gradle" ]; then
    say "Gradle $GRADLE (once)"
    place=$GRADLE_USER_HOME/openflashback
    rm -rf "$place/unfinished"
    mkdir -p "$place/unfinished"
    curl -fL --retry 3 -o "$place/unfinished/gradle.zip" "https://services.gradle.org/distributions/gradle-$GRADLE-bin.zip"
    echo "$GRADLE_SHA256  $place/unfinished/gradle.zip" | sha256sum -c --quiet - || die 'the download is damaged or was changed'
    unzip -q "$place/unfinished/gradle.zip" -d "$place/unfinished"
    mv "$place/unfinished/gradle-$GRADLE" "$place/"
    rm -rf "$place/unfinished"
fi

output=target/android-app
rm -rf "$output/lib" "$output/gradle"
mkdir -p "$output/lib"

say 'Rust'
export CARGO_NDK_PLATFORM=26 CARGO_INCREMENTAL=0
cargo ndk -t arm64-v8a -o "$output/lib" build --release --locked -p app-android --features demo

say 'APK'
# No usage data to Google, and nothing is written next to the sources.
"$gradle" -p android --project-cache-dir "$PWD/$output/cache" --console=plain \
    -Pkotlin.project.persistent.dir="$PWD/$output/kotlin" :app:assembleDebug
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
apk=target/OpenFlashback-$version-debug.apk
cp "$output/gradle/outputs/apk/debug/app-debug.apk" "$apk"

say 'Checks'
contents=$(unzip -Z1 "$apk")
[ "$(grep '^lib/' <<<"$contents")" = "$LIBRARY" ] || die "the APK should hold exactly one library, $LIBRARY"
if grep -iE '\.(dat|cube|dng|png|jks|keystore)$' <<<"$contents"; then
    die 'these files must not be in the APK'
fi
"$tools/zipalign" -c -P 16 4 "$apk" || die 'the APK is not aligned for phones with large memory pages'
"$tools/apksigner" verify --min-sdk-version 26 "$apk" || die 'the signature is not valid'
symbols=$("$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-nm -D --defined-only "$output/$LIBRARY")
for symbol in ANativeActivity_onCreate android_main; do
    grep -q " $symbol\$" <<<"$symbols" || die "the library does not offer $symbol, so Android could not start it"
done
"$tools/aapt2" dump badging "$apk" | grep -E '^(package|minSdkVersion|targetSdkVersion|uses-permission|native-code)'

say 'Contents'
unzip -v "$apk"
echo "Ready: $apk ($(stat -c %s "$apk") bytes)"
