// The trial's script (docs/MOBILE-TRIAL.md), the native twin of apps/mobile/src/trial.ts. It only
// runs when the app is started with BOSUN_TRIAL_URL set (the collector on the Mac). It asks the
// collector what to do: pair, report when Home shows data, or walk the measured path.
import Foundation
import QuartzCore
import UIKit

@MainActor
enum Trial {
    struct Hooks {
        let scrollTo: (CGFloat) -> Void
        let focus: () -> Void
        let type: (Character) -> Void
        let typed: () -> Int
    }

    static let url = ProcessInfo.processInfo.environment["BOSUN_TRIAL_URL"]
    static var hooks: Hooks?
    static var scroll = ScrollInfo()
    private static let started = CACurrentMediaTime()
    private static var arrivals: [Double] = []
    private static var shown: [[Double]] = []
    private static var waits: [Double] = []
    private static var streaming = false
    private static var afterCommit: [CheckedContinuation<Void, Never>] = []
    private static var observing = false

    static func mark(_ name: String, _ data: [String: Any] = [:]) {
        guard let url, let to = URL(string: url) else { return }
        var body = data
        body["app"] = "native"
        body["mark"] = name
        body["t"] = Int((CACurrentMediaTime() - started) * 1000)
        body["wall"] = Int(Date().timeIntervalSince1970 * 1000)
        var req = URLRequest(url: to)
        req.httpMethod = "POST"
        req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        URLSession.shared.dataTask(with: req).resume()
    }

    /// A piece of streamed text came off the socket.
    static func textIn() {
        if streaming { arrivals.append(CACurrentMediaTime()) }
    }

    /// The frame's text went into the views; it counts as shown once that frame's drawing is handed over.
    static func flushed() {
        guard streaming, !arrivals.isEmpty else { return }
        shown.append(arrivals)
        arrivals = []
    }

    /// Runs after Core Animation has committed the frame's changes (its own observer runs at 2,000,000).
    private static func observe() {
        guard !observing else { return }
        observing = true
        let observer = CFRunLoopObserverCreateWithHandler(nil, CFRunLoopActivity.beforeWaiting.rawValue, true, 2_500_000) { _, _ in
            MainActor.assumeIsolated {
                let now = CACurrentMediaTime()
                for batch in shown { for t in batch { waits.append((now - t) * 1000) } }
                shown = []
                let waiting = afterCommit
                afterCommit = []
                for c in waiting { c.resume() }
            }
        }
        CFRunLoopAddObserver(CFRunLoopGetMain(), observer, .commonModes)
    }

    /// Resumes once the next frame has been drawn (as far as the app can tell).
    static func painted() async {
        await Frames.shared.frame()
        await withCheckedContinuation { afterCommit.append($0) }
    }

    private static func sleep(_ ms: Int) async {
        try? await Task.sleep(for: .milliseconds(ms))
    }

    private static func until(_ seconds: Double = 20, _ ok: () -> Bool) async {
        let end = CACurrentMediaTime() + seconds
        while !ok(), CACurrentMediaTime() < end { await sleep(16) }
    }

    private static func stats(_ deltas: [Double]) -> [String: Any] {
        let sorted = deltas.dropFirst().sorted()
        let r = { (v: Double) in (v * 10).rounded() / 10 }
        return [
            "n": sorted.count,
            "worst": r(sorted.last ?? 0),
            "median": r(sorted.isEmpty ? 0 : sorted[sorted.count / 2]),
            "over17": sorted.filter { $0 > 17.5 }.count,
            "over33": sorted.filter { $0 > 34 }.count,
        ]
    }

    static func start(_ store: Store) {
        guard let url, let next = URL(string: "\(url)/next?app=native") else { return }
        observe()
        Task { @MainActor in
            guard let (data, _) = try? await URLSession.shared.data(from: next),
                  let plan = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let step = plan["step"] as? String
            else { return }
            if step == "pair", let link = plan["link"] as? String {
                // The Keychain outlives a reinstall in the simulator: drop what an earlier run left.
                if store.paired { store.forget() }
                try? await store.pair(link: link)
                mark("paired")
            }
            await until { store.paired && store.loaded }
            await painted()
            mark("home-data", ["bots": store.bots.count])
            if step == "run" { await walk(store) }
            if step == "chat" { _ = await open(store, "Ada") }
            if step == "type" { await typing(store) }
        }
    }

    private static func open(_ store: Store, _ name: String) async -> Int {
        guard let bot = store.bots.first(where: { $0.name == name }) else { return -1 }
        hooks = nil
        let t0 = CACurrentMediaTime()
        store.open(ChatRoute(chatId: bot.chat_id, botId: bot.id, title: bot.name))
        let chat = store.chat(bot.chat_id)
        await until { chat.loaded }
        await painted()
        let ms = Int((CACurrentMediaTime() - t0) * 1000)
        // The push slides in over about a third of a second; let it finish before the next step.
        await until(3) { hooks != nil }
        await sleep(500)
        return ms
    }

    private static func back(_ store: Store) async {
        if !store.path.isEmpty { store.path.removeLast() }
        await sleep(600)
    }

