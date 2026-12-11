# A bot's computer: Chromium with a DevTools (CDP) endpoint and a few common tools.
# Built by the daemon from this file alone (no build context): `docker build -t <tag> - < Dockerfile`.
FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      chromium fonts-liberation fonts-noto-color-emoji ca-certificates \
      curl git jq python3 socat procps \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --home-dir /data --shell /bin/bash bot

# Chromium listens on loopback only; socat makes it reachable on the published port.
# /data is the computer's disk (a volume): the browser profile and the bot's files live there.
RUN printf '%s\n' \
  '#!/bin/sh' \
  'mkdir -p /data/profile /data/work' \
  'rm -f /data/profile/Singleton*' \
  'socat TCP-LISTEN:9223,fork,reuseaddr,bind=0.0.0.0 TCP:127.0.0.1:9222 &' \
  'exec chromium --headless=new --no-sandbox --disable-gpu --disable-dev-shm-usage \' \
  '  --no-first-run --no-default-browser-check --password-store=basic \' \
  '  --remote-debugging-port=9222 --user-data-dir=/data/profile --window-size=1280,800 about:blank' \
  > /usr/local/bin/computer-start && chmod +x /usr/local/bin/computer-start

USER bot
WORKDIR /data/work
EXPOSE 9223
CMD ["/usr/local/bin/computer-start"]
