// The three screens of the spike: pair with a pasted link, Home, and a chat.
import SwiftUI
import UIKit

enum Theme {
    static let bg = Color(red: 0.043, green: 0.047, blue: 0.055)
    static let card = Color(red: 0.075, green: 0.078, blue: 0.094)
    static let bubble = Color(red: 0.11, green: 0.115, blue: 0.135)
    static let border = Color.white.opacity(0.09)
    static let text = Color(red: 0.925, green: 0.925, blue: 0.933)
    static let muted = Color(red: 0.61, green: 0.615, blue: 0.64)
    static let faint = Color(red: 0.42, green: 0.425, blue: 0.45)
    static let warning = Color(red: 0.96, green: 0.65, blue: 0.14)
}

@main
struct BosunNativeApp: App {
    @State private var store = Store()
    @Environment(\.scenePhase) private var phase
    @State private var away = false

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(store)
                .preferredColorScheme(.dark)
                .tint(Theme.text)
                .onAppear { store.boot() }
                .onChange(of: phase) { _, new in
                    if new == .background { away = true }
                    if new == .active, away {
                        away = false
                        store.resumed()
                    }
                }
        }
    }
}

struct RootView: View {
    @Environment(Store.self) private var store

    var body: some View {
        @Bindable var store = store
        ZStack {
            Theme.bg.ignoresSafeArea()
            if !store.ready {
                EmptyView()
            } else if !store.paired {
                PairView()
            } else {
                NavigationStack(path: $store.path) {
                    HomeView().navigationDestination(for: ChatRoute.self) { ChatView(route: $0) }
                }
            }
        }
    }
}

// ---- pairing ----

struct PairView: View {
    @Environment(Store.self) private var store
    @State private var link = ""
    @State private var error = ""
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            Text("Bosun").font(.system(size: 34, weight: .medium))
            Text("On your Mac, open Bosun, then Settings, Hosts, and make a pairing link. Paste it here. This phone gets its own access, which you can revoke there.")
                .foregroundStyle(Theme.muted)
            HStack(spacing: 8) {
                TextField("bosun://pair/…", text: $link)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .padding(.horizontal, 14)
                    .frame(height: 48)
                    .overlay(RoundedRectangle(cornerRadius: 14).stroke(Theme.border))
                Button {
                    link = UIPasteboard.general.string ?? link
                } label: {
                    Image(systemName: "doc.on.clipboard").frame(width: 48, height: 48).overlay(RoundedRectangle(cornerRadius: 14).stroke(Theme.border))
                }
                .accessibilityLabel("Paste")
            }
            Button {
                Task {
                    busy = true
                    error = ""
                    do { try await store.pair(link: link) } catch { self.error = error.localizedDescription }
                    busy = false
                }
            } label: {
                Text(busy ? "Adding…" : "Add host").fontWeight(.medium).frame(maxWidth: .infinity).frame(height: 50)
                    .background(RoundedRectangle(cornerRadius: 14).fill(Theme.text))
                    .foregroundStyle(.black)
            }
            .disabled(busy || link.trimmingCharacters(in: .whitespaces).isEmpty)
            .opacity(link.trimmingCharacters(in: .whitespaces).isEmpty ? 0.35 : 1)
            if !error.isEmpty { Text(error).font(.subheadline).foregroundStyle(.red) }
            Text("Hosts are reached over your Tailscale network. Nothing goes through another server.")
                .font(.footnote).foregroundStyle(Theme.faint)
            Spacer()
        }
        .padding(20)
        .foregroundStyle(Theme.text)
    }
}

// ---- home ----

struct HomeView: View {
    @Environment(Store.self) private var store

    private struct Need: Identifiable {
        let id: String
        let bot: Bot?
        let text: String
        let at: Double
        let chatId: String
    }

    private var needs: [Need] {
        let bot = { (id: String) in store.bots.first { $0.id == id } }
        var list: [Need] = []
        for c in store.cards {
            var text = "Asks for you"
            if case .decision(_, let question, _, _)? = c.block { text = question }
            list.append(Need(id: c.card_id, bot: bot(c.bot_id), text: text, at: c.created_at, chatId: c.chat_id))
        }
        for i in store.items where i.status == "needs_you" {
            let b = bot(i.bot_id)
            list.append(Need(id: i.id, bot: b, text: i.title, at: i.updated_at, chatId: b?.chat_id ?? ""))
        }
        return list.sorted { $0.at > $1.at }
    }

