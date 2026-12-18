#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
: "${ANDROID_NDK_HOME:?Set ANDROID_NDK_HOME to Android NDK r29}"
revision=17533b124c225c9090ef1de5cd2ee201e8c398e8
version=2025.11.1
source_dir="${KINGART_CLOUDFLARED_SOURCE:-$PWD/target/cloudflared-$version}"
output_dir="${KINGART_NATIVE_DIR:-$PWD/target/kingart-native}"
go_tool="${KINGART_GO:-go}"
if [[ ! -f "$source_dir/go.mod" ]]; then
    mkdir -p "$source_dir"
    git -C "$source_dir" init -q
    git -C "$source_dir" fetch --depth 1 https://github.com/cloudflare/cloudflared.git "$revision"
    git -C "$source_dir" checkout -q --detach FETCH_HEAD
fi
test "$(git -C "$source_dir" rev-parse HEAD)" = "$revision"
test -z "$(git -C "$source_dir" status --porcelain)"
test "$#" -gt 0
compiler="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/linux-x86_64/bin"
for abi in "$@"; do
    case "$abi" in
        arm64-v8a) arch=arm64; driver=aarch64-linux-android ;;
        armeabi-v7a) arch=arm; driver=armv7a-linux-androideabi ;;
        x86_64) arch=amd64; driver=x86_64-linux-android ;;
        x86) arch=386; driver=i686-linux-android ;;
        *) echo "Unsupported ABI: $abi" >&2; exit 2 ;;
    esac
    mkdir -p "$output_dir/$abi"
    (cd "$source_dir" && GOTOOLCHAIN=local GOOS=android GOARCH="$arch" GOARM=7 CGO_ENABLED=1 \
        CC="$compiler/${driver}26-clang" CXX="$compiler/${driver}26-clang++" \
        "$go_tool" build -mod=vendor -buildmode=pie -trimpath \
        -ldflags "-s -w -X main.Version=$version" \
        -o "$output_dir/$abi/libcloudflared.so" ./cmd/cloudflared)
    cp "$source_dir/LICENSE" "$output_dir/$abi/cloudflared-LICENSE"
done
