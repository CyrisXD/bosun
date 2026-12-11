#!/bin/sh
# Builds the native spike for the iOS simulator. No signing with an account, no device.
#
#   sh scripts/build.sh          write the Xcode project from project.yml (needs xcodegen) and build
#   sh scripts/build.sh run      the same, then install and start it on a simulator
#
# DEVICE picks the simulator (default "iPhone 18 Pro"); CONFIG the build (default Release).
set -eu
cd "$(dirname "$0")/.."
DEVICE="${DEVICE:-iPhone 18 Pro}"
CONFIG="${CONFIG:-Release}"

if command -v xcodegen >/dev/null; then xcodegen generate --quiet; fi
# "-" signs the app to run on this Mac only, which the simulator needs for the Keychain.
xcodebuild -project BosunNative.xcodeproj -scheme BosunNative -configuration "$CONFIG" \
  -sdk iphonesimulator -destination "platform=iOS Simulator,name=$DEVICE" \
  -derivedDataPath DerivedData CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= -quiet build
APP="DerivedData/Build/Products/$CONFIG-iphonesimulator/BosunNative.app"
echo "built $APP ($(du -sh "$APP" | cut -f1))"

if [ "${1:-}" = "run" ]; then
  xcrun simctl bootstatus "$DEVICE" -b >/dev/null
  xcrun simctl install "$DEVICE" "$APP"
  xcrun simctl launch "$DEVICE" dev.bosun.native
fi
