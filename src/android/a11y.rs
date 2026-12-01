//! Screen reader bridge: GPUI's accessibility tree to Android's, through
//! AccessKit's Android adapter.
//!
//! GPUI builds an `accesskit` tree for every window and hands the platform
//! its updates after each frame while a screen reader is active
//! (`PlatformWindow::a11y_init` and `a11y_tree_update`). The adapter injects a
//! delegate into the Activity's decor view that answers Android's node queries
//! from that tree and turns the reader's actions back into GPUI's callback.
//! The delegate's Java class comes from the dex embedded in `accesskit_android`,
//! so the host needs no Java for this.
//!
//! Android asks for nodes on its UI thread, from inside
//! `AccessibilityNodeProvider`, while GPUI updates the tree on its own thread.
//! The adapter serialises both behind its own lock; a query sees the tree of
//! the last update, one frame old at most.
//!
//! AccessKit's Android adapter has no deactivation signal. After a reader turns
//! off, GPUI goes on building tree updates and the adapter ignores them.

use std::ffi::c_void;

use gpui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use gpui::A11yCallbacks;

/// GPUI's activation callback in the shape AccessKit's adapter calls it.
struct TreeCallbacks(Box<dyn Fn() -> Option<TreeUpdate> + Send>);

impl ActivationHandler for TreeCallbacks {
    /// Android's first node query: GPUI answers with the full tree it built at
    /// window creation, and notes that a reader is active.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0)()
    }
}

/// A screen reader's action, queued for the GPUI thread by GPUI's own callback.
struct Actions(Box<dyn Fn(ActionRequest) + Send>);

impl ActionHandler for Actions {
    fn do_action(&mut self, request: ActionRequest) {
        (self.0)(request)
    }
}

/// Builds the adapter for the Activity's decor view, or logs and returns `None`
/// when no Activity is registered or the view already has a delegate (the
/// adapter panics in that case, on the UI thread).
pub(super) fn adapter(callbacks: A11yCallbacks) -> Option<accesskit_android::InjectingAdapter> {
    let A11yCallbacks {
        activation,
        action,
        deactivation,
    } = callbacks;
    drop(deactivation);
    let (vm, host) = super::jni::with_env(|env| {
        let activity = super::jni::activity(env)?;
        macro_rules! call {
            ($target:expr, $name:literal, $sig:literal) => {{
                let value = env
                    .call_method($target, jni::jni_str!($name), jni::jni_sig!($sig), &[])
                    .and_then(|v| v.l())
                    .map_err(|e| {
                        env.exception_clear();
                        e.to_string()
                    })?;
                if value.is_null() {
                    return Err(concat!($name, " returned null").into());
                }
                value
            }};
        }
        let window = call!(&activity, "getWindow", "()Landroid/view/Window;");
        let decor = call!(&window, "getDecorView", "()Landroid/view/View;");
        let delegate = env
            .call_method(
                &decor,
                jni::jni_str!("getAccessibilityDelegate"),
                jni::jni_sig!("()Landroid/view/View$AccessibilityDelegate;"),
                &[],
            )
            .and_then(|v| v.l())
            .map_err(|e| {
                env.exception_clear();
                e.to_string()
            })?;
        if !delegate.is_null() {
            return Err("the decor view already has an accessibility delegate".into());
        }
        let vm = env.get_java_vm().map_err(|e| e.to_string())?;
        let host = env.new_global_ref(&decor).map_err(|e| e.to_string())?;
        Ok((vm.get_raw() as *mut c_void, host))
    })
    .inspect_err(|error| log::warn!("a11y: no screen reader bridge: {error}"))
    .ok()?;

    // The adapter brings its own `jni` version; the raw VM pointer and the
    // global reference mean the same objects to both.
    let vm = unsafe { accesskit_android::jni::JavaVM::from_raw(vm.cast()) }
        .inspect_err(|error| log::warn!("a11y: the JVM pointer is invalid: {error}"))
        .ok()?;
    let mut guard = vm
        .attach_current_thread()
        .inspect_err(|error| log::warn!("a11y: cannot attach to the JVM: {error}"))
        .ok()?;
    let env = &mut *guard;
    let host = unsafe { accesskit_android::jni::objects::JObject::from_raw(host.as_raw().cast()) };
    Some(accesskit_android::InjectingAdapter::new(
        env,
        &host,
        TreeCallbacks(activation),
        Actions(action),
    ))
}
