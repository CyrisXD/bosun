#!/bin/sh
# Builds the phone app for the iOS simulator. No signing, no device, no App Store.
#
#   sh scripts/ios-build.sh            build the web app, sync it into ios/, build App.app
#   sh scripts/ios-build.sh run        the same, then install and start it on a simulator
#
# DEVICE picks the simulator (default "iPhone 18 Pro"); CONFIG the build (default Release).
# The built app is at ios/DerivedData/Build/Products/<CONFIG>-iphonesimulator/App.app.
set -eu
cd "$(dirname "$0")/.."
DEVICE="${DEVICE:-iPhone 18 Pro}"
CONFIG="${CONFIG:-Release}"

pnpm exec vite build
pnpm exec cap sync ios
xcodebuild -project ios/App/App.xcodeproj -scheme App -configuration "$CONFIG" \
  -sdk iphonesimulator -destination "platform=iOS Simulator,name=$DEVICE" \
  -derivedDataPath ios/DerivedData CODE_SIGN_IDENTITY=- DEVELOPMENT_TEAM= -quiet build
APP="ios/DerivedData/Build/Products/$CONFIG-iphonesimulator/App.app"
echo "built $APP ($(du -sh "$APP" | cut -f1))"

if [ "${1:-}" = "run" ]; then
  xcrun simctl bootstatus "$DEVICE" -b >/dev/null
  xcrun simctl install "$DEVICE" "$APP"
  xcrun simctl launch "$DEVICE" dev.bosun.mobile
fi
