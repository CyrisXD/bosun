#!/bin/sh
# Build Bosun's patched `msb` for Apple silicon (see README.md), and with `publish` put it on a
# GitHub release of its own. Needs: git, cargo, just, a C compiler, and gh for `publish`.
set -eu

MSB_TAG=v0.9.0-rc.2
LIBKRUN_REV=77cad8a1b7d3c519fe12fd1e1e8dc6b2c5d383a3
BUILD=1
RELEASE="microsandbox-${MSB_TAG#v}-bosun.$BUILD"
ASSET=msb-darwin-aarch64

here=$(cd "$(dirname "$0")" && pwd)
dist="$here/dist"
work="${MSB_WORK:-$here/.work}"

[ "$(uname -s)-$(uname -m)" = "Darwin-arm64" ] || { echo "Build this on a Mac with Apple silicon." >&2; exit 1; }

if [ ! -f "$dist/$ASSET" ] || [ "${1:-}" = "rebuild" ]; then
  mkdir -p "$work" "$dist"
  [ -d "$work/microsandbox" ] || git clone --depth 1 --branch "$MSB_TAG" https://github.com/superradcompany/microsandbox "$work/microsandbox"
  if [ ! -d "$work/libkrun" ]; then
    git clone https://github.com/superradcompany/libkrun "$work/libkrun"
    git -C "$work/libkrun" checkout -q "$LIBKRUN_REV"
    git -C "$work/libkrun" apply "$here/libkrun-balloon-free-pages.patch"
  fi
  # Point microsandbox at the patched libkrun beside it.
  sed -i '' \
    -e "s|^msb_krun = .*|msb_krun = { path = \"$work/libkrun/src/krun\" }|" \
    -e "s|^msb_krun_utils = .*|msb_krun_utils = { path = \"$work/libkrun/src/utils\" }|" \
    "$work/microsandbox/Cargo.toml"
  (cd "$work/microsandbox" && just build-msb release)
  cp "$work/microsandbox/build/msb" "$dist/$ASSET"
fi

"$dist/$ASSET" --version
codesign -d --entitlements - "$dist/$ASSET" 2>&1 | grep -q hypervisor || { echo "msb is not signed with the hypervisor entitlement." >&2; exit 1; }
echo "sha256: $(shasum -a 256 "$dist/$ASSET" | cut -d' ' -f1)"
echo "file:   $dist/$ASSET"

if [ "${1:-}" = "publish" ]; then
  gh release create "$RELEASE" "$dist/$ASSET" "$here/libkrun-balloon-free-pages.patch" "$here/LICENSE" \
    --title "microsandbox ${MSB_TAG#v}, patched for Bosun ($BUILD)" \
    --notes "msb for Apple silicon with memory given back to macOS. The patch and how to build it: third_party/microsandbox in the repo. Apache-2.0." \
    --latest=false
fi
