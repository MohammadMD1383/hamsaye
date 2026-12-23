#!/bin/sh
# Builds the engine for Android. Needs ANDROID_NDK_HOME, Rust, and the interface built with `npm --prefix ui run build`.
set -e
cd "$(dirname "$0")/../.."
: "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
case "$(uname -s)" in Darwin) H=darwin-x86_64 ;; *) H=linux-x86_64 ;; esac
B="$ANDROID_NDK_HOME/toolchains/llvm/prebuilt/$H/bin"
export RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384"
for t in ${TARGETS:-aarch64-linux-android armv7-linux-androideabi x86_64-linux-android}; do
  case $t in
    aarch64*) abi=arm64-v8a cc=aarch64-linux-android26-clang ;;
    armv7*) abi=armeabi-v7a cc=armv7a-linux-androideabi26-clang ;;
    x86_64*) abi=x86_64 cc=x86_64-linux-android26-clang ;;
  esac
  rustup target add "$t" >/dev/null 2>&1 || true
  u=$(echo "$t" | tr a-z- A-Z_); l=$(echo "$t" | tr - _)
  export "CARGO_TARGET_${u}_LINKER=$B/$cc" "CC_$l=$B/$cc" "AR_$l=$B/llvm-ar"
  cargo build --release -p hamsaye-mobile --target "$t"
  mkdir -p "mobile/android/app/src/main/jniLibs/$abi"
  cp "target/$t/release/libhamsaye_mobile.so" "mobile/android/app/src/main/jniLibs/$abi/"
done
