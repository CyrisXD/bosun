#!/bin/sh
# Renders og.png and the PNG icons from og/*.html with a headless Chromium (Playwright's).
set -eu
cd "$(dirname "$0")/.."
B=$(find ~/Library/Caches/ms-playwright -name chrome-headless-shell -type f | sort | tail -1)
python3 -m http.server 8799 --bind 127.0.0.1 >/dev/null 2>&1 & P=$!
trap 'kill $P' EXIT
sleep 1
shot() { "$B" --hide-scrollbars --window-size="$1" --virtual-time-budget=3000 --screenshot="$2" "http://127.0.0.1:8799/og/$3" 2>/dev/null; }
shot 1200,630 public/og.png og.html
shot 180,180 public/apple-touch-icon.png icon.html
shot 192,192 public/icon-192.png icon.html
