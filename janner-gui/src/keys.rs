//! Keys: a keystroke as core reads keys, and where it goes (the open
//! box or picker, the session's keys, the list's commands).

use gpui_kit::*;

use crate::app::*;

/// The window's key for `keystroke`, as core reads keys (control.rs),
/// if it has one: with Cmd or Alt held, none (those are the system's and
/// the inputs').
pub fn key_of(keystroke: &Keystroke) -> Option<Key> {
    let m = keystroke.modifiers;
    if m.platform || m.alt || m.function {
        return None;
    }
    if m.control {
        return match keystroke.key.as_str() {
            "h" => Some(Key::CtrlH),
            "l" => Some(Key::CtrlL),
            "d" => Some(Key::CtrlD),
            "u" => Some(Key::CtrlU),
            "c" => Some(Key::CtrlC),
            _ => None,
        };
    }
    Some(match keystroke.key.as_str() {
        "enter" => Key::Enter,
        "escape" => Key::Esc,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "tab" if m.shift => Key::BackTab,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        _ => {
            let typed = keystroke.key_char.as_deref()?;
            let mut chars = typed.chars();
            let c = chars.next()?;
            if chars.next().is_some() {
                return None;
            }
            Key::Char(c)
        }
    })
}

impl Janner {
    pub fn list_key(&mut self, key: Key, window: &mut Window, cx: &mut Context<Self>) {
        // Esc lets a meeting in the details go.
        if key == Key::Esc && self.meeting.take().is_some() {
            return cx.notify();
        }
        // Just after work ends, 1–5 rate it rather than pick views.
        if let Key::Char(c @ '1'..='5') = key
            && let Some(session) = self.rating_open()
        {
            self.rate(session, c as u8 - b'0', window, cx);
            return cx.notify();
        }
        if self.focus_shown() {
            match key {
                Key::Esc | Key::Char('f') => {
                    self.focus_view = false;
                    return cx.notify();
                }
                Key::Char('w' | 's' | 'n' | 'i' | 'b' | 'm' | 'r' | 'x' | '{' | '}') => {}
                _ => return,
            }
        }
        // The TUI's q and Ctrl+C: the window quits on ⌘Q alone.
        if matches!(key, Key::Char('q') | Key::CtrlC) {
            return;
        }
        if let Some(command) = control::command_for(key, self.pane, &self.cursor) {
            self.run_command(command, window, cx);
        }
        self.scroll_to_selection();
        cx.notify();
    }

    /// Every key down in the window: the open box's and pickers' few
    /// (the inputs take the rest), else the panes'. True when taken.
    pub fn key_down(
        &mut self,
        keystroke: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = key_of(keystroke);
        if self.line.is_some() {
            match key {
                Some(Key::Esc) => self.close_line(window, cx),
                Some(Key::Tab) => self.complete_activity(window, cx),
                _ => return false,
            }
            return true;
        }
        // The away question takes the keys, but not Cmd's.
        if self.away.is_some() && !keystroke.modifiers.platform {
            self.away_key(keystroke, window, cx);
            return true;
        }
        match &self.overlay {
            // j k (or the arrows, Space) scroll it; any other key closes.
            Some(Overlay::Help) => {
                let by = match keystroke.key.as_str() {
                    "j" | "down" => 60.,
                    "k" | "up" => -60.,
                    "space" | "pagedown" => 400.,
                    "pageup" => -400.,
                    _ => {
                        self.overlay = None;
                        return true;
                    }
                };
                let handle = &self.panel_scroll;
                let offset = handle.offset();
                let y = (-f32::from(offset.y) + by).clamp(0., f32::from(handle.max_offset().y));
                handle.set_offset(point(offset.x, px(-y)));
                cx.notify();
                return true;
            }
            Some(Overlay::Book(_)) => {
                if let Some(key) = key {
                    self.booker_key(key, window, cx);
                }
                return true;
            }
            Some(
                Overlay::Palette { .. }
                | Overlay::Search { .. }
                | Overlay::Projects { .. }
                | Overlay::Slot { .. }
                | Overlay::Themes { .. },
            ) => {
                match key {
                    Some(Key::Esc) => self.close_overlay(window, cx),
                    Some(Key::Down) => self.move_choice(1, cx),
                    Some(Key::Up) => self.move_choice(-1, cx),
                    Some(Key::Tab) => self.complete_palette(window, cx),
                    _ => return false,
                }
                cx.notify();
                return true;
            }
            None => {}
        }
        match key {
            Some(key) => {
                self.list_key(key, window, cx);
                true
            }
            None => false,
        }
    }
}
