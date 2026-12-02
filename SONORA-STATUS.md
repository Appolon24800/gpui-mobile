# Sonora integration status

Updated 2026-12-02 13:56 CET on the Ubuntu VM.
See `/home/appolon/android-port/SONORA-MOBILE.md`. Evidence is under `docs/android/evidence/`.

Branch `sonora/android`, pushed to `origin`.
The contract is `docs/android/PLATFORM-CONTRACT.md` in Sonora's `android/mobile` branch.

## Done

Every line was observed on `appolon-truenas-vm` with `cargo +1.100.0`, `CARGO_BUILD_JOBS=4`,
`CARGO_TARGET_DIR=/home/appolon/android-port/target/gpui-mobile`, the NDK 28.2.13676358 variables
from the brief, `RUSTFLAGS="" RUSTC_WRAPPER=`, behind the link lock. Commands and outputs:
`docs/android/evidence/2026-12-01-checks.txt` at `2bea878`.

- Builds on the host: `cargo check`, `cargo check --all-targets`, `cargo test --lib`
  (46 passed), and for `x86_64-linux-android` and `aarch64-linux-android`, with and without the
  `a11y` feature. At `dc592eb` the same checks pass: clippy shows two warnings, in
  `src/momentum.rs` and `src/target_platform.rs`, files this branch does not touch.
- `c61640f` docs: how to point the crate at a gpui fork. `[patch.crates-io]` cannot replace
  `gpui-pre` with the fork (observed, `2026-12-01-patch-crates-io.txt`).
- `ff0b2ad`, `dacc9ab` hooks on the `android-activity` path and the host-driven path:
  `Platform::on_app_lifecycle` (phases from `Start`, `Resume`, `Pause`, `Stop`, `Destroy`;
  `host::lifecycle(phase)`), `Platform::on_memory_warning` (`LowMemory`, `host::trim_memory`),
  system back (`android::back::set_handler` and `set_enabled`, `host::back()`, a `KEYCODE_BACK`
  that the app handles no longer becomes an `escape`), the keyboard as `WindowInsets::ime` with
  `visual_viewport_bounds`, `keyboard_height()`, `host::insets_changed()`, and
  `set_text_input_configuration` → `gpuiConfigureIme` on the Activity.
- `a03a2cb` screen reader bridge behind the `a11y` feature: `a11y_init`, `a11y_tree_update`
  through `accesskit_android` 0.7 (embedded delegate, injected into the decor view).
- `33bdf98` example: `GpuiInputActivity` gained `gpuiSetBackEnabled` (registers its
  `OnBackInvokedCallback` only while the app handles back), `gpuiConfigureIme`, and
  `example/minimal`, the smallest app on the hooks (lifecycle, memory, back, insets, keyboard,
  labelled buttons, one `frame N ms` log line per rendered frame). `build.gradle.kts` takes
  `-Pabi` and `-PnativeLibraryName`. The Java compiles (Gradle, `2026-12-01-builds.txt`).
- `2bea878` document access for the keyboard: after each frame the platform reads the focused
  document from GPUI's input handler and calls `gpuiPublishImeState` when it changed; the
  Activity's `InputConnection` answers `getTextBeforeCursor`, `getTextAfterCursor`,
  `getSelectedText`, the initial selection and the caps mode from it.
- `6cfc2b5`, `0326f87` host insets (`host::set_insets(safe_area, ime)`), the Android system
  clipboard, and the Activity's back callback registered only while the app handles back.
- The Sonora app links this branch. On the x86_64 API 35 `sonora_core` emulator, its Activity
  remained resumed and SurfaceFlinger recorded presented buffers on the GPUI SurfaceView.
  See Sonora's `docs/android/evidence/2026-12-02-integration/`.
- On API 35, Sonora at `da0b8fdc` with gpui-mobile `7960682` handled single-tap playback,
  long-press row menus and flings through GPUI's portable recognizer. Sonora's
  `docs/android/evidence/2026-12-02-touch-tables/` records the device checks.
- `918f1b4` the screen reader bridge lives as long as the GPUI window and follows a recreated
  Activity: a new decor view gets a new delegate and GPUI is told the reader deactivated.
  Compile-verified for both Android targets with `a11y`; not run with a reader.
- `dc592eb` the app before any surface: `host::start_before_surface(_with_assets)` runs
  `launch` at once on GPUI's thread, `cx.open_window` answers `Err` until a surface exists, and
  `host::on_surface_ready(f)` runs `f(&mut App)` once the first surface opened the native window.
  It answers the application's "`start` before a surface" entry. A lifecycle phase the host
  reported before GPUI registered its callback is delivered once it registers (compile-verified).
