//! Mouse reporting is opt-in for the foreground terminal program. Without a
//! request from that program, the editor retains selection and scrollback.
use gpui::{Modifiers, MouseButton};
use vt100::{MouseProtocolEncoding as Encoding, MouseProtocolMode as Mode};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Press(MouseButton),
    Release(MouseButton),
    Move(Option<MouseButton>),
    Wheel(isize),
}
#[derive(Default)]
pub struct Pointer {
    held: Option<MouseButton>,
    last: Option<(u16, u16, u8)>,
}
fn number(button: MouseButton) -> Option<u8> {
    match button {
        MouseButton::Left => Some(0),
        MouseButton::Middle => Some(1),
        MouseButton::Right => Some(2),
        MouseButton::Navigate(_) => None,
    }
}
fn report(encoding: Encoding, button: u8, col: u16, row: u16, release: bool) -> Vec<u8> {
    let (x, y) = (u32::from(col) + 1, u32::from(row) + 1);
    if encoding == Encoding::Sgr {
        let end = if release { 'm' } else { 'M' };
        return format!("\x1b[<{button};{x};{y}{end}").into_bytes();
    }
    let code = if release { button | 3 } else { button };
    let mut bytes = b"\x1b[M".to_vec();
    bytes.push(32 + code);
    for n in [x, y] {
        if encoding == Encoding::Default {
            if n > 223 {
                return vec![];
            }
            bytes.push((n + 32) as u8);
        } else {
            if n > 2015 {
                return vec![];
            }
            bytes.extend_from_slice(
                char::from_u32(n + 32)
                    .unwrap()
                    .encode_utf8(&mut [0; 4])
                    .as_bytes(),
            );
        }
    }
    bytes
}
impl Pointer {
    pub fn clear(&mut self) {
        *self = Self::default();
    }
    // None allows native selection. An empty buffer consumes an event that
    // should not generate input, such as motion inside the same terminal cell.
    pub fn handle(
        &mut self,
        screen: &vt100::Screen,
        event: Action,
        col: u16,
        row: u16,
        mods: Modifiers,
    ) -> Option<Vec<u8>> {
        let mode = screen.mouse_protocol_mode();
        if mode == Mode::None || screen.scrollback() != 0 {
            self.clear();
            return None;
        }
        if mods.shift && !matches!(event,Action::Release(b) if self.held==Some(b)) {
            return None;
        }
        let mut repeat = 1;
        let base = match event {
            Action::Press(b) => {
                let id = number(b)?;
                self.last = None;
                self.held = Some(b);
                id
            }
            Action::Release(b) => {
                if self.held != Some(b) {
                    return None;
                }
                self.clear();
                if mode == Mode::Press {
                    return Some(vec![]);
                }
                number(b)?
            }
            Action::Wheel(change) => {
                if mode == Mode::Press {
                    return None;
                }
                repeat = change.unsigned_abs().min(32);
                if change > 0 { 64 } else { 65 }
            }
            Action::Move(down) => {
                if !matches!(mode, Mode::AnyMotion | Mode::ButtonMotion)
                    || down.is_none() && mode == Mode::ButtonMotion
                    || down != self.held
                {
                    return None;
                }
                let button = match down {
                    Some(b) => number(b)?,
                    None => 3,
                };
                32 + button
            }
        };
        let code = base
            + if mode == Mode::Press {
                0
            } else {
                8 * u8::from(mods.alt) + 16 * u8::from(mods.control)
            };
        if matches!(event, Action::Move(_)) {
            let position = (col, row, code);
            if self.last == Some(position) {
                return Some(vec![]);
            }
            self.last = Some(position);
        }
        Some(
            report(
                screen.mouse_protocol_encoding(),
                code,
                col,
                row,
                matches!(event, Action::Release(_)),
            )
            .repeat(repeat),
        )
    }
}

#[test]
fn xterm_modes_respect_selection_motion_and_release() {
    let mut parser = vt100::Parser::new(24, 80, 100);
    let mut mouse = Pointer::default();
    let left = MouseButton::Left;
    let plain = Modifiers::default();
    let shifted = Modifiers {
        shift: true,
        ..plain
    };
    let down = Action::Press(left);
    let up = Action::Release(left);
    assert_eq!(mouse.handle(parser.screen(), down, 1, 2, plain), None);
    parser.process(b"\x1b[?1002h\x1b[?1006h");
    assert_eq!(mouse.handle(parser.screen(), down, 1, 2, shifted), None);
    assert_eq!(mouse.handle(parser.screen(), up, 1, 2, plain), None);
    assert_eq!(
        mouse.handle(parser.screen(), Action::Move(None), 1, 2, plain),
        None
    );
    assert_eq!(
        mouse.handle(parser.screen(), down, 1, 2, plain).unwrap(),
        b"\x1b[<0;2;3M"
    );
    let motion = Action::Move(Some(left));
    assert_eq!(
        mouse.handle(parser.screen(), motion, 2, 3, plain).unwrap(),
        b"\x1b[<32;3;4M"
    );
    assert!(
        mouse
            .handle(parser.screen(), motion, 2, 3, plain)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        mouse.handle(parser.screen(), up, 3, 4, shifted).unwrap(),
        b"\x1b[<0;4;5m"
    );
    assert_eq!(
        mouse
            .handle(parser.screen(), Action::Wheel(-2), 0, 0, plain)
            .unwrap(),
        b"\x1b[<65;1;1M\x1b[<65;1;1M"
    );
    parser.process(b"\x1b[?1002l\x1b[?1003h");
    assert_eq!(
        mouse
            .handle(parser.screen(), Action::Move(None), 1, 1, plain)
            .unwrap(),
        b"\x1b[<35;2;2M"
    );
    parser.process(b"\x1b[?1003l");
    assert_eq!(mouse.handle(parser.screen(), down, 0, 0, plain), None);
}
#[test]
fn legacy_coordinates_preserve_raw_bytes_and_never_wrap() {
    assert_eq!(report(Encoding::Default, 0, 127, 0, false), b"\x1b[M \xa0!");
    assert_eq!(report(Encoding::Utf8, 1, 127, 0, true), b"\x1b[M#\xc2\xa0!");
    assert!(report(Encoding::Default, 2, 223, 0, false).is_empty());
    assert!(report(Encoding::Utf8, 2, 2015, 0, false).is_empty());
    assert_eq!(
        report(Encoding::Sgr, 2, 255, 400, false),
        b"\x1b[<2;256;401M"
    );
}
