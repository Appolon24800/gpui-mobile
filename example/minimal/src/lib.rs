//! The smallest Android app on gpui-mobile, for the platform hooks and for
//! frame timing where the full example (gpui-kit, many packages) would be in
//! the way. It has no dependency but `gpui`, `android-activity`, `jni` and this crate.
//!
//! Build the library for an Android target, drop it into the example's
//! `jniLibs`, and assemble the example's Gradle project with
//! `-Pabi=<abi> -PnativeLibraryName=gpui_mobile_minimal`.
//!
//! Both Android entry points run it: `GpuiActivity`, the example's launcher, a
//! `NativeActivity` on `android-activity`; and `GpuiHostActivity`, a plain Activity on
//! gpui-mobile's host-driven path (the one Sonora uses), started with
//! `am start -n dev.gpui.mobile.example/dev.gpui.mobile.GpuiHostActivity`.
//!
//! What it shows and logs (tag `gpui-minimal`):
//!
//! - the lifecycle phase, from `cx.on_app_lifecycle`, and memory warnings
//! - the insets, safe area and keyboard, and the visible viewport
//! - a second page reached by a tap: while on it the app handles back, and
//!   the system back action returns to the first page
//! - a field that opens the software keyboard and shows what it typed
//! - buttons with labels for a screen reader
//! - a list of 500 rows to scroll, and a button that animates a bar at the
//!   display's rate until tapped again
//! - one `frame` log line per rendered frame: `frame N first +T ms` for the
//!   first one, `T` ms since `android_main` was entered, then `frame N I`
//!   with the interval `I` since the previous render in ms
//! - after a tap on a button, the next `frame` line says how many ms passed
//!   between GPUI receiving the tap and starting that render: the wait the
//!   frame pacer added (none on an idle screen, at most one refresh while
//!   an animation runs)
//!
//! Frame pacing and idle behaviour are read from those lines: scroll the list
//! or start the animation and take the intervals, then leave it alone and
//! count the lines (none means no redraws). The method is in
//! `docs/android/evidence/`.

use std::cell::{Cell, RefCell};
use std::sync::OnceLock;
use std::time::Instant;

use gpui::{
    div, prelude::*, px, rgb, App, AppLifecyclePhase, Context, Entity, IntoElement, MouseButton,
    ParentElement, Render, Styled, Window, WindowOptions,
};