- `dc592eb` `GpuiHostActivity` in the example: a plain Activity with a `SurfaceView` on the
  host-driven path, with JNI exports in `jni.rs` for surface, lifecycle, memory, back, insets
  and touch, so an app's host needs JNI only for its launch. `GpuiIme` holds what both
  Activities need for the keyboard. The minimal example runs from either Activity, has a
  500-row list and an animation toggle, and logs `frame 1 first +T ms since android_main`.
  Its x86_64 debug APK with both Activities built (`assembleDebug`) and was installed on the
  API 36 emulator.
- `/dev/kvm` is open to every process of `appolon` through its own group, whatever udev does to
  the ACL (`docs/android/evidence/2026-12-02-emulator-kvm.md`).
- `7bcaa2e` on API 30 and later the safe area reads `getInsets(systemBars() | displayCutout())`
  instead of `getSystemWindowInset*`, which counts the keyboard: the bottom edge of the safe
  area no longer rises while the keyboard shows, for a host that lets the platform read the
  insets. Compile-verified for both Android targets with `a11y`; not run with a keyboard.
- `d9c76be` `host::configuration_changed(Configuration { dark, density, font_scale, locale })`
  for a host that handles a configuration change without recreating its Activity: `dark`
  reaches `on_appearance_changed`, `density` becomes the window's scale factor with a relayout,
  `font_scale` and `locale` are kept for `gpui_mobile::font_scale()` and `locale()` with one
  forced frame. `GpuiHostActivity.onConfigurationChanged` forwards it. Compile-verified on both
  targets; not run.
- `8e9a16a` assigns `gpui_mobile_minimal` to both Activities in the minimal APK. Gradle's merged
  manifest and the library's exported JNI entry points confirm the host Activity can find its
  library. The device launch still needs a check.
- `6e73e6f` gives each surface-destroy command its own acknowledgement and keeps the existing
  renderer when Android reuses a native window address. The host applies density changes when
  the surface changes and takes the assets and launch callback from the same start call.
  The x86_64 Android check passed with `a11y`. [Host startup checks](docs/android/evidence/2026-12-02-host-startup.md)
- `63dc10c` uses Android's API 30 refresh-rate callback for the initial pacing interval and
  display mode changes. `d529288` handles deferred NativeActivity lifecycle work before the
  loop sleeps and delivers `Disconnected` before quitting. `873a533` skips frame requests
  while the native surface is detached. All 46 host tests passed. Android compile checks
  passed on both architectures with `a11y`.
  [Build and source checks](docs/android/evidence/2026-12-02-display-refresh.md)

## In progress

- The frame pacing and first-frame instrumentation commits `e73876d` and `d48bd0d` are on
  `origin/sonora/android`. The Android touch checks used Sonora's older platform pin.
- The application lane is using `sonora_core`. The minimal APK includes the refresh-rate
  callback and has been repackaged for the host Activity. Rebuild the native library to include
  the later lifecycle and surface fixes before measuring them.
- **The measurement run holds the emulator `sonora_core` from 13:55 CET** (thread
  `6d23719d`, 2026-12-02) for the minimal app and Sonora frame checks. Until this line goes,
  it owns `docs/android/evidence/2026-12-02-frames.md`, `scripts/frame-intervals.py`,
  `src/android/a11y.rs` and `example/minimal/src/lib.rs`; another run should not drive the
  device or edit those files meanwhile.

## Next

1. Minimal app on the emulator through `GpuiHostActivity` (the path Sonora uses): the launch
   order (`host: launching before the surface`, `no window yet`, `lifecycle: foreground`,
   `active`, `host: the surface is ready`), then one minute at idle, the animation and a scroll
   of the list through `scripts/frame-intervals.py`, cold start from `frame 1 first +T ms`
   over five launches. Repackage with `-Pabi=x86_64 -PnativeLibraryName=gpui_mobile_minimal`.
   Open `dev.gpui.mobile.example` through the device tool with `--activity
   dev.gpui.mobile.GpuiHostActivity`. Save the logs under `docs/android/evidence/2026-12-02-frames.md`.