    /// The same 1,300 words of markdown the Capacitor app asks for.
    private static func longReply() -> String {
        var parts: [String] = []
        for i in 1...12 {
            parts.append("## Part \(i)")
            parts.append("The build for part \(i) went through the usual steps: fetch, compile, test and package. Nothing here is new, but it is long enough to make the page work while the words arrive, and that is the point of it. **Bold words**, `inline code` and a link to (https://example.com/part/\(i)) keep the markdown parser busy on every pass.")
            parts.append("- first point of part \(i), with a few more words to wrap the line on a phone\n- second point, shorter\n- third point with `code` in it")
            parts.append("```ts\nexport function add(a: number, b: number): number {\n  return a + b\n}\n```")
        }
        return parts.joined(separator: "\n\n")
    }

    private static func walk(_ store: Store) async {
        let frames = Frames.shared

        // Home → chat: a short chat, first time (messages fetched) and again (already here).
        let first = await open(store, "Ada")
        await back(store)
        let again = await open(store, "Ada")
        await back(store)
        mark("open-small", ["first": first, "again": again])

        // The long chat: open, scroll to the oldest message (pages come in on the way), and back.
        mark("open-long", ["ms": await open(store, "Long")])
        guard let h = hooks, let long = store.bots.first(where: { $0.name == "Long" }) else { return }
        let chat = store.chat(long.chat_id)
        frames.record()
        var still = 0
        let deadline = CACurrentMediaTime() + 90
        while still < 45, CACurrentMediaTime() < deadline {
            let before = scroll
            h.scrollTo(min(before.y + 48, max(0, before.height - before.viewport)))
            await frames.frame()
            still = scroll.height == before.height && scroll.y >= scroll.height - scroll.viewport - 1 && !chat.more ? still + 1 : 0
        }
        mark("scroll-up", stats(frames.stop()))
        mark("long-loaded", ["rows": chat.messages.count, "height": Int(scroll.height)])
        frames.record()
        while scroll.y > 0.5, CACurrentMediaTime() < deadline + 60 {
            h.scrollTo(max(0, scroll.y - 48))
            await frames.frame()
        }
        mark("scroll-down", stats(frames.stop()))
        // A real finger, when someone is there: frames are counted for 5 s from the first movement.
        mark("flick-ready")
        let from = scroll.y
        await until(15) { abs(scroll.y - from) > 1 }
        frames.record()
        await sleep(5000)
        mark("flick", stats(frames.stop()))
        mark("flick-moved", ["px": Int(abs(scroll.y - from))])
        await back(store)

        // A long reply streaming in: from a piece of text arriving on the socket to the frame
        // that shows it, and the frames while it runs.
        _ = await open(store, "Stream")
        guard let stream = store.bots.first(where: { $0.name == "Stream" }) else { return }
        let live = store.chat(stream.chat_id)
        waits = []
        arrivals = []
        shown = []
        streaming = true
        let t0 = CACurrentMediaTime()
        frames.record()
        await store.send(stream.chat_id, "[[say:\(longReply())]]")
        await until(60) { live.messages.last?.role == "bot" && live.messages.last?.status == "done" }
        await painted()
        mark("stream-frames", stats(frames.stop()))
        streaming = false
        let sorted = waits.sorted()
        let r = { (v: Double) in (v * 10).rounded() / 10 }
        mark("stream", [
            "ms": Int((CACurrentMediaTime() - t0) * 1000),
            "pieces": sorted.count,
            "median": r(sorted.isEmpty ? 0 : sorted[sorted.count / 2]),
            "p95": r(sorted.isEmpty ? 0 : sorted[Int(Double(sorted.count) * 0.95)]),
            "worst": r(sorted.last ?? 0),
        ])
        await back(store)

        // Ten chats opened one after another; the Mac reads the app's memory at this mark.
        for name in ["Ada", "Juno", "Bo", "Cy", "Di", "Eli", "Fay", "Gus", "Hal", "Ivy"] {
            _ = await open(store, name)
            await back(store)
        }
        mark("ten-chats", ["chats": store.chats.count])
        await sleep(4000)
        await typing(store)
        mark("walk-done")
    }

    private static func typing(_ store: Store) async {
        let frames = Frames.shared
        // Typing: focus the composer (the keyboard comes up), then 64 characters go in one at a time.
        _ = await open(store, "Ada")
        guard let typing = hooks else { return }
        var keyboardAt = 0.0
        let token = NotificationCenter.default.addObserver(forName: UIResponder.keyboardDidShowNotification, object: nil, queue: .main) { _ in
            MainActor.assumeIsolated { keyboardAt = CACurrentMediaTime() }
        }
        let focused = CACurrentMediaTime()
        typing.focus()
        await sleep(1500)
        frames.record()
        for ch in "The quick brown fox jumps over the lazy dog and keeps on typing." {
            typing.type(ch)
            await sleep(60)
        }
        mark("typing", stats(frames.stop()))
        NotificationCenter.default.removeObserver(token)
        mark("keyboard", ["show_ms": keyboardAt > 0 ? Int((keyboardAt - focused) * 1000) : -1, "typed": typing.typed()])
    }
}