    var body: some View {
        List {
            if !needs.isEmpty {
                Section {
                    ForEach(needs) { n in
                        row(face: n.bot, name: n.bot?.name ?? "A bot", line: n.text, time: shortTime(n.at)) {
                            if let b = n.bot { store.open(ChatRoute(chatId: n.chatId, botId: b.id, title: b.name)) }
                        }
                    }
                } header: { Text("Needs you").foregroundStyle(Theme.warning) }
            }
            section("Projects", store.bots.filter { $0.project_id != nil })
            section("Bots", store.bots.filter { $0.kind == "personal" && $0.project_id == nil })
            section("Automations", store.bots.filter { $0.kind == "automation" && $0.project_id == nil })
            if !store.groups.isEmpty {
                Section("Groups") {
                    ForEach(store.groups) { g in
                        row(face: nil, name: g.name, line: g.last_message ?? "No messages yet", time: shortTime(g.last_message_at)) {
                            store.open(ChatRoute(chatId: g.id, botId: "", title: g.name))
                        }
                    }
                }
            }
            if store.state != .open, store.loaded {
                Text("Not connected to \(store.hostName). Trying again.").font(.subheadline).foregroundStyle(Theme.warning).listRowBackground(Theme.bg)
            }
        }
        .listStyle(.plain)
        .scrollContentBackground(.hidden)
        .background(Theme.bg)
        .navigationTitle("Bosun")
        .refreshable { await store.refresh("*") }
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Text(store.hostName)
                    Button("Remove this host", role: .destructive) { store.forget() }
                } label: { Image(systemName: "ellipsis.circle") }
            }
        }
    }

    @ViewBuilder
    private func section(_ title: String, _ bots: [Bot]) -> some View {
        if !bots.isEmpty {
            Section(title) {
                ForEach(bots) { b in
                    row(face: b, name: projectName(b) ?? b.name, line: line(b), time: shortTime(b.last_message_at), warn: b.status == "waiting") {
                        store.open(ChatRoute(chatId: b.chat_id, botId: b.id, title: b.name))
                    }
                }
            }
        }
    }

    private func projectName(_ b: Bot) -> String? {
        store.projects.first { $0.id == b.project_id }?.name
    }

    private func line(_ b: Bot) -> String {
        switch b.status {
        case "thinking": return "Thinking"
        case "working", "coding": return "Working"
        case "waiting": return "Needs you"
        case "error": return "Stopped on an error"
        default: return b.last_message?.replacingOccurrences(of: "\n", with: " ") ?? "No messages yet"
        }
    }

    private func row(face: Bot?, name: String, line: String, time: String, warn: Bool = false, open: @escaping () -> Void) -> some View {
        Button(action: open) {
            HStack(spacing: 14) {
                if let face {
                    BotFace(state: FaceState(status: face.status), colour: face.colour, size: 44)
                } else {
                    Image(systemName: "person.2").frame(width: 44, height: 44).background(Circle().fill(Theme.card)).foregroundStyle(Theme.muted)
                }
                VStack(alignment: .leading, spacing: 2) {
                    Text(name).font(.body.weight(.medium)).foregroundStyle(Theme.text)
                    Text(line).font(.subheadline).foregroundStyle(warn ? Theme.warning : Theme.muted).lineLimit(1)
                }
                Spacer(minLength: 8)
                Text(time).font(.footnote).foregroundStyle(Theme.faint)
            }
            .frame(minHeight: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .listRowBackground(Theme.bg)
        .listRowSeparator(.hidden)
        .listRowInsets(EdgeInsets(top: 5, leading: 16, bottom: 5, trailing: 16))
    }
}

// ---- chat ----

struct ScrollInfo: Equatable {
    var y: CGFloat = 0
    var height: CGFloat = 0
    var viewport: CGFloat = 0
}

extension View {
    /// Upside down. The chat's scroll view is flipped and each row is flipped back, so the newest
    /// message sits at offset 0: the view stays on it as text streams in, and older pages join
    /// at the far end without moving what is on screen.
    func flipped() -> some View { scaleEffect(x: 1, y: -1) }
}

struct ChatView: View {
    let route: ChatRoute
    @Environment(Store.self) private var store
    @State private var position = ScrollPosition(edge: .top)
    @State private var info = ScrollInfo()

    private var bot: Bot? { store.bots.first { $0.id == route.botId } }

    var body: some View {
        let chat = store.chat(route.chatId)
        VStack(spacing: 0) {
            ScrollView {
                LazyVStack(alignment: .leading, spacing: 16) {
                    ForEach(chat.messages.reversed()) { m in
                        MessageRow(message: m, bot: m.bot_id.flatMap { id in store.bots.first { $0.id == id } } ?? bot).flipped()
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
            .scrollPosition($position)
            .scrollIndicators(.hidden)
            .scrollDismissesKeyboard(.interactively)
            .onScrollGeometryChange(for: ScrollInfo.self) { g in
                ScrollInfo(y: g.contentOffset.y, height: g.contentSize.height, viewport: g.containerSize.height)
            } action: { _, new in
                info = new
                Trial.scroll = new
                if chat.more, new.height - new.y - new.viewport < 900 { Task { await store.loadOlder(route.chatId) } }
            }
            .flipped()
            // One point of air keeps the scroll view from sliding its content under the title bar,
            // which would put the gap at the wrong end of a flipped view.
            .padding(.top, 1)
            Composer(route: route, scrollTo: { position.scrollTo(y: $0) })
        }
        .background(Theme.bg)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) {
                HStack(spacing: 8) {
                    if let bot { BotFace(state: FaceState(status: bot.status), colour: bot.colour, size: 30) }
                    VStack(alignment: .leading, spacing: 0) {
                        Text(route.title).font(.headline)
                        if let s = status { Text(s).font(.caption).foregroundStyle(Theme.muted) }
                    }
                }
            }
        }
    }

    private var status: String? {
        if store.state != .open { return "Not connected" }
        switch bot?.status {
        case "thinking": return "Thinking"
        case "working", "coding": return "Working"
        case "waiting": return "Needs you"
        default: return nil
        }
    }
}

/// The message field. It is a view of its own so that typing redraws only this, not the chat.
struct Composer: View {
    let route: ChatRoute
    let scrollTo: (CGFloat) -> Void
    @Environment(Store.self) private var store
    @State private var text = ""
    @FocusState private var typing: Bool

    var body: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField("Message \(route.title)", text: $text, axis: .vertical)
                .lineLimit(1...5)
                .focused($typing)
                .padding(.horizontal, 16)
                .padding(.vertical, 11)
                .overlay(RoundedRectangle(cornerRadius: 22).stroke(typing ? Color.blue.opacity(0.8) : Theme.border))
            Button {
                let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
                text = ""
                Task { await store.send(route.chatId, t) }
            } label: {
                Image(systemName: "arrow.up").fontWeight(.semibold).frame(width: 44, height: 44).background(Circle().fill(Theme.text)).foregroundStyle(.black)
            }
            .disabled(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            .opacity(text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? 0.3 : 1)
            .accessibilityLabel("Send")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .overlay(alignment: .top) { Rectangle().fill(Theme.border).frame(height: 1) }
        .onAppear {
            Trial.hooks = Trial.Hooks(scrollTo: scrollTo, focus: { typing = true }, type: { text.append($0) }, typed: { text.count })
        }
    }
}

struct MessageRow: View {
    let message: Message
    let bot: Bot?

    var body: some View {
        if message.role == "user" {
            HStack {
                Spacer(minLength: 56)
                VStack(alignment: .leading, spacing: 8) { blocks }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 9)
                    .background(RoundedRectangle(cornerRadius: 18).fill(Theme.bubble))
            }
        } else {
            HStack(alignment: .top, spacing: 10) {
                BotFace(state: message.status == "streaming" ? .working : .idle, colour: bot?.colour, size: 28)
                VStack(alignment: .leading, spacing: 10) { blocks }
                Spacer(minLength: 0)
            }
        }
    }

    @ViewBuilder
    private var blocks: some View {
        ForEach(Array(message.blocks.enumerated()), id: \.offset) { _, block in
            switch block {
            case .text(let text):
                MarkdownText(text: text)
            case .table(let title, let columns, let rows):
                TableBlock(title: title, columns: columns, rows: rows)
            case .decision(let cardId, let question, let options, let answer):
                DecisionCard(cardId: cardId, question: question, options: options, answer: answer)
            case .tools(let steps):
                Text("\(steps) \(steps == 1 ? "tool" : "tools")").font(.subheadline).foregroundStyle(Theme.muted)
            case .other(let kind):
                Text("A \(kind.replacingOccurrences(of: "_", with: " ")) block (not drawn in this spike)").font(.footnote).foregroundStyle(Theme.faint)
            }
        }
    }
}

/// Markdown as the chat needs it. SwiftUI only parses inline markdown, so the block level
/// (headings, bullets, fenced code) is split here by hand.
struct MarkdownText: View {
    let text: String

    private enum Piece {
        case heading(String)
        case paragraph(String)
        case bullet(String)
        case code(String)
    }

    private var pieces: [Piece] {
        var out: [Piece] = []
        var paragraph: [Substring] = []
        var code: [Substring]?
        func close() {
            if !paragraph.isEmpty { out.append(.paragraph(paragraph.joined(separator: "\n"))) }
            paragraph = []
        }
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            if line.hasPrefix("```") {
                if let c = code {
                    out.append(.code(c.joined(separator: "\n")))
                    code = nil
                } else {
                    close()
                    code = []
                }
            } else if code != nil {
                code?.append(line)
            } else if line.hasPrefix("#") {
                close()
                out.append(.heading(String(line.drop(while: { $0 == "#" || $0 == " " }))))
            } else if line.hasPrefix("- ") || line.hasPrefix("* ") {
                close()
                out.append(.bullet(String(line.dropFirst(2))))
            } else if line.allSatisfy(\.isWhitespace) {
                close()
            } else {
                paragraph.append(line)
            }
        }
        close()
        // A fence still open: the reply is streaming.
        if let c = code { out.append(.code(c.joined(separator: "\n"))) }
        return out
    }

    private func inline(_ s: String) -> AttributedString {
        (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(Array(pieces.enumerated()), id: \.offset) { _, piece in
                switch piece {
                case .heading(let s):
                    Text(inline(s)).font(.headline).padding(.top, 4)
                case .paragraph(let s):
                    Text(inline(s))
                case .bullet(let s):
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text("•").foregroundStyle(Theme.muted)
                        Text(inline(s))
                    }
                case .code(let s):
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(s).font(.system(.footnote, design: .monospaced)).padding(12)
                    }
                    .background(RoundedRectangle(cornerRadius: 10).fill(Theme.card))
                }
            }
        }
        .foregroundStyle(Theme.text)
        .textSelection(.enabled)
    }
}

