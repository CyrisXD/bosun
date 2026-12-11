//! Terminals: a PTY per worker, with the screen state kept here in the daemon. Clients attach
//! over a binary WebSocket, get a snapshot that redraws the screen, then raw bytes in order.

use std::io::{Read, Write};
use std::path::Path;
use std::sync::{Arc, Mutex};

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config as TermConfig, Term};
use alacritty_terminal::vte::ansi::{Color, NamedColor, Processor};
use portable_pty::{ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use tokio::sync::{broadcast, watch};

use crate::lock;

/// What the daemon needs from a terminal emulator. `libghostty-vt` is the intended engine; it
/// needs Zig to build, so `alacritty_terminal` stands in behind this trait (see DECISIONS.md).
pub trait TerminalState: Send {
    /// Feed program output. Returns bytes the terminal answers with (cursor reports and the like).
    fn feed(&mut self, bytes: &[u8]) -> Vec<u8>;
    fn resize(&mut self, cols: u16, rows: u16);
    /// Bytes that redraw the scrollback, the screen and the cursor on a blank terminal.
    fn snapshot(&self) -> Vec<u8>;
    /// The last `lines` non-empty lines as plain text.
    fn text(&self, lines: usize) -> String;
}

#[derive(Clone, Copy)]
struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

#[derive(Clone, Default)]
struct Replies(Arc<Mutex<Vec<u8>>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(text) = event {
            lock(&self.0).extend_from_slice(text.as_bytes());
        }
    }
}

pub struct AlacrittyState {
    term: Term<Replies>,
    parser: Processor,
    replies: Replies,
}

impl AlacrittyState {
    pub fn new(cols: u16, rows: u16) -> Self {
        let replies = Replies::default();
        let config = TermConfig { scrolling_history: 2000, ..TermConfig::default() };
        let size = Size { cols: cols.max(2) as usize, rows: rows.max(2) as usize };
        Self { term: Term::new(config, &size, replies.clone()), parser: Processor::new(), replies }
    }

    fn line_text(&self, line: i32) -> String {
        let grid = self.term.grid();
        let mut out = String::new();
        for col in 0..grid.columns() {
            let cell = &grid[Line(line)][Column(col)];
            if !cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                out.push(cell.c);
            }
        }
        out.trim_end().to_string()
    }
}

fn colour(out: &mut String, c: Color, fg: bool) {
    use std::fmt::Write;
    let base = if fg { 30 } else { 40 };
    let _ = match c {
        Color::Named(n) => match n as usize {
            i @ 0..=7 => write!(out, ";{}", base + i),
            i @ 8..=15 => write!(out, ";{}", base + 60 + i - 8),
            _ => write!(out, ";{}", base + 9),
        },
        Color::Indexed(i) => write!(out, ";{};5;{i}", base + 8),
        Color::Spec(rgb) => write!(out, ";{};2;{};{};{}", base + 8, rgb.r, rgb.g, rgb.b),
    };
}

fn sgr(cell: &Cell) -> String {
    let mut s = String::from("\x1b[0");
    let f = cell.flags;
    for (flag, code) in [
        (Flags::BOLD, ";1"),
        (Flags::DIM, ";2"),
        (Flags::ITALIC, ";3"),
        (Flags::UNDERLINE, ";4"),
        (Flags::INVERSE, ";7"),
        (Flags::HIDDEN, ";8"),
        (Flags::STRIKEOUT, ";9"),
    ] {
        if f.contains(flag) {
            s.push_str(code);
        }
    }
    if cell.fg != Color::Named(NamedColor::Foreground) {
        colour(&mut s, cell.fg, true);
    }
    if cell.bg != Color::Named(NamedColor::Background) {
        colour(&mut s, cell.bg, false);
    }
    s.push('m');
    s
}

impl TerminalState for AlacrittyState {
    fn feed(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.parser.advance(&mut self.term, bytes);
        std::mem::take(&mut *lock(&self.replies.0))
    }

    fn resize(&mut self, cols: u16, rows: u16) {
        self.term.resize(Size { cols: cols.max(2) as usize, rows: rows.max(2) as usize });
    }

