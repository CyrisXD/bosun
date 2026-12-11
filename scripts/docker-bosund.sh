#!/bin/sh
# Build the bosund image. Default: this machine's chip, loaded into Docker as bosun/bosund.
#   scripts/docker-bosund.sh            # this machine
#   scripts/docker-bosund.sh multi      # linux/amd64 + linux/arm64 (checks both build; nothing is pushed)
set -eu
cd "$(dirname "$0")/.."
if [ "${1:-}" = "multi" ]; then
  exec docker buildx build --platform linux/amd64,linux/arm64 -f docker/bosund/Dockerfile -t bosun/bosund .
fi
exec docker build -f docker/bosund/Dockerfile -t bosun/bosund .
