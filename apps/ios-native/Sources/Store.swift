// The app's state: one host, what Home lists, and the chats that have been opened. The daemon
// owns the truth; this is a cache that is re-read when the daemon signals a change.
import Foundation
import Observation
import QuartzCore
import Security

/// One chat as the app holds it. Messages are kept oldest first.
@Observable @MainActor
final class Chat {
    var messages: [Message] = []
    var loaded = false
    /// Older messages exist on the host.
    var more = false

    func upsert(_ m: Message) {
        if let i = messages.firstIndex(where: { $0.id == m.id }) {
            // A streaming message is ahead of the stored copy: a re-read must not roll it back.
            if messages[i].status == "streaming", m.status == "streaming" { return }
            messages[i] = m
        } else {
            messages.append(m)
            messages.sort { $0.seq < $1.seq }
        }
    }
}

struct ChatRoute: Hashable {
    let chatId: String
    let botId: String
    let title: String
}

@Observable @MainActor
final class Store {
    static let page = 60

    var ready = false
    var paired = false
    var hostName = ""
    var state: Client.State = .closed
    var loaded = false
    var bots: [Bot] = []
    var projects: [Project] = []
    var groups: [ChatGroup] = []
    var items: [Item] = []
    var cards: [PendingCard] = []
    var path: [ChatRoute] = []
    @ObservationIgnored var chats: [String: Chat] = [:]
    @ObservationIgnored private(set) var client: Client?
    @ObservationIgnored private var address = ""
    /// Text that arrived since the last frame, by message id. It goes on screen once per frame.
    @ObservationIgnored private var pending: [String: (chat: Chat, text: String)] = [:]

    // ---- start, pair, forget ----

    func boot() {
        if let saved = Keychain.load() {
            attach(Client(address: saved.address, token: saved.token), address: saved.address)
            Task { _ = try? await client?.connect() }
        }
        Frames.shared.onFrame = { [weak self] in self?.flush() }
        ready = true
        Trial.mark("ready")
        Trial.start(self)
    }

    /// Add the host from a pairing link, `bosun://pair/<host:port>?code=<code>`.
    func pair(link: String) async throws {
        let text = link.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let parts = URLComponents(string: text), parts.scheme == "bosun", parts.host == "pair",
              let code = parts.queryItems?.first(where: { $0.name == "code" })?.value, !code.isEmpty
        else { throw RpcError(code: 0, message: "That is not a Bosun pairing link.") }
        let address = String(parts.path.dropFirst())
        let c = Client(address: address, token: "")
        do {
            let host = try await c.connect(pair: (code, "Bosun Native on iPhone"))
            hostName = host.name
        } catch let e as RpcError where e.code == RpcError.unauthorized {
            throw RpcError(code: e.code, message: "That host refused the link: it has expired or was already used. Make a new one there.")
        } catch {
            c.close()
            throw RpcError(code: 0, message: "Could not reach that host. Check that this phone is on the same Tailscale network.")
        }
        Keychain.save(address: address, token: c.token)
        attach(c, address: address)
        await refresh("*")
    }

    func forget() {
        let c = client
        client = nil
        paired = false
        loaded = false
        chats = [:]
        path = []
        Keychain.clear()
        Task {
            try? await c?.send("device.leave")
            c?.close()
        }
    }

    private func attach(_ c: Client, address: String) {
        client = c
        self.address = address
        paired = true
        state = c.state
        c.onState = { [weak self] s in
            guard let self else { return }
            self.state = s
            Trial.mark("host-\(s)")
            // Reconnect is the catch-up: read everything once.
            if s == .open { Task { await self.refresh("*") } }
        }
        c.onChanged = { [weak self] topic in Task { await self?.refresh(topic) } }
        c.onChat = { [weak self] chatId, event in self?.apply(chatId, event) }
    }

    // ---- reading ----

    func refresh(_ topic: String) async {
        guard let c = client, c.state == .open else { return }
        let all = topic == "*"
        do {
            if all || topic == "bots" { bots = try await c.call("bot.list") }
            if all || topic == "groups" { groups = try await c.call("group.list") }
            if all || topic == "projects" { projects = try await c.call("project.list") }
            if all || topic == "items" { items = try await c.call("item.list") }
            if all || topic == "cards" { cards = try await c.call("card.pending") }
            if all || topic == "host" { hostName = (try await c.call("host.info", as: HostInfo.self)).name }
            if topic.hasPrefix("chat:") { await reload(String(topic.dropFirst(5))) }
            if all {
                for id in chats.keys { await reload(id) }
                if !loaded { Trial.mark("host-loaded") }
                loaded = true
            }
        } catch {
            // A dropped connection is handled by the client's reconnect; the re-read happens then.
        }
    }

    private func reload(_ chatId: String) async {
        guard let chat = chats[chatId], let c = client else { return }
        guard let fresh: [Message] = try? await c.call("chat.messages", ["chat_id": chatId, "limit": Store.page]) else { return }
        if !chat.loaded {
            chat.messages = fresh
            chat.more = fresh.count == Store.page
            chat.loaded = true
        } else {
            for m in fresh { chat.upsert(m) }
        }
    }

    // ---- chats ----

