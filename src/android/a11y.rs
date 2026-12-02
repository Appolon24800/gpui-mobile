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
//! the last update.
//!
//! AccessKit's Android adapter does not report when a reader turns off.
//! GPUI stops building the tree when the adapter is detached from the old view.

use std::sync::Arc;

use accesskit_android::InjectingAdapter;
use gpui::accesskit::{ActionHandler, ActionRequest, ActivationHandler, TreeUpdate};
use gpui::A11yCallbacks;
use jni::{objects::JObject, refs::Weak, Env};
use parking_lot::Mutex;

/// Shares the GPUI window's callbacks with the adapter for the current Android Activity.
#[derive(Clone)]
struct Callbacks(Arc<Mutex<A11yCallbacks>>);

impl ActivationHandler for Callbacks {
    /// GPUI returns its initial window node and schedules the full tree for a later frame.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0.lock().activation)()
    }
}

impl ActionHandler for Callbacks {
    /// GPUI's callback queues the action for its own thread.
    fn do_action(&mut self, request: ActionRequest) {
        (self.0.lock().action)(request)
    }
}

/// The accessibility delegate and the identity of the view where it is installed.
struct Attached {
    view: Weak<JObject<'static>>,
    adapter: InjectingAdapter,
}

/// Keeps the GPUI window's accessibility callbacks across Activity recreation.
pub(super) struct Bridge {
    callbacks: Callbacks,
    attached: Option<Attached>,
}

impl Bridge {
    pub(super) fn new(callbacks: A11yCallbacks) -> Self {
        let mut bridge = Self {
            callbacks: Callbacks(Arc::new(Mutex::new(callbacks))),
            attached: None,
        };
        bridge.attach();
        bridge
    }

    /// Installs the delegate if the current Activity has a new decor view.
    pub(super) fn attach(&mut self) {
        if let Err(error) = super::jni::with_env(|env| {
            let decor = decor_view(env)?;
            if let Some(attached) = &self.attached {
                if env
                    .is_same_object(&attached.view, &decor)
                    .map_err(|e| e.to_string())?
                {
                    return Ok(());
                }
            }
            if self.attached.take().is_some() {
                (self.callbacks.0.lock().deactivation)();
            }
            let delegate = env
                .call_method(
                    &decor,
                    jni::jni_str!("getAccessibilityDelegate"),
                    jni::jni_sig!("()Landroid/view/View$AccessibilityDelegate;"),
                    &[],
                )
                .and_then(|value| value.l())
                .map_err(|error| error.to_string())?;
            if !delegate.is_null() {
                return Err("the decor view already has an accessibility delegate".into());
            }
            let view = env
                .new_weak_ref(&decor)
                .map_err(|error| error.to_string())?;
            // SAFETY: AccessKit uses a different jni version. Both wrappers use the
            // current thread's JNI environment and the same live local reference.
            let mut adapter_env =
                unsafe { accesskit_android::jni::JNIEnv::from_raw(env.get_raw().cast()) }
                    .map_err(|error| error.to_string())?;
            let decor = unsafe {
                accesskit_android::jni::objects::JObject::from_raw(decor.as_raw().cast())
            };
            let adapter = InjectingAdapter::new(
                &mut adapter_env,
                &decor,
                self.callbacks.clone(),
                self.callbacks.clone(),
            );
            self.attached = Some(Attached { view, adapter });
            Ok(())
        }) {
            log::warn!("a11y: cannot attach screen reader bridge: {error}");
        }
    }

    /// Delivers the latest tree within a JNI local frame so temporary references are freed.
    pub(super) fn update(&mut self, tree: TreeUpdate) {
        let Some(attached) = &mut self.attached else {
            return;
        };
        if let Err(error) = super::jni::with_env(|_| {
            attached.adapter.update_if_active(|| tree);
            Ok(())
        }) {
            log::warn!("a11y: cannot update screen reader tree: {error}");
        }
    }
}

/// Finds the view whose origin matches GPUI's edge-to-edge window.
fn decor_view<'local>(env: &mut Env<'local>) -> Result<JObject<'local>, String> {
    let activity = super::jni::activity(env)?;
    let window = env
        .call_method(
            &activity,
            jni::jni_str!("getWindow"),
            jni::jni_sig!("()Landroid/view/Window;"),
            &[],
        )
        .and_then(|value| value.l())
        .map_err(|error| error.to_string())?;
    let decor = env
        .call_method(
            &window,
            jni::jni_str!("getDecorView"),
            jni::jni_sig!("()Landroid/view/View;"),
            &[],
        )
        .and_then(|value| value.l())
        .map_err(|error| error.to_string())?;
    if decor.is_null() {
        return Err("getDecorView returned null".into());
    }
    Ok(decor)
}