2. The hooks on the same run: tap to page 2 and the system back action (the `OnBackInvokedCallback`
   is registered only on page 2), the text field with the keyboard (ime inset, typed text),
   `adb shell am send-trim-memory dev.gpui.mobile.example RUNNING_CRITICAL`, a rotation (the
   Activity is recreated: `surface re-attached`, the typed text and the frame count survive),
   and `agent-device snapshot -i` for the tree with "Open the second page", "Text field" and
   the rows. If the platform logs that the decor view already has a delegate, attach the
   bridge to a view without one.
3. The same on `GpuiActivity` (`android-activity`), where `Displayed` and the first frame
   differ: check that the first `lifecycle:` line is now `foreground` (the delivered phase).
   Exercise pause, resume and destroy after a paced animation, and confirm the last phase
   reaches the app before the loop quits.
4. Sonora on the emulator with the SurfaceFlinger method in Sonora's
   `docs/android/PERFORMANCE.md`: a minute at idle with playback paused, a scroll, the
   fullscreen player opening, and cold start to the first presented buffer. The emulator renders
   in software, so record it as pacing only.
5. On the same run, `agent-device settings appearance dark` and a display-size change
   (`adb shell wm density`): the window's `lifecycle`-free path of `configuration_changed`
   (dark through `set_appearance`, density through a scale-factor change and a relayout).
6. Confirm the new loop has no idle redraws and still wakes for delayed tasks. Confirm the
   refresh-rate log follows Android on hardware with multiple display modes.
7. The example app (`example/Cargo.toml`) cannot build on this branch: gpui-kit 0.9.1 depends
   on `gpui-pre`. Decide with upstream: a gpui-kit against the fork, or an example without
   gpui-kit. Upstream's CI checks the example and fails on this branch until then.
8. The minimal example on the API 36 image: either `[profile.dev.package.wgpu-types]
   debug-assertions = false` in `example/minimal/Cargo.toml` (one full rebuild of its target
   directory) or a `gpui_wgpu` that builds its instance flags with
   `InstanceFlags::from_env_or_default()`, after which `WGPU_DEBUG=0` is enough. Offer the
   second to `sonorahq/gpui`.

## Blockers

- **No GPUI debug build can render on `sonora_api36` (API 36).** Its Vulkan driver
  (`vulkan.ranchu.so`) takes `SIGSEGV` inside `vkSetDebugUtilsObjectNameEXT` when wgpu names its
  first descriptor set layout; `InstanceFlags::DEBUG` is set in every debug build because
  `gpui_wgpu` calls `InstanceFlags::default()`. Sonora died 3.4 s after launch on 2026-12-02
  07:31, before its first window; the minimal example's debug APK will do the same. The API 35
  image does not crash. Analysis and the symbolised frames: Sonora's
  `docs/android/evidence/2026-12-02-api36-vulkan-crash.md`. A fix belongs in `gpui_wgpu`
  (`InstanceFlags::from_env_or_default()`, then `WGPU_DEBUG=0` on Android); `--config
  profile.dev.package.wgpu-types.debug-assertions=false` rebuilds the whole graph and was not
  tried further.
- The application lane released `sonora_core` after verification at 11:26 CET. The AVD is
  still booted and the T3 Device list showed no open device panel for the application thread.
- A `uaccess` device loses an ACL granted with `setfacl` at the next udev event. The rule in
  `/etc/udev/rules.d/99-kvm-appolon.rules` now gives the device to group `appolon` and removes
  the tag; to undo it, delete the file and run `sudo udevadm control --reload &&
  sudo udevadm trigger --name-match=kvm`.

## Unverified

- Runtime behaviour of everything in `918f1b4` and `dc592eb`: the bridge across a recreated
  Activity, `start_before_surface`, `on_surface_ready`, the delivered lifecycle phase, the
  `GpuiHostActivity` JNI exports, `GpuiIme` in both Activities.
- Clipboard round trip through the Android system service.
- The Java changes (`gpuiSetBackEnabled`, `gpuiConfigureIme`, `gpuiPublishImeState` and the
  `InputConnection` overrides): compiled by Gradle, never executed.
- Whether the decor view of an Activity has no accessibility delegate (the bridge needs that),
  and whether TalkBack reads the tree.
- Whether `getInsets(ime())` is zero once the window resized under `adjustResize`, and the
  keyboard inset before API 30 (expected in `safe_area.bottom` there).
- Rapid surface recreation, including a destroy queued before the render thread handles create,
  and density changes on the updated host-driven path.
- Performance: no frame time, idle behaviour or cold start was measured on this branch.
- iOS build. The `aarch64-linux-android` build type-checks and was never run.
