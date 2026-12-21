//! Capture from anywhere: a shortcut from any app (`capture_shortcut`,
//! ⌃⌥Space unless set) opens a small box near the top of the screen; a
//! line typed there goes to Janner as `c` captures it (quick add: plain,
//! to the Inbox; `p:home on:fri` where it says). Enter captures, Esc or
//! a click elsewhere closes it, and from another app you're back there.
//!
//! The shortcut's through the system's hotkeys (global-hotkey: Carbon's
//! on macOS, no permission asked); one that's taken or can't be read is
//! said, and the box is still `/capture`'s `c` away in the window.

use std::str::FromStr;

use global_hotkey::hotkey::HotKey;
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme as _, StyledExt as _};
use gpui_kit::*;

use crate::app::Janner;

/// The box's width, in points.
const WIDTH: f32 = 600.;

/// The shortcut, listened for while Janner runs.
pub struct Shortcut {
    // Kept alive: the hotkey's registered while it is.
    _manager: GlobalHotKeyManager,
    _listening: Task<()>,
}

impl Janner {
    /// Listens for `capture_shortcut` from any app; none when it's empty.
    /// What's wrong with it, when it can't be had.
    pub fn listen_for_capture(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<Option<Shortcut>, String> {
        let typed = self.settings.capture_shortcut.trim().to_string();
        if typed.is_empty() {
            return Ok(None);
        }
        let hotkey = HotKey::from_str(&typed)
            .map_err(|e| format!("The capture shortcut {typed} can't be read: {e}"))?;
        let manager =
            GlobalHotKeyManager::new().map_err(|e| format!("No shortcut from other apps: {e}"))?;
        manager.register(hotkey).map_err(|_| {
            format!(
                "The capture shortcut {typed} is taken by another app: \
                     capture_shortcut in settings.conf sets another."
            )
        })?;
        let (send, receive) = async_channel::unbounded();
        let id = hotkey.id();
        GlobalHotKeyEvent::set_event_handler(Some(move |event: GlobalHotKeyEvent| {
            if event.id == id && event.state == HotKeyState::Pressed {
                let _ = send.try_send(());
            }
        }));
        let listening = cx.spawn_in(window, async move |this, cx| {
            while receive.recv().await.is_ok() {
                if this
                    .update_in(cx, |this, window, cx| this.open_capture(window, cx))
                    .is_err()
                {
                    break;
                }
            }
        });
        Ok(Some(Shortcut {
            _manager: manager,
            _listening: listening,
        }))
    }

    /// The capture box, near the top of the main screen; pressed again
    /// while it's open, closed.
    pub fn open_capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(open) = self.capture.take()
            && open
                .update(cx, |_, window, _| window.remove_window())
                .is_ok()
        {
            return;
        }
        // From another app, back there once it closes.
        let from_elsewhere = cx.active_window().is_none();
        let screen = cx
            .primary_display()
            .map(|d| d.bounds())
            .unwrap_or(Bounds::new(
                point(px(0.), px(0.)),
                size(px(1440.), px(900.)),
            ));
        let bounds = Bounds {
            origin: point(
                screen.origin.x + (screen.size.width - px(WIDTH)) / 2.,
                screen.origin.y + screen.size.height * 0.22,
            ),
            size: size(px(WIDTH), px(108.)),
        };
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            is_movable: false,
            focus: true,
            show: true,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };
        let janner = cx.entity();
        let main = window.window_handle();
        cx.activate(true);
        let opening = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| CaptureBox::new(janner, main, from_elsewhere, window, cx))
        });
        cx.spawn(async move |this, cx| match opening.await {
            Ok((handle, _)) => {
                let _ = this.update(cx, |this, _| this.capture = Some(handle));
            }
            Err(e) => eprintln!("janner: couldn't open the capture box: {e}"),
        })
        .detach();
    }
}

/// The box: one line, what's wrong with it if it was, and its keys.
pub struct CaptureBox {
    janner: WeakEntity<Janner>,
    /// Janner's main window, where the capture's said.
    main: AnyWindowHandle,
    input: Entity<InputState>,
    error: Option<String>,
    /// Opened from another app: Janner steps back once it closes.
    from_elsewhere: bool,
    _subscriptions: Vec<Subscription>,
}

impl CaptureBox {
    fn new(
        janner: Entity<Janner>,
        main: AnyWindowHandle,
        from_elsewhere: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Capture: what came up (p: on: due: as in quick add)")
        });
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                if let InputEvent::PressEnter { .. } = event {
                    this.capture(window, cx);
                }
            }),
            // Clicked away from: gone.
            cx.observe_window_activation(window, |this, window, cx| {
                if !window.is_window_active() {
                    this.close(window, cx);
                }
            }),
        ];
        Self {
            janner: janner.downgrade(),
            main,
            input,
            error: None,
            from_elsewhere,
            _subscriptions: subscriptions,
        }
    }

    /// The line captured, as `c` does; the box closed, or kept open with
    /// what's wrong.
    fn capture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.input.read(cx).value().trim().to_string();
        if text.is_empty() {
            return self.close(window, cx);
        }
        let janner = self.janner.clone();
        let mut failed = None;
        let _ = self.main.update(cx, |_, main, cx| {
            let _ = janner.update(cx, |janner, cx| match janner.planner.capture(&text) {
                Ok(done) => janner.act(Ok(done), main, cx),
                Err(e) => failed = Some(e.to_string()),
            });
        });
        match failed {
            Some(e) => {
                self.error = Some(e);
                cx.notify();
            }
            None => self.close(window, cx),
        }
    }

    /// Closed; from another app, Janner steps back so it's in front again.
    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.remove_window();
        if self.from_elsewhere {
            cx.defer(|cx| cx.hide());
        }
    }
}

impl Render for CaptureBox {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        div()
            .size_full()
            .v_flex()
            .gap_2()
            .p_4()
            .bg(theme.background)
            .border_1()
            .border_color(theme.border)
            .rounded_lg()
            .text_color(theme.foreground)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.close(window, cx);
                }
            }))
            .child(Input::new(&self.input))
            .children(
                self.error
                    .clone()
                    .map(|e| div().text_sm().text_color(theme.danger).child(e)),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Enter captures · Esc closes · plain goes to the Inbox"),
            )
    }
}
