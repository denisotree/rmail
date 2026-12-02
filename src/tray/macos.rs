//! The menu bar item, which Slint makes once its event loop runs and gives
//! none of what macOS menu bar items need:
//!
//! - a name for VoiceOver. Slint names the item only through its title,
//!   which macOS shows as text beside the icon, so the tray leaves the title
//!   empty and names the item's button here;
//! - a template picture. A template image is one macOS tints for the menu bar,
//!   light or dark, but Slint makes a plain one from each picture it is given.
//!   The picture without unread mail is a black silhouette made for tinting, so
//!   this marks whatever picture the button gets as a template, whenever it
//!   gets one;
//! - the menu bar's appearance. A picture with the unread dot has its red in
//!   it and cannot be tinted, so its silhouette is drawn in the
//!   colour the appearance asks for, and drawn again when it changes.
//!
//! The button is found among the application's windows, for a while, as the
//! item may not be there yet, and again when the one watched belongs to an
//! item that is gone.

use objc2::Message;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadMarker, MainThreadOnly, class, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSImage, NSView, NSWindow};
use objc2_foundation::{NSObject, NSString};
use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::time::Duration;

/// How long apart, and how many times, to look for the item.
const INTERVAL: Duration = Duration::from_millis(250);
const ATTEMPTS: u32 = 40;
/// `NSKeyValueObservingOptionNew | NSKeyValueObservingOptionInitial`.
const OBSERVING: usize = 1 | 4;
const IMAGE: &str = "image";
const APPEARANCE: &str = "effectiveAppearance";

/// The button that is being watched, and what watches it.
struct Watched {
    button: Retained<NSView>,
    observer: Retained<ItemObserver>,
}

