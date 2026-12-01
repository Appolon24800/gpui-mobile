# GPUI Mobile

Mobile platform layer for [GPUI](https://github.com/zed-industries/zed) — run Rust UI apps natively on **iOS** and **Android**.

[![Build & Test](https://github.com/itsbalamurali/gpui-mobile/actions/workflows/ci.yml/badge.svg)](https://github.com/itsbalamurali/gpui-mobile/actions/workflows/ci.yml)

## Overview

Implements the `gpui::Platform` trait for mobile targets, following the same architecture as Zed's desktop platform crates.

| Platform | Renderer | Text |
|----------|----------|------|
| **iOS** | Metal via wgpu | CoreText |
| **Android** | Vulkan/GL via wgpu | cosmic-text + swash |

**Highlights:** GPU-accelerated rendering, touch input with momentum scrolling, keyboard support, safe area insets, dark mode, and emoji rendering.

## Custom Android hosts

Custom Android hosts should extend `dev.gpui.mobile.GpuiInputActivity` instead of
`android.app.NativeActivity` to receive multistage IME composition through a
native `InputConnection`. Include `GpuiInputActivity.java` and retain the usual
`android.app.lib_name` metadata. For GPUI file prompts, also package
`GpuiPathPicker.java` and register its non-exported Activity as shown in the
example manifest. The picker imports documents into app cache before returning
filesystem paths; it does not require broad storage permissions.

## Platform hooks

GPUI declares mobile hooks as default methods of `Platform` and `PlatformWindow`;
this crate implements them for Android. Each is additive and the `a11y` one is a
Cargo feature, off by default, so an app that enables nothing sees no change.

| Hook | Where | What the app does |
| --- | --- | --- |
| Lifecycle | `Platform::on_app_lifecycle` | `cx.on_app_lifecycle(\|phase, cx\| ..)`. Phases come from `Start`, `Resume`, `Pause`, `Stop`, `Destroy`, and on the host-driven path from `host::lifecycle(phase)`. |
| Memory | `Platform::on_memory_warning` | `cx.on_memory_warning(\|cx\| ..)`. From `MainEvent::LowMemory`, or `host::trim_memory(level)` from `level` 10 on. |
| Back | `android::back::set_handler`, `android::back::set_enabled` | A press with a handler, while enabled, is the app's; otherwise it is the `escape` keystroke it always was. `GpuiInputActivity.gpuiSetBackEnabled` registers its `OnBackInvokedCallback` only while the app handles back. `host::back()` is the host-driven entry. |
| Insets | `insets()`, `on_insets_changed`, `visual_viewport_bounds` | `safe_area` and `ime` in `WindowInsets`; the visible viewport shrinks by the keyboard. `host::insets_changed()` from `onApplyWindowInsets`. |
| Keyboard | `show_keyboard`, `hide_keyboard`, `set_text_input_configuration` | `gpuiConfigureIme` on the Activity applies autocorrect, capitalisation, suggestions and the action key. `gpuiPublishImeState` hands the keyboard the focused document each time it changes, and the Activity's `InputConnection` answers `getTextBeforeCursor` and friends from it. |
| Screen readers | `a11y_init`, `a11y_tree_update` (feature `a11y`) | GPUI's tree reaches TalkBack through `accesskit_android`, whose delegate is injected into the decor view. |

`example/minimal` is the smallest app on these hooks, and logs one line per rendered
frame for timing. Build it for an Android ABI, copy its library into
`example/android/gradle/app/src/main/jniLibs/<abi>/`, and run the example's Gradle
project with `-Pabi=<abi> -PnativeLibraryName=gpui_mobile_minimal`.

## gpui source

`Cargo.toml` builds against the `sonorahq/gpui` fork at a pinned `rev`, not the
`gpui-pre` snapshot on crates.io. An application that uses this crate pins the
same `gpui`, `gpui_wgpu`, `wgpu` and `font-kit` sources, or cargo builds two
`gpui` crates whose types never meet. To move the pin, change every `rev`
together. To test a local clone of the fork, patch the git source from the
application's workspace root:

```toml
[patch."https://github.com/sonorahq/gpui"]
gpui = { path = "vendor/gpui/crates/gpui" }
gpui_wgpu = { path = "vendor/gpui/crates/gpui_wgpu" }
```

`[patch.crates-io]` cannot substitute the fork for `gpui-pre`, because the
package name differs. The crate documentation lists the same steps.

## Quick Start

### Prerequisites

- **Rust** 1.75+
- **iOS**: macOS + Xcode 15+, [XcodeGen](https://github.com/yonaskolb/XcodeGen) (`brew install xcodegen`)
- **Android**: Android SDK + NDK r25+, [cargo-ndk](https://github.com/nickelc/cargo-ndk) (`cargo install cargo-ndk`)

### Build & Run

```bash
cd example

# iOS
./build.sh ios --device        # or --simulator
./build.sh ios --device --release

# Android
./build.sh android --device    # or --emulator
./build.sh android --device --release
```

### Manual Build

```bash
# iOS
rustup target add aarch64-apple-ios
cd example && cargo build --target aarch64-apple-ios
cd ios && xcodegen generate --spec project.yml
xcodebuild -project GpuiExample.xcodeproj -scheme GpuiExample build

# Android
rustup target add aarch64-linux-android
cd example
cargo ndk -t arm64-v8a -P 31 -o android/gradle/app/src/main/jniLibs build
cd android/gradle && ./gradlew assembleDebug
```

## Platform Support

| Platform | Status | Min Version | GPU Backend |
|----------|--------|-------------|-------------|
| iOS (device + sim) | ✅ | iOS 13.0+ | Metal |
| Android (arm64) | ✅ | API 26+ | Vulkan (preferred), GL ES 3.0 |
| Android (armv7/x86_64) | ⚠️ Untested | API 26+ | Vulkan / GL ES |

## Screenshots

Running on a Motorola Edge 50 Pro (Android, Vulkan):

| Home | Counter | Settings | About |
|------|---------|----------|-------|
| ![Home](screenshots/home.png) | ![Counter](screenshots/counter.png) | ![Settings](screenshots/settings.png) | ![About](screenshots/about.png) |

A demo video is available at [`screenshots/demo.mp4`](screenshots/demo.mp4).

## Example App

The example app includes screens for Home, Counter, About, Settings, Components (Apple Glass + Material Design), Animations, and Shaders.

## Contributing

1. Fork & create a feature branch
2. Ensure all targets compile:
   ```bash
   cargo check
   cargo check --target aarch64-apple-ios
   cargo check --target aarch64-linux-android
   cargo test
   cargo fmt --all
   ```
3. Open a Pull Request

## License

Licensed under any one of:

- [GPL-3.0-or-later](LICENSE-GPL)
- [AGPL-3.0-or-later](LICENSE-AGPL)
- [Apache-2.0](LICENSE-APACHE)

## Acknowledgements

[Zed Industries](https://github.com/zed-industries/zed) (GPUI framework) · [wgpu](https://wgpu.rs/) · [cosmic-text](https://github.com/pop-os/cosmic-text) · [swash](https://github.com/dfrg/swash) · [Google Noto Fonts](https://github.com/googlefonts/noto-emoji)
