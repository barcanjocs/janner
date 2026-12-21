//! The system's notifications (macOS): a pomodoro's turns said where
//! they're seen with Janner's window hidden, with a sound unless the
//! pomodoros are set `silent`.
//!
//! Through UserNotifications, so they're Janner's, with its icon, and
//! follow Focus and the system's settings for it. That wants an app
//! bundle: run as `cargo run` (no bundle id) there are none, quietly.
//! Shown in front of Janner too (the delegate says so), where macOS would
//! otherwise drop them.

#[cfg(target_os = "macos")]
pub use mac::Notifier;

#[cfg(not(target_os = "macos"))]
pub struct Notifier;

#[cfg(not(target_os = "macos"))]
impl Notifier {
    pub fn new() -> Option<Self> {
        None
    }
    pub fn ask(&self) {}
    pub fn send(&self, _title: &str, _body: &str, _sound: bool) {}
}

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::{Bool, NSObject, NSObjectProtocol, ProtocolObject};
    use objc2::{AllocAnyThread, define_class, msg_send};
    use objc2_foundation::{NSBundle, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
        UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationSound,
        UNUserNotificationCenter, UNUserNotificationCenterDelegate,
    };

    /// Each notification its own id, so one doesn't replace the last.
    static NEXT: AtomicUsize = AtomicUsize::new(0);

    define_class!(
        // SAFETY: NSObject has no subclassing requirements, and Delegate
        // doesn't implement Drop.
        #[unsafe(super(NSObject))]
        #[name = "JannerNotificationDelegate"]
        struct Delegate;

        unsafe impl NSObjectProtocol for Delegate {}

        unsafe impl UNUserNotificationCenterDelegate for Delegate {
            /// In front of Janner too: a banner, in the list, with its
            /// sound.
            #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
            fn will_present(
                &self,
                _center: &UNUserNotificationCenter,
                _notification: &UNNotification,
                handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
            ) {
                handler.call((UNNotificationPresentationOptions::Banner
                    | UNNotificationPresentationOptions::List
                    | UNNotificationPresentationOptions::Sound,));
            }
        }
    );

    impl Delegate {
        fn new() -> Retained<Self> {
            let this = Self::alloc().set_ivars(());
            unsafe { msg_send![super(this), init] }
        }
    }

    pub struct Notifier {
        center: Retained<UNUserNotificationCenter>,
        // Kept alive: the center holds it weakly.
        _delegate: Retained<Delegate>,
    }

    impl Notifier {
        /// The system's notifications for Janner; none outside an app
        /// bundle, where asking for them would crash.
        pub fn new() -> Option<Self> {
            NSBundle::mainBundle().bundleIdentifier()?;
            let center = UNUserNotificationCenter::currentNotificationCenter();
            let delegate = Delegate::new();
            center.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            Some(Self {
                center,
                _delegate: delegate,
            })
        }

        /// Asks to send them (macOS asks the person once; after that this
        /// says what they chose, and nothing shows).
        pub fn ask(&self) {
            let done = RcBlock::new(|_granted: Bool, _error: *mut NSError| {});
            self.center
                .requestAuthorizationWithOptions_completionHandler(
                    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
                    &done,
                );
        }

        /// Shows `title` and `body` now, with the system's sound if `sound`.
        pub fn send(&self, title: &str, body: &str, sound: bool) {
            let content = UNMutableNotificationContent::new();
            content.setTitle(&NSString::from_str(title));
            content.setBody(&NSString::from_str(body));
            if sound {
                content.setSound(Some(&UNNotificationSound::defaultSound()));
            }
            let id = format!("janner-{}", NEXT.fetch_add(1, Ordering::Relaxed));
            let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
                &NSString::from_str(&id),
                &content,
                None,
            );
            self.center
                .addNotificationRequest_withCompletionHandler(&request, None);
        }
    }
}
