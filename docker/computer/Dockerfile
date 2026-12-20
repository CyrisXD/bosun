# syntax=docker/dockerfile:1
# A bot's computer is two containers from this one image, with nothing shared between them:
#   - the shell: where the bot's own commands run, with its files on /data;
#   - the desktop: an X display, a window manager and Chromium on screen, which the owner can watch
#     and take over. Its browser profile (logins, cookies) lives on /seat.
# The bot's commands never run in the desktop, so they cannot read the browser's logins, watch the
# keyboard or replace the screen. Nothing on the desktop starts a program for the bot either: no
# terminal, no run dialog, no key bindings.
# Built by the daemon from this file alone (no build context): `docker build -t <tag> - < Dockerfile`.
#
# Nothing in here listens on a network port. The screen (VNC) is a Unix socket and the browser's
# DevTools port is loopback only; the daemon reaches both through `docker exec`.
FROM debian:bookworm-slim

RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      xvfb x11vnc fluxbox xdotool x11-utils x11-xserver-utils imagemagick \
      chromium fonts-liberation fonts-dejavu-core fonts-noto-color-emoji ca-certificates \
      curl git jq python3 socat procps \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --uid 1000 --create-home --home-dir /data --shell /bin/bash bot \
 && mkdir -p /seat /etc/chromium/policies/managed && chown bot:bot /seat \
 && printf '%s\n' '#!/bin/sh' 'exec xsetroot -solid "#111113"' > /usr/bin/fbsetbg && chmod +x /usr/bin/fbsetbg

# What the browser will not open, however it is asked (a tool, the address bar, a link): local
# files and its own settings pages. That keeps its stored logins out of reach of what drives it.
COPY --chmod=644 <<'EOF' /etc/chromium/policies/managed/bosun.json
{
  "URLBlocklist": ["file://*", "chrome://*", "devtools://*", "view-source:*", "javascript://*"],
  "URLAllowlist": ["chrome://newtab", "chrome://new-tab-page", "chrome://downloads"],
  "PasswordManagerEnabled": false,
  "BrowserSignin": 0,
  "SyncDisabled": true,
  "PromotionalTabsEnabled": false,
  "DefaultBrowserSettingEnabled": false
}
EOF

# The container's main program only waits: desktops are started on demand, one per bot.
COPY --chmod=755 <<'EOF' /usr/local/bin/computer-start
#!/bin/sh
mkdir -p /data/work /data/shared /tmp/bosun /tmp/.X11-unix
exec sleep infinity
EOF

# desktop-up <n> <browser profile dir> <home dir>
# Start (or keep) desktop n: display :n, a window manager, a view-only screen socket and Chromium.
# Only run in the desktop container.
COPY --chmod=755 <<'EOF' /usr/local/bin/desktop-up
#!/bin/sh
set -eu
umask 077
N="$1"; PROFILE="$2"; export HOME="$3"
case "$N" in ''|*[!0-9]*) echo "bad display" >&2; exit 64 ;; esac
D=":$N"; RUN=/tmp/bosun; FB="$RUN/fluxbox-$N"
mkdir -p "$RUN" "$PROFILE" "$HOME/Downloads" /tmp/.X11-unix
if ! xdpyinfo -display "$D" >/dev/null 2>&1; then
  rm -f "/tmp/.X$N-lock" "/tmp/.X11-unix/X$N"
  nohup Xvfb "$D" -screen 0 1280x800x24 -nolisten tcp -noreset >"$RUN/xvfb-$N.log" 2>&1 &
  i=0
  until xdpyinfo -display "$D" >/dev/null 2>&1; do
    i=$((i + 1))
    if [ "$i" -gt 100 ]; then echo "the display did not start" >&2; exit 1; fi
    sleep 0.1
  done
fi
export DISPLAY="$D"
if ! pgrep -f "fluxbox -rc $FB/init\$" >/dev/null; then
  # Without ~/.fluxbox, fluxbox copies its default settings (toolbar on) over this file on first start.
  mkdir -p "$FB" "$HOME/.fluxbox"
  printf 'session.configVersion:\t13\nsession.screen0.toolbar.visible:\tfalse\nsession.screen0.workspaces:\t1\nsession.menuFile:\t%s\nsession.appsFile:\t%s\nsession.keyFile:\t%s\n' "$FB/menu" "$FB/apps" "$FB/keys" >"$FB/init"
  # An empty menu and no key bindings: fluxbox's defaults include a run dialog.
  printf '[begin] (Desktop)\n[end]\n' >"$FB/menu"
  : >"$FB/keys"
  printf '[app] (name=chromium)\n  [Deco] {NONE}\n  [Maximized] {yes}\n[end]\n' >"$FB/apps"
  xsetroot -solid '#111113' >/dev/null 2>&1 || true
  nohup fluxbox -rc "$FB/init" >"$RUN/fluxbox-$N.log" 2>&1 &
