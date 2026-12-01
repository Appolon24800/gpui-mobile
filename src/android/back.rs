//! The system back action: whether the app handles it, and what runs when it does.
//!
//! Android's back button and back gesture reach the app as `KEYCODE_BACK`, or
//! through `OnBackInvokedCallback` on Android 13 and later. GPUI's own
//! `PlatformWindow::set_back_handler` and `set_back_enabled` have no public
//! caller inside GPUI, so an application registers through this module instead
//! and both routes end in the same place.
//!
//! A press is the app's while a handler is registered and the app said it can
//! go back; the handler runs on the GPUI thread. Otherwise the press stays what
//! it always was, an `escape` keystroke for GPUI, and one that GPUI does not
//! consume reaches the Activity, which leaves the app.

use std::cell::RefCell;

/// The closure the application runs on a back press that it handles.
pub type BackHandler = Box<dyn FnMut()>;

thread_local! {
    /// The handler. Stored and called on the GPUI thread.
    static HANDLER: RefCell<Option<BackHandler>> = const { RefCell::new(None) };
}

/// Whether the application would handle back right now. Read from the thread
/// that sorts key events and from the Java UI thread's `isBackEnabled`.
static ENABLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stores the closure to run when the user goes back and the app can go back.
/// `None` removes it. Call on the GPUI thread.
pub fn set_handler(handler: Option<BackHandler>) {
    HANDLER.with(|slot| *slot.borrow_mut() = handler);
}

/// Declares whether the application would handle the system back action right
/// now, for instance because its navigation has depth. The Activity hears of a
/// change through `gpuiSetBackEnabled(boolean)` when it has that method, so a
/// host can register its `OnBackInvokedCallback` only while the app handles back
/// and Android can preview leaving the app the rest of the time.
pub fn set_enabled(enabled: bool) {
    if ENABLED.swap(enabled, std::sync::atomic::Ordering::SeqCst) != enabled {
        tell_activity(enabled);
    }
}

/// Whether the application last said it handles back.
pub fn is_enabled() -> bool {
    ENABLED.load(std::sync::atomic::Ordering::SeqCst)
}

/// Tells the Activity whether the app handles back. An Activity without the
/// method keeps whatever it does by default.
pub(crate) fn tell_activity(enabled: bool) {
    use jni::objects::JValue;
    let result = super::jni::with_env(|env| {
        let activity = super::jni::activity(env)?;
        env.call_method(
            &activity,
            jni::jni_str!("gpuiSetBackEnabled"),
            jni::jni_sig!("(Z)V"),
            &[JValue::Bool(enabled)],
        )
        .map_err(|error| error.to_string())?;
        Ok(())
    });
    if let Err(error) = result {
        log::debug!("back: the Activity has no gpuiSetBackEnabled: {error}");
        let _ = super::jni::with_env(|env| {
            env.exception_clear();
            Ok(())
        });
    }
}

/// Runs the handler when the app handles back. Returns whether the press was
/// taken; a press that was not taken keeps its usual fate (see the module docs).
/// The handler is taken out while it runs, so it can replace or remove itself.
pub(crate) fn dispatch() -> bool {
    if !is_enabled() {
        return false;
    }
    let Some(mut handler) = HANDLER.with(|slot| slot.borrow_mut().take()) else {
        return false;
    };
    handler();
    HANDLER.with(|slot| {
        let mut slot = slot.borrow_mut();
        if slot.is_none() {
            *slot = Some(handler);
        }
    });
    true
}

/// A back press from the Activity (`nativeBack`, or the host's `back()`): the
/// app's handler when it has one and can go back, else a `KEYCODE_BACK` pair
/// for GPUI, which sees the press as an `escape` it may still use.
pub(crate) fn press(platform: &super::platform::AndroidPlatform) {
    if dispatch() {
        return;
    }
    let Some(window) = platform.primary_window() else {
        return;
    };
    for action in [
        super::keyboard::AKEY_EVENT_ACTION_DOWN,
        super::keyboard::AKEY_EVENT_ACTION_UP,
    ] {
        window.handle_key_event(super::AndroidKeyEvent {
            key_code: super::keyboard::AKEYCODE_BACK,
            action,
            meta_state: 0,
            unicode_char: 0,
        });
    }
}