    fn snapshot(&self) -> Vec<u8> {
        let grid = self.term.grid();
        let (rows, cols) = (grid.screen_lines() as i32, grid.columns());
        let mut out = String::from("\x1b[0m\x1b[2J\x1b[3J\x1b[H");
        let top = -(grid.history_size() as i32);
        let cursor = grid.cursor.point;
        // Stop at the last line with content (or the cursor): blank lines below would scroll a
        // shorter client screen.
        let blank = |line: i32| {
            (0..cols).all(|c| {
                let cell = &grid[Line(line)][Column(c)];
                cell.c == ' ' && cell.bg == Color::Named(NamedColor::Background)
            })
        };
        let last =
            (cursor.line.0..rows).rev().find(|&l| !blank(l)).unwrap_or(cursor.line.0).max(cursor.line.0);
        for line in top..=last {
            if line > top {
                out.push_str("\r\n");
            }
            let row = &grid[Line(line)];
            let end = (0..cols).rev().find(|&c| {
                let cell = &row[Column(c)];
                cell.c != ' ' || cell.bg != Color::Named(NamedColor::Background)
            });
            let Some(end) = end else { continue };
            let mut last = String::new();
            for col in 0..=end {
                let cell = &row[Column(col)];
                if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                let style = sgr(cell);
                if style != last {
                    out.push_str(&style);
                    last = style;
                }
                out.push(cell.c);
            }
            out.push_str("\x1b[0m");
        }
        out.push_str(&format!("\x1b[{};{}H", cursor.line.0.max(0) + 1, cursor.column.0 + 1));
        out.into_bytes()
    }

    fn text(&self, lines: usize) -> String {
        let grid = self.term.grid();
        let top = -(grid.history_size() as i32);
        let mut found: Vec<String> = vec![];
        for line in (top..grid.screen_lines() as i32).rev() {
            let text = self.line_text(line);
            if !text.is_empty() || !found.is_empty() {
                found.push(text);
            }
            if found.len() >= lines {
                break;
            }
        }
        found.reverse();
        found.join("\n")
    }
}

/// One message to an attached client.
#[derive(Clone, Debug)]
pub enum Frame {
    Data { seq: u64, bytes: Arc<[u8]> },
    Exit(i32),
}

struct Inner {
    state: Box<dyn TerminalState>,
    seq: u64,
}

/// A program running in a PTY, with its screen state.
pub struct Terminal {
    pub id: String,
    inner: Mutex<Inner>,
    tx: broadcast::Sender<Frame>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    exit: watch::Sender<Option<i32>>,
}

pub struct Spawn<'a> {
    pub program: &'a str,
    pub args: &'a [String],
    pub cwd: &'a Path,
    pub env: &'a [(String, String)],
    pub env_remove: &'a [&'a str],
    pub cols: u16,
    pub rows: u16,
}

