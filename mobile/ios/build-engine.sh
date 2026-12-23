#!/bin/sh
# Called by Xcode. Builds the engine for the platform being built.
set -e
export PATH="$HOME/.cargo/bin:$PATH"
cd "$(dirname "$0")/../.."
P=${PLATFORM_NAME:-iphoneos}
OUT="mobile/ios/build/$P"; mkdir -p "$OUT"
unset SDKROOT
libs=
for a in ${ARCHS:-arm64}; do
  case "$P-$a" in
    iphoneos-arm64) t=aarch64-apple-ios ;;
    iphonesimulator-arm64) t=aarch64-apple-ios-sim ;;
    iphonesimulator-x86_64) t=x86_64-apple-ios ;;
    *) echo "no engine for $P $a" >&2; exit 1 ;;
  esac
  rustup target add $t
  IPHONEOS_DEPLOYMENT_TARGET=15.0 cargo build --release -p hamsaye-mobile --target $t
  libs="$libs target/$t/release/libhamsaye_mobile.a"
done
lipo -create $libs -output "$OUT/libhamsaye_mobile.a"
