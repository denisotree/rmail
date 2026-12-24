//! Show the window when the user opens rmail again from the Dock,
//! Finder or Spotlight.
//!
//! macOS does not start a second process for an application that is already
//! running; it sends the running one a reopen Apple Event. AppKit forwards
//! that event to `applicationShouldHandleReopen:`, which winit's application
//! delegate does not implement, so a window hidden in the tray would stay
//! hidden. The event is handled here instead.
//!
//! Quitting goes past the app the same way, so [`on_quit`] answers for it.

use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Sel};
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
use objc2_foundation::{NSAppleEventManager, NSObject};
use std::cell::{OnceCell, RefCell};

/// `kCoreEventClass` and `kAEReopenApplication`.
const CORE_EVENT_CLASS: u32 = u32::from_be_bytes(*b"aevt");
const REOPEN_APPLICATION: u32 = u32::from_be_bytes(*b"rapp");

thread_local! {
    /// NSAppleEventManager does not retain its handlers.
    static HANDLER: OnceCell<Retained<ReopenHandler>> = const { OnceCell::new() };
    static CALLBACK: RefCell<Option<Box<dyn Fn()>>> = const { RefCell::new(None) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RmailReopenHandler"]
    struct ReopenHandler;

    impl ReopenHandler {
        #[unsafe(method(handleReopen:withReplyEvent:))]
        fn handle_reopen(&self, _event: &AnyObject, _reply: &AnyObject) {
            CALLBACK.with(|callback| {
                if let Some(callback) = callback.borrow().as_ref() {
                    callback();
                }
            });
        }
    }
);

/// Call `callback` whenever the application is reopened. Install it once the
/// event loop runs: AppKit registers its own handler while it finishes
/// launching, and the later registration replaces it.
pub(super) fn on_reopen(callback: impl Fn() + 'static) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    CALLBACK.with(|slot| *slot.borrow_mut() = Some(Box::new(callback)));
    HANDLER.with(|handler| {
        let handler = handler.get_or_init(|| {
            // SAFETY: `init` is NSObject's designated initializer.
            unsafe { msg_send![ReopenHandler::alloc(main_thread), init] }
        });
        let manager = NSAppleEventManager::sharedAppleEventManager();
        // SAFETY: the handler implements the selector with the signature
        // NSAppleEventManager calls, and HANDLER keeps it alive for the life
        // of the thread.
        unsafe {
            let _: () = msg_send![
                &manager,
                setEventHandler: &**handler,
                andSelector: sel!(handleReopen:withReplyEvent:),
                forEventClass: CORE_EVENT_CLASS,
                andEventID: REOPEN_APPLICATION,
            ];
        }
    });
}

/// Shows the app in the Dock, or only in the menu bar. AppKit takes an app
/// that comes back to the Dock for one in the background until it is
/// activated, which leaves its menus dead, so this activates it.
pub(super) fn show_in_dock(shown: bool) {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(main_thread);
    let policy = if shown {
        NSApplicationActivationPolicy::Regular
    } else {
        NSApplicationActivationPolicy::Accessory
    };
    if app.activationPolicy() == policy {
        return;
    }
    app.setActivationPolicy(policy);
    if shown {
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }
}

/// Shows the app again after the user hid it with Command-H: a window of a
/// hidden app can't be focused.
pub(super) fn unhide() {
    if let Some(main_thread) = MainThreadMarker::new() {
        let app = NSApplication::sharedApplication(main_thread);
        if app.isHidden() {
            app.unhide(None);
            #[allow(deprecated)]
            app.activateIgnoringOtherApps(true);
        }
    }
}

/// Gives the keyboard back to the app the user was in, once a window that
/// came up from the background is gone.
pub(super) fn step_back() {
    if let Some(main_thread) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main_thread).hide(None);
    }
}

/// `kAEQuitApplication`, and `kAEQuitReason`, which macOS adds to it when the
/// session ends: a logout, a restart or a shutdown.
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");
const QUIT_REASON: u32 = u32::from_be_bytes(*b"why?");
/// `NSTerminateCancel` and `NSTerminateNow`.
const TERMINATE_CANCEL: usize = 0;
const TERMINATE_NOW: usize = 1;

type QuitCallback = Box<dyn Fn(super::QuitFrom) -> bool>;

thread_local! {
    static ON_QUIT: RefCell<Option<QuitCallback>> = const { RefCell::new(None) };
}

/// Who asks the app to end, from the Apple event it is handling. Command-Q
/// and the menu send none, and the Dock's Quit gives no reason.
fn quit_from() -> super::QuitFrom {
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: these getters take no arguments, or a four-character code, and
    // give an autoreleased descriptor or nil.
    let session_ends = unsafe {
        let event: Option<Retained<AnyObject>> = msg_send![&manager, currentAppleEvent];
        event.is_some_and(|event| {
            let id: u32 = msg_send![&event, eventID];
            let reason: Option<Retained<AnyObject>> =
                msg_send![&event, attributeDescriptorForKeyword: QUIT_REASON];
            id == QUIT_APPLICATION && reason.is_some()
        })
    };
    if session_ends {
        super::QuitFrom::Session
    } else {
        super::QuitFrom::User
    }
}

extern "C-unwind" fn should_terminate(
    _delegate: *mut AnyObject,
    _selector: Sel,
    _application: *mut AnyObject,
) -> usize {
    let ends = ON_QUIT.with(|callback| {
        callback
            .borrow()
            .as_ref()
            .is_none_or(|callback| callback(quit_from()))
    });
    if ends {
        TERMINATE_NOW
    } else {
        TERMINATE_CANCEL
    }
}

/// Asks `callback` whether the app may end when Command-Q, the app menu, the
/// Dock or the system wants it to. All of them come to AppKit's `terminate:`,
/// which asks the application's delegate. winit's delegate doesn't answer, so
/// its class gets the method here. Install it once the event loop runs and
/// the delegate is there. Says whether it is in place.
pub(super) fn on_quit(callback: impl Fn(super::QuitFrom) -> bool + 'static) -> bool {
    let Some(main_thread) = MainThreadMarker::new() else {
        return false;
    };
    ON_QUIT.with(|slot| *slot.borrow_mut() = Some(Box::new(callback)));
    let app = NSApplication::sharedApplication(main_thread);
    let selector = sel!(applicationShouldTerminate:);
    // SAFETY: the method has the signature AppKit calls it with: it takes the
    // application and gives an NSApplicationTerminateReply, an NSUInteger.
    // AppKit notes which methods a delegate has when it is set, so the same
    // delegate, kept alive meanwhile, is set again.
    unsafe {
        let delegate: Option<Retained<AnyObject>> = msg_send![&app, delegate];
        let Some(delegate) = delegate else {
            return false;
        };
        let class = std::ptr::from_ref(delegate.class()).cast_mut();
        let method: extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject) -> usize =
            should_terminate;
        let method: objc2::runtime::Imp = std::mem::transmute(method);
        let added = objc2::ffi::class_addMethod(class, selector, method, c"Q@:@".as_ptr());
        let _: () = msg_send![&app, setDelegate: None::<&AnyObject>];
        let _: () = msg_send![&app, setDelegate: &*delegate];
        added.as_bool()
    }
}
