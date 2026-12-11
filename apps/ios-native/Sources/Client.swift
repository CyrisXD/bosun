// A small client for the Bosun daemon: JSON-RPC 2.0 over one WebSocket, written from
// docs/PROTOCOL.md. It pairs or signs in with its first request, matches answers to calls by id,
// hands change signals and chat events to the store, and reconnects when the socket drops.
import Foundation

struct RpcError: Error, LocalizedError {
    let code: Int
    let message: String
    var errorDescription: String? { message }
    static let unauthorized = -32001
}

@MainActor
final class Client {
    enum State { case connecting, open, closed, unauthorized }

    let url: URL
    private(set) var token: String
    private(set) var state: State = .closed
    var onState: (State) -> Void = { _ in }
    var onChanged: (String) -> Void = { _ in }
    var onChat: (String, ChatEvent) -> Void = { _, _ in }

    private let session = URLSession(configuration: .default)
    private let decoder = JSONDecoder()
    private var task: URLSessionWebSocketTask?
    private var nextId = 1
    private var waiting: [Int: CheckedContinuation<Data, Error>] = [:]
    private var closed = false
    private var retries = 0

    /// `address` is `host:port`, as in a pairing link.
    init(address: String, token: String) {
        url = URL(string: "ws://\(address)/rpc")!
        self.token = token
    }

    private struct Head: Decodable {
        struct Err: Decodable {
            let code: Int
            let message: String
        }
        let id: Int?
        let method: String?
        let error: Err?
    }
    private struct Reply<T: Decodable>: Decodable { let result: T }
    private struct Push<T: Decodable>: Decodable { let params: T }
    private struct Changed: Decodable { let topic: String }
    private struct ChatPush: Decodable {
        let chat_id: String
        let event: ChatEvent
    }
    private struct Signed: Decodable {
        let host: HostInfo
        let token: String?
    }

    /// Open the socket and sign in: with a pairing code the first time, with this phone's token after.
    @discardableResult
    func connect(pair: (code: String, name: String)? = nil) async throws -> HostInfo {
        closed = false
        set(.connecting)
        let t = session.webSocketTask(with: url)
        task = t
        t.resume()
        listen(t)
        do {
            let signed: Signed
            if let pair {
                signed = try await call("pair", ["code": pair.code, "name": pair.name])
            } else {
                signed = try await call("auth", ["token": token])
            }
            if let fresh = signed.token { token = fresh }
            retries = 0
            set(.open)
            return signed.host
        } catch let e as RpcError where e.code == RpcError.unauthorized {
            task = nil
            t.cancel(with: .normalClosure, reason: nil)
            set(.unauthorized)
            throw e
        } catch {
            dropped(t)
            throw error
        }
    }

    func close() {
        closed = true
        let t = task
        task = nil
        t?.cancel(with: .normalClosure, reason: nil)
        failAll(RpcError(code: 0, message: "closed"))
        set(.closed)
    }

    func call<T: Decodable>(_ method: String, _ params: [String: Any] = [:], as: T.Type = T.self) async throws -> T {
        try decoder.decode(Reply<T>.self, from: try await raw(method, params)).result
    }

    /// A call whose answer is not read (`null` or `{}`).
    func send(_ method: String, _ params: [String: Any] = [:]) async throws {
        _ = try await raw(method, params)
    }

    private func raw(_ method: String, _ params: [String: Any]) async throws -> Data {
        guard let task else { throw RpcError(code: 0, message: "not connected") }
        let id = nextId
        nextId += 1
        let body = try JSONSerialization.data(withJSONObject: ["jsonrpc": "2.0", "id": id, "method": method, "params": params])
        return try await withCheckedThrowingContinuation { c in
            waiting[id] = c
            task.send(.string(String(decoding: body, as: UTF8.self))) { error in
                guard let error else { return }
                Task { @MainActor in self.waiting.removeValue(forKey: id)?.resume(throwing: error) }
            }
        }
    }

    private func listen(_ t: URLSessionWebSocketTask) {
        t.receive { [weak self] result in
            Task { @MainActor in
                guard let self, self.task === t else { return }
                switch result {
                case .failure:
                    self.dropped(t)
                case .success(.string(let text)):
                    self.handle(Data(text.utf8))
                    self.listen(t)
                case .success(.data(let data)):
                    self.handle(data)
                    self.listen(t)
                @unknown default:
                    self.listen(t)
                }
            }
        }
    }

    private func handle(_ data: Data) {
        guard let head = try? decoder.decode(Head.self, from: data) else { return }
        if let id = head.id {
            guard let c = waiting.removeValue(forKey: id) else { return }
            if let e = head.error { c.resume(throwing: RpcError(code: e.code, message: e.message)) } else { c.resume(returning: data) }
        } else if head.method == "changed", let p = try? decoder.decode(Push<Changed>.self, from: data) {
            onChanged(p.params.topic)
        } else if head.method == "chat.event", let p = try? decoder.decode(Push<ChatPush>.self, from: data) {
            onChat(p.params.chat_id, p.params.event)
        }
    }

    private func failAll(_ error: Error) {
        let all = waiting
        waiting = [:]
        for c in all.values { c.resume(throwing: error) }
    }

    /// The socket died. Try again with a growing wait, unless this side closed it or the host said no.
    private func dropped(_ t: URLSessionWebSocketTask) {
        guard task === t else { return }
        task = nil
        failAll(RpcError(code: 0, message: "connection lost"))
        guard !closed, state != .unauthorized else { return }
        set(.closed)
        let wait = min(0.5 * pow(2, Double(retries)), 8)
        retries += 1
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(wait))
            if !self.closed, self.task == nil { _ = try? await self.connect() }
        }
    }

    /// Coming back to the app: if the socket is gone, connect now instead of waiting out the timer.
    func wake() {
        if task == nil, !closed, state != .unauthorized { Task { _ = try? await connect() } }
    }

    private func set(_ s: State) {
        state = s
        onState(s)
    }
}
