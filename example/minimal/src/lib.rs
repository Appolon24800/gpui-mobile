//! The smallest Android app on gpui-mobile, for the platform hooks and for
//! frame timing where the full example (gpui-kit, many packages) would be in
//! the way. It has no dependency but `gpui`, `android-activity` and this crate.
//!
//! Build the library for an Android target, drop it into the example's
//! `jniLibs`, and assemble the example's Gradle project with
//! `-Pabi=<abi> -PnativeLibraryName=gpui_mobile_minimal`.
//!
//! What it shows and logs (tag `gpui-minimal`):
//!
//! - the lifecycle phase, from `cx.on_app_lifecycle`, and memory warnings
//! - the insets, safe area and keyboard, and the visible viewport
//! - a second page reached by a tap: while on it the app handles back, and
//!   the system back action returns to the first page
//! - a field that opens the software keyboard and shows what it typed
//! - buttons with labels for a screen reader
//! - one `frame` log line per rendered frame, with the time since the last

use std::cell::RefCell;
use std::time::Instant;

use gpui::{
    div, prelude::*, px, rgb, App, AppLifecyclePhase, Context, Entity, IntoElement, MouseButton,
    ParentElement, Render, Styled, Window, WindowOptions,
};

thread_local! {
    /// The root view, for the callbacks that get no `App` of their own.
    static ROOT: RefCell<Option<Entity<Root>>> = const { RefCell::new(None) };
    /// The lifecycle and memory observers, which only live while kept.
    static SUBSCRIPTIONS: RefCell<Vec<gpui::Subscription>> = const { RefCell::new(Vec::new()) };
}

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
        }
    }

    fn show_page(&mut self, page: usize) {
        self.page = page;
        gpui_mobile::android::back::set_enabled(page > 0);
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.frames += 1;
        let now = Instant::now();
        if let Some(last) = self.last_frame {
            log::info!(
                "frame {} {:.2}",
                self.frames,
                (now - last).as_secs_f64() * 1000.0
            );
        }
        self.last_frame = Some(now);
        self.insets = format!(
            "safe t{} b{} l{} r{} | ime t{} b{} | viewport {}x{}",
            px_value(_window.insets().safe_area.top),
            px_value(_window.insets().safe_area.bottom),
            px_value(_window.insets().safe_area.left),
            px_value(_window.insets().safe_area.right),
            px_value(_window.insets().ime.top),
            px_value(_window.insets().ime.bottom),
            px_value(_window.visual_viewport_bounds().size.width),
            px_value(_window.visual_viewport_bounds().size.height),
        );

        let page = self.page;
        let text_color = rgb(0xf2f2f2);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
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
            )))
            .child(
                div()
                    .id("open-page")
                    .role(gpui::Role::Button)
                    .aria_label("Open the second page")
                    .px_4()
                    .py_2()
                    .bg(rgb(0x0a66ff))
                    .rounded_md()
                    .child("open the second page")
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, _| {
                            log::info!("tap: open page 2");
                            this.show_page(1);
                        }),
                    ),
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
            .child(format!("frames rendered {}", self.frames))
    }
}

fn px_value(pixels: gpui::Pixels) -> f32 {
    f32::from(pixels)
}

/// Called by `android-activity` on the thread that then runs everything.
#[no_mangle]
fn android_main(app: android_activity::AndroidApp) {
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

        let root = cx.new(|_| Root::new());
        ROOT.with(|slot| *slot.borrow_mut() = Some(root.clone()));
        cx.open_window(WindowOptions::default(), |_, _| root.clone())
            .expect("open window");
        log::info!("window opened");
    });
    log::info!("android_main: run returned");
}
