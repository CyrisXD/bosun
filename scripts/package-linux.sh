#!/bin/sh
# Build the Linux packages in Docker, from this checkout as it is now (uncommitted changes too).
#   sh scripts/package-linux.sh            the chip Docker runs on
#   sh scripts/package-linux.sh x64        or arm64
#   sh scripts/package-linux.sh arm64 test then run the packaged app's test in the container
# Output: apps/desktop/release/ (next to the macOS files). Build caches are kept in Docker volumes.
set -eu
cd "$(dirname "$0")/.."
arch="${1:-$(docker info --format '{{.Architecture}}' | sed 's/aarch64/arm64/;s/x86_64/x64/')}"
test="${2:-}"
docker build -q -t bosun-package docker/package >/dev/null
unpacked="linux-unpacked"; [ "$arch" = arm64 ] && unpacked="linux-arm64-unpacked"
# The sources go in as a copy: the Mac's node_modules and target folders are of no use there.
git ls-files -co --exclude-standard -z | tar --null -T - -cf - 2>/dev/null | docker run --rm -i \
  -v bosun-package-work:/work -v bosun-package-cargo:/opt/cargo/registry \
  -v "$PWD/apps/desktop/release:/out" \
  -e ARCH="$arch" -e TEST="$test" -e UNPACKED="$unpacked" bosun-package sh -euc '
    mkdir -p /work/src && cd /work/src
    # Replace the sources, keep the build folders.
    find . -mindepth 1 -maxdepth 1 ! -name target ! -name node_modules -exec rm -rf {} +
    tar -xf - 
    pnpm install --frozen-lockfile >/dev/null
    node scripts/package.mjs --arch "$ARCH"
    cd apps/desktop/release
    cp -f *.AppImage *.deb latest-linux*.yml bosund-*-linux-*.tar.gz /out/
    if [ -n "$TEST" ]; then
      cd /work/src/apps/desktop
      BOSUN_PACKAGED="$PWD/release/$UNPACKED/bosun-desktop" xvfb-run -a dbus-run-session -- npx playwright test e2e/packaged.spec.ts --retries 0
    fi'
