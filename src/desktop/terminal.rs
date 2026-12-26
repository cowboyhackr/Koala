// Only an explicit desktop action opens a terminal. Model tools have no handle
// to this object, its input queue or its output.
use crate::store::{Result, id};
use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::{
    io::{Read, Write},
    path::Path,
    thread,
};
const COLUMN: f32 = 7.225;
type Cell = (u16, u16);
// Rows before the live grid have negative indices. Scrolling changes the
// viewport only. Receiving output or resizing invalidates these positions.
type BufferCell = (i32, u16);
#[derive(Default)]
pub struct Selection {
    pub origin: std::rc::Rc<std::cell::Cell<gpui::Point<gpui::Pixels>>>,
    pub dragging: bool,
    anchor: Option<BufferCell>,
    cursor: Option<BufferCell>,
    unit: Option<(BufferCell, BufferCell)>,
    drag_clicks: usize,
    rectangular: bool,
}
impl Selection {
    fn range(&self) -> Option<(BufferCell, BufferCell)> {
        let (a, b) = (self.anchor?, self.cursor?);
        if self.rectangular {
            return (a.1 != b.1)
                .then_some(((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1))));
        }
        (a != b).then_some((a.min(b), a.max(b)))
    }
    // A wide character belongs to both of its cells. Copy it only once,
    // including when one of the rectangle's edges cuts through it.
    fn edges(screen: &vt100::Screen, row: u16, left: u16, right: u16) -> (u16, u16) {
        let continuation = |col| {
            screen
                .cell(row, col)
                .is_some_and(|c| c.is_wide_continuation())
        };
        (
            left.saturating_sub(u16::from(continuation(left))),
            right.saturating_add(u16::from(continuation(right))),
        )
    }
    fn columns(&self, screen: &vt100::Screen, row: u16) -> std::ops::Range<u16> {
        let Some((a, b)) = self.visible(screen) else {
            return 0..0;
        };
        if !(a.0..=b.0).contains(&row) {
            return 0..0;
        }
        if self.rectangular {
            let (left, right) = Self::edges(screen, row, a.1, b.1);
            return left..right;
        }
        let left = if row == a.0 { a.1 } else { 0 };
        let right = if row == b.0 { b.1 } else { screen.size().1 };
        left..right
    }
    pub fn visible(&self, screen: &vt100::Screen) -> Option<(Cell, Cell)> {
        let (a, b) = self.range()?;
        let (rows, cols) = screen.size();
        let first = -(screen.scrollback() as i32);
        if self.rectangular {
            let last = first + i32::from(rows) - 1;
            if a.0 > last || b.0 < first {
                return None;
            }
            return Some((
                ((a.0 - first).max(0) as u16, a.1),
                ((b.0.min(last) - first) as u16, b.1),
            ));
        }
        let map = |(r, c): BufferCell| {
            if r < first {
                (0, 0)
            } else if r >= first + i32::from(rows) {
                (rows - 1, cols)
            } else {
                ((r - first) as u16, c)
            }
        };
        let (a, b) = (map(a), map(b));
        (a != b).then_some((a, b))
    }
    fn all(&mut self, screen: &mut vt100::Screen) {
        let old = screen.scrollback();
        screen.set_scrollback(usize::MAX);
        let first = -(screen.scrollback() as i32);
        screen.set_scrollback(old);
        let (rows, cols) = screen.size();
        self.clear();
        self.anchor = Some((first, 0));
        self.cursor = Some((i32::from(rows) - 1, cols));
    }
    fn text(&self, screen: &mut vt100::Screen) -> Option<String> {
        let ((mut start, mut left), (end, right)) = self.range()?;
        let (rows, cols) = screen.size();
        let old = screen.scrollback();
        let mut text = String::new();
        if self.rectangular {
            for r in start..=end {
                screen.set_scrollback((-r).max(0) as usize);
                let row = (r + screen.scrollback() as i32) as u16;
                let (from, to) = Self::edges(screen, row, left, right);
                if r != start {
                    text.push('\n');
                }
                text.push_str(&screen.contents_between(row, from, row, to));
            }
            screen.set_scrollback(old);
            return Some(text);
        }
        // Walk one screen at a time. Avoid cloning the terminal or sending
        // cursor movement to the running program.
        loop {
            screen.set_scrollback((-start).max(0) as usize);
            let offset = screen.scrollback() as i32;
            let last = end.min(i32::from(rows) - 1 - offset);
            let r1 = (start + offset) as u16;
            let r2 = (last + offset) as u16;
            text.push_str(&screen.contents_between(
                r1,
                left,
                r2,
                if last == end { right } else { cols },
            ));
            if last == end {
                break;
            }
            if !screen.row_wrapped(r2) {
                text.push('\n');
            }
            start = last + 1;
            left = 0;
        }
        screen.set_scrollback(old);
        Some(text)
    }
    fn extend(&mut self, at: BufferCell) {
        if let Some((a, b)) = self.unit {
            if at < a {
                self.anchor = Some(b);
                self.cursor = Some(at);
            } else {
                self.anchor = Some(a);
                self.cursor = Some(b.max(at));
            }
        } else {
            self.cursor = Some(at);
        }
    }
    fn begin(&mut self, screen: &mut vt100::Screen, (row, col): Cell, clicks: usize) {
        self.clear();
        self.dragging = true;
        self.drag_clicks = clicks;
        let old = screen.scrollback();
        let (rows, cols) = screen.size();
        let r = i32::from(row) - old as i32;
        if clicks <= 1 {
            self.anchor = Some((r, col));
            self.cursor = self.anchor;
            return;
        }
        screen.set_scrollback(usize::MAX);
        let first = -(screen.scrollback() as i32);
        let mut top = r;
        while top > first {
            screen.set_scrollback((1 - top).max(0) as usize);
            if !screen.row_wrapped((top - 1 + screen.scrollback() as i32) as u16) {
                break;
            }
            top -= 1;
        }
        let mut bottom = r;
        while bottom < i32::from(rows) - 1 {
            screen.set_scrollback((-bottom).max(0) as usize);
            if !screen.row_wrapped((bottom + screen.scrollback() as i32) as u16) {
                break;
            }
            bottom += 1;
        }
        let (mut a, mut b) = ((top, 0), (bottom, cols));
        if clicks == 2 {
            let mut class = |r: i32, c: u16| {
                screen.set_scrollback((-r).max(0) as usize);
                let row = (r + screen.scrollback() as i32) as u16;
                let mut cell = screen.cell(row, c)?;
                if cell.is_wide_continuation() {
                    cell = screen.cell(row, c.saturating_sub(1))?;
                }
                let ch = cell.contents().chars().next().unwrap_or(' ');
                Some(if ch.is_whitespace() {
                    ' '
                } else if matches!(
                    ch,
                    '(' | ')' | '[' | ']' | '{' | '}' | '\'' | ',' | '"' | '\x60'
                ) {
                    // xterm keeps file paths, flags and URLs intact.
                    's'
                } else {
                    'w'
                })
            };
            a = (r, col.min(cols - 1));
            let group = if class(a.0, a.1) == Some(' ') {
                Some(' ')
            } else {
                Some('w')
            };
            b = (r, a.1 + 1);
            loop {
                let prev = if a.1 > 0 {
                    (a.0, a.1 - 1)
                } else if a.0 > top {
                    (a.0 - 1, cols - 1)
                } else {
                    break;
                };
                if class(prev.0, prev.1) != group {
                    break;
                }
                a = prev;
            }
            loop {
                let next = if b.1 < cols {
                    b
                } else if b.0 < bottom {
                    (b.0 + 1, 0)
                } else {
                    break;
                };
                if class(next.0, next.1) != group {
                    break;
                }
                b = (next.0, next.1 + 1);
            }
        }
        screen.set_scrollback(old);
        self.unit = Some((a, b));
        self.anchor = Some(a);
        self.cursor = Some(b);
    }
    fn drag_to(&mut self, screen: &mut vt100::Screen, cell: Cell) {
        let at = (i32::from(cell.0) - screen.scrollback() as i32, cell.1);
        if self.drag_clicks > 1
            && let Some((first, last)) = self.unit
        {
            if at >= first && at < last {
                self.extend(first);
                return;
            }
            let mut target = Self::default();
            target.begin(screen, cell, self.drag_clicks);
            if let Some((start, end)) = target.unit {
                self.extend(if at < first { start } else { end });
                return;
            }
        }
        self.extend(at);
    }
    fn clear(&mut self) {
        self.rectangular = false;
        self.drag_clicks = 0;
        self.anchor = None;
        self.cursor = None;
        self.dragging = false;
        self.unit = None;
    }
}
pub enum Next {
    Wait,
    Done,
    Output(async_channel::Receiver<Vec<u8>>),
}
fn runner(path: &Path) -> Option<(&'static str, &'static [&'static str], bool)> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    let mut compile = false;
    let (program, args): (&str, &[&str]) = match extension.as_str() {
        "py" | "pyw" => (if cfg!(windows) { "python" } else { "python3" }, &[]),
        "js" | "mjs" | "cjs" => ("node", &[]),
        "ts" | "mts" => ("deno", &["run"]),
        "go" => ("go", &["run"]),
        "cs" => ("dotnet", &["run", "--file"]),
        "csproj" | "fsproj" => ("dotnet", &["run", "--project"]),
        "fsx" => ("dotnet", &["fsi"]),
        "java" => ("java", &[]),
        "kts" => ("kotlinc", &["-script"]),
        "swift" => ("swift", &[]),
        "rb" => ("ruby", &[]),
        "php" => ("php", &[]),
        "sh" => ("/bin/sh", &[]),
        "bash" => ("/bin/bash", &[]),
        "zsh" => ("/bin/zsh", &[]),
        "ps1" => ("pwsh", &["-NoProfile", "-File"]),
        "r" => ("Rscript", &[]),
        "dart" => ("dart", &["run"]),
        "lua" => ("lua", &[]),
        "pl" => ("perl", &[]),
        "scala" => ("scala", &[]),
        "exs" => ("elixir", &[]),
        "jl" => ("julia", &[]),
        "c" => {
            compile = true;
            ("cc", &[])
        }
        "cpp" | "cc" | "cxx" => {
            compile = true;
            ("c++", &[])
        }
        "rs" => {
            compile = true;
            ("rustc", &[])
        }
        _ => return None,
    };
    Some((program, args, compile))
}
// vt100 accepts ISO 2022 shifts but does not apply character sets.
#[derive(Default, Clone, Copy)]
struct Banks {
    sets: [u8; 4],
    active: usize,
}
#[derive(Default)]
struct TabStops {
    // Only overrides are stored. The default grid extends when resized.
    cleared: bool,
    overrides: std::collections::BTreeMap<u16, bool>,
}
enum TabAction {
    Set,
    Clear,
    ClearAll,
    Forward(u16),
    Backward(u16),
}
impl TabStops {
    fn apply(&mut self, parser: &mut vt100::Parser<Reports>, action: TabAction) {
        let (_, col) = parser.screen().cursor_position();
        let last = parser.screen().size().1.saturating_sub(1);
        let stop = |c: &u16| {
            self.overrides
                .get(c)
                .copied()
                .unwrap_or(!self.cleared && c.is_multiple_of(8))
        };
        let destination = match action {
            TabAction::ClearAll => {
                self.cleared = true;
                self.overrides.clear();
                return;
            }
            _ if col > last => return,
            TabAction::Set | TabAction::Clear => {
                self.overrides.insert(col, matches!(action, TabAction::Set));
                return;
            }
            TabAction::Forward(n) => (col + 1..=last)
                .filter(stop)
                .nth(n.saturating_sub(1).into())
                .unwrap_or(last),
            TabAction::Backward(n) => (0..col)
                .rev()
                .filter(stop)
                .nth(n.saturating_sub(1).into())
                .unwrap_or(0),
        };
        parser.process(format!("\x1b[{}G", destination + 1).as_bytes());
    }
}
#[derive(Default)]
struct Charset {
    tabs: [TabStops; 2],
    tab: Option<TabAction>,
    newline: bool,
    buffer_mode: Option<u16>,
    soft_reset: bool,
    printed: Option<char>,
    sgr: Option<String>,

    banks: Banks,
    saved: Banks,
    single: Option<usize>,
    replacement: Option<char>,
    previous: Option<char>,
    repeat: Option<(char, u16)>,
    extra: Option<&'static [u8]>,
    reset: bool,
}
impl vte::Perform for Charset {
    fn esc_dispatch(&mut self, prefix: &[u8], ignore: bool, byte: u8) {
        self.previous = None;
        if ignore {
            return;
        }
        match (prefix, byte) {
            ([slot @ b'('..=b'+'], set) => self.banks.sets[usize::from(*slot - b'(')] = set,
            ([], b'n' | b'o') => self.banks.active = usize::from(byte - b'n' + 2),
            ([], b'N' | b'O') => self.single = Some(usize::from(byte - b'N' + 2)),
            ([], b'H') => self.tab = Some(TabAction::Set),
            ([], b'D') => self.extra = Some(b"\n"),
            ([], b'E') => self.extra = Some(b"\r\n"),
            ([], b'7') => self.saved = self.banks,
            ([], b'8') => self.banks = self.saved,
            ([], b'c') => {
                *self = Self {
                    newline: self.newline,
                    reset: true,
                    ..Default::default()
                }
            }
            _ => {}
        }
    }
    fn csi_dispatch(&mut self, params: &vte::Params, prefix: &[u8], ignore: bool, action: char) {
        let previous = self.previous.take();
        if ignore {
            return;
        }
        let mut it = params.iter();
        let first = it.next();
        let single = it.next().is_none();
        match (prefix, action) {
            ([], 'f' | 'a' | 'e' | '`') => {
                self.replacement = Some(match action {
                    'f' => 'H',
                    'a' => 'C',
                    'e' => 'B',
                    _ => 'G',
                })
            }
            ([], 'I' | 'Z' | 'g') if single => {
                if let Some([n]) = first {
                    self.tab = match (action, *n) {
                        ('I', n) => Some(TabAction::Forward(n)),
                        ('Z', n) => Some(TabAction::Backward(n)),
                        ('g', 0) => Some(TabAction::Clear),
                        ('g', 3) => Some(TabAction::ClearAll),
                        _ => None,
                    };
                }
            }
            (b"!", 'p') if single && first == Some(&[0][..]) => {
                *self = Self {
                    tabs: std::mem::take(&mut self.tabs),
                    newline: self.newline,
                    soft_reset: true,
                    ..Default::default()
                };
            }
            ([], 'h' | 'l') => {
                if params.iter().any(|p| p == [20]) {
                    self.newline = action == 'h';
                }
                // Finish assignments before processing text in this same read.
                self.extra = Some(b"");
            }
            ([], 'm')
                if params
                    .iter()
                    .any(|p| matches!(p, [38 | 48, 2, 0, _, _, _] | [4, _])) =>
            {
                // ISO colon notation can include an omitted color-space ID.
                let mut codes = Vec::new();
                for p in params {
                    match p {
                        [plane @ (38 | 48), 2, 0, r, g, b]
                            if *r <= 255 && *g <= 255 && *b <= 255 =>
                        {
                            codes.push(format!("{plane}:2:{r}:{g}:{b}"))
                        }
                        [4, 0] => codes.push("24".into()),
                        [4, 1..=5] => codes.push("4".into()),
                        _ => codes.push(p.iter().map(u16::to_string).collect::<Vec<_>>().join(":")),
                    }
                }
                self.sgr = Some(format!("\x1b[{}m", codes.join(";")));
            }
            ([], 's' | 'u') if single && first == Some(&[0][..]) => {
                if action == 's' {
                    self.saved = self.banks;
                    self.extra = Some(b"\x1b7");
                } else {
                    self.banks = self.saved;
                    self.extra = Some(b"\x1b8");
                }
            }
            ([], 'b') if single => {
                if let (Some(ch), Some([n])) = (previous, first) {
                    self.repeat = Some((ch, (*n).max(1)));
                }
            }
            (b"?", 'h' | 'l') => {
                let set = action == 'h';
                for p in params {
                    match p {
                        [7] => {
                            self.extra.get_or_insert(b"");
                        }
                        [mode @ (47 | 1047)] => self.buffer_mode = Some(*mode),
                        [1048] | [1049] => {
                            if set {
                                self.saved = self.banks;
                            } else {
                                self.banks = self.saved;
                            }
                            if p == [1049] {
                                self.buffer_mode = Some(1049);
                            }
                            if p == [1048] {
                                self.extra = Some(if set { b"\x1b7" } else { b"\x1b8" });
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    fn osc_dispatch(&mut self, _: &[&[u8]], _: bool) {
        self.previous = None;
    }
    fn execute(&mut self, byte: u8) {
        self.previous = None;
        if byte == 9 {
            self.tab = Some(TabAction::Forward(1));
        }
        if self.newline && matches!(byte, 10..=12) {
            self.extra = Some(b"\r");
        }
        if matches!(byte, 14 | 15) {
            self.banks.active = usize::from(byte == 14);
        }
    }
    fn print(&mut self, ch: char) {
        self.printed = Some(ch);
        let set = self.banks.sets[self.single.take().unwrap_or(self.banks.active)];
        self.replacement = match (set, ch) {
            (b'0', '`'..='~') => "◆▒␉␌␍␊°±␤␋┘┐┌└┼⎺⎻─⎼⎽├┤┴┬│≤≥π≠£·"
                .chars()
                .nth(ch as usize - 96),
            (b'A', '#') => Some('£'),
            _ => None,
        };
        self.previous = Some(self.replacement.unwrap_or(ch)).filter(|c| !c.is_control());
    }
}

pub struct Terminal {
    // A manually launched program has its own PTY, parser and input queue.
    // Retain the existing shell for this chat without sending it program input.
    is_program: bool,
    shell: Option<Box<Terminal>>,
    build: Option<(tempfile::TempDir, std::path::PathBuf, std::path::PathBuf)>,
    running_build: Option<tempfile::TempDir>,
    pub selection: Selection,
    pointer: crate::terminal_mouse::Pointer,
    wheel_pixels: f32,
    pub cursor_visible: bool,
    pub finished: bool,
    pub status: String,
    pub id: String,
    pub parser: vt100::Parser<Reports>,
    utf8_tail: Vec<u8>,
    decoder: vte::Parser,
    charset: Charset,
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn MasterPty + Send>,
    input: std::sync::mpsc::SyncSender<Vec<u8>>,
}
// Reply only to fixed terminal queries. Never echo an OSC payload or
// service a clipboard, title, file or window operation.
#[derive(Default)]
pub struct Reports {
    pending: Vec<u8>,
    insert: bool,
    nowrap: bool,
    newline: bool,
    focus_events: bool,
    focused: bool,
    steady: bool,
    style: u16,
    dark: bool,
}
impl Reports {
    fn focus_bytes(&self) -> &'static [u8] {
        if self.focused { b"\x1b[I" } else { b"\x1b[O" }
    }
    fn reset_modes(&mut self) {
        self.insert = false;
        self.nowrap = false;
        // The host terminal keeps convertEol across both RIS and DECSTR.
        self.steady = false;
        self.style = 0;
        self.focus_events = false;
    }
    fn blinking(&self) -> bool {
        if self.style == 0 {
            !self.steady
        } else {
            self.style % 2 == 1
        }
    }
    fn report_color(&mut self, kind: u8, index: Option<u8>, value: u32) {
        let [_, r, g, b] = value.to_be_bytes();
        let slot = index.map(|n| format!("{n};")).unwrap_or_default();
        let reply =
            format!("\x1b]{kind};{slot}rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}\x1b\\");
        if self.pending.len() + reply.len() <= 1024 {
            self.pending.extend_from_slice(reply.as_bytes());
        }
    }
}
impl vt100::Callbacks for Reports {
    fn unhandled_osc(&mut self, _: &mut vt100::Screen, params: &[&[u8]]) {
        let (foreground, background) = theme(self.dark);
        match params {
            [b"4", pairs @ ..] if !pairs.is_empty() && pairs.len().is_multiple_of(2) => {
                let slots: Option<Vec<u8>> = pairs
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|pair| {
                        if pair[1] != b"?"
                            || pair[0].len() > 3
                            || !pair[0].iter().all(u8::is_ascii_digit)
                        {
                            return None;
                        }
                        std::str::from_utf8(pair[0]).ok()?.parse().ok()
                    })
                    .collect();
                if let Some(slots) = slots {
                    for slot in slots {
                        self.report_color(4, Some(slot), color(vt100::Color::Idx(slot), 0));
                    }
                }
            }
            [kind, queries @ ..] if !queries.is_empty() && queries.iter().all(|q| *q == b"?") => {
                let first = match *kind {
                    b"10" => 10,
                    b"11" => 11,
                    b"12" => 12,
                    _ => return,
                };
                if queries.len() > 13 - first {
                    return;
                }
                for n in first..first + queries.len() {
                    self.report_color(n as u8, None, if n == 11 { background } else { foreground });
                }
            }
            _ => {}
        }
    }
    fn unhandled_csi(
        &mut self,
        screen: &mut vt100::Screen,
        prefix: Option<u8>,
        second: Option<u8>,
        params: &[&[u16]],
        code: char,
    ) {
        if prefix.is_none() && second.is_none() && matches!(code, 'h' | 'l') {
            for param in params {
                match *param {
                    [4] => self.insert = code == 'h',
                    [20] => self.newline = code == 'h',
                    _ => {}
                }
            }
            return;
        }
        if prefix == Some(b'?') && second.is_none() && matches!(code, 'h' | 'l') {
            // vt100 calls us once for each unhandled mode in the group.
            // Apply assignments idempotently, even with a full reply queue.
            let enabled = code == 'h';
            for arg in params {
                match *arg {
                    [7] => self.nowrap = !enabled,
                    [12] => self.steady = !enabled,
                    [1004] if self.focus_events != enabled => {
                        self.focus_events = enabled;
                        if enabled && self.pending.len() <= 1021 {
                            let bytes = self.focus_bytes();
                            self.pending.extend_from_slice(bytes);
                        }
                    }
                    _ => {}
                }
            }
            return;
        }
        let n = match params {
            [] => 0,
            [arg] if arg.len() == 1 => arg[0],
            _ => return,
        };
        if (prefix, second, code) == (Some(b' '), None, 'q') && n <= 6 {
            self.style = n;
            return;
        }
        if self.pending.len() >= 1024 {
            return;
        }
        if (prefix, second, code) == (Some(b'$'), None, 'p') && matches!(n, 4 | 20) {
            let enabled = if n == 4 { self.insert } else { self.newline };
            self.pending.extend_from_slice(
                format!("\x1b[{n};{}$y", if enabled { 1 } else { 2 }).as_bytes(),
            );
            return;
        }
        if (prefix, second, code) == (Some(b'?'), Some(b'$'), 'p') {
            use vt100::{MouseProtocolEncoding as Encoding, MouseProtocolMode as Mouse};
            // DECRQM reports the parser's current state, even when the
            // request immediately follows a change in the same read.
            let active = match n {
                1 => Some(screen.application_cursor()),
                7 => Some(!self.nowrap),
                9 => Some(screen.mouse_protocol_mode() == Mouse::Press),
                12 => Some(!self.steady),
                1004 => Some(self.focus_events),
                25 => Some(!screen.hide_cursor()),
                1000 => Some(screen.mouse_protocol_mode() == Mouse::PressRelease),
                1002 => Some(screen.mouse_protocol_mode() == Mouse::ButtonMotion),
                1003 => Some(screen.mouse_protocol_mode() == Mouse::AnyMotion),
                1005 => Some(screen.mouse_protocol_encoding() == Encoding::Utf8),
                1006 => Some(screen.mouse_protocol_encoding() == Encoding::Sgr),
                47 | 1047 | 1049 => Some(screen.alternate_screen()),
                2004 => Some(screen.bracketed_paste()),
                _ => None,
            };
            let status = match active {
                Some(true) => 1,
                Some(false) => 2,
                None => 0,
            };
            self.pending
                .extend_from_slice(format!("\x1b[?{n};{status}$y").as_bytes());
            return;
        }
        if second.is_some() {
            return;
        }
        match (prefix, n, code) {
            (None, 18, 't') => {
                let (rows, cols) = screen.size();
                self.pending
                    .extend_from_slice(format!("\x1b[8;{rows};{cols}t").as_bytes());
            }
            (None, 5, 'n') => self.pending.extend_from_slice(b"\x1b[0n"),
            (None, 0, 'c') => self.pending.extend_from_slice(b"\x1b[?1;2c"),
            (Some(b'>'), 0, 'c') => self.pending.extend_from_slice(b"\x1b[>0;276;0c"),
            (None | Some(b'?'), 6, 'n') => {
                let (r, c) = screen.cursor_position();
                let flag = if prefix.is_some() { "?" } else { "" };
                self.pending.extend_from_slice(
                    format!("\x1b[{flag}{};{}R", u32::from(r) + 1, u32::from(c) + 1).as_bytes(),
                );
            }
            _ => {}
        }
    }
}
impl Terminal {
    pub fn can_run(&self) -> bool {
        !self.is_program || self.finished
    }
    pub fn running(&self) -> bool {
        !self.finished || self.shell.as_deref().is_some_and(|t| !t.finished)
    }
    pub fn has_shell(&self) -> bool {
        self.shell.is_some()
    }
    pub fn session(&mut self, key: &str) -> Option<&mut Self> {
        if self.id == key {
            Some(self)
        } else {
            self.shell.as_deref_mut().filter(|t| t.id == key)
        }
    }
    pub fn keep_shell(&mut self, previous: Option<Self>) {
        debug_assert!(self.is_program);
        if let Some(mut old) = previous {
            self.shell = if old.is_program {
                old.shell.take()
            } else if !old.finished {
                old.focus_changed(false);
                old.reset_pointer();
                Some(Box::new(old))
            } else {
                None
            };
        }
    }
    pub fn take_shell(&mut self) -> Option<Self> {
        self.shell.take().map(|s| *s)
    }
    pub fn new(directory: &Path) -> Result<(Self, async_channel::Receiver<Vec<u8>>)> {
        Self::spawn(directory, CommandBuilder::new_default_prog())
    }
    pub fn preview(path: &Path) -> Option<String> {
        let (program, args, compile) = runner(path)?;
        let name = path.file_name()?.to_string_lossy();
        let mut display = std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        display.push(' ');
        if name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        {
            display.push_str(&name);
        } else {
            display.push_str(&format!("'{}'", name.replace(char::from(39), r#"'"'"'"#)));
        }
        if compile {
            display.push_str(" -o <build>/program && <build>/program");
        }
        Some(display)
    }
    pub fn run(path: &Path) -> Result<(Self, async_channel::Receiver<Vec<u8>>)> {
        let (program, args, compile) = runner(path).ok_or("Unsupported file type.")?;
        let mut command = CommandBuilder::new(program);
        for arg in args {
            command.arg(*arg);
        }
        command.arg(path);
        let directory = path.parent().ok_or("Choose a file.")?;
        let mut build = None;
        if compile {
            let mut builder = tempfile::Builder::new();
            builder.prefix("koala-build-");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                builder.permissions(std::fs::Permissions::from_mode(0o700));
            }
            let temp = builder.tempdir().map_err(|e| e.to_string())?;
            let binary = temp.path().join(if cfg!(windows) {
                "program.exe"
            } else {
                "program"
            });
            command.arg("-o");
            command.arg(&binary);
            build = Some((temp, binary, directory.to_owned()));
        }
        let (mut terminal, out) = Self::spawn(directory, command)?;
        terminal.is_program = true;
        terminal.build = build;
        Ok((terminal, out))
    }
    // EOF can precede process termination. Poll without blocking the application.
    pub fn after_eof(&mut self) -> Result<Next> {
        let Some(status) = self.child.try_wait().map_err(|e| e.to_string())? else {
            return Ok(Next::Wait);
        };
        let Some((temp, binary, dir)) = self.build.take().filter(|_| status.success()) else {
            self.running_build = None;
            self.status = format!("Exited · {}", status.exit_code());
            self.finished = true;
            return Ok(Next::Done);
        };
        if !std::fs::symlink_metadata(&binary).is_ok_and(|meta| meta.is_file()) {
            return Err("The compiler did not produce a program.".into());
        }
        let (rows, cols) = self.parser.screen().size();
        let (mut program, out) = Self::spawn_size(
            &dir,
            CommandBuilder::new(binary),
            PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            },
        )?;
        program.is_program = true;
        program.shell = self.shell.take();
        program.running_build = Some(temp);
        program.id = self.id.clone();
        std::mem::swap(&mut self.parser, &mut program.parser);
        std::mem::swap(&mut self.utf8_tail, &mut program.utf8_tail);
        std::mem::swap(&mut self.decoder, &mut program.decoder);
        std::mem::swap(&mut self.charset, &mut program.charset);
        *self = program;
        Ok(Next::Output(out))
    }
    fn spawn(
        directory: &Path,
        command: CommandBuilder,
    ) -> Result<(Self, async_channel::Receiver<Vec<u8>>)> {
        let size = PtySize {
            rows: 12,
            cols: 44,
            pixel_height: 0,
            pixel_width: 0,
        };
        Self::spawn_size(directory, command, size)
    }
    fn spawn_size(
        directory: &Path,
        mut command: CommandBuilder,
        size: PtySize,
    ) -> Result<(Self, async_channel::Receiver<Vec<u8>>)> {
        let pair = native_pty_system()
            .openpty(size)
            .map_err(|e| e.to_string())?;

        command.cwd(directory);
        command.env_clear();
        for key in [
            "HOME",
            "USER",
            "LOGNAME",
            "PATH",
            "SHELL",
            "LANG",
            "TMPDIR",
            "SystemRoot",
            "COMSPEC",
            "USERPROFILE",
            "TEMP",
        ] {
            if let Some(v) = std::env::var_os(key) {
                command.env(key, v);
            }
        }
        command.env("TERM", "xterm-256color");
        let mut read = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
        let mut write = pair.master.take_writer().map_err(|e| e.to_string())?;
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|e| e.to_string())?;
        let (tx, rx) = async_channel::bounded(32);
        let (input, keys) = std::sync::mpsc::sync_channel::<Vec<u8>>(128);
        thread::spawn(move || {
            let mut b = [0; 8192];
            loop {
                match read.read(&mut b) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if tx.send_blocking(b[..n].to_vec()).is_err() {
                            break;
                        }
                    }
                }
            }
        });
        thread::spawn(move || {
            while let Ok(bytes) = keys.recv() {
                if write.write_all(&bytes).and_then(|_| write.flush()).is_err() {
                    break;
                }
            }
        });
        Ok((
            Self {
                is_program: false,
                shell: None,
                build: None,
                running_build: None,
                selection: Selection::default(),
                pointer: Default::default(),
                wheel_pixels: 0.,
                cursor_visible: true,
                finished: false,
                status: directory.to_string_lossy().replace(['\r', '\n'], " "),
                id: id(),
                utf8_tail: Vec::new(),
                decoder: Default::default(),
                charset: Default::default(),
                parser: vt100::Parser::new_with_callbacks(
                    size.rows,
                    size.cols,
                    2000,
                    Reports::default(),
                ),
                child,
                master: pair.master,
                input,
            },
            rx,
        ))
    }
    pub fn resize(&mut self, width: f32, height: f32) {
        let cols = ((width / COLUMN) as u16).clamp(20, 240);
        let rows = ((height / 16.) as u16).clamp(3, 90);
        if self.parser.screen().size() != (rows, cols)
            && self
                .master
                .resize(PtySize {
                    rows,
                    cols,
                    pixel_height: 0,
                    pixel_width: 0,
                })
                .is_ok()
        {
            self.selection.clear();
            self.parser.screen_mut().set_size(rows, cols);
        }
    }
    pub fn receive(&mut self, bytes: &[u8], dark: bool) {
        self.parser.callbacks_mut().dark = dark;
        self.process(bytes);
    }
    fn print_cell(&mut self, ch: char) {
        let width = vt100::cell_width(ch).unwrap_or(0) as u16;
        let cols = self.parser.screen().size().1;
        let col = self.parser.screen().cursor_position().1;
        let nowrap = self.parser.callbacks().nowrap;
        if nowrap && width > 0 && col.saturating_add(width) > cols {
            // xterm leaves the cursor just past the margin until the next
            // printable cell. Changing DECAWM before it can restore wrapping.
            self.parser.process(format!("\x1b[{cols}G").as_bytes());
            if width > 1 {
                return;
            }
        }
        if self.parser.callbacks().insert && width > 0 {
            if !nowrap && col.saturating_add(width) > cols {
                // Move before shifting cells so wrapping does not overwrite
                // the start of an occupied row, including at a scroll margin.
                self.parser.process(b"\r\n");
            }
            self.parser
                .process(if width == 2 { b"\x1b[2@" } else { b"\x1b[1@" });
        }
        self.parser.process(ch.encode_utf8(&mut [0; 4]).as_bytes());
    }
    pub fn process(&mut self, bytes: &[u8]) {
        // Keep a partial code point with its next read. Insert mode needs
        // the character's full width before emitting any of its bytes.
        let mut joined = std::mem::take(&mut self.utf8_tail);
        let bytes = if joined.is_empty() {
            bytes
        } else {
            joined.extend_from_slice(bytes);
            joined.as_slice()
        };
        let bytes = if let Some(i) = (bytes.len().saturating_sub(3)..bytes.len())
            .rev()
            .find(|&i| bytes[i] & 0xc0 != 0x80)
            && bytes[i] >= 0xc2
            && std::str::from_utf8(&bytes[i..]).is_err_and(|e| e.error_len().is_none())
        {
            self.utf8_tail.extend_from_slice(&bytes[i..]);
            &bytes[..i]
        } else {
            bytes
        };
        self.selection.clear();
        self.cursor_visible = true;
        let mode = self.parser.screen().mouse_protocol_mode();
        let alternate = self.parser.screen().alternate_screen();
        // Keep escapes and non-text payloads byte-for-byte. Flush whole spans
        // to vt100 except when a printable character needs substitution.
        let mut start = 0;
        for (i, byte) in bytes.iter().enumerate() {
            self.decoder
                .advance(&mut self.charset, std::slice::from_ref(byte));
            if let Some(ch) = self.charset.printed.take()
                && (self.parser.callbacks().nowrap || self.parser.callbacks().insert)
                && i + 1 - start >= ch.len_utf8()
                && bytes[..=i].ends_with(ch.encode_utf8(&mut [0; 4]).as_bytes())
            {
                self.parser.process(&bytes[start..i + 1 - ch.len_utf8()]);
                let ch = self.charset.replacement.take().unwrap_or(ch);
                self.print_cell(ch);
                start = i + 1;
            } else if let Some(mode) = self.charset.buffer_mode.take() {
                self.parser.process(&bytes[start..i]);
                let old_alt = self.parser.screen().alternate_screen();
                let (row, col) = self.parser.screen().cursor_position();
                self.parser.process(&bytes[i..=i]);
                if mode == 1047 {
                    self.parser.process(if *byte == b'h' {
                        b"\x1b[?47h"
                    } else {
                        b"\x1b[?47l"
                    });
                }
                let alt = self.parser.screen().alternate_screen();
                if old_alt != alt {
                    if alt {
                        self.charset.tabs[1] = TabStops::default();
                        if mode != 1049 {
                            self.parser.process(b"\x1b[2J");
                        }
                    }
                    // Only 1049 restores the saved normal cursor on exit.
                    if alt || mode != 1049 {
                        self.parser.process(
                            format!("\x1b[{};{}H", u32::from(row) + 1, u32::from(col) + 1)
                                .as_bytes(),
                        );
                    }
                }
                start = i + 1;
            } else if let Some(sgr) = self.charset.sgr.take() {
                self.parser.process(&bytes[start..=i]);
                self.parser.process(sgr.as_bytes());
                start = i + 1;
            } else if let Some(action) = self.charset.tab.take() {
                // HT itself must not be consumed twice. Complete the CSI or
                // ESC sequence for the remaining tab operations first.
                let end = if *byte == 9 { i } else { i + 1 };
                self.parser.process(&bytes[start..end]);
                let buffer = usize::from(self.parser.screen().alternate_screen());
                self.charset.tabs[buffer].apply(&mut self.parser, action);
                start = i + 1;
            } else if std::mem::take(&mut self.charset.soft_reset) {
                self.parser.process(&bytes[start..=i]);
                let (row, col) = self.parser.screen().cursor_position();
                self.parser.callbacks_mut().reset_modes();
                self.parser.process(b"\x1b[?1;6;9;1000;1002;1003;1005;1006;2004l\x1b[?25h\x1b>\x1b[m\x1b[r\x1b[H\x1b7");
                self.parser.process(
                    format!("\x1b[{};{}H", u32::from(row) + 1, u32::from(col) + 1).as_bytes(),
                );
                start = i + 1;
            } else if let Some(ch) = self.charset.replacement.take() {
                self.parser.process(&bytes[start..i]);
                self.parser.process(ch.encode_utf8(&mut [0; 4]).as_bytes());
                start = i + 1;
            } else if let Some(extra) = self.charset.extra.take() {
                self.parser.process(&bytes[start..=i]);
                self.parser.process(extra);
                start = i + 1;
            } else if let Some((ch, n)) = self.charset.repeat.take() {
                self.parser.process(&bytes[start..=i]);
                // Limit expansion of untrusted terminal output to a screen.
                let (rows, cols) = self.parser.screen().size();
                let n = n.min(rows.saturating_mul(cols));
                // REP includes combining marks attached to the previous cell.
                let screen = self.parser.screen();
                let (row, col) = screen.cursor_position();
                let mut encoded = [0; 4];
                let glyph = if vt100::cell_width(ch) == Some(0) {
                    col.checked_sub(1)
                        .and_then(|x| {
                            let cell = screen.cell(row, x)?;
                            if cell.is_wide_continuation() {
                                screen.cell(row, x.checked_sub(1)?)
                            } else {
                                Some(cell)
                            }
                        })
                        .map_or("", |cell| cell.contents())
                } else {
                    ch.encode_utf8(&mut encoded)
                };
                if self.parser.callbacks().nowrap || self.parser.callbacks().insert {
                    let glyph = glyph.to_owned();
                    for _ in 0..n {
                        for c in glyph.chars() {
                            self.print_cell(c);
                        }
                    }
                } else {
                    self.parser.process(glyph.repeat(usize::from(n)).as_bytes());
                }
                start = i + 1;
            } else if std::mem::take(&mut self.charset.reset) {
                self.parser.process(&bytes[start..=i]);
                self.parser.callbacks_mut().reset_modes();
                start = i + 1;
            }
        }
        self.parser.process(&bytes[start..]);
        let replies = std::mem::take(&mut self.parser.callbacks_mut().pending);
        if !self.finished && !replies.is_empty() {
            // A saturated PTY must not block the window or another session.
            let _ = self.input.try_send(replies);
        }
        if self.parser.screen().mouse_protocol_mode() != mode
            || self.parser.screen().alternate_screen() != alternate
        {
            self.reset_pointer();
        }
    }
    pub fn focus_changed(&mut self, focused: bool) {
        let state = self.parser.callbacks_mut();
        if state.focused == focused {
            return;
        }
        state.focused = focused;
        self.cursor_visible = true;
        if !self.finished && state.focus_events {
            let _ = self.input.try_send(state.focus_bytes().to_vec());
        }
    }
    pub fn blink(&self) -> bool {
        let state = self.parser.callbacks();
        state.focused && state.blinking() && !self.finished && !self.parser.screen().hide_cursor()
    }
    pub fn cursor(&self) -> Option<Cursor> {
        let screen = self.parser.screen();
        let state = self.parser.callbacks();
        if self.finished
            || screen.hide_cursor()
            || screen.scrollback() != 0
            || state.focused && state.blinking() && !self.cursor_visible
        {
            return None;
        }
        let (r, c) = screen.cursor_position();
        let c = c.min(screen.size().1.saturating_sub(1));
        if self.selection.columns(screen, r).contains(&c) {
            return None;
        }
        let cell = screen.cell(r, c)?;
        let col = if cell.is_wide_continuation() {
            c.saturating_sub(1)
        } else {
            c
        };
        let width = if screen.cell(r, col)?.is_wide() {
            2.
        } else {
            1.
        } * COLUMN;
        let x = f32::from(col) * COLUMN;
        let y = f32::from(r) * 16.;
        Some(match (state.focused, state.style) {
            (false, _) => Cursor::Outline(x, y, width),
            (_, 3 | 4) => Cursor::Underline(x, y + 14., width),
            (_, 5 | 6) => Cursor::Bar(x, y),
            _ => Cursor::Block(r, col),
        })
    }
    pub fn reset_pointer(&mut self) {
        self.selection.dragging = false;
        self.pointer.clear();
        self.wheel_pixels = 0.;
    }
    pub fn wheel(&mut self, pixels: f32) -> isize {
        if self.wheel_pixels.signum() != pixels.signum() {
            self.wheel_pixels = 0.;
        }
        self.wheel_pixels += pixels;
        let n = (self.wheel_pixels / 12.).trunc();
        self.wheel_pixels -= n * 12.;
        n as isize
    }
    pub fn report_mouse(
        &mut self,
        action: crate::terminal_mouse::Action,
        p: gpui::Point<gpui::Pixels>,
        mods: gpui::Modifiers,
    ) -> Result<bool> {
        if self.finished || self.selection.dragging {
            return Ok(false);
        }
        let screen = self.parser.screen();
        let (rows, cols) = screen.size();
        let origin = self.selection.origin.get();
        let row =
            ((crate::logical(p.y - origin.y) / 16.).floor() as u16).min(rows.saturating_sub(1));
        let col =
            ((crate::logical(p.x - origin.x) / COLUMN).floor() as u16).min(cols.saturating_sub(1));
        let Some(bytes) = self.pointer.handle(screen, action, col, row, mods) else {
            // A full-screen terminal program can use the alternate buffer
            // without requesting mouse reports. One wheel gesture becomes
            // one cursor key in the mode selected by that program.
            if let crate::terminal_mouse::Action::Wheel(change) = action
                && change != 0
                && !mods.shift
                && screen.alternate_screen()
                && screen.mouse_protocol_mode() == vt100::MouseProtocolMode::None
            {
                let prefix = if screen.application_cursor() {
                    'O'
                } else {
                    '['
                };
                let key = if change > 0 { 'A' } else { 'B' };
                self.enqueue(format!("\x1b{prefix}{key}"))?;
                return Ok(true);
            }
            return Ok(false);
        };
        if !bytes.is_empty() {
            self.input
                .try_send(bytes)
                .map_err(|_| "Terminal input is busy.")?;
        }
        Ok(true)
    }
    pub fn select(&mut self, p: gpui::Point<gpui::Pixels>, clicks: usize, shift: bool, alt: bool) {
        let (rows, cols) = self.parser.screen().size();
        let origin = self.selection.origin.get();
        let row = ((crate::logical(p.y - origin.y) / 16.) as u16).min(rows - 1);
        let x = crate::logical(p.x - origin.x) / COLUMN;
        let snap = clicks > 1 || (clicks == 0 && self.selection.drag_clicks > 1);
        let col = (if snap { x.floor() } else { x.round() } as u16).min(cols);
        let mut cell = (row, col);
        let rectangular = if clicks == 0 || (shift && self.selection.anchor.is_some()) {
            self.selection.rectangular
        } else {
            alt && clicks == 1
        };
        if !rectangular
            && self
                .parser
                .screen()
                .cell(row, col)
                .is_some_and(|c| c.is_wide_continuation())
        {
            cell.1 = cell.1.saturating_sub(1);
        }
        if clicks > 0 && !(shift && self.selection.anchor.is_some()) {
            self.selection.begin(self.parser.screen_mut(), cell, clicks);
            self.selection.rectangular = rectangular;
        } else {
            self.selection.dragging = true;
            if shift {
                self.selection.drag_clicks = 1;
            }
            self.selection.drag_to(self.parser.screen_mut(), cell);
        }
    }
    pub fn copy(&mut self) -> Option<String> {
        self.selection.text(self.parser.screen_mut())
    }
    pub fn select_all(&mut self) {
        self.selection.all(self.parser.screen_mut());
    }
    pub fn scroll(&mut self, change: isize) {
        let top = self
            .parser
            .screen()
            .scrollback()
            .saturating_add_signed(change);
        self.parser.screen_mut().set_scrollback(top);
    }
    fn enqueue(&mut self, text: String) -> Result<()> {
        if self.finished {
            return Err("Terminal session ended.".into());
        }
        if text.is_empty() {
            return Ok(());
        }
        self.selection.clear();
        self.cursor_visible = true;
        self.parser.screen_mut().set_scrollback(0);
        self.input
            .try_send(text.into_bytes())
            .map_err(|_| "Terminal input is busy.".into())
    }
    pub fn paste(&mut self, text: &str) -> Result<()> {
        self.enqueue(paste_text(text, self.parser.screen().bracketed_paste())?)
    }
    pub fn send(&mut self, k: &gpui::Keystroke) -> Result<()> {
        if k.modifiers.shift && matches!(k.key.as_str(), "pageup" | "pagedown") {
            // Keep one row in view across consecutive page jumps.
            let page =
                isize::try_from(self.parser.screen().size().0.saturating_sub(1)).unwrap_or(23);
            self.scroll(if k.key == "pageup" { page } else { -page });
            return Ok(());
        }
        let mut text = encode(k, self.parser.screen().application_cursor());
        if self.charset.newline && k.key == "enter" {
            text.push('\n');
        }
        self.enqueue(text)
    }
}
fn paste_text(text: &str, bracketed: bool) -> Result<String> {
    if text.len() > 1024 * 1024
        || text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t'))
    {
        return Err("Paste plain text of at most 1 MB.".into());
    }
    let plain = text.replace("\r\n", "\n").replace('\r', "\n");
    if bracketed {
        return Ok(format!("\x1b[200~{plain}\x1b[201~"));
    }
    if plain.contains(['\n', '\t']) {
        return Err("This terminal accepts one line of plain text at a time.".into());
    }
    Ok(plain)
}
fn encode(k: &gpui::Keystroke, application: bool) -> String {
    let m = k.modifiers;
    let code = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let key = k.key.as_str();
    if let Some(final_char) = match key {
        "up" => Some('A'),
        "down" => Some('B'),
        "right" => Some('C'),
        "left" => Some('D'),
        "home" => Some('H'),
        "end" => Some('F'),
        "f1" => Some('P'),
        "f2" => Some('Q'),
        "f3" => Some('R'),
        "f4" => Some('S'),
        _ => None,
    } {
        return if code > 1 {
            format!("\x1b[1;{code}{final_char}")
        } else if application || key.starts_with('f') {
            format!("\x1bO{final_char}")
        } else {
            format!("\x1b[{final_char}")
        };
    }
    if let Some(number) = match key {
        "insert" if m.control || m.shift => return String::new(),
        "insert" => return "\x1b[2~".into(),
        "delete" => Some(3),
        "pageup" if !m.control => return "\x1b[5~".into(),
        "pagedown" if !m.control => return "\x1b[6~".into(),
        "pageup" => Some(5),
        "pagedown" => Some(6),
        "f5" => Some(15),
        "f6" => Some(17),
        "f7" => Some(18),
        "f8" => Some(19),
        "f9" => Some(20),
        "f10" => Some(21),
        "f11" => Some(23),
        "f12" => Some(24),
        _ => None,
    } {
        return if code > 1 {
            format!("\x1b[{number};{code}~")
        } else {
            format!("\x1b[{number}~")
        };
    }
    let text = match key {
        "enter" => "\r".into(),
        "space" if m.control => "\0".into(),
        "space" => " ".into(),
        "backspace" if m.control => "\x08".into(),
        "backspace" => "\x7f".into(),
        "tab" if m.shift => "\x1b[Z".into(),
        "tab" => "\t".into(),
        "escape" => "\x1b".into(),
        _ if m.control && key.len() == 1 => match key.as_bytes()[0] {
            b'a'..=b'z' | b'@'..=b'_' => char::from(key.as_bytes()[0] & 31).to_string(),
            b'3'..=b'7' => char::from(key.as_bytes()[0] - b'3' + 27).to_string(),
            b'8' | b'?' => "\x7f".into(),
            b'2' if m.shift => "\0".into(),
            b'-' if m.shift => "\x1f".into(),
            _ => String::new(),
        },
        _ => k.key_char.clone().unwrap_or_default(),
    };
    // Option can produce a complete character in the active Mac layout.
    // A leading Escape would turn that character into a terminal shortcut.
    if cfg!(target_os = "macos") && m.alt && !m.control && !text.is_ascii() {
        return text;
    }
    if m.alt && !text.is_empty() {
        format!("\x1b{text}")
    } else {
        text
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn reads_a_short_lived_pty_without_a_login_shell() {
    let mut command = CommandBuilder::new("/usr/bin/printf");
    command.arg("native terminal");
    let (mut t, rx) = Terminal::spawn(&std::env::temp_dir(), command).unwrap();
    t.resize(460., 220.);
    for _ in 0..100 {
        if let Ok(b) = rx.try_recv() {
            t.parser.process(&b);
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert_eq!(t.parser.screen().contents(), "native terminal");
}

fn theme(dark: bool) -> (u32, u32) {
    if dark {
        (0xffffff, 0x1e1e1e)
    } else {
        (0x1a1c1f, 0xffffff)
    }
}
fn blend(fg: u32, bg: u32, alpha: u32) -> u32 {
    [0, 8, 16].into_iter().fold(0, |out, shift| {
        let a = (fg >> shift) & 255u32;
        let b = (bg >> shift) & 255u32;
        out | (((a * alpha + b * (255 - alpha) + 127) / 255) << shift)
    })
}
fn color(v: vt100::Color, default: u32) -> u32 {
    match v {
        vt100::Color::Default => default,
        vt100::Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        vt100::Color::Idx(i @ 0..=15) => [
            0x2e3436, 0xcc0000, 0x4e9a06, 0xc4a000, 0x3465a4, 0x75507b, 0x06989a, 0xd3d7cf,
            0x555753, 0xef2929, 0x8ae234, 0xfce94f, 0x729fcf, 0xad7fa8, 0x34e2e2, 0xeeeeec,
        ][i as usize],
        vt100::Color::Idx(i @ 16..=231) => {
            let n = i - 16;
            let level = |x: u8| if x == 0 { 0 } else { 55 + 40 * x };
            u32::from_be_bytes([0, level(n / 36), level(n / 6 % 6), level(n % 6)])
        }
        vt100::Color::Idx(i) => (8 + 10 * (u32::from(i) - 232)) * 0x010101,
    }
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Cursor {
    Block(u16, u16),
    Bar(f32, f32),
    Underline(f32, f32, f32),
    Outline(f32, f32, f32),
}
pub fn styled(
    screen: &vt100::Screen,
    cursor: Option<Cursor>,
    dark: bool,
    selection: &Selection,
) -> gpui::Div {
    use gpui::{
        FontStyle, FontWeight, HighlightStyle, ParentElement, SharedString, Styled, StyledText,
        TextAlign, canvas, div, point, px,
    };
    use unicode_segmentation::UnicodeSegmentation;
    let mut glyphs = Vec::<(u16, u16, SharedString, HighlightStyle)>::new();
    let (rows, cols) = screen.size();
    let mut lines = String::new();
    let mut spans: Vec<(std::ops::Range<usize>, HighlightStyle)> = vec![];
    for r in 0..rows {
        if r != 0 {
            lines.push('\n');
        }
        let selected_columns = selection.columns(screen, r);
        for c in 0..cols {
            let Some(cell) = screen.cell(r, c) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let start = lines.len();
            let text = cell.contents();
            if text.is_ascii() {
                lines.push_str(if text.is_empty() { " " } else { text });
            } else {
                // Native fallback fonts have proportional advances. Reserve the
                // VT cells in Menlo and draw their contents at grid coordinates.
                lines.push_str(if cell.is_wide() { "  " } else { " " });
            }
            let (ink, surface) = theme(dark);
            let mut fg = color(
                match cell.fgcolor() {
                    vt100::Color::Idx(i @ 0..=7) if cell.bold() => vt100::Color::Idx(i + 8),
                    other => other,
                },
                ink,
            );
            let mut bg = color(cell.bgcolor(), surface);
            let selected = selected_columns.contains(&c);
            if cell.inverse() ^ (cursor == Some(Cursor::Block(r, c))) {
                std::mem::swap(&mut fg, &mut bg);
            }
            if cell.dim() {
                fg = blend(fg, bg, 128)
            }
            if selected {
                bg = blend(0x5999d7, bg, 0x77)
            }
            let style = HighlightStyle {
                color: Some(gpui::rgb(fg).into()),
                background_color: Some(gpui::rgb(bg).into()),
                font_weight: cell.bold().then_some(FontWeight::BOLD),
                font_style: cell.italic().then_some(FontStyle::Italic),
                underline: cell.underline().then(Default::default),
                ..Default::default()
            };
            if !text.is_ascii() {
                glyphs.push((r, c, text.to_owned().into(), style));
            }
            if let Some((range, previous)) = spans.last_mut()
                && *previous == style
                && range.end == start
            {
                range.end = lines.len();
            } else {
                spans.push((start..lines.len(), style));
            }
        }
    }
    let mut layer = div()
        .absolute()
        .inset_0()
        .whitespace_nowrap()
        .child(StyledText::new(lines).with_highlights(spans));
    if !glyphs.is_empty() {
        layer = layer.child(
            canvas(
                |_, _, _| (),
                move |bounds, _, w, cx| {
                    // Adjacent cells can form a single flag, skin-tone or ZWJ glyph.
                    // Shape them together without moving the following cell.
                    let mut iter = glyphs.into_iter().peekable();
                    while let Some((row, col, mut text, mut style)) = iter.next() {
                        let columns =
                            |s: &str| s.chars().filter_map(vt100::cell_width).sum::<usize>() as u16;
                        let mut width = columns(&text);
                        while let Some((next_row, next_col, next, other)) = iter.peek() {
                            if *next_row != row
                                || *next_col != col + width
                                || style != *other
                                || text.len() + next.len() > 128
                            {
                                break;
                            }
                            let joined = format!("{text}{next}");
                            if joined.graphemes(true).nth(1).is_some() {
                                break;
                            }
                            width += columns(next);
                            text = joined.into();
                            iter.next();
                        }
                        style.background_color = None;
                        style.underline = None;
                        let run = w.text_style().highlight(style).to_run(text.len());
                        let shape = |size| {
                            w.text_system().shape_line(
                                text.clone(),
                                px(size),
                                std::slice::from_ref(&run),
                                None,
                            )
                        };
                        let mut line = shape(12.);
                        let available = f32::from(width) * COLUMN;
                        if line.width > px(available + 0.1) {
                            line = shape((12. * available / crate::logical(line.width)).min(12.));
                        }
                        let position = bounds.origin
                            + point(
                                px(f32::from(col) * COLUMN
                                    + (available - crate::logical(line.width)).max(0.) / 2.),
                                px(f32::from(row) * 16.),
                            );
                        let _ = line.paint(position, px(16.), TextAlign::Left, None, w, cx);
                    }
                },
            )
            .absolute()
            .inset_0(),
        );
    }
    layer
}

#[cfg(feature = "snapshots")]
pub fn sample() -> Terminal {
    #[cfg(unix)]
    let mut command = CommandBuilder::new("/usr/bin/printf");
    #[cfg(windows)]
    let mut command = {
        let mut cmd = CommandBuilder::new("cmd.exe");
        cmd.args(["/d", "/c", "echo"]);
        cmd
    };
    command.arg("Preview");
    let (mut t, _) = Terminal::spawn(&std::env::temp_dir(), command).unwrap();
    t.finished = true;
    t.status = "Exited · 0".into();
    t.process(b"Checking project\r\n\x1b[32;1mPassed\x1b[0m  12 tests\r\n");
    t
}

#[test]
fn selection_copies_wrapped_text_in_both_directions() {
    let mut parser = vt100::Parser::new(4, 6, 0);
    parser.process(b"abcdefghijkl\r\nLine 2");
    let mut selection = Selection {
        anchor: Some((2, 4)),
        cursor: Some((0, 3)),
        ..Default::default()
    };
    assert_eq!(
        selection.text(parser.screen_mut()).unwrap(),
        "defghijkl\nLine"
    );
    std::mem::swap(&mut selection.anchor, &mut selection.cursor);
    assert_eq!(
        selection.text(parser.screen_mut()).unwrap(),
        "defghijkl\nLine"
    );
    selection.clear();
    assert!(selection.text(parser.screen_mut()).is_none());
}

#[test]
fn paste_preserves_brackets_and_blocks_control_input() {
    assert_eq!(
        paste_text("alpha\r\nbeta", true).unwrap(),
        "\x1b[200~alpha\nbeta\x1b[201~"
    );
    assert!(paste_text("alpha\x1b[201~\n", true).is_err());
    assert!(paste_text("alpha\n", false).is_err());
    assert_eq!(paste_text("alpha", false).unwrap(), "alpha");
    let key = |k| gpui::Keystroke::parse(k).unwrap();
    assert_eq!(encode(&key("up"), true), "\x1bOA");
    assert_eq!(encode(&key("ctrl-left"), false), "\x1b[1;5D");
    assert_eq!(encode(&key("ctrl-c"), false), "\x03");
    assert_eq!(encode(&key("shift-tab"), false), "\x1b[Z");
}

#[test]
fn launch_arguments_preserve_filenames_and_do_not_evaluate_them() {
    for (name, cmd) in [
        ("input.CsProj", "dotnet run --project input.CsProj"),
        ("example.ts", "deno run example.ts"),
        ("input name.go", "go run 'input name.go'"),
        ("example.ps1", "pwsh -NoProfile -File example.ps1"),
    ] {
        assert_eq!(Terminal::preview(Path::new(name)).unwrap(), cmd);
    }
    assert!(Terminal::preview(Path::new("file.md")).is_none());
    assert!(runner(Path::new("main.rs")).unwrap().2);
    assert!(runner(Path::new("main.CPP")).unwrap().2);
}
#[cfg(all(test, unix))]
#[test]
fn only_a_successful_compile_starts_the_same_terminal_program() {
    let root = tempfile::tempdir().unwrap();
    let input = root.path().join("input ; test.c");
    for success in [false, true] {
        std::fs::write(
            &input,
            if success {
                "#include <stdio.h>\nint main(void){puts(\"native-test-ok\");return 0;}"
            } else {
                "invalid source"
            },
        )
        .unwrap();
        let (mut t, mut rx) = Terminal::run(&input).unwrap();
        let (mut shell, _out) =
            Terminal::spawn(root.path(), CommandBuilder::new("/bin/cat")).unwrap();
        let original_id = shell.id.clone();
        shell.process(b"preserved shell");
        assert!(shell.can_run());
        t.keep_shell(Some(shell));
        assert!(t.has_shell() && !t.can_run());
        t.session(&original_id).unwrap().process(b" output");
        assert_eq!(t.status, root.path().to_string_lossy());
        let session = t.id.clone();
        let work = t.build.as_ref().unwrap().0.path().to_owned();
        let mut ran = false;
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            match rx.try_recv() {
                Ok(bytes) => t.process(&bytes),
                Err(async_channel::TryRecvError::Closed) => match t.after_eof().unwrap() {
                    Next::Wait => {}
                    Next::Output(next) => {
                        assert!(!ran);
                        ran = true;
                        rx = next;
                        assert_eq!(t.id, session);
                    }
                    Next::Done => break,
                },
                Err(async_channel::TryRecvError::Empty) => {}
            }
            thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(t.finished);
        assert_eq!(
            t.status
                .strip_prefix("Exited · ")
                .unwrap()
                .parse::<u32>()
                .unwrap()
                == 0,
            success
        );
        assert!(t.can_run());
        let shell = t.take_shell().unwrap();
        assert_eq!(shell.id, original_id);
        assert_eq!(shell.parser.screen().contents(), "preserved shell output");
        assert!(!t.parser.screen().contents().contains("preserved shell"));
        assert_eq!(ran, success, "{}", t.parser.screen().contents());
        assert_eq!(
            t.parser.screen().contents().contains("native-test-ok"),
            success
        );
        assert!(!work.exists());
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }
}

#[cfg(all(feature = "snapshots", unix))]
#[test]
fn pointer_bytes_stay_with_the_active_terminal() {
    use crate::terminal_mouse::Action;
    use gpui::{Modifiers, MouseButton, point, px};
    let mut a = sample();
    let mut b = sample();
    let prepare = |t: &mut Terminal| {
        let (tx, rx) = std::sync::mpsc::sync_channel(3);
        t.input = tx;
        t.finished = false;
        t.selection.origin.set(point(px(10.), px(30.)));
        t.process(b"\x1b[?1000h\x1b[?1006h");
        rx
    };
    let ar = prepare(&mut a);
    let br = prepare(&mut b);
    let plain = Modifiers::default();
    let p = point(px(18.), px(62.));
    assert_eq!(a.wheel(-3.), 0);
    assert_eq!(a.wheel(-9.), -1);
    assert_eq!(a.wheel(10.), 0);
    let down = Action::Press(MouseButton::Left);
    let up = Action::Release(MouseButton::Left);
    assert!(a.report_mouse(down, p, plain).unwrap());
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[<0;2;3M");
    a.reset_pointer();
    assert!(!b.report_mouse(up, p, plain).unwrap());
    assert!(!a.report_mouse(up, p, plain).unwrap());
    assert_eq!(a.wheel(2.), 0);
    b.finished = true;
    assert!(!b.report_mouse(down, p, plain).unwrap());
    assert!(br.try_recv().is_err());
    assert!(ar.try_recv().is_err());
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn terminal_reports_stay_local_across_split_reads_and_scrollback() {
    let mut a = sample();
    let mut b = sample();
    let setup = |t: &mut Terminal| {
        let (tx, rx) = std::sync::mpsc::sync_channel(2);
        t.input = tx;
        t.finished = false;
        t.process(b"\x1b[2J\x1b[H");
        rx
    };
    let ar = setup(&mut a);
    let br = setup(&mut b);
    a.process(b"\x1b[4;6H\x1b[6");
    assert!(ar.try_recv().is_err());
    b.process(b"X\x1b[?6n");
    assert_eq!(br.try_recv().unwrap(), b"\x1b[?1;2R");
    a.process(b"n\x1b[5n\x1b[c\x1b[>0c");
    assert_eq!(
        ar.try_recv().unwrap(),
        b"\x1b[4;6R\x1b[0n\x1b[?1;2c\x1b[>0;276;0c"
    );
    a.process(b"\x1b]52;c;?\x07\x1b[6;5n\x1b[99n");
    assert!(ar.try_recv().is_err());
    a.process(&b"\r\n".repeat(80));
    let rows = usize::from(a.parser.screen().size().0);
    a.send(&gpui::Keystroke::parse("shift-pageup").unwrap())
        .unwrap();
    assert_eq!(a.parser.screen().scrollback(), rows - 1);
    a.send(&gpui::Keystroke::parse("shift-pagedown").unwrap())
        .unwrap();
    assert_eq!(a.parser.screen().scrollback(), 0);
    assert!(ar.try_recv().is_err());
    a.scroll(5);
    let scroll = a.parser.screen().scrollback();
    assert!(scroll > 0);
    a.process(b"\x1b[5n");
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[0n");
    assert_eq!(a.parser.screen().scrollback(), scroll);
    a.finished = true;
    a.process(b"\x1b[6n");
    assert!(ar.try_recv().is_err());
}
#[test]
fn reports_reflect_the_current_grid_and_only_recognized_modes() {
    let mut parser = vt100::Parser::new_with_callbacks(8, 31, 0, Reports::default());
    parser.process(b"\x1b[18t\x1b[?25$p\x1b[?2004h\x1b[?2004$");
    parser.process(b"p\x1b[?25l\x1b[?25$p\x1b[?1006h\x1b[?1006$p");
    assert_eq!(
        std::mem::take(&mut parser.callbacks_mut().pending),
        b"\x1b[8;8;31t\x1b[?25;1$y\x1b[?2004;1$y\x1b[?25;2$y\x1b[?1006;1$y"
    );
    parser.screen_mut().set_size(9, 42);
    parser.process(b"\x1b[18t\x1b[?2004l\x1b[?2004$p\x1b[?7777$p\x1b[?25;1$p\x1b[21t");
    assert_eq!(
        parser.callbacks().pending,
        b"\x1b[8;9;42t\x1b[?2004;2$y\x1b[?7777;0$y"
    );
}
#[test]
fn terminal_control_keys_do_not_alias_unrelated_letters() {
    #[cfg(target_os = "macos")]
    {
        let mut k = gpui::Keystroke::parse("alt-o").unwrap();
        k.key_char = Some("ø".into());
        assert_eq!(encode(&k, false), "ø");
    }
    for (key, expected) in [
        ("ctrl-insert", ""),
        ("shift-insert", ""),
        ("insert", "\x1b[2~"),
        ("alt-pageup", "\x1b[5~"),
        ("ctrl-pagedown", "\x1b[6;5~"),
        ("ctrl-3", "\x1b"),
        ("ctrl-4", "\x1c"),
        ("ctrl-7", "\x1f"),
        ("ctrl-8", "\x7f"),
        ("ctrl-backspace", "\x08"),
        ("ctrl-1", ""),
        ("ctrl-c", "\x03"),
    ] {
        assert_eq!(
            encode(&gpui::Keystroke::parse(key).unwrap(), false),
            expected,
            "{key}"
        );
    }
}

#[test]
fn osc_color_queries_use_the_rendered_theme_and_never_echo_arbitrary_text() {
    let mut p = vt100::Parser::new_with_callbacks(10, 20, 0, Reports::default());
    p.process(b"\x1b]10;?;");
    assert!(p.callbacks_mut().pending.is_empty());
    p.process(b"?\x07");
    assert_eq!(
        std::mem::take(&mut p.callbacks_mut().pending),
        b"\x1b]10;rgb:1a1a/1c1c/1f1f\x1b\\\x1b]11;rgb:ffff/ffff/ffff\x1b\\"
    );
    p.callbacks_mut().dark = true;
    p.process(b"\x1b]11;?\x1b\\\x1b]4;2;?;232;?\x07");
    assert_eq!(std::mem::take(&mut p.callbacks_mut().pending),b"\x1b]11;rgb:1e1e/1e1e/1e1e\x1b\\\x1b]4;2;rgb:4e4e/9a9a/0606\x1b\\\x1b]4;232;rgb:0808/0808/0808\x1b\\");
    p.process(b"\x1b]52;c;?\x07\x1b]4;256;?\x07\x1b]11;rgb:ff/ff/ff\x07\x1b]4;0;?;99;data\x07\x1b]12;?;?\x07");
    assert!(p.callbacks_mut().pending.is_empty());
    p.process(&b"\x1b]12;?\x07".repeat(100));
    assert!(p.callbacks_mut().pending.len() <= 1024);
    assert_eq!(blend(0xffffff, 0, 128), 0x808080);
    assert_eq!(color(vt100::Color::Idx(255), 0), 0xeeeeee);
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn focus_events_follow_the_owning_terminal_even_during_reset() {
    let (mut a, mut b) = (sample(), sample());
    let setup = |t: &mut Terminal| {
        let (tx, rx) = std::sync::mpsc::sync_channel(8);
        t.input = tx;
        t.finished = false;
        rx
    };
    let ar = setup(&mut a);
    let br = setup(&mut b);
    a.focus_changed(true);
    assert!(ar.try_recv().is_err());
    a.process(b"\x1b[?100");
    a.process(b"4;2004h\x1b[?1004$p");
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[I\x1b[?1004;1$y");
    b.process(b"\x1b[?1004h");
    assert_eq!(br.try_recv().unwrap(), b"\x1b[O");
    a.focus_changed(true);
    a.focus_changed(false);
    a.focus_changed(false);
    b.focus_changed(true);
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[O");
    assert!(ar.try_recv().is_err());
    assert_eq!(br.try_recv().unwrap(), b"\x1b[I");
    b.process(b"\x1b[?1004l");
    b.focus_changed(false);
    assert!(br.try_recv().is_err());
    a.process(b"\x1b");
    a.process(b"c\x1b[?1004$p");
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[?1004;2$y");
    a.focus_changed(true);
    assert!(ar.try_recv().is_err());
    b.finished = true;
    b.process(b"\x1b[?1004h");
    b.focus_changed(true);
    assert!(br.try_recv().is_err());
    a.process(b"\x1b[?1004h");
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[I");
    b.is_program = true;
    b.keep_shell(Some(a));
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[O");
    let mut shell = b.take_shell().unwrap();
    shell.focus_changed(true);
    assert_eq!(ar.try_recv().unwrap(), b"\x1b[I");
}
#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn terminal_cursor_tracks_width_visibility_and_blink_modes() {
    let mut t = sample();
    t.finished = false;
    t.focus_changed(true);
    t.process("\x1bc一\x1b[H".as_bytes());
    assert!(t.blink());
    assert_eq!(t.cursor(), Some(Cursor::Block(0, 0)));
    t.process(b"\x1b[4 ");
    t.process(b"q");
    assert_eq!(t.cursor(), Some(Cursor::Underline(0., 14., 14.45)));
    assert!(!t.blink());
    t.process(b"\x1b[5 q");
    assert_eq!(t.cursor(), Some(Cursor::Bar(0., 0.)));
    t.cursor_visible = false;
    assert!(t.cursor().is_none());
    t.focus_changed(false);
    assert_eq!(t.cursor(), Some(Cursor::Outline(0., 0., 14.45)));
    t.focus_changed(true);
    t.process(b"\x1b[0 q\x1b[?12l");
    assert!(!t.blink());
    t.process(b"\x1b[?25l");
    assert!(t.cursor().is_none());
    t.process(b"\x1bc");
    assert!(t.blink());
    assert_eq!(t.cursor(), Some(Cursor::Block(0, 0)));
}

#[test]
fn terminal_selection_crosses_scrollback_without_moving_the_view() {
    let mut p = vt100::Parser::new(3, 6, 2000);
    p.process(b"first\r\none longword\r\nthird\r\nfourth\r\nlast");
    let s = p.screen_mut();
    let mut selection = Selection::default();
    s.set_scrollback(1);
    selection.all(s);
    assert_eq!(
        selection.text(s).unwrap(),
        "first\none longword\nthird\nfourth\nlast"
    );
    assert_eq!(s.scrollback(), 1);
    assert_eq!(selection.visible(s), Some(((0, 0), (2, 6))));
    selection.begin(s, (0, 1), 2);
    assert_eq!(selection.text(s).unwrap(), "longword");
    assert_eq!(s.scrollback(), 1);
    s.set_scrollback(0);
    assert!(selection.visible(s).is_none());
    s.set_scrollback(2);
    selection.begin(s, (0, 3), 3);
    assert_eq!(selection.text(s).unwrap(), "one longword");
    assert_eq!(selection.visible(s), Some(((0, 0), (1, 6))));
    selection.extend((-3, 2));
    assert_eq!(selection.text(s).unwrap(), "rst\none longword");
    selection.extend((1, 4));
    assert_eq!(selection.text(s).unwrap(), "one longword\nthird\nfour");
    assert_eq!(s.scrollback(), 2);
}
#[test]
fn terminal_selection_respects_wide_cells_and_alternate_buffers() {
    let mut p = vt100::Parser::new(3, 12, 2000);
    p.process("id 東京 ok\r\none\r\ntwo\r\nthree".as_bytes());
    let mut selection = Selection::default();
    p.screen_mut().set_scrollback(1);
    selection.begin(p.screen_mut(), (0, 4), 2);
    assert_eq!(selection.text(p.screen_mut()).unwrap(), "東京");
    p.process(b"\x1b[?1049h\x1b[Halternate");
    selection.all(p.screen_mut());
    assert_eq!(selection.text(p.screen_mut()).unwrap().trim(), "alternate");
}

#[cfg(all(feature = "snapshots", unix))]
#[test]
fn alternate_buffer_wheel_follows_the_current_program_mode() {
    use crate::terminal_mouse::Action::Wheel;
    use gpui::{Modifiers, point, px};
    let mut t = sample();
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    t.input = tx;
    t.finished = false;
    let pos = point(px(0.), px(0.));
    let plain = Modifiers::default();
    assert!(!t.report_mouse(Wheel(2), pos, plain).unwrap());
    assert_eq!(t.wheel(10.), 0);
    t.process(b"\x1b[?1049h");
    assert_eq!(t.wheel(2.), 0);
    assert!(t.report_mouse(Wheel(3), pos, plain).unwrap());
    assert_eq!(rx.try_recv().unwrap(), b"\x1b[A");
    t.process(b"\x1b[?1h");
    assert!(t.report_mouse(Wheel(-2), pos, plain).unwrap());
    assert_eq!(rx.try_recv().unwrap(), b"\x1bOB");
    assert!(
        !t.report_mouse(
            Wheel(-1),
            pos,
            Modifiers {
                shift: true,
                ..plain
            }
        )
        .unwrap()
    );
    t.process(b"\x1b[?1000h\x1b[?1006h");
    assert!(t.report_mouse(Wheel(1), pos, plain).unwrap());
    assert_eq!(rx.try_recv().unwrap(), b"\x1b[<64;1;1M");
    t.process(b"\x1b[?1000l\x1b[?1049l");
    assert!(!t.report_mouse(Wheel(1), pos, plain).unwrap());
    assert!(rx.try_recv().is_err());
}

#[cfg(all(feature = "snapshots", unix))]
#[test]
fn shift_click_extends_the_terminal_selection_across_history() {
    use gpui::{point, px};
    let mut t = sample();
    t.parser = vt100::Parser::new_with_callbacks(3, 10, 2000, Reports::default());
    t.parser.process(b"first\r\nsecond\r\nthird\r\nlast");
    let cell = |col: f32, row: f32| point(px(col * COLUMN), px(row * 16.));
    t.scroll(1);
    t.select(cell(2., 0.), 1, false, false);
    t.selection.dragging = false;
    t.scroll(-1);
    t.select(cell(3., 1.), 1, true, false);
    assert_eq!(t.copy().unwrap(), "rst\nsecond\nthi");
    assert_eq!(t.parser.screen().scrollback(), 0);
    t.select(cell(1., 0.), 0, false, false);
    assert_eq!(t.copy().unwrap(), "rst\ns");
    t.select(cell(2., 2.), 2, false, false);
    assert_eq!(t.copy().unwrap(), "last");
    t.select(cell(2., 0.), 1, true, false);
    assert_eq!(t.copy().unwrap(), "cond\nthird\nlast");
}

#[test]
fn word_and_line_drags_keep_paths_and_urls_intact() {
    let mut p = vt100::Parser::new(5, 36, 2000);
    p.process(
        "one 'src/東京/my-file.rs' two\r\nnext https://example.test/a-b\r\nlast line".as_bytes(),
    );
    let screen = p.screen_mut();
    let mut s = Selection::default();
    s.begin(screen, (0, 13), 2);
    assert_eq!(s.text(screen).unwrap(), "src/東京/my-file.rs");
    s.drag_to(screen, (0, 1));
    assert_eq!(s.text(screen).unwrap(), "one 'src/東京/my-file.rs");
    s.drag_to(screen, (1, 15));
    assert_eq!(
        s.text(screen).unwrap(),
        "src/東京/my-file.rs' two\nnext https://example.test/a-b"
    );
    s.begin(screen, (1, 3), 3);
    s.drag_to(screen, (2, 1));
    assert_eq!(
        s.text(screen).unwrap(),
        "next https://example.test/a-b\nlast line"
    );
    s.drag_to(screen, (0, 12));
    assert_eq!(
        s.text(screen).unwrap(),
        "one 'src/東京/my-file.rs' two\nnext https://example.test/a-b"
    );
}

#[cfg(all(feature = "snapshots", unix))]
#[test]
fn rectangular_drag_uses_columns_across_scrollback_and_wide_text() {
    use gpui::{point, px};
    let mut t = sample();
    t.parser = vt100::Parser::new_with_callbacks(3, 12, 2000, Reports::default());
    t.parser
        .process("aa123 zz\r\na東京 x\r\nbb456 yy\r\ncc789 xx".as_bytes());
    let cell = |col: f32, row: f32| point(px(col * COLUMN), px(row * 16.));
    t.scroll(1);
    t.select(cell(2., 0.), 1, false, true);
    t.scroll(-1);
    t.select(cell(5., 2.), 0, false, false);
    assert_eq!(t.copy().unwrap(), "123\n東京\n456\n789");
    assert_eq!(t.parser.screen().scrollback(), 0);
    assert!(t.selection.columns(t.parser.screen(), 0).contains(&1));
    assert!(!t.selection.columns(t.parser.screen(), 1).contains(&1));
    assert!(!t.selection.columns(t.parser.screen(), 1).contains(&5));
    t.select(cell(5., 2.), 1, false, true);
    t.select(cell(5., 0.), 0, false, false);
    assert!(t.copy().is_none());
    t.scroll(1);
    t.select(cell(2., 0.), 0, false, false);
    assert_eq!(t.copy().unwrap(), "123\n東京\n456\n789");
    assert_eq!(t.parser.screen().scrollback(), 1);
    t.select(cell(1., 0.), 1, false, false);
    t.select(cell(2., 1.), 0, false, false);
    assert_eq!(t.copy().unwrap(), "a123 zz\na");
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn graphics_shifts_preserve_escape_payloads_split_utf8_and_session_state() {
    let mut t = sample();
    let stream = "\x1bc\x1b)0\x0el\x1b[31mqqk\x1b[0m\r\nx東京x\r\nmqqj\x0fq";
    for b in stream.as_bytes() {
        t.process(&[*b]);
    }
    assert_eq!(t.parser.screen().contents(), "┌──┐\n│東京│\n└──┘q");
    assert_eq!(
        t.parser.screen().cell(0, 1).unwrap().fgcolor(),
        vt100::Color::Idx(1)
    );
    t.process(b"\x1b(0\x1b7\x1b(B\x1b8\x1b]0;qqqq\x07q\x1b(B\x1b*0\x1bNqq\x1b(A#");
    assert!(t.parser.screen().contents().ends_with("q──q£"));
    t.process(b"\x1bc\x0eqq#");
    assert_eq!(t.parser.screen().contents(), "qq#");
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn cursor_aliases_and_repeats_work_in_both_terminal_buffers() {
    let mut t = sample();
    t.process(b"\x1bc\x1b(0q\x1b[3");
    t.process(b"b\x1b(B\x1b[s\x1b[2;2fB\x1b[2aC\x1b[e\x1b[1");
    t.process(b"`D\x1b[uE");
    assert_eq!(t.parser.screen().contents(), "────E\n B  C\nD");
    t.process(b"\x1b[?1047h\x1b[H\x1b[?1048h\x1b[3;3f!\x1b[?1048lA");
    assert!(t.parser.screen().alternate_screen());
    assert_eq!(t.parser.screen().contents(), "A\n\n  !");
    t.process(b"\x1b[?1047l");
    assert_eq!(t.parser.screen().contents(), "────E\n B  C\nD");
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn tab_stops_and_vertical_controls_follow_the_active_buffer() {
    let mut t = sample();
    t.process(b"\x1bc\x1b[3g\x1b[4G\x1bH\x1b[7G\x1bH\r\tA\x1b[IB");
    assert_eq!(t.parser.screen().contents(), "   A  B");
    t.process(b"\x1b[2Z\x1b[g\r\t");
    assert_eq!(t.parser.screen().cursor_position(), (0, 6));
    t.process(b"\x1b[?1049h\t");
    assert_eq!(t.parser.screen().cursor_position(), (0, 8));
    t.process(b"\x1b[?1049l\x1bD!\x1bEN\x1b[20h\nZ");
    assert_eq!(t.parser.screen().contents(), "   A  B\n      !\nN\nZ");
    t.process(b"\x1bc\x1b[2I");
    assert_eq!(t.parser.screen().cursor_position(), (0, 16));
}
#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn soft_reset_preserves_text_position_and_tabs_but_clears_input_modes() {
    let mut t = sample();
    t.process(b"\x1bc\x1b[3gABC\x1bH\x1b[?1;2004h\x1b[?25l\x1b[20h\x1b[31m\x1b(0\x1b[!");
    t.process(b"pq\nx\r\t");
    let screen = t.parser.screen();
    assert_eq!(screen.contents(), "ABCq\nx");
    assert_eq!(screen.cursor_position(), (1, 3));
    assert!(!screen.application_cursor() && !screen.bracketed_paste() && !screen.hide_cursor());
    assert_eq!(screen.fgcolor(), vt100::Color::Default);
    assert!(t.charset.newline && t.parser.callbacks().newline);
    t.process(b"\x1bcabc\ndef\x1b[20l\n!");
    assert_eq!(t.parser.screen().contents(), "abc\ndef\n   !");
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn wrapping_and_insert_mode_handle_split_wide_characters_and_reset() {
    let mut t = sample();
    t.parser.screen_mut().set_size(4, 8);
    for b in "\x1bcabcd\r\x1b[4h東X\x1b[4l!\x1b[2;1H\x1b[?7l1234567890".as_bytes() {
        t.process(&[*b]);
    }
    assert_eq!(t.parser.screen().contents(), "東X!bcd\n12345670");
    t.process(b"\x1b[?7hA\x1b[4h\x1b[!pB");
    // Physical rows and pending wrap match Koala's xterm buffer.
    assert_eq!(
        t.parser.screen().rows(0, 8).take(3).collect::<Vec<_>>(),
        ["東X!bcd", "12345670", "AB"]
    );
    assert!(t.parser.screen().row_wrapped(1));
    assert_eq!(t.parser.screen().cursor_position(), (2, 2));
    assert!(!t.parser.callbacks().insert);
    assert!(!t.parser.callbacks().nowrap);
}
#[cfg(all(test, feature = "snapshots", unix))]
#[test]
fn extended_color_space_and_underline_controls_remain_local() {
    let mut t = sample();
    t.process(b"\x1bc\x1b[38:2::12:13:14;48:2:0:50:51:52;4:3mX\x1b[4:0mY");
    let cell = t.parser.screen().cell(0, 0).unwrap();
    assert_eq!(cell.fgcolor(), vt100::Color::Rgb(12, 13, 14));
    assert_eq!(cell.bgcolor(), vt100::Color::Rgb(50, 51, 52));
    assert!(cell.underline());
    assert!(!t.parser.screen().cell(0, 1).unwrap().underline());
}

#[test]
fn emoji_grid_and_selection_use_the_same_columns() {
    let mut parser = vt100::Parser::new(4, 8, 16);
    parser.process("1234567🙂🌟東京e\u{301}".as_bytes());
    assert!(parser.screen().row_wrapped(0));
    assert_eq!(parser.screen().cursor_position(), (1, 6));
    assert_eq!(parser.screen().cell(0, 7).unwrap().contents(), "🙂");
    let selected = Selection {
        anchor: Some((0, 7)),
        cursor: Some((1, 6)),
        ..Default::default()
    };
    assert_eq!(
        selected.text(parser.screen_mut()).as_deref(),
        Some("🙂🌟東京e\u{301}")
    );
}

#[cfg(all(test, feature = "snapshots", unix))]
#[test]
#[ignore = "requires the project xterm.js package and node"]
fn compare_xterm_buffers() {
    let output = std::process::Command::new("node")
        .arg(concat!(env!("CARGO_MANIFEST_DIR"), "/verify-terminal.cjs"))
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let cases: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
    assert!(!cases.is_empty());
    let mut t = sample();
    for case in &cases {
        let input = case["input"].as_str().unwrap().as_bytes();
        for size in [1, 3, 8192] {
            t.parser = vt100::Parser::new_with_callbacks(4, 8, 2000, Reports::default());
            t.decoder = vte::Parser::new();
            t.charset = Charset::default();
            t.utf8_tail.clear();
            for chunk in input.chunks(size) {
                t.process(chunk);
            }
            let s = t.parser.screen();
            let actual = serde_json::json!({
                "rows":s.rows(0,8).collect::<Vec<_>>(),
                "cursor":s.cursor_position(),
                "alternate":s.alternate_screen(),
                "paste":s.bracketed_paste(),
                "application":s.application_cursor()
            });
            assert_eq!(
                actual, case["expected"],
                "{} with read size {size}",
                case["name"]
            );
        }
    }
}