thread_local! {
    /// The root view, for the callbacks that get no `App` of their own.
    static ROOT: RefCell<Option<Entity<Root>>> = const { RefCell::new(None) };
    /// The lifecycle and memory observers, which only live while kept.
    static SUBSCRIPTIONS: RefCell<Vec<gpui::Subscription>> =
        const { RefCell::new(Vec::new()) };
    /// When GPUI received the last tap on a button, for the next frame's line.
    static TAPPED: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// When `android_main` was entered; the first frame's log gives its distance.
static START: OnceLock<Instant> = OnceLock::new();

/// Rows in the list on the first page.
const ROWS: usize = 500;

/// Runs `f` on the root view from a callback that has no `App`, as the back
/// handler and the software keyboard's text callback.
fn with_root(cx: &mut App, f: impl FnOnce(&mut Root, &mut Context<Root>)) {
    let Some(root) = ROOT.with(|slot| slot.borrow().clone()) else {
        return;
    };
    root.update(cx, f);
}

/// Everything the one view shows.
struct Root {
    phase: &'static str,
    memory_warnings: usize,
    page: usize,
    typed: String,
    insets: String,
    frames: usize,
    last_frame: Option<Instant>,
    /// Whether the bar animates; each frame asks for the next.
    animating: bool,
    /// Steps with every rendered frame while animating.
    tick: u64,
}

impl Root {
    fn new() -> Self {
        Self {
            phase: "none",
            memory_warnings: 0,
            page: 0,
            typed: String::new(),
            insets: String::new(),
            frames: 0,
            last_frame: None,
            animating: false,
            tick: 0,
        }
    }

    fn show_page(&mut self, page: usize) {
        self.page = page;
        gpui_mobile::android::back::set_enabled(page > 0);
    }

    /// A blue button with a label for screen readers.
    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        div()
            .id(id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .px_4()
            .py_2()
            .bg(rgb(0x0a66ff))
            .rounded_md()
            .child(label)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    TAPPED.with(|tapped| tapped.set(Some(Instant::now())));
                    action(this, cx)
                }),
            )
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        let now = Instant::now();
        match self.last_frame {
            Some(last) => log::info!(
                "frame {} {:.2}",
                self.frames,
                (now - last).as_secs_f64() * 1000.0
            ),
            None => log::info!(
                "frame {} first +{:.1} ms since android_main",
                self.frames,
                START
                    .get()
                    .map_or(0.0, |start| { (now - *start).as_secs_f64() * 1000.0 })
            ),
        }
        self.last_frame = Some(now);
        if let Some(tapped) = TAPPED.with(Cell::take) {
            log::info!(
                "frame {} {:.2} ms after the tap",
                self.frames,
                (now - tapped).as_secs_f64() * 1000.0
            );
        }
        self.tick = self.tick.wrapping_add(1);
        if self.animating {
            window.request_animation_frame();
        }
        self.insets = format!(
            "safe t{} b{} l{} r{} | ime t{} b{} | viewport {}x{}",
            px_value(window.insets().safe_area.top),
            px_value(window.insets().safe_area.bottom),
            px_value(window.insets().safe_area.left),
            px_value(window.insets().safe_area.right),
            px_value(window.insets().ime.top),
            px_value(window.insets().ime.bottom),
            px_value(window.visual_viewport_bounds().size.width),
            px_value(window.visual_viewport_bounds().size.height),
        );

        let page = self.page;
        let text_color = rgb(0xf2f2f2);
        let column = div()
            .size_full()
            .flex()
            .flex_col()
            .gap_2()
            .p_4()
            .bg(rgb(0x1c1c1e))
            .text_color(text_color)
            .text_size(px(16.0))
            .child(div().child(format!("phase {}", self.phase)))
            .child(div().child(format!("memory warnings {}", self.memory_warnings)))
            .child(div().child(self.insets.clone()))
            .child(div().child(format!(
                "page {} | back {}",
                page + 1,
                match gpui_mobile::android::back::is_enabled() {
                    true => "handled",
                    false => "leaves the app",
                }
            )));
        if page == 1 {
            return column.child(
                self.button("back", "Back to the first page", cx, |this, cx| {
                    log::info!("tap: back to page 1");
                    this.show_page(0);
                    cx.notify();
                }),
            );
        }
        column
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_2()
                    .child(
                        self.button("open-page", "Open the second page", cx, |this, cx| {
                            log::info!("tap: open page 2");
                            this.show_page(1);
                            cx.notify();
                        }),
                    )
                    .child(self.button(
                        "animate",
                        "Start or stop the animation",
                        cx,
                        |this, cx| {
                            this.animating = !this.animating;
                            log::info!("tap: animation {}", this.animating);
                            cx.notify();
                        },
                    )),
            )
            .child(
                div()
                    .id("type")
                    .role(gpui::Role::TextInput)
                    .aria_label("Text field")
                    .px_4()
                    .py_2()
                    .bg(rgb(0xf7f7f9))
                    .text_color(rgb(0x1c1c1e))
                    .rounded_md()
                    .child(format!("typed: {}", self.typed))
                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                        log::info!("tap: show keyboard");
                        gpui_mobile::show_keyboard();
                    }),
            )
            .child(
                // The bar moves across the window in two seconds of frames.
                div()
                    .w_full()
                    .h(px(6.0))
                    .bg(rgb(0x333333))
                    .rounded_full()
                    .child(
                        div()
                            .h_full()
                            .w(px(60.0))
                            .rounded_full()
                            .bg(match self.animating {
                                true => rgb(0x30d158),
                                false => rgb(0x0a66ff),
                            })
                            .ml(px((self.tick % 120) as f32 / 120.0 * 300.0)),
                    ),
            )
            .child(div().child(format!("frames rendered {}", self.frames)))
            .child(
                div()
                    .id("rows")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(div().flex().flex_col().children((0..ROWS).map(|index| {
                        div()
                            .py_1()
                            .border_b_1()
                            .border_color(rgb(0x2c2c2e))
                            .child(format!("row {index}"))
                    }))),
            )
    }
}

fn px_value(pixels: gpui::Pixels) -> f32 {
    f32::from(pixels)
}

