#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

target_dir="${CARGO_TARGET_DIR:-$PWD/target}"
abi_dir="${KINGART_NATIVE_DIR:-$target_dir/kingart-native}"
if (( $# == 0 )); then
    set -- arm64-v8a
fi
variant="$1"
if (( $# > 1 )); then
    variant=universal
fi
output="${KINGART_OUTPUT:-$target_dir/kingartstudio-$variant.apk}"
export CARGO_PROFILE_RELEASE_CODEGEN_UNITS="${CARGO_PROFILE_RELEASE_CODEGEN_UNITS:-8}"
export CARGO_PROFILE_RELEASE_LTO="${CARGO_PROFILE_RELEASE_LTO:-false}"

if [[ -n "${KINGART_NATIVE_LIB:-}" && $# != 1 ]]; then
    echo "KINGART_NATIVE_LIB can only be used with one ABI." >&2
    exit 2
fi

declare -A seen
native_libraries=()
cloudflared=()
for abi in "$@"; do
    case "$abi" in
        arm64-v8a) triple=aarch64-linux-android; driver=aarch64-linux-android ;;
        armeabi-v7a) triple=armv7-linux-androideabi; driver=armv7a-linux-androideabi ;;
        x86_64) triple=x86_64-linux-android; driver=x86_64-linux-android ;;
        x86) triple=i686-linux-android; driver=i686-linux-android ;;
        *) echo "Unsupported ABI: $abi" >&2; exit 2 ;;
    esac
    if [[ -v "seen[$abi]" ]]; then
        echo "ABI specified twice: $abi" >&2
        exit 2
    fi
    seen[$abi]=1

    native_lib="${KINGART_NATIVE_LIB:-$abi_dir/$abi/librustudio_android.so}"
    if [[ "${KINGART_USE_PREBUILT:-0}" == 1 || -n "${KINGART_NATIVE_LIB:-}" ]]; then
        test -s "$native_lib" || { echo "Missing $abi library: $native_lib" >&2; exit 1; }
    else
        : "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to an installed Android NDK}"
        ndk_bin="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
        lower="${triple//-/_}"
        upper="${lower^^}"
        extra=()
        if [[ "$abi" == armeabi-v7a ]]; then
            extra+=("CARGO_TARGET_${upper}_RUSTFLAGS=${CARGO_TARGET_ARMV7_LINUX_ANDROIDEABI_RUSTFLAGS:-} -C target-feature=+vfp3,+neon")
        fi
        env \
            "CC_$lower=$ndk_bin/${driver}26-clang" \
            "CXX_$lower=$ndk_bin/${driver}26-clang++" \
            "AR_$lower=$ndk_bin/llvm-ar" \
            "CARGO_TARGET_${upper}_LINKER=$ndk_bin/${driver}26-clang" \
            "${extra[@]}" \
            cargo build --locked -p rustudio-android --target "$triple" --release
        mkdir -p "$(dirname "$native_lib")"
        cp "$target_dir/$triple/release/librustudio_android.so" "$native_lib"
    fi
    python3 - "$abi" "$native_lib" <<'PY'
from pathlib import Path
import struct
import sys

abi, library = sys.argv[1:]
expected = {"arm64-v8a": (2, 183), "armeabi-v7a": (1, 40), "x86_64": (2, 62), "x86": (1, 3)}
with Path(library).open("rb") as file:
    header = file.read(20)
if (len(header) != 20 or header[:4] != b"\x7fELF" or header[5] != 1
        or (header[4], struct.unpack_from("<H", header, 18)[0]) != expected[abi]):
    raise SystemExit(f"{library} is not an ELF library for {abi}")
PY
    native_libraries+=("$abi" "$native_lib")
    if [[ "${KINGART_WITH_CLOUDFLARED:-0}" == 1 ]]; then
        helper="$abi_dir/$abi/libcloudflared.so"
        test -s "$helper" && test -s "$abi_dir/$abi/cloudflared-LICENSE"
        cloudflared+=("$abi" "$helper")
        license="$abi_dir/$abi/cloudflared-LICENSE"
    fi
done

if [[ "${KINGART_NATIVE_ONLY:-0}" == 1 ]]; then
    exit 0
fi

: "${ANDROID_HOME:?Set ANDROID_HOME to the Android SDK}"
: "${KINGART_KEYSTORE:?Set KINGART_KEYSTORE to the signing keystore}"
: "${KINGART_KEYSTORE_PASSWORD:?Set KINGART_KEYSTORE_PASSWORD}"
android_jar="${ANDROID_JAR:-$ANDROID_HOME/platforms/android-33/android.jar}"
build_tools="${ANDROID_BUILD_TOOLS:-$ANDROID_HOME/build-tools/35.0.0}"
mkdir -p "$target_dir" "$(dirname "$output")"
stage=$(mktemp -d "$target_dir/kingart-android.XXXXXX")
trap 'rm -rf "$stage"' EXIT

mkdir -p "$stage"/{classes,dex,res/drawable,assets}
python3 tools/android/kingart-manifest.py crates/rustudio-android/manifest.yaml "$stage/AndroidManifest.xml"
cp assets/icons/kingartstudio-512.png "$stage/res/drawable/app_icon.png"
cp api-dump.json "$stage/assets/"
if [[ -n "${license:-}" ]]; then
    cp "$license" "$stage/assets/cloudflared-LICENSE"
fi

javac --release 11 -classpath "$android_jar" -d "$stage/classes" \
    crates/rustudio-android/java/com/logosforgestudios/rustudio/*.java
mapfile -d '' -t classes < <(find "$stage/classes" -name '*.class' -print0)
"$build_tools/d8" --min-api 26 --lib "$android_jar" --output "$stage/dex" "${classes[@]}"

"$build_tools/aapt2" compile --dir "$stage/res" -o "$stage/resources.zip"
"$build_tools/aapt2" link -I "$android_jar" --manifest "$stage/AndroidManifest.xml" \
    -A "$stage/assets" -o "$stage/base.apk" "$stage/resources.zip"

python3 - "$stage" "${native_libraries[@]}" -- "${cloudflared[@]}" <<'PY'
from pathlib import Path
import sys
import zipfile

stage = Path(sys.argv[1])
with zipfile.ZipFile(stage / "base.apk", "a", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as apk:
    for dex in sorted((stage / "dex").glob("classes*.dex")):
        apk.write(dex, dex.name, compress_type=zipfile.ZIP_STORED)
    separator = sys.argv.index("--")
    for args, filename in [(sys.argv[2:separator], "librustudio_android.so"),
                           (sys.argv[separator + 1:], "libcloudflared.so")]:
        for abi, library in zip(args[::2], args[1::2]):
            apk.write(library, f"lib/{abi}/{filename}")
PY

"$build_tools/zipalign" -P 16 -f 4 "$stage/base.apk" "$stage/aligned.apk"
"$build_tools/apksigner" sign --ks "$KINGART_KEYSTORE" \
    --ks-pass env:KINGART_KEYSTORE_PASSWORD --v4-signing-enabled false --out "$output" "$stage/aligned.apk"
"$build_tools/apksigner" verify --verbose "$output"
"$build_tools/zipalign" -P 16 -c 4 "$output"
ls -lh "$output"