struct TableBlock: View {
    let title: String?
    let columns: [String]
    let rows: [[String]]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            if let title, !title.isEmpty {
                Text(title).font(.subheadline.weight(.medium)).padding(.horizontal, 14).padding(.top, 12)
            }
            ScrollView(.horizontal, showsIndicators: false) {
                Grid(alignment: .leading, horizontalSpacing: 18, verticalSpacing: 9) {
                    GridRow {
                        ForEach(Array(columns.enumerated()), id: \.offset) { _, c in
                            Text(c).font(.footnote.weight(.medium)).foregroundStyle(Theme.muted)
                        }
                    }
                    Rectangle().fill(Theme.border).frame(height: 1).gridCellUnsizedAxes(.horizontal)
                    ForEach(Array(rows.enumerated()), id: \.offset) { _, row in
                        GridRow {
                            ForEach(Array(row.enumerated()), id: \.offset) { _, cell in
                                Text(cell).font(.subheadline).lineLimit(1)
                            }
                        }
                    }
                }
                .padding(14)
            }
        }
        .foregroundStyle(Theme.text)
        .background(RoundedRectangle(cornerRadius: 14).fill(Theme.card))
        .overlay(RoundedRectangle(cornerRadius: 14).stroke(Theme.border))
    }
}

/// A question with one-tap answers. It never blocks the chat.
struct DecisionCard: View {
    let cardId: String
    let question: String
    let options: [String]
    let answer: String?
    @Environment(Store.self) private var store
    @State private var picked: String?

