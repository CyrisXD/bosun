#!/bin/sh
# Build the launch page image on the Dokploy host, then press Deploy on "Launch page" in Dokploy
# (project Bosun), or run compose-deploy through the Dokploy MCP.
set -eu
# The Dokploy host, as user@address (its Tailscale address); kept out of the repo.
HOST="${BOSUN_DEPLOY_HOST:?set BOSUN_DEPLOY_HOST to user@address of the Dokploy host}"
cd "$(dirname "$0")"
node --test --no-warnings
rsync -a --delete --exclude .data --exclude node_modules ./ "$HOST":/opt/bosun-landing/
ssh "$HOST" 'docker build -q -t bosun-landing:latest /opt/bosun-landing'
echo "Image built. Now redeploy \"Launch page\" in Dokploy."
