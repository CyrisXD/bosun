# Bosun on the phone

Two phone apps exist as a trial (see `docs/MOBILE-TRIAL.md` for the numbers and the recommendation):

- `apps/mobile`: Capacitor + Vue, the whole phone app. Reuses `packages/client` and `packages/ui`.
- `apps/ios-native`: a SwiftUI spike of pairing, Home and Chat only.

Both talk to the same daemons as the desktop app, over the same protocol (`docs/PROTOCOL.md`),
with their own device token from a pairing link. There is no server in between.

## Run it

```
# the web build in a browser (uses localStorage instead of the Keychain)
pnpm --filter mobile dev

# the iOS simulator (needs Xcode; no Apple account)
sh apps/mobile/scripts/ios-build.sh run        # Capacitor app
sh apps/ios-native/scripts/build.sh run        # native spike (needs xcodegen to regenerate the project)

# tests: Playwright at 390×844 against a test daemon with the fake agent
pnpm e2e:mobile
```

Pair: on the Mac, start the daemon so the phone can reach it (`BOSUN_BIND=0.0.0.0`; with only
the Tailscale address the desktop app and `bosun` on the Mac cannot reach it),
open Settings > Hosts in the desktop app, make a pairing link, and scan its QR code or paste it
in the phone app. In the simulator the Mac is `127.0.0.1`.

Not done: a real phone. That needs an Apple developer team for signing, which this run did not use.

## What the phone app does

- **Home**: Needs you (cards and items waiting for the owner, a worker's permission requests and
  questions among them), Projects (manager face, live worker count, "Needs you" when the manager
  or one of its workers waits), then the host's sections as the owner arranged them on the Mac
  (`side.get`) as a strip of chips (icon, name, count or amber dot); the picked one (remembered on
  the phone) shows below, folders show as small headings
  with their rows under them, in the owner's Manual order. The phone does not edit them. Pull to
  refresh; updates live.
- **Chat**: streaming replies, every block the desktop draws, cards answered with one tap, `@`
  for a group's members, a photo from the library or camera as an attachment.
- **Project**: workers (state, branch, +/−, files not committed), open pull requests with their
  checks, items. Per worker: everything it changed as one read-only diff, and its terminal as
  text that refreshes.
- **Usage**: this month, today, budget bars, per bot, OpenRouter balance.
- **Settings**: hosts (state, remove, add), theme.
- A banner and a badge on Home when a card arrives while the app is open.

Not on the phone on purpose: editing files, committing, creating bots or projects, bot settings.

## Network and storage

- Plain `ws://` over Tailscale. iOS only allows that where the app's `Info.plist` says so, and
  it says: the Tailscale address range `100.64.0.0/10`, names under `ts.net`, and `127.0.0.1`
  (the simulator). Everything else must be TLS. Why and the exact keys: `docs/DECISIONS.md`.
- The hosts and this phone's tokens are kept in the iOS Keychain. Nothing else is stored.

## Push notifications (designed, not built)

The app only knows about a new card while it is open. Telling a locked phone needs Apple's push
service (APNs), and APNs needs two things this project does not have yet: an Apple developer
account (for the app's push entitlement and a signing key) and something that is always online to
send the push. The owner's Mac is the natural sender; a relay is only needed if the Mac should
not hold the APNs key.

**What should push**: a new card (decision, approval, vault, budget) and an item that
becomes "needs you". Not chat replies, not worker progress: the phone is for what needs the owner.

**Path A: the daemon sends (recommended first).**
1. The app asks for notification permission and gets a device token from APNs.
2. It gives it to each paired host: `device.push_register {apns_token, environment}` (new RPC;
   stored with the device row; `device.push_unregister` on remove; dropped on revoke).
3. The owner puts an APNs auth key (`.p8`, key id, team id) in the vault on the Mac once.
4. When a card is posted, the daemon signs a JWT with that key and posts to
   `api.push.apple.com/3/device/<token>` over HTTP/2: title "Ada needs you", body the card's
   question, `thread-id` the chat, and in the payload only `{host_id, chat_id, card_id}`.
5. Tapping it opens the app on that chat. Decision cards can carry their options as notification
   actions (a category per card kind), answered through a background `card.answer`.
6. When a card is answered elsewhere, a silent push removes the notification.

Good: no new server, the card's text never leaves the owner's machines and Apple. Cost: every
host needs the key, and a Mac that is asleep sends nothing (it also runs no bots then).

**Path B: a relay.** A tiny service holds the APNs key; daemons post `{device, title, body}` to
it with a per-install secret. Good when the key should not sit on every host, or for other
people's installs later. Cost: a server to run, and the text passes through it (it can be
end-to-end encrypted with a key from pairing and decrypted by a notification service extension).

**Either way**
- The payload carries ids, never secrets; vault cards say "Ada asks to use a login", not which.
- Android would use FCM the same way; it is out of scope.
- A local stopgap that needs no account: while the app is in the foreground or recently
  backgrounded it can post local notifications from the socket. iOS suspends the socket within
  about 30 seconds of leaving the app, so this does not replace push.

**Order of work**: Apple developer account and signing → the app on a real phone → path A with
a sandbox APNs key → notification actions → decide on a relay.