    var body: some View {
        let chosen = answer ?? picked
        VStack(alignment: .leading, spacing: 12) {
            Text(question).font(.body.weight(.medium))
            ViewThatFits(in: .horizontal) {
                HStack(spacing: 8) { buttons(chosen) }
                VStack(alignment: .leading, spacing: 8) { buttons(chosen) }
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .foregroundStyle(Theme.text)
        .background(RoundedRectangle(cornerRadius: 16).fill(Theme.card))
        .overlay(RoundedRectangle(cornerRadius: 16).stroke(Theme.border))
    }

    @ViewBuilder
    private func buttons(_ chosen: String?) -> some View {
        ForEach(options, id: \.self) { option in
            Button {
                picked = option
                store.answer(cardId, option)
            } label: {
                Text(option).font(.callout.weight(.medium)).lineLimit(1).padding(.horizontal, 14).frame(minHeight: 44)
                    .background(RoundedRectangle(cornerRadius: 12).fill(chosen == option ? Theme.text : Color.clear))
                    .overlay(RoundedRectangle(cornerRadius: 12).stroke(Theme.border))
                    .foregroundStyle(chosen == option ? Color.black : Theme.text)
            }
            .buttonStyle(.plain)
            .disabled(chosen != nil)
            .opacity(chosen != nil && chosen != option ? 0.4 : 1)
        }
    }
}

// ---- the bot's face ----

enum FaceState {
    case idle, thinking, working

    init(status: String) {
        switch status {
        case "thinking", "waiting": self = .thinking
        case "working", "coding": self = .working
        default: self = .idle
        }
    }
}

/// The bot avatar, drawn in a canvas: a dark squircle with two glowing eyes in the bot's colour.
/// Idle blinks now and then; thinking looks up with three dots; working narrows its eyes and types.
struct BotFace: View {
    var state: FaceState = .idle
    var colour: String?
    var size: CGFloat = 44

    var body: some View {
        // An idle face only blinks, so it is drawn eight times a second, not sixty.
        TimelineView(.periodic(from: .now, by: state == .idle ? 0.125 : 1.0 / 30)) { timeline in
            Canvas { ctx, sz in draw(&ctx, sz, timeline.date.timeIntervalSinceReferenceDate) }
        }
        .frame(width: size, height: size)
        .accessibilityHidden(true)
    }

    private var glow: Color {
        guard let hex = colour, hex.count == 7, let n = UInt32(hex.dropFirst(), radix: 16) else { return Color(red: 0.27, green: 0.89, blue: 1) }
        return Color(red: Double((n >> 16) & 255) / 255, green: Double((n >> 8) & 255) / 255, blue: Double(n & 255) / 255)
    }

    private func draw(_ ctx: inout GraphicsContext, _ sz: CGSize, _ t: Double) {
        let s = sz.width
        let body = Path(roundedRect: CGRect(origin: .zero, size: sz), cornerRadius: s * 0.28, style: .continuous)
        ctx.fill(body, with: .color(Color(red: 0.06, green: 0.075, blue: 0.09)))
        ctx.fill(body, with: .radialGradient(Gradient(colors: [glow.opacity(0.22), glow.opacity(0)]), center: CGPoint(x: s / 2, y: s * 0.5), startRadius: 0, endRadius: s * 0.6))
        ctx.stroke(body, with: .color(.white.opacity(0.06)), lineWidth: 1)

        // Each bot keeps its own time, so a list of faces does not blink in step.
        let own = t + Double(abs((colour ?? "").hashValue % 400)) / 100
        var eyeH = s * 0.15
        var dx: CGFloat = 0
        var dy: CGFloat = 0
        switch state {
        case .idle:
            if own.truncatingRemainder(dividingBy: 4.2) < 0.13 { eyeH = s * 0.03 }
        case .thinking:
            dx = s * 0.03 * CGFloat(sin(own * 1.6))
            dy = -s * 0.05
        case .working:
            eyeH = s * 0.085
        }
        var eyes = ctx
        eyes.addFilter(.shadow(color: glow.opacity(0.9), radius: s * 0.07))
        for x in [0.36, 0.64] {
            let r = CGRect(x: s * x - s * 0.075 + dx, y: s * 0.45 - eyeH / 2 + dy, width: s * 0.15, height: eyeH)
            eyes.fill(Path(roundedRect: r, cornerRadius: min(eyeH, s * 0.15) / 2), with: .color(glow))
        }

        let my = s * 0.68
        switch state {
        case .idle:
            var smile = Path()
            smile.move(to: CGPoint(x: s * 0.44, y: my - s * 0.01))
            smile.addQuadCurve(to: CGPoint(x: s * 0.56, y: my - s * 0.01), control: CGPoint(x: s * 0.5, y: my + s * 0.05))
            ctx.stroke(smile, with: .color(glow.opacity(0.85)), style: StrokeStyle(lineWidth: max(1.2, s * 0.03), lineCap: .round))
        case .thinking:
            for i in 0..<3 {
                let on = 0.35 + 0.65 * max(0, sin(own * 5 - Double(i) * 0.9))
                let r = s * 0.022
                ctx.fill(Path(ellipseIn: CGRect(x: s * (0.42 + 0.08 * CGFloat(i)) - r, y: my - r, width: r * 2, height: r * 2)), with: .color(glow.opacity(on)))
            }
        case .working:
            for i in 0..<4 {
                let h = s * (0.03 + 0.05 * CGFloat(abs(sin(own * 9 + Double(i) * 1.3))))
                ctx.fill(Path(roundedRect: CGRect(x: s * (0.38 + 0.07 * CGFloat(i)), y: my + s * 0.03 - h, width: s * 0.04, height: h), cornerRadius: s * 0.01), with: .color(glow.opacity(0.85)))
            }
        }
    }
}
