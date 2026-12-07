//! Mouse reports and wheel turns, as xterm 5.5 decides them: the core's
//! `CoreMouseService.triggerMouseEvent` (`common/services/CoreMouseService.ts`)
//! and the browser terminal's two wheel listeners (`browser/Terminal.ts:607-661`
//! with 690-704, and 800-825).

#[cfg(test)]
mod tests;

use super::{arrows, Arrow, MouseAction, MouseButton, MouseEvent, Wheel};
use crate::screen::Screen;
use crate::{Modes, MouseEncoding, MouseProtocol, MouseTracking};

/// The reporter's memory: the last event that passed the protocol, so a
/// move to the same place is not reported twice. Only RIS forgets it.
#[derive(Debug, Default)]
pub(crate) struct MouseReports {
    last: Option<Reported>,
}

/// An event as the protocol left it (xterm's `ICoreMouseEvent` after the
/// checks): its cell 1-based, and the modifiers the protocol keeps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Reported {
    col: usize,
    row: usize,
    x: u32,
    y: u32,
    button: MouseButton,
    action: MouseAction,
    shift: bool,
    alt: bool,
    ctrl: bool,
}

impl MouseReports {
    /// The report of `event` under the program's protocol, or `None` when
    /// it reports nothing (`triggerMouseEvent`, 242-291).
    pub(crate) fn report(
        &mut self,
        event: &MouseEvent,
        protocol: MouseProtocol,
        screen: &Screen,
    ) -> Option<Vec<u8>> {
        if event.col >= screen.cols() || event.row >= screen.rows() {
            return None;
        }
        // The combinations that make no sense.
        match (event.button, event.action) {
            (MouseButton::Wheel, MouseAction::Move) => return None,
            (MouseButton::None, action) if action != MouseAction::Move => return None,
            _ => {}
        }
        let mut reported = Reported {
            col: event.col + 1,
            row: event.row + 1,
            x: event.x,
            y: event.y,
            button: event.button,
            action: event.action,
            shift: event.mods.shift,
            alt: event.mods.alt,
            ctrl: event.mods.ctrl,
        };
        let pixels = protocol.encoding == MouseEncoding::SgrPixels;
        let repeated = self
            .last
            .is_some_and(|last| last.same_place(&reported, pixels));
        if reported.action == MouseAction::Move && repeated {
            return None;
        }
        if !restrict(protocol.tracking, &mut reported) {
            return None;
        }
        // Kept even when the encoding then drops the report (line 288).
        self.last = Some(reported);
        encode(&reported, protocol.encoding)
    }

    /// What a wheel turn of `lines` whole lines does: a report when the
    /// program tracks the wheel, arrow keys on a screen with no scrollback
    /// (neither for a turn of no whole line), else a scroll of the view,
    /// whatever its lines: xterm's viewport scrolls by the turn's pixels,
    /// a part of a line too (`Viewport.handleWheel`,
    /// `browser/Viewport.ts:256-262`). With Shift held, nothing: xterm reads
    /// no vertical scroll then (`Viewport.getLinesScrolled` and
    /// `_getPixelsScrolled`, `browser/Viewport.ts:301-304, 349-352`), so it
    /// neither reports, nor sends arrows, nor scrolls.
    pub(crate) fn wheel(
        &mut self,
        event: &MouseEvent,
        lines: u32,
        modes: Modes,
        screen: &Screen,
    ) -> Wheel {
        if event.mods.shift {
            return Wheel::Nothing;
        }
        // xterm's VT200, DRAG and ANY take wheel events (690-704).
        let tracked = matches!(
            modes.mouse.tracking,
            MouseTracking::Normal | MouseTracking::ButtonEvent | MouseTracking::AnyEvent
        );
        if tracked {
            if lines == 0 {
                return Wheel::Nothing;
            }
            return match self.report(event, modes.mouse, screen) {
                Some(bytes) => Wheel::Send(bytes),
                None => Wheel::Nothing,
            };
        }
        // Without scrollback (`less`, `vim`), the wheel is the arrow keys
        // (800-825).
        if !screen.has_scrollback() {
            if lines == 0 {
                return Wheel::Nothing;
            }
            let arrow = match event.action {
                MouseAction::Up => Arrow::Up,
                MouseAction::Down | MouseAction::Move => Arrow::Down,
            };
            let count = usize::try_from(lines).unwrap_or(usize::MAX);
            return Wheel::Send(arrows(arrow, count, modes.cursor_keys_app));
        }
        Wheel::ScrollView
    }
}

impl Reported {
    /// `_equalEvents`: the same cell (or pixel), button, action and
    /// modifiers.
    fn same_place(&self, other: &Self, pixels: bool) -> bool {
        let place = if pixels {
            (self.x, self.y) == (other.x, other.y)
        } else {
            (self.col, self.row) == (other.col, other.row)
        };
        place
            && (self.button, self.action) == (other.button, other.action)
            && (self.ctrl, self.alt, self.shift) == (other.ctrl, other.alt, other.shift)
    }
}

/// The protocol's `restrict` (13-83): whether it reports the event, and the
/// modifiers it keeps.
fn restrict(tracking: MouseTracking, event: &mut Reported) -> bool {
    match tracking {
        MouseTracking::Off => false,
        MouseTracking::X10 => {
            if event.button == MouseButton::Wheel || event.action != MouseAction::Down {
                return false;
            }
            (event.ctrl, event.alt, event.shift) = (false, false, false);
            true
        }
        MouseTracking::Normal => event.action != MouseAction::Move,
        MouseTracking::ButtonEvent => {
            !(event.action == MouseAction::Move && event.button == MouseButton::None)
        }
        MouseTracking::AnyEvent => true,
    }
}

/// `eventCode` (92-114): the button, the action and the modifiers in one
/// number. Only SGR reports which button was released.
fn event_code(event: &Reported, sgr: bool) -> u32 {
    let mut code =
        u32::from(event.ctrl) << 4 | u32::from(event.shift) << 2 | u32::from(event.alt) << 3;
    if event.button == MouseButton::Wheel {
        code |= 64 | u32::from(event.action == MouseAction::Down);
        return code;
    }
    code |= match event.button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None | MouseButton::Wheel => 3,
    };
    match event.action {
        MouseAction::Move => code |= 32,
        MouseAction::Up if !sgr => code |= 3,
        _ => {}
    }
    code
}

/// The encodings (121-151). DEFAULT's three values are raw bytes, one each
/// (sent through the binary channel, not UTF-8), and a value past 255 drops
/// the report.
fn encode(event: &Reported, encoding: MouseEncoding) -> Option<Vec<u8>> {
    let released = event.action == MouseAction::Up && event.button != MouseButton::Wheel;
    let end = if released { 'm' } else { 'M' };
    match encoding {
        MouseEncoding::Default => {
            let value = |n: usize| u8::try_from(n + 32).ok();
            let code = value(event_code(event, false) as usize)?;
            Some(vec![
                0x1B,
                b'[',
                b'M',
                code,
                value(event.col)?,
                value(event.row)?,
            ])
        }
        MouseEncoding::Sgr => {
            let code = event_code(event, true);
            Some(format!("\x1b[<{code};{};{}{end}", event.col, event.row).into_bytes())
        }
        MouseEncoding::SgrPixels => {
            let code = event_code(event, true);
            Some(format!("\x1b[<{code};{};{}{end}", event.x, event.y).into_bytes())
        }
    }
}