/// Registers the callbacks that need no window and opens the window. On the
/// `android-activity` path a native window already exists; on the host-driven path
/// `open_window` answers `Err` until a surface does, and [`surface_ready`] opens it.
fn launch(cx: &mut App) {
    let async_cx = cx.to_async();
    gpui_mobile::set_text_input_callback(Some(Box::new(move |text: &str| {
        let text = text.to_owned();
        let cx = async_cx.clone();
        let _ = cx.update(|cx| {
            with_root(cx, |root, cx| {
                root.typed.push_str(&text);
                cx.notify();
            });
        });
    })));
    let async_cx = cx.to_async();
    gpui_mobile::android::back::set_handler(Some(Box::new(move || {
        log::info!("back handler: return to page 1");
        let cx = async_cx.clone();
        let _ = cx.update(|cx| {
            with_root(cx, |root, cx| {
                root.show_page(0);
                cx.notify();
            });
        });
    })));

    SUBSCRIPTIONS.with(|slots| {
        slots.borrow_mut().push(cx.on_app_lifecycle(|phase, cx| {
            let name = match phase {
                AppLifecyclePhase::Active => "active",
                AppLifecyclePhase::Inactive => "inactive",
                AppLifecyclePhase::Background => "background",
                AppLifecyclePhase::Foreground => "foreground",
                AppLifecyclePhase::Disconnected => "disconnected",
            };
            log::info!("lifecycle: {name}");
            with_root(cx, |root, cx| {
                root.phase = name;
                cx.notify();
            });
        }));
        slots.borrow_mut().push(cx.on_memory_warning(|cx| {
            log::info!("memory warning");
            with_root(cx, |root, cx| {
                root.memory_warnings += 1;
                cx.notify();
            });
        }));
    });

    match open_window(cx) {
        Ok(()) => log::info!("window opened"),
        Err(error) => log::info!("no window yet: {error}"),
    }
}

/// Opens the root view once in this process, when a native window exists. A call
/// while it is open does nothing.
fn open_window(cx: &mut App) -> Result<(), anyhow::Error> {
    if ROOT.with(|slot| slot.borrow().is_some()) {
        return Ok(());
    }
    cx.open_window(WindowOptions::default(), |_, cx| {
        let root = cx.new(|_| Root::new());
        ROOT.with(|slot| *slot.borrow_mut() = Some(root.clone()));
        root
    })?;
    Ok(())
}

/// Called by `android-activity` on the thread that then runs everything.
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
    let _ = START.set(Instant::now());
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("gpui-minimal"),
    );
    gpui_mobile::android::jni::install_panic_hook();
    log::info!("android_main: entered");
    let _platform = gpui_mobile::android::jni::init_platform(&app);
    let shared = gpui_mobile::android::jni::shared_platform().expect("platform was just built");
    log::info!("android_main: running");

    gpui::Application::with_platform(shared.into_rc()).run(|cx: &mut App| {
        log::info!("android_main: launching");
        launch(cx)
    });
    log::info!("android_main: run returned");
}

/// Called by `GpuiHostActivity.onCreate`: registers the Activity and starts GPUI's
/// thread before any surface exists, so the app exists from process start and the
/// window opens once the first surface does.
///
/// # Safety
/// Called by the JVM with a live reference to the Activity.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn Java_dev_gpui_mobile_GpuiHostActivity_nativeStart(
    _env: *mut std::ffi::c_void,
    _class: *mut std::ffi::c_void,
    activity: *mut std::ffi::c_void,
) {
    let _ = START.set(Instant::now());
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("gpui-minimal"),
    );
    let registered = gpui_mobile::android::jni::with_env(|env| {
        // SAFETY: a live local reference for this call.
        let activity = unsafe { jni::objects::JObject::from_raw(env, activity.cast()) };
        gpui_mobile::android::jni::set_host_activity(env, &activity)
    });
    if let Err(error) = registered {
        log::error!("host: cannot register the Activity: {error}");
        return;
    }
    gpui_mobile::android::host::start_before_surface(|cx: &mut App| {
        log::info!("host: launching before the surface");
        launch(cx)
    });
    gpui_mobile::android::host::on_surface_ready(|cx| {
        log::info!("host: the surface is ready, opening the window");
        if let Err(error) = open_window(cx) {
            log::error!("host: cannot open the window: {error}");
        }
    });
}