impl Terminal {
    pub fn spawn(id: &str, s: Spawn) -> anyhow::Result<Arc<Terminal>> {
        let size = PtySize { rows: s.rows, cols: s.cols, pixel_width: 0, pixel_height: 0 };
        let pair = native_pty_system().openpty(size)?;
        let mut cmd = CommandBuilder::new(s.program);
        cmd.args(s.args);
        cmd.cwd(s.cwd);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        for (k, v) in s.env {
            cmd.env(k, v);
        }
        for k in s.env_remove {
            cmd.env_remove(k);
        }
        let mut child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;
        let (tx, _) = broadcast::channel(2048);
        let (exit, _) = watch::channel(None);
        let term = Arc::new(Terminal {
            id: id.to_string(),
            inner: Mutex::new(Inner { state: Box::new(AlacrittyState::new(s.cols, s.rows)), seq: 0 }),
            tx,
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            killer: Mutex::new(child.clone_killer()),
            exit,
        });
        let t = term.clone();
        std::thread::Builder::new().name(format!("term-{id}")).spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => t.on_output(&buf[..n]),
                }
            }
            let code = child.wait().map(|s| s.exit_code() as i32).unwrap_or(-1);
            t.exit.send_replace(Some(code));
            let _ = t.tx.send(Frame::Exit(code));
        })?;
        Ok(term)
    }

    fn on_output(&self, bytes: &[u8]) {
        let replies = {
            let mut inner = lock(&self.inner);
            let replies = inner.state.feed(bytes);
            inner.seq += 1;
            let _ = self.tx.send(Frame::Data { seq: inner.seq, bytes: bytes.into() });
            replies
        };
        // With a client attached, its terminal answers queries. Otherwise the daemon does.
        if !replies.is_empty() && self.tx.receiver_count() == 0 {
            self.write(&replies);
        }
    }

    /// A snapshot, the sequence number it is current at, and the live stream after it.
    pub fn attach(&self) -> (Vec<u8>, u64, broadcast::Receiver<Frame>) {
        let inner = lock(&self.inner);
        (inner.state.snapshot(), inner.seq, self.tx.subscribe())
    }

    pub fn write(&self, bytes: &[u8]) {
        let mut w = lock(&self.writer);
        let _ = w.write_all(bytes);
        let _ = w.flush();
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        if cols < 2 || rows < 2 {
            return;
        }
        let _ = lock(&self.master).resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        lock(&self.inner).state.resize(cols, rows);
    }

    pub fn text(&self, lines: usize) -> String {
        lock(&self.inner).state.text(lines)
    }

    pub fn kill(&self) {
        let _ = lock(&self.killer).kill();
    }

    pub fn exit_code(&self) -> Option<i32> {
        *self.exit.borrow()
    }

    /// Wait for the program to end.
    pub async fn wait(&self) -> i32 {
        let mut rx = self.exit.subscribe();
        loop {
            if let Some(code) = *rx.borrow_and_update() {
                return code;
            }
            if rx.changed().await.is_err() {
                return -1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_keeps_text_and_redraws_from_a_snapshot() {
        let mut a = AlacrittyState::new(40, 6);
        a.feed(b"hello \x1b[1;31mred\x1b[0m world\r\nsecond line");
        assert_eq!(a.text(10), "hello red world\nsecond line");
        // A fresh terminal fed the snapshot shows the same screen.
        let mut b = AlacrittyState::new(40, 6);
        b.feed(&a.snapshot());
        assert_eq!(b.text(10), a.text(10));
        assert!(String::from_utf8_lossy(&a.snapshot()).contains("\x1b[0;1;31mred"));
    }

    #[test]
    fn scrollback_survives_a_snapshot() {
        let mut a = AlacrittyState::new(20, 3);
        for i in 0..10 {
            a.feed(format!("line {i}\r\n").as_bytes());
        }
        let mut b = AlacrittyState::new(20, 3);
        b.feed(&a.snapshot());
        assert_eq!(b.text(20), a.text(20));
        assert!(a.text(20).starts_with("line 0"));
    }

    #[test]
    fn cursor_reports_are_answered() {
        let mut a = AlacrittyState::new(20, 3);
        assert_eq!(a.feed(b"ab\x1b[6n"), b"\x1b[1;3R");
    }

    #[tokio::test]
    async fn a_program_in_a_pty_streams_and_exits() {
        let dir = std::env::temp_dir();
        let args =
            vec!["-c".to_string(), "printf 'ready\\n'; read line; echo \"got $line\"; exit 3".to_string()];
        let term = Terminal::spawn(
            "t1",
            Spawn {
                program: "/bin/sh",
                args: &args,
                cwd: &dir,
                env: &[],
                env_remove: &[],
                cols: 60,
                rows: 10,
            },
        )
        .unwrap();
        let (_, _, mut rx) = term.attach();
        let mut seen = String::new();
        while !seen.contains("ready") {
            if let Ok(Frame::Data { bytes, .. }) = rx.recv().await {
                seen.push_str(&String::from_utf8_lossy(&bytes));
            }
        }
        term.write(b"ping\n");
        assert_eq!(term.wait().await, 3);
        assert!(term.text(10).contains("got ping"), "{}", term.text(10));
    }
}
