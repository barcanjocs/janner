//! The menu bar item (macOS): Janner's J, and while something runs its
//! clock and name beside it, always in sight. A click opens Janner's
//! panel under it (panel.rs).
//!
//! This is AppKit's side only: an `NSStatusItem` with a title and the
//! logo, whose click sends where it is down a channel; and Janner's main
//! window, hidden and shown on its own (closing it leaves Janner running
//! in the bar, which the panel needs: a hidden app shows no windows).
//! Elsewhere than macOS there's no menu bar: `MenuBar::new` gives `None`.

/// A click on the item: where its bottom middle is, in points from the
/// main screen's top left (as GPUI places windows).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Click {
    pub x: f32,
    pub y: f32,
}

#[cfg(target_os = "macos")]
pub use mac::{MenuBar, fit_height, hide_main_window, remember_main_window, show_main_window};

#[cfg(not(target_os = "macos"))]
pub struct MenuBar;

#[cfg(not(target_os = "macos"))]
impl MenuBar {
    pub fn new() -> Option<(Self, async_channel::Receiver<Click>)> {
        None
    }
    pub fn set_title(&mut self, _title: &str) {}
}

#[cfg(not(target_os = "macos"))]
pub fn remember_main_window(_window: &gpui_kit::Window) {}
#[cfg(not(target_os = "macos"))]
pub fn hide_main_window() {}
#[cfg(not(target_os = "macos"))]
pub fn show_main_window() {}
#[cfg(not(target_os = "macos"))]
pub fn fit_height(window: &mut gpui_kit::Window, height: f32) {
    let width = window.bounds().size.width;
    window.resize(gpui_kit::size(width, gpui_kit::px(height)));
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;

    use async_channel::{Receiver, Sender};
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol};
    use objc2::{
        AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
    };
    use objc2_app_kit::{
        NSButton, NSCellImagePosition, NSFont, NSFontWeightRegular, NSImage, NSScreen, NSStatusBar,
        NSStatusItem, NSVariableStatusItemLength, NSView, NSWindow,
    };
    use objc2_foundation::{NSData, NSSize, NSString};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::Click;

    /// Janner's J in the menu bar (icon/menubar.png, from make-icon.sh):
    /// a template, so macOS tints it to the bar; 2x, 18 points high.
    const LOGO: &[u8] = include_bytes!("../icon/menubar.png");

    thread_local! {
        /// Janner's main window, to hide and show by itself.
        static MAIN: RefCell<Option<Retained<NSWindow>>> = const { RefCell::new(None) };
    }

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and Target
        // doesn't implement Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "JannerStatusTarget"]
        #[ivars = Sender<Click>]
        struct Target;

        impl Target {
            /// The item clicked: where its bottom middle is goes to the app.
            #[unsafe(method(clicked:))]
            fn clicked(&self, button: &NSButton) {
                let Some(window) = button.window() else {
                    return;
                };
                let frame = window.frame();
                let mtm = MainThreadMarker::from(self);
                // AppKit counts up from the main screen's bottom; GPUI down
                // from its top.
                let screen_height = NSScreen::screens(mtm)
                    .firstObject()
                    .map_or(frame.origin.y + frame.size.height, |s| s.frame().size.height);
                let _ = self.ivars().try_send(Click {
                    x: (frame.origin.x + frame.size.width / 2.0) as f32,
                    y: (screen_height - frame.origin.y) as f32,
                });
            }
        }

        unsafe impl NSObjectProtocol for Target {}
    );

    impl Target {
        fn new(mtm: MainThreadMarker, send: Sender<Click>) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(send);
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct MenuBar {
        item: Retained<NSStatusItem>,
        // Kept alive: the button holds it weakly.
        _target: Retained<Target>,
        mtm: MainThreadMarker,
        title: String,
    }

    impl MenuBar {
        /// The item, in the menu bar from now until it's dropped, and
        /// where its clicks arrive.
        pub fn new() -> Option<(Self, Receiver<Click>)> {
            let mtm = MainThreadMarker::new()?;
            let (send, receive) = async_channel::unbounded();
            let target = Target::new(mtm, send);
            let item =
                NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
            if let Some(button) = item.button(mtm) {
                // Digits of one width, so the clock doesn't jiggle the item.
                let size = NSFont::menuBarFontOfSize(0.0).pointSize();
                let font = unsafe {
                    NSFont::monospacedDigitSystemFontOfSize_weight(size, NSFontWeightRegular)
                };
                button.setFont(Some(&font));
                // The logo, the clock and task (when there's work) after it.
                let data = NSData::with_bytes(LOGO);
                if let Some(logo) = NSImage::initWithData(NSImage::alloc(), &data) {
                    let size = logo.size();
                    logo.setSize(NSSize::new(size.width / 2.0, size.height / 2.0));
                    logo.setTemplate(true);
                    button.setImage(Some(&logo));
                    button.setImagePosition(NSCellImagePosition::ImageLeft);
                }
                unsafe {
                    button.setTarget(Some(&target));
                    button.setAction(Some(sel!(clicked:)));
                }
            }
            let bar = Self {
                item,
                _target: target,
                mtm,
                title: String::new(),
            };
            Some((bar, receive))
        }

        /// What the menu bar shows after the logo; set only when it changed.
        pub fn set_title(&mut self, title: &str) {
            if self.title == title {
                return;
            }
            self.title = title.to_string();
            if let Some(button) = self.item.button(self.mtm) {
                button.setTitle(&NSString::from_str(title));
            }
        }
    }

    impl Drop for MenuBar {
        fn drop(&mut self) {
            NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
        }
    }

    /// Keeps `window` (Janner's main one) to hide and show by itself.
    pub fn remember_main_window(window: &gpui_kit::Window) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: AppKit's handle is the window's content view, alive as
        // long as the window is.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        MAIN.with(|main| *main.borrow_mut() = view.window());
    }

    /// `window` (the panel) made `height` points tall, its top where it
    /// is: AppKit keeps a window's bottom edge when it's resized, which
    /// would push the panel up into the menu bar.
    pub fn fit_height(window: &gpui_kit::Window, height: f32) {
        let Ok(handle) = HasWindowHandle::window_handle(window) else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // SAFETY: as in `remember_main_window`.
        let view: &NSView = unsafe { handle.ns_view.cast().as_ref() };
        let Some(ns_window) = view.window() else {
            return;
        };
        let mut frame = ns_window.frame();
        let height = f64::from(height);
        if (frame.size.height - height).abs() < 1. {
            return;
        }
        frame.origin.y += frame.size.height - height;
        frame.size.height = height;
        ns_window.setFrame_display(frame, true);
    }

    /// The main window out of sight, Janner running on.
    pub fn hide_main_window() {
        MAIN.with(|main| {
            if let Some(window) = main.borrow().as_ref() {
                window.orderOut(None);
            }
        });
    }

    /// The main window back, in front.
    pub fn show_main_window() {
        MAIN.with(|main| {
            if let Some(window) = main.borrow().as_ref() {
                window.makeKeyAndOrderFront(None);
            }
        });
    }
}
