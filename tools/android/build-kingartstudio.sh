#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to an installed Android NDK}"
: "${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK}"
: "${KINGART_KEYSTORE:?Set KINGART_KEYSTORE to the signing keystore}"
: "${KINGART_KEYSTORE_PASSWORD:?Set KINGART_KEYSTORE_PASSWORD}"

android_jar="${ANDROID_JAR:-$ANDROID_HOME/platforms/android-33/android.jar}"
build_tools="${ANDROID_BUILD_TOOLS:-$ANDROID_HOME/build-tools/35.0.0}"
output="${KINGART_OUTPUT:-$PWD/target/kingartstudio-arm64.apk}"
target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
ndk_bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CC_aarch64_linux_android="$ndk_bin/aarch64-linux-android26-clang"
export CXX_aarch64_linux_android="$ndk_bin/aarch64-linux-android26-clang++"
export AR_aarch64_linux_android="$ndk_bin/llvm-ar"
export CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER="$CC_aarch64_linux_android"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-8}"
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-false}"

mkdir -p "$target_dir" "$(dirname "$output")"
stage=$(mktemp -d "$target_dir/kingart-android.XXXXXX")
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage"/{classes,dex,res/drawable,assets}
python3 tools/android/kingart-manifest.py crates/rustudio-android/manifest.yaml "$stage/AndroidManifest.xml"
cp assets/icons/rustudio-512.png "$stage/res/drawable/app_icon.png"
cp api-dump.json "$stage/assets/"

javac --release 11 -classpath "$android_jar" -d "$stage/classes" \
    crates/rustudio-android/java/com/logosforgestudios/rustudio/*.java
mapfile -d '' -t classes < <(find "$stage/classes" -name '*.class' -print0)
"$build_tools/d8" --min-api 26 --lib "$android_jar" --output "$stage/dex" "${classes[@]}"

"$build_tools/aapt2" compile --dir "$stage/res" -o "$stage/resources.zip"
"$build_tools/aapt2" link -I "$android_jar" --manifest "$stage/AndroidManifest.xml" \
    -A "$stage/assets" -o "$stage/base.apk" "$stage/resources.zip"

native_lib="${KINGART_NATIVE_LIB:-}"
if [[ -z "$native_lib" ]]; then
    cargo build --locked -p rustudio-android --target aarch64-linux-android --release
    native_lib="$target_dir/aarch64-linux-android/release/librustudio_android.so"
fi
test -f "$native_lib"
python3 - "$stage" "$native_lib" <<'PY'
from pathlib import Path
import sys
import zipfile

stage, native_lib = map(Path, sys.argv[1:])
with zipfile.ZipFile(stage / "base.apk", "a", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as apk:
    for dex in sorted((stage / "dex").glob("classes*.dex")):
        apk.write(dex, dex.name, compress_type=zipfile.ZIP_STORED)
    apk.write(native_lib, "lib/arm64-v8a/librustudio_android.so")
PY

"$build_tools/zipalign" -P 16 -f 4 "$stage/base.apk" "$stage/aligned.apk"
"$build_tools/apksigner" sign --ks "$KINGART_KEYSTORE" \
    --ks-pass env:KINGART_KEYSTORE_PASSWORD --v4-signing-enabled false --out "$output" "$stage/aligned.apk"
"$build_tools/apksigner" verify --verbose "$output"
"$build_tools/zipalign" -P 16 -c 4 "$output"
ls -lh "$output"