fi
VIEW="$RUN/view-$N.sock"
if ! pgrep -f "x11vnc .*-unixsock $VIEW( |\$)" >/dev/null; then
  rm -f "$VIEW"
  nohup x11vnc -display "$D" -forever -shared -viewonly -nopw -rfbport 0 -unixsock "$VIEW" -xkb -ncache 0 -quiet >"$RUN/vnc-view-$N.log" 2>&1 &
fi
PORT=$((9222 + N))
if ! pgrep -f -- "--remote-debugging-port=$PORT( |\$)" >/dev/null; then
  rm -f "$PROFILE"/Singleton*
  cd "$HOME"
  # The tabs it had when the computer last stopped come back; a new profile starts on an empty page.
  if [ -n "$(ls -A "$PROFILE/Default/Sessions" 2>/dev/null)" ]; then FIRST="--restore-last-session"; else FIRST="about:blank"; fi
  nohup chromium --no-sandbox --test-type --disable-gpu --disable-dev-shm-usage \
    --no-first-run --no-default-browser-check --password-store=basic \
    --disable-session-crashed-bubble --hide-crash-restore-bubble \
    --window-position=0,0 --window-size=1280,800 --start-maximized \
    --remote-debugging-address=127.0.0.1 --remote-debugging-port=$PORT \
    --user-data-dir="$PROFILE" "$FIRST" >"$RUN/chromium-$N.log" 2>&1 &
fi
i=0
until [ -S "$VIEW" ]; do
  i=$((i + 1))
  if [ "$i" -gt 100 ]; then echo "the screen did not start" >&2; exit 1; fi
  sleep 0.1
done
EOF

# desktop-control <n> on|off
# A second screen socket that accepts the mouse and keyboard. It only exists while the owner holds control.
COPY --chmod=755 <<'EOF' /usr/local/bin/desktop-control
#!/bin/sh
set -eu
N="$1"
case "$N" in ''|*[!0-9]*) echo "bad display" >&2; exit 64 ;; esac
S="/tmp/bosun/control-$N.sock"
case "$2" in
  on)
    if ! pgrep -f "x11vnc .*-unixsock $S( |\$)" >/dev/null; then
      rm -f "$S"
      nohup x11vnc -display ":$N" -forever -shared -nopw -rfbport 0 -unixsock "$S" -xkb -ncache 0 -quiet >"/tmp/bosun/vnc-control-$N.log" 2>&1 &
    fi
    i=0
    until [ -S "$S" ]; do
      i=$((i + 1))
      if [ "$i" -gt 100 ]; then echo "control did not start" >&2; exit 1; fi
      sleep 0.1
    done
    ;;
  off)
    pkill -f "x11vnc .*-unixsock $S( |\$)" || true
    rm -f "$S"
    ;;
  *) echo "on or off" >&2; exit 64 ;;
esac
EOF

# desktop-down <n>: close desktop n. The browser profile and files stay.
COPY --chmod=755 <<'EOF' /usr/local/bin/desktop-down
#!/bin/sh
N="$1"
case "$N" in ''|*[!0-9]*) echo "bad display" >&2; exit 64 ;; esac
PORT=$((9222 + N))
pkill -TERM -f -- "--remote-debugging-port=$PORT( |\$)" || true
i=0
while pgrep -f -- "--remote-debugging-port=$PORT( |\$)" >/dev/null && [ "$i" -lt 30 ]; do i=$((i + 1)); sleep 0.1; done
pkill -KILL -f -- "--remote-debugging-port=$PORT( |\$)" || true
pkill -f "x11vnc .*-unixsock /tmp/bosun/(view|control)-$N.sock( |\$)" || true
pkill -f "fluxbox -rc /tmp/bosun/fluxbox-$N/init\$" || true
pkill -f "Xvfb :$N " || true
rm -f "/tmp/bosun/view-$N.sock" "/tmp/bosun/control-$N.sock" "/tmp/.X$N-lock" "/tmp/.X11-unix/X$N"
exit 0
EOF

USER bot
ENV HOME=/data
WORKDIR /data/work
CMD ["/usr/local/bin/computer-start"]
