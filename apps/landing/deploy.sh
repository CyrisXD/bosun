#!/bin/sh
# Build the launch page image on the Dokploy host, then press Deploy on "Launch page" in Dokploy
# (project Bosun), or run compose-deploy through the Dokploy MCP.
set -eu
cd "$(dirname "$0")"
node --test --no-warnings
rsync -a --delete --exclude .data --exclude node_modules ./ root@100.95.39.37:/opt/bosun-landing/
ssh root@100.95.39.37 'docker build -q -t bosun-landing:latest /opt/bosun-landing'
echo "Image built. Now redeploy \"Launch page\" in Dokploy."
