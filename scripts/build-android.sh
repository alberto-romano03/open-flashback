#!/usr/bin/env bash
# Builds the Android app and lists what is inside.
#   ./scripts/build-android.sh           for tests, with a simulated camera
#   ./scripts/build-android.sh release   for everybody
#
# A release needs target/LICENSES-android.txt, made by
#   ./scripts/licenses.ps1 target/LICENSES-android.txt -Android
# and is signed if these are set. Without them it cannot be installed:
#   OPENFLASHBACK_KEY            key store that holds one key
#   OPENFLASHBACK_KEY_PASSWORD   its password
#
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
LICENSES=target/LICENSES-android.txt

# Only the program that signs may know it.
password=${OPENFLASHBACK_KEY_PASSWORD:-}
unset OPENFLASHBACK_KEY_PASSWORD

say() { printf '\n== %s\n' "$*"; }
die() { printf '\nStopped: %s\n' "$*" >&2; exit 1; }

kind=${1:-debug}
case $kind in
    debug) features=(--features demo) task=assembleDebug id=app.openflashback.debug ;;
    release) features=() task=assembleRelease id=app.openflashback ;;
    *) die "there is no build called $kind" ;;
esac
[ "$kind" = debug ] || [ -s "$LICENSES" ] || die "$LICENSES is missing"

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
rm -rf "$output/lib" "$output/assets" "$output/gradle"
mkdir -p "$output/lib" "$output/assets"
if [ "$kind" = release ]; then
    cp "$LICENSES" "$output/assets/LICENSES.txt"
fi

say 'Rust'
export CARGO_NDK_PLATFORM=26 CARGO_INCREMENTAL=0
cargo ndk -t arm64-v8a -o "$output/lib" build --release --locked -p app-android "${features[@]}"

say 'APK'
# No usage data to Google, and nothing is written next to the sources.
"$gradle" -p android --project-cache-dir "$PWD/$output/cache" --console=plain \
    -Pkotlin.project.persistent.dir="$PWD/$output/kotlin" ":app:$task"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n 1)
if [ "$kind" = debug ]; then
    apk=target/OpenFlashback-$version-debug.apk
    cp "$output/gradle/outputs/apk/debug/app-debug.apk" "$apk"
else
    apk=target/OpenFlashback-$version-android-arm64.apk
    unsigned=$output/gradle/outputs/apk/release/app-release-unsigned.apk
    if [ -n "${OPENFLASHBACK_KEY:-}" ]; then
        OPENFLASHBACK_KEY_PASSWORD=$password "$tools/apksigner" sign --ks "$OPENFLASHBACK_KEY" \
            --ks-pass env:OPENFLASHBACK_KEY_PASSWORD --v4-signing-enabled false --out "$apk" "$unsigned"
    else
        apk=${apk%.apk}-unsigned.apk
        cp "$unsigned" "$apk"
    fi
fi

say 'Checks'
contents=$(unzip -Z1 "$apk")
[ "$(grep '^lib/' <<<"$contents")" = "$LIBRARY" ] || die "the APK should hold exactly one library, $LIBRARY"
if grep -iE '\.(dat|cube|dng|png|jks|p12|keystore)$' <<<"$contents"; then
    die 'these files must not be in the APK'
fi
"$tools/zipalign" -c -P 16 4 "$apk" || die 'the APK is not aligned for phones with large memory pages'
case $apk in
    *-unsigned.apk) echo 'Not signed.' ;;
    *) "$tools/apksigner" verify --min-sdk-version 26 --print-certs "$apk" || die 'the signature is not valid' ;;
esac
symbols=$("$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/linux-x86_64/bin/llvm-nm -D --defined-only "$output/$LIBRARY")
for symbol in ANativeActivity_onCreate android_main; do
    grep -q " $symbol\$" <<<"$symbols" || die "the library does not offer $symbol, so Android could not start it"
done
badging=$("$tools/aapt2" dump badging "$apk")
grep -q "^package: name='$id' " <<<"$badging" || die "the app should be called $id"
if [ "$kind" = release ]; then
    grep -qx 'assets/LICENSES.txt' <<<"$contents" || die 'the license texts are not in the APK'
    if grep -q '^application-debuggable' <<<"$badging"; then die 'a release must not be open to debuggers'; fi
    manifest=$("$tools/aapt2" dump xmltree --file AndroidManifest.xml "$apk")
    if grep -qE 'DemoActivity|TestReminderActivity' <<<"$manifest"; then die 'the parts for tests must not be in a release'; fi
fi
grep -E '^(package|minSdkVersion|targetSdkVersion|uses-permission|native-code)' <<<"$badging"

say 'Contents'
unzip -v "$apk"
echo "Ready: $apk ($(stat -c %s "$apk") bytes)"