thread_local! {
    static WATCHED: RefCell<Option<Watched>> = const { RefCell::new(None) };
    /// Whether the button's picture is to be a template.
    pub(super) static TEMPLATE: Cell<bool> = const { Cell::new(true) };
    /// Whether a search for the button is under way.
    static LOOKING: Cell<bool> = const { Cell::new(false) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RmailTrayObserver"]
    struct ItemObserver;

    impl ItemObserver {
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn observe(
            &self,
            key_path: Option<&NSString>,
            _object: Option<&AnyObject>,
            _change: Option<&AnyObject>,
            _context: *mut c_void,
        ) {
            match key_path.map(NSString::to_string).as_deref() {
                // Slint put a new picture on the button.
                Some(IMAGE) => apply_template(),
                // The menu bar went light or dark. AppKit tells this outside
                // Slint's event loop, which hands the tray a new picture only
                // on its next turn; going through the loop is that turn now,
                // not at the next click. At launch the menu bar turns dark
                // just after the item appears.
                Some(APPEARANCE) => {
                    let _ = slint::invoke_from_event_loop(super::refresh);
                }
                _ => {}
            }
        }
    }
);

/// Name the menu bar item and watch it, as soon as it exists.
pub(super) fn watch_item() {
    if !LOOKING.replace(true) {
        look(ATTEMPTS);
    }
}

fn look(attempts: u32) {
    if watch() || attempts == 0 || !super::is_shown() {
        LOOKING.set(false);
        return;
    }
    slint::Timer::single_shot(INTERVAL, move || look(attempts - 1));
}

/// Stop watching: the item is about to go.
pub(super) fn forget_item() {
    let Some(watched) = WATCHED.with(|slot| slot.borrow_mut().take()) else {
        return;
    };
    let object: &AnyObject = &watched.button;
    for key in [IMAGE, APPEARANCE] {
        // SAFETY: the observer was added for each of these key paths.
        let _: () = unsafe {
            msg_send![object, removeObserver: &*watched.observer, forKeyPath: &*NSString::from_str(key)]
        };
    }
}

/// Whether to move the watch to another button, given whether the window of
/// the button watched is shown (`None`: it has none) and whether another
/// button is shown. The window of an item that was removed is hidden, or goes
/// with it, and the item that took its place has a button of its own. A live
/// item's window can be hidden too, in the menu bar's overflow or by the
/// notch, and with no other button to go to the watch stays.
fn needs_new_button(window_shown: Option<bool>, other_button_shown: bool) -> bool {
    match window_shown {
        Some(true) => false,
        Some(false) => other_button_shown,
        None => true,
    }
}

/// Watch the item again if the button that is watched is no longer the
/// item's, as it is each time the tray is drawn. When the button's window is
/// gone, so is the item, and the watch looks for a new one. When the window is
/// only hidden, as a live item's is in the menu bar's overflow or behind the
/// notch, the watch stays, unless another button is shown: that is the item's
/// now.
pub(super) fn recheck_item() {
    let Some(main_thread) = MainThreadMarker::new() else {
        return;
    };
    let watched = WATCHED.with(|slot| {
        let slot = slot.borrow();
        let watched = slot.as_ref()?;
        let object: &AnyObject = &watched.button;
        // SAFETY: reading a view's window on the main thread.
        let window: Option<Retained<NSWindow>> = unsafe { msg_send![object, window] };
        Some((
            window.map(|window| window.isVisible()),
            Retained::as_ptr(&watched.button),
        ))
    });
    let Some((window_shown, watched)) = watched else {
        return;
    };
    if window_shown == Some(true) {
        return;
    }
    // With no window the item is gone, and there is no need to look.
    // The watch keeps the button alive, so its address is not another's.
    let other_button_shown = window_shown.is_some()
        && visible_button(main_thread).is_some_and(|button| !std::ptr::eq(&*button, watched));
    if needs_new_button(window_shown, other_button_shown) {
        forget_item();
        watch_item();
    }
}

/// Whether the button's picture is a template from now on, which it is made
/// at once and again whenever it is replaced.
pub(super) fn set_template(template: bool) {
    TEMPLATE.set(template);
    apply_template();
}

/// Whether the menu bar is dark, where its item can tell.
pub(super) fn dark_menu_bar() -> bool {
    WATCHED.with(|slot| {
        let slot = slot.borrow();
        let Some(watched) = slot.as_ref() else {
            return false;
        };
        let object: &AnyObject = &watched.button;
        // SAFETY: reading a view's appearance and its name on the main thread.
        let name: Option<Retained<NSString>> = unsafe {
            let appearance: Option<Retained<AnyObject>> = msg_send![object, effectiveAppearance];
            appearance.and_then(|appearance| msg_send![&*appearance, name])
        };
        name.is_some_and(|name| appearance_is_dark(&name.to_string()))
    })
}

/// Whether the appearance named `name` is a dark one: NSAppearanceNameDarkAqua,
/// its high contrast variant, and the vibrant one.
fn appearance_is_dark(name: &str) -> bool {
    name.contains("Dark")
}

fn apply_template() {
    let template = TEMPLATE.get();
    WATCHED.with(|slot| {
        let slot = slot.borrow();
        let Some(watched) = slot.as_ref() else {
            return;
        };
        let object: &AnyObject = &watched.button;
        // SAFETY: reading a button's picture on the main thread.
        let image: Option<Retained<NSImage>> = unsafe { msg_send![object, image] };
        if let Some(image) = image {
            image.setTemplate(template);
            // The button drew the picture when it got it, before it was a
            // template, and keeps that drawing (black on a dark menu bar)
            // until it is told to draw again.
            watched.button.setNeedsDisplay(true);
        }
    });
}

/// Name and watch the app's status bar button; whether there is one yet.
fn watch() -> bool {
    if WATCHED.with(|slot| slot.borrow().is_some()) {
        return true;
    }
    let Some(main_thread) = MainThreadMarker::new() else {
        return false;
    };
    let Some(button) = visible_button(main_thread) else {
        return false;
    };
    let object: &AnyObject = &button;
    let name = NSString::from_str("rmail");
    // SAFETY: setting a view's accessibility label on the main thread.
    let _: () = unsafe { msg_send![object, setAccessibilityLabel: &*name] };
    // SAFETY: `init` is NSObject's designated initializer.
    let observer: Retained<ItemObserver> =
        unsafe { msg_send![ItemObserver::alloc(main_thread), init] };
    WATCHED.with(|slot| {
        *slot.borrow_mut() = Some(Watched {
            button: button.clone(),
            observer: observer.clone(),
        });
    });
    for key in [IMAGE, APPEARANCE] {
        // SAFETY: the observer implements the callback, and `forget_item`
        // removes it before the button goes. Slint's own observer is the same
        // on the item.
        let _: () = unsafe {
            msg_send![
                object,
                addObserver: &*observer,
                forKeyPath: &*NSString::from_str(key),
                options: OBSERVING,
                context: std::ptr::null_mut::<c_void>(),
            ]
        };
    }
    true
}

/// The status bar button of a window that is shown. A removed item's window
/// lingers in the list, hidden, with its button; the one to look for is in a
/// window that is shown.
fn visible_button(main_thread: MainThreadMarker) -> Option<Retained<NSView>> {
    NSApplication::sharedApplication(main_thread)
        .windows()
        .iter()
        .filter(|window| window.isVisible())
        .filter_map(|window| window.contentView())
        .find_map(|view| find_button(&view))
}

/// The status bar button in `view` or under it.
fn find_button(view: &NSView) -> Option<Retained<NSView>> {
    let object: &AnyObject = view;
    // SAFETY: NSStatusBarButton is an AppKit class, and asking a view's class
    // has no preconditions.
    let button: bool = unsafe { msg_send![object, isKindOfClass: class!(NSStatusBarButton)] };
    if button {
        return Some(view.retain());
    }
    view.subviews().iter().find_map(|child| find_button(&child))
}

#[cfg(test)]
mod tests {
    use super::{appearance_is_dark, needs_new_button};

    #[test]
    fn the_watch_moves_only_to_another_visible_button_or_when_the_window_is_gone() {
        // Shown: nothing to do.
        assert!(!needs_new_button(Some(true), false));
        assert!(!needs_new_button(Some(true), true));
        // Hidden, as a live item's is in the menu bar's overflow or by the
        // notch, with no other button to go to: the watch stays.
        assert!(!needs_new_button(Some(false), false));
        // Hidden, and another button is shown: that one is the item's.
        assert!(needs_new_button(Some(false), true));
        // The window went with the item.
        assert!(needs_new_button(None, false));
        assert!(needs_new_button(None, true));
    }

    #[test]
    fn the_dark_appearances_are_the_ones_named_dark() {
        assert!(appearance_is_dark("NSAppearanceNameDarkAqua"));
        assert!(appearance_is_dark(
            "NSAppearanceNameAccessibilityHighContrastDarkAqua"
        ));
        assert!(appearance_is_dark("NSAppearanceNameVibrantDark"));
        assert!(!appearance_is_dark("NSAppearanceNameAqua"));
        assert!(!appearance_is_dark("NSAppearanceNameVibrantLight"));
        assert!(!appearance_is_dark(""));
    }
}
