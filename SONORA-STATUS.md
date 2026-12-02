# Sonora integration status

Updated 2026-12-02 on the Ubuntu VM.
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
  `a11y` feature. Clippy shows eight warnings, each on a line that was there before this branch.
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
- `example/minimal` built for `x86_64-linux-android` (debug, opt-level 1) and packaged as
  `example/android/gradle/app/build/outputs/apk/debug/app-debug.apk` (54 MB, `assembleDebug`
  succeeded). The library was built twice, 9 min each; never run.

- The Sonora app links this branch at `9768b56`. On the x86_64 API 35 `sonora_core`
  emulator, its Activity remained resumed and SurfaceFlinger recorded presented buffers on
  the GPUI SurfaceView. See Sonora's `docs/android/evidence/2026-12-02-integration/`.
  The device screenshot and snapshot failed, so the content of those frames is unverified.
- KVM opened read-write for `appolon`, and the T3 hub booted the API 35 emulator.
- Android GPUI copy and paste now call `ClipboardManager`, and the optional clipboard
  package uses the same implementation. The platform checks passed on both Android
  targets, with the default features and with `a11y` enabled.
- Sonora built a debug APK containing both ARM64 and x86_64 libraries. The APK signature
  and 16 KiB ZIP alignment passed verification.

## In progress

- The API 36 phone image and `sonora_api36` AVD are installed. Device testing awaits KVM
  access for the T3 device hub.

## Next

1. Restore KVM access and run the Sonora debug APK on the API 36 x86_64 phone
   emulator through the T3 device tools. Verify the shared views render, then validate the host's available lifecycle,
   keyboard and safe-area hooks. Save proof for each hook in the application repo.
2. Verify system clipboard copy and paste in both directions between Sonora and another
   Android app. Then inspect the minimal example's screen reader tree for "Open the second
   page" and "Text field". If the platform logs that the decor view already has a delegate,
   attach the bridge to a view without one.
3. Performance on the emulator: scroll the page and read the `frame N ms` lines for intervals;
   leave it idle for a minute and count lines (none means no redraws); compare an
   `agent-device open --relaunch` with the first native frame for cold start. Record the device, the API level, the debug
   build caveat, and the method in `docs/android/evidence/`.
4. Host-driven path on the emulator: either a small Java `Activity` in the example that calls
   `set_host_activity`, `start`, `surface_created`, `resumed`, `lifecycle`, `back`,
   `insets_changed`, or Lane A's Kotlin host once it builds. Observe lifecycle, back and insets
   there as in item 1.
5. Check `visual_viewport_bounds` and `insets()` with the keyboard open under `adjustResize`
   (the example manifest): if the window shrank and the `ime` inset is also non-zero, the
   visible area is cut twice; then clear the `ime` edges when the window height is below the
   display's.
6. The example app (`example/Cargo.toml`) cannot build on this branch: gpui-kit 0.9.1 depends
   on `gpui-pre`. Decide with upstream: a gpui-kit against the fork, or an example without
   gpui-kit. Upstream's CI checks the example and fails on this branch until then.

## Blockers

- `sonora_api36` exited before coming online. `/dev/kvm` lost the `appolon` ACL entry,
  and the running T3 hub lacks the `kvm` group. At 05:55 CET on 2026-12-02 a T3 device
  attempt and the SDK acceleration check confirmed the same failure. See Sonora's
  `docs/android/evidence/2026-12-02-media-clipboard/README.md`.
- The API 35 Device screenshot request failed twice and its snapshot helper timed out.

## Unverified

- The Sonora APK now includes a host for `GpuiPathPicker.openFiles(Activity, boolean)`.
  Verify the system picker result on Android for a file selection and cancellation.
- Runtime behavior of the lifecycle, back, memory, keyboard and accessibility hooks.
- Clipboard round trip through the Android system service.
- The Java changes (`gpuiSetBackEnabled`, `gpuiConfigureIme`, `gpuiPublishImeState` and the
  `InputConnection` overrides): compiled by Gradle, never executed.
- Whether the decor view of a `NativeActivity` has no accessibility delegate (the bridge needs
  that), and whether TalkBack reads the tree.
- Whether `getInsets(ime())` is zero once the window resized under `adjustResize`, and the
  keyboard inset before API 30 (expected in `safe_area.bottom` there).
- The host-driven path end to end (lifecycle, back, insets through `jni::refresh_host_insets`).
- Performance: no frame time, idle behaviour or cold start was measured.
- iOS build. The `aarch64-linux-android` build type-checks and was never run.
