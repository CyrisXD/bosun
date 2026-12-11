# Phone app trial: Capacitor or native

Two apps were built against the same daemon and measured the same way:

- **Capacitor** (`apps/mobile`): the whole phone app in Vue, reusing the desktop's packages.
- **Native** (`apps/ios-native`): a SwiftUI spike with pairing by pasted link, Home and Chat only.

Short version: both are smooth in the simulator. Native starts in about half the time and uses
about a sixth of the memory. Capacitor is already the whole app and shares every block with the
desktop. **Recommendation: go on with Capacitor**, and keep the native spike as the fallback if a
real phone shows a problem the simulator could not. The reasons and the open risks are at the end.

## How it was measured

- iPhone 18 Pro simulator, iOS 27, on this Mac. Release builds of both apps, signed to run locally.
- One test daemon with the fake agent and the same seeded data for both (14 bots, a project, a
  group, two open cards, a 500-message chat with a table in every tenth message and a decision
  card in every twentieth). Each app got a fresh daemon and ran the same script
  (`apps/mobile/src/trial.ts`, `apps/ios-native/Sources/Trial.swift`); a collector on the Mac
  wrote down the timings (`apps/mobile/scripts/trial.mjs`). Raw marks: `docs/trial/*.jsonl`.
- Frame times are from `requestAnimationFrame` (Capacitor) and `CADisplayLink` (native), both on
  the main thread. The simulator draws at 60 frames a second, so a frame is 16.7 ms.

What this does **not** show:
- **No real phone.** A simulator runs on the Mac's processor. Treat every number as "no problem
  found", not as what a phone will do.
- **No finger.** Scrolling and typing were driven by code, because the tool that taps the
  simulator needed an approval and nobody was there. Code-driven scrolling moves the list on the
  main thread every frame, which is harder on a web view than a real flick (iOS scrolls web
  content off the main thread), so the Capacitor scroll numbers are the pessimistic ones.
- `xctrace` was not used.

## Numbers

| | Capacitor | Native |
|---|---|---|
| Cold start to Home showing data (5 runs) | **1.03 s** (1.00 to 1.04) | **0.58 s** (0.54 to 0.60) |
| Home to a short chat, first time | 24 ms | 119 ms |
| Home to the same chat again | 13 ms | 58 ms |
| Home to the 500-message chat (newest 60 shown) | 30 ms | 49 ms |
| Scroll up through all 500 messages, older pages loading on the way | 1,252 frames, worst 25 ms, none over 34 ms | 1,029 frames, worst 16.7 ms, none over 34 ms |
| Scroll back down through all 500 | 1,208 frames, worst 18 ms, none over 34 ms | 985 frames, worst 33 ms (one), none over 34 ms |
| Long reply streaming in (1,300 words in 3.2 s, 577 pieces): piece on the socket to on screen | median 13 ms, 95% under 20 ms, worst 21 ms | median 14 ms, 95% under 20 ms, worst 32 ms |
| Frames while it streams | 181 frames, median 18 ms, worst 22 ms, none over 34 ms | 189 frames, median 16.7 ms, worst 33 ms, none over 34 ms |
| Typing 64 characters with the keyboard open | 243 frames, worst 19 ms, none over 34 ms | 225 frames, worst 44 ms, 3 over 34 ms (three more runs: worst 39 to 49 ms, 1 to 7 over 34 ms) |
| Memory after opening 10 chats | **238 MB** (app 27, web content 163, GPU 38, network 10) | **36 MB** |
| App size (simulator build) | 8.4 MB (6.1 MB of it the web build) | 1.3 MB |
| Back after 1 minute in the background | told 0.15 s after the tap, data fresh at 0.18 s | told 0.61 s after the tap, data fresh at 0.64 s |

How to read some of these:
- **Opening a chat.** The native times include the first frame of the system's slide-in, which
  then runs for about a third of a second. The Capacitor app has no transition: the chat is
  simply there. So Capacitor is quicker to show a chat, and native feels more like iOS.
- **Streaming.** Both draw text once per frame, so a piece waits at most a frame. Capacitor's
  frames ran a little long while streaming (median 18 ms, about 55 a second) because each frame
  re-renders the Markdown of the growing reply; it never dropped one.
- **Typing.** The native text field had a slightly long frame for most characters and a few
  long ones. It is not the chat redrawing: moving the composer into its own view changed
  nothing. The cause was not found; it may be the simulator's keyboard. Worth a look on a phone.
- **Keyboard.** Capacitor made room 0.11 s after focus (it reacts when the keyboard starts to
  move); native reported the keyboard fully up after 0.68 s. These are different moments, not a
  difference in speed. In both the composer sits on the keyboard with no gap
  (`m17-capacitor-keyboard.png`, `m17-native-keyboard.png`).