    func chat(_ id: String) -> Chat {
        if let c = chats[id] { return c }
        let c = Chat()
        chats[id] = c
        return c
    }

    func open(_ route: ChatRoute) {
        Trial.mark("chat-open")
        let chat = chat(route.chatId)
        path.append(route)
        Task {
            try? await client?.send("chat.subscribe", ["chat_id": route.chatId])
            if !chat.loaded { await reload(route.chatId) }
        }
    }

    func loadOlder(_ chatId: String) async {
        guard let chat = chats[chatId], chat.more, let c = client, let first = chat.messages.first else { return }
        chat.more = false
        guard let older: [Message] = try? await c.call("chat.messages", ["chat_id": chatId, "before_seq": first.seq, "limit": Store.page]) else {
            chat.more = true
            return
        }
        chat.messages.insert(contentsOf: older, at: 0)
        chat.more = older.count == Store.page
    }

    func send(_ chatId: String, _ text: String) async {
        guard let c = client, let m: Message = try? await c.call("chat.send", ["chat_id": chatId, "text": text]) else { return }
        chats[chatId]?.upsert(m)
    }

    func answer(_ cardId: String, _ answer: String) {
        Task { try? await client?.send("card.answer", ["card_id": cardId, "answer": answer]) }
    }

    private func apply(_ chatId: String, _ event: ChatEvent) {
        guard let chat = chats[chatId] else { return }
        switch event {
        case .turnStarted(let m):
            chat.upsert(m)
        case .text(let id, let text):
            Trial.textIn()
            pending[id, default: (chat, "")].text += text
        case .block(let id, let index, let block):
            flush()
            guard let i = chat.messages.firstIndex(where: { $0.id == id }) else { return }
            if index < chat.messages[i].blocks.count { chat.messages[i].blocks[index] = block } else { chat.messages[i].blocks.append(block) }
        case .done(let m):
            pending[m.id] = nil
            if let i = chat.messages.firstIndex(where: { $0.id == m.id }) { chat.messages[i] = m } else { chat.upsert(m) }
        case .other:
            break
        }
    }

    /// Once per frame: append the text that came in to the last text block of its message.
    private func flush() {
        guard !pending.isEmpty else { return }
        for (id, p) in pending {
            guard let i = p.chat.messages.firstIndex(where: { $0.id == id }) else { continue }
            if case .text(let old)? = p.chat.messages[i].blocks.last {
                p.chat.messages[i].blocks[p.chat.messages[i].blocks.count - 1] = .text(old + p.text)
            } else {
                p.chat.messages[i].blocks.append(.text(String(p.text.drop(while: { $0 == "\n" }))))
            }
        }
        pending = [:]
        Trial.flushed()
    }

    /// The app came back to the front: sockets may have died while it was away.
    func resumed() {
        guard paired else { return }
        Trial.mark("resumed", ["states": ["\(state)"]])
        client?.wake()
        Task {
            await refresh("*")
            Trial.mark("resume-fresh", ["states": ["\(state)"]])
        }
    }
}

/// One callback per display frame, and the frame times while something is being measured.
@MainActor
final class Frames: NSObject {
    static let shared = Frames()
    var onFrame: () -> Void = {}
    private var link: CADisplayLink?
    private var last: CFTimeInterval = 0
    private var deltas: [Double]?
    private var next: [CheckedContinuation<Void, Never>] = []

    override init() {
        super.init()
        let l = CADisplayLink(target: self, selector: #selector(tick))
        l.add(to: .main, forMode: .common)
        link = l
    }

    @objc private func tick(_ l: CADisplayLink) {
        let now = CACurrentMediaTime()
        if last > 0 { deltas?.append((now - last) * 1000) }
        last = now
        onFrame()
        let waiting = next
        next = []
        for c in waiting { c.resume() }
    }

    /// Resumes on the next frame.
    func frame() async {
        await withCheckedContinuation { next.append($0) }
    }

    /// Resumes after the next frame's changes have been handed to the system to draw.
    func painted() async {
        await frame()
        await withCheckedContinuation { c in DispatchQueue.main.async { c.resume() } }
    }

    func record() { deltas = [] }
    func stop() -> [Double] {
        let d = deltas ?? []
        deltas = nil
        return d
    }
}

/// This phone's access to its host, kept in the Keychain.
enum Keychain {
    private static let base: [String: Any] = [kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: "dev.bosun.native", kSecAttrAccount as String: "host"]

    static func load() -> (address: String, token: String)? {
        var q = base
        q[kSecReturnData as String] = true
        var out: AnyObject?
        guard SecItemCopyMatching(q as CFDictionary, &out) == errSecSuccess, let data = out as? Data,
              let saved = try? JSONDecoder().decode([String: String].self, from: data),
              let address = saved["address"], let token = saved["token"]
        else { return nil }
        return (address, token)
    }

    static func save(address: String, token: String) {
        clear()
        var q = base
        q[kSecValueData as String] = try? JSONEncoder().encode(["address": address, "token": token])
        q[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlock
        SecItemAdd(q as CFDictionary, nil)
    }

    static func clear() {
        SecItemDelete(base as CFDictionary)
    }
}
