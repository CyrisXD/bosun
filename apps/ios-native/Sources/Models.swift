// The shapes this app reads, written from docs/PROTOCOL.md ("Writing a client"). Only the fields
// the three screens use are decoded; everything else in the JSON is ignored.
import Foundation

struct HostInfo: Decodable {
    let id: String
    let name: String
}

struct Bot: Decodable, Identifiable, Hashable {
    let id: String
    let kind: String
    let name: String
    let colour: String
    let project_id: String?
    let chat_id: String
    let status: String
    let last_message: String?
    let last_message_at: Double?
}

struct Project: Decodable, Identifiable {
    let id: String
    let name: String
}

struct ChatGroup: Decodable, Identifiable {
    let id: String
    let name: String
    let bot_ids: [String]
    let last_message: String?
    let last_message_at: Double?
}

struct Item: Decodable, Identifiable {
    let id: String
    let bot_id: String
    let title: String
    let status: String
    let updated_at: Double
}

struct PendingCard: Decodable, Identifiable {
    let card_id: String
    let kind: String
    let chat_id: String
    let bot_id: String
    let created_at: Double
    let block: Block?
    var id: String { card_id }
}

struct Message: Decodable, Identifiable {
    let id: String
    let seq: Int
    let role: String
    let bot_id: String?
    var blocks: [Block]
    var status: String
}

/// One block of a message. The JSON carries its kind in `type`.
enum Block: Decodable {
    case text(String)
    case table(title: String?, columns: [String], rows: [[String]])
    case decision(cardId: String, question: String, options: [String], answer: String?)
    case tools(steps: Int)
    /// A kind this spike does not draw (chart, pr, worker, approval and the rest).
    case other(String)

    private enum Key: String, CodingKey {
        case type, text, title, columns, rows, card_id, question, options, answer, steps
    }
    private struct Skip: Decodable {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        let type = try c.decode(String.self, forKey: .type)
        switch type {
        case "text":
            self = .text(try c.decode(String.self, forKey: .text))
        case "table":
            self = .table(
                title: try c.decodeIfPresent(String.self, forKey: .title),
                columns: try c.decode([String].self, forKey: .columns),
                rows: try c.decode([[String]].self, forKey: .rows))
        case "decision":
            self = .decision(
                cardId: try c.decode(String.self, forKey: .card_id),
                question: try c.decode(String.self, forKey: .question),
                options: try c.decode([String].self, forKey: .options),
                answer: try c.decodeIfPresent(String.self, forKey: .answer))
        case "tools":
            self = .tools(steps: (try? c.decode([Skip].self, forKey: .steps))?.count ?? 0)
        default:
            self = .other(type)
        }
    }
}

/// A live piece of a chat turn (`chat.event`).
enum ChatEvent: Decodable {
    case turnStarted(Message)
    case text(messageId: String, text: String)
    case block(messageId: String, index: Int, block: Block)
    case done(Message)
    case other

    private enum Key: String, CodingKey {
        case type, message, message_id, text, index, block
    }

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: Key.self)
        switch try c.decode(String.self, forKey: .type) {
        case "turn_started":
            self = .turnStarted(try c.decode(Message.self, forKey: .message))
        case "text":
            self = .text(messageId: try c.decode(String.self, forKey: .message_id), text: try c.decode(String.self, forKey: .text))
        case "block":
            self = .block(
                messageId: try c.decode(String.self, forKey: .message_id),
                index: try c.decode(Int.self, forKey: .index),
                block: try c.decode(Block.self, forKey: .block))
        case "done":
            self = .done(try c.decode(Message.self, forKey: .message))
        default:
            self = .other
        }
    }
}

/// "now", "5m", "3h", then a date: the same short label the other apps use. Times are Unix milliseconds.
func shortTime(_ ms: Double?) -> String {
    guard let ms, ms > 0 else { return "" }
    let diff = Date().timeIntervalSince1970 * 1000 - ms
    if diff < 60_000 { return "now" }
    if diff < 3_600_000 { return "\(Int(diff / 60_000))m" }
    if diff < 86_400_000 { return "\(Int(diff / 3_600_000))h" }
    let f = DateFormatter()
    f.dateFormat = diff < 6 * 86_400_000 ? "EEE" : "d MMM"
    return f.string(from: Date(timeIntervalSince1970: ms / 1000))
}