- **Coming back.** In the simulator the socket was still open after a minute in both apps, so
  this measured "notice and re-read", not a reconnect. The gap between the two is when each is
  told it is in front (the web page hears earlier than SwiftUI's scene phase); both re-read in
  about 25 ms. A real phone usually closes the socket; both apps then reconnect and read
  everything again. That path was not measured here.
- **Memory.** A web view is three extra processes. iOS counts them separately from the app, but
  they are the first thing it reclaims when the phone is short of memory, and then the page
  reloads when the owner comes back.

## Side by side

The same chat (a status report and an open decision card):

| Capacitor | Native |
|---|---|
| ![Capacitor chat](screenshots/m17-capacitor-chat.png) | ![Native chat](screenshots/m17-native-chat.png) |

The Capacitor chat draws the chart and the pull request; the spike shows a placeholder for every
block beyond text, tables and decisions.

## What was worse in each

**Capacitor**
- Memory: 238 MB against 36 MB.
- Starts in a second instead of half a second.
- No swipe from the left edge to go back, and no slide between screens. Back is a button.
- The keyboard needed work that iOS does for a native app: a plugin to hide the web form bar,
  hand-made room for the keyboard, and the first attempt broke when the plugin was added.
- Text selection, long-press menus and scroll physics are the web view's. Close, not identical.
- A failure that only showed natively: an unsigned build could not use the Keychain. The web
  tests (Chromium, `localStorage`) cannot see that class of bug.

**Native**
- It is a second app. Every block the desktop can draw has to be written again in Swift, and
  again each time one changes. The spike draws 3 of 17 kinds (and tool steps as one line).
- SwiftUI has no full Markdown: only inline styles. Headings, lists and code are split by hand
  here; tables inside Markdown, nested lists and syntax colours are not done.
- The chat list needs the flipped-scroll trick to stay pinned to the newest message.
- Typing showed long frames (above).
- No tests. The Capacitor app is covered by Playwright against a real daemon.

## How much code

| | Lines |
|---|---|
| Capacitor app, all 8 screens (without the trial script) | 1,565 of Vue and TypeScript |
| …of that, what the spike also covers (pairing, Home, Chat, store, components) | 1,068 |
| Shared with the desktop and reused as is (`packages/client`, `packages/ui`) | 1,880 |
| Native spike: 3 screens, 3 block kinds, its own protocol client (without the trial script) | 1,268 of Swift |

So for the same three screens the spike is a little more code than the Capacitor app, and it
could not reuse the 1,880 lines that carry the protocol types, the 17 blocks and the bot face.

## What a full native app would cost

An estimate, not a measurement. To match the Capacitor app as it is today:

| Part | Rough size |
|---|---|
| The other 13 block kinds (chart, pull request, worker, diff, image, approval, vault, budget, item, bot message, routine event, attachment, error) and tool steps | 1,200 to 1,500 lines |
| Markdown done properly (a library, or tables, nested lists and code colours by hand) | 300 to 600 |
| Project, worker diff and terminal screens | about 700 |
| Usage and Settings, several hosts | about 700 |
| QR scan, photo attach, `@` mentions, banner and badge, light theme | about 500 |
| The bot face's other nine states | about 300 |
| Tests (XCUITest against the test daemon) | about 800 |

About 5,000 to 6,000 lines of Swift on top of the spike: three to five weeks for one person.
After that, every change to a block or a screen is made twice.

## Recommendation

Go on with **Capacitor**.
- It is the whole app now, and nothing measured here says it is too slow: no dropped frames
  while scrolling 500 messages, streaming or typing.
- One codebase for blocks and protocol matters more to this project than half a second at start.
- What native does better (memory, start, the iOS feel of navigation) is real but not what
  decides whether the owner can check on bots from the phone.

Do these next, in this order, and let them decide whether the answer holds:
1. Put the Capacitor app on a real phone (needs an Apple developer team for signing) and use it
   for a few days over Tailscale. Watch three things: scrolling by finger in a long chat, typing,
   and how often iOS throws the page away in the background.
2. Add the swipe-back gesture and a short slide between screens. It is the most visible gap.
3. Push notifications (`docs/MOBILE.md`). The part that handles a notification is Swift in
   either case, so this is also the cheapest way to learn how much native the app needs.

Switch to native only if step 1 shows the web view being killed often enough to annoy, or a
finger finds jank the simulator did not. If that happens the spike is a working start: its
protocol client and chat list would be kept.

Both apps stay in the repo. Nothing was deleted.
