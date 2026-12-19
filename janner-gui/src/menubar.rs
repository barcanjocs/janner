//! The menu bar item (macOS): what's running and for how long, always in
//! sight, and a menu to stop, step away, come back, note it or start
//! what's booked now, with Janner's window closed or behind others.
//!
//! This is AppKit's side only: an `NSStatusItem` showing a title and a
//! menu of `Entry`s. A click sends the item's tag down a channel; the app
//! (`Janner::menu_pick`) knows what each tag means. Elsewhere than macOS
//! there's no menu bar: `MenuBar::new` gives `None`.

/// One line of the menu.
#[derive(Clone, Debug, PartialEq)]
pub enum Entry {
    /// Clickable; picking it sends the tag.
    Action(String, isize),
    /// Greyed out: what's running, a heading.
    Label(String),
    Separator,
    /// A submenu of its own entries.
    Sub(String, Vec<Entry>),
}

#[cfg(target_os = "macos")]
pub use mac::{MenuBar, unhide};

#[cfg(not(target_os = "macos"))]
pub struct MenuBar;

#[cfg(not(target_os = "macos"))]
impl MenuBar {
    pub fn new() -> Option<(Self, async_channel::Receiver<isize>)> {
        None
    }
    pub fn set_title(&mut self, _title: &str) {}
    pub fn set_menu(&mut self, _entries: Vec<Entry>) -> bool {
        false
    }
}

#[cfg(not(target_os = "macos"))]
pub fn unhide() {}

#[cfg(target_os = "macos")]
mod mac {
    use async_channel::{Receiver, Sender};
    use objc2::rc::Retained;
    use objc2::runtime::{NSObject, NSObjectProtocol};
    use objc2::{
        AllocAnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, sel,
    };
    use objc2_app_kit::{
        NSApplication, NSCellImagePosition, NSFont, NSFontWeightRegular, NSImage, NSMenu,
        NSMenuItem, NSStatusBar, NSStatusItem, NSVariableStatusItemLength,
    };
    use objc2_foundation::{NSData, NSSize, NSString};

    /// Janner's J in the menu bar (icon/menubar.png, from make-icon.sh):
    /// a template, so macOS tints it to the bar; 2x, 18 points high.
    const LOGO: &[u8] = include_bytes!("../icon/menubar.png");

    use super::Entry;

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and Target
        // doesn't implement Drop.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "JannerMenuTarget"]
        #[ivars = Sender<isize>]
        struct Target;

        impl Target {
            /// A menu item picked: its tag goes to the app.
            #[unsafe(method(pick:))]
            fn pick(&self, item: &NSMenuItem) {
                let _ = self.ivars().try_send(item.tag());
            }
        }

        unsafe impl NSObjectProtocol for Target {}
    );

    impl Target {
        fn new(mtm: MainThreadMarker, send: Sender<isize>) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(send);
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct MenuBar {
        item: Retained<NSStatusItem>,
        target: Retained<Target>,
        mtm: MainThreadMarker,
        title: String,
        entries: Vec<Entry>,
    }

    impl MenuBar {
        /// The item, in the menu bar from now until it's dropped, and
        /// where its clicks arrive.
        pub fn new() -> Option<(Self, Receiver<isize>)> {
            let mtm = MainThreadMarker::new()?;
            let (send, receive) = async_channel::unbounded();
            let item =
                NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
            // Digits of one width, so the clock doesn't jiggle the item.
            if let Some(button) = item.button(mtm) {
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
            }
            let bar = Self {
                item,
                target: Target::new(mtm, send),
                mtm,
                title: String::new(),
                entries: Vec::new(),
            };
            Some((bar, receive))
        }

        /// What the menu bar shows; set only when it changed.
        pub fn set_title(&mut self, title: &str) {
            if self.title == title {
                return;
            }
            self.title = title.to_string();
            if let Some(button) = self.item.button(self.mtm) {
                button.setTitle(&NSString::from_str(title));
            }
        }

        /// The menu, built again only when it changed. Whether it was.
        pub fn set_menu(&mut self, entries: Vec<Entry>) -> bool {
            if self.entries == entries {
                return false;
            }
            let menu = self.menu(&entries);
            self.item.setMenu(Some(&menu));
            self.entries = entries;
            true
        }

        fn menu(&self, entries: &[Entry]) -> Retained<NSMenu> {
            let menu = NSMenu::new(self.mtm);
            // Enabled as each entry says, not as AppKit guesses.
            menu.setAutoenablesItems(false);
            for entry in entries {
                let item = match entry {
                    Entry::Separator => NSMenuItem::separatorItem(self.mtm),
                    Entry::Label(text) => {
                        let item = self.item_titled(text, false);
                        item.setEnabled(false);
                        item
                    }
                    Entry::Action(text, tag) => {
                        let item = self.item_titled(text, true);
                        item.setTag(*tag);
                        unsafe { item.setTarget(Some(&self.target)) };
                        item
                    }
                    Entry::Sub(text, entries) => {
                        let item = self.item_titled(text, false);
                        item.setSubmenu(Some(&self.menu(entries)));
                        item
                    }
                };
                menu.addItem(&item);
            }
            menu
        }

        fn item_titled(&self, text: &str, picks: bool) -> Retained<NSMenuItem> {
            let action = picks.then_some(sel!(pick:));
            unsafe {
                NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(self.mtm),
                    &NSString::from_str(text),
                    action,
                    &NSString::from_str(""),
                )
            }
        }
    }

    impl Drop for MenuBar {
        fn drop(&mut self) {
            NSStatusBar::systemStatusBar().removeStatusItem(&self.item);
        }
    }

    /// Janner back from hidden (`cx.hide()`, which closing its window
    /// does), for the menu's Open.
    pub fn unhide() {
        if let Some(mtm) = MainThreadMarker::new() {
            NSApplication::sharedApplication(mtm).unhide(None);
        }
    }
}
