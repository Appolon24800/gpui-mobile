# Sonora integration status

Updated 2026-12-02 00:05 CET by Lane P (platform). Updated at the end of every work session.
See `/home/appolon/android-port/SONORA-MOBILE.md`. Evidence is under `docs/android/evidence/`.

Branch `sonora/android`, pushed to `origin`. Baseline for Sonora: the latest commit below.
The contract with the application lane is `docs/android/PLATFORM-CONTRACT.md` in the Sonora
repository (`android/mobile`, `94936e40`).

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

## In progress

_Nothing._

## Next

1. Get KVM access, then run the APK on `sonora_core` and observe each hook. Needs root once:
   `setfacl -m u:appolon:rw /dev/kvm` (or `usermod -aG kvm appolon` and a new login). Then
   `device_open`, install the APK, and read `logcat -s gpui-minimal gpui-android`: Home and
   back for `lifecycle:` lines; `adb shell am send-trim-memory dev.gpui.mobile.example
   RUNNING_CRITICAL` for `memory warning`; tap "open the second page" then
   `adb shell input keyevent KEYCODE_BACK` for the handler, and the same on page 1 for the app
   leaving; tap the field for `ime_insets updated` and `safe_area_insets updated`; type for
   `gpuiPublishImeState`. Write each observation under `docs/android/evidence/`.
2. Screen reader tree: `adb shell uiautomator dump /sdcard/ui.xml` with the app in front, pull
   it, and look for "Open the second page" and "Text field". If `a11y: no screen reader bridge`
   is logged, the decor view already had a delegate; find a host view that has none.
3. Performance on the emulator: scroll the page and read the `frame N ms` lines for intervals;
   leave it idle for a minute and count lines (none means no redraws); `adb shell am start -W`
   plus the first `frame` line for cold start. Record the device, the API level, the debug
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

- **No KVM access for `appolon`**: `/dev/kvm` is `root:kvm` with an ACL for nobody's session,
  `appolon` is not in the `kvm` group, and `sudo` needs a password. The emulator exits with
  "x86_64 emulation currently requires hardware acceleration". Asked twice through
  `request_secret` (around 23:00 and 23:45), no answer. `2026-12-01-emulator-kvm.txt`.

## Unverified

- Every runtime behaviour of every hook above. Nothing ran on a device or emulator.
- The Java changes (`gpuiSetBackEnabled`, `gpuiConfigureIme`, `gpuiPublishImeState` and the
  `InputConnection` overrides): compiled by Gradle, never executed.
- Whether the decor view of a `NativeActivity` has no accessibility delegate (the bridge needs
  that), and whether TalkBack reads the tree.
- Whether `getInsets(ime())` is zero once the window resized under `adjustResize`, and the
  keyboard inset before API 30 (expected in `safe_area.bottom` there).
- The host-driven path end to end (lifecycle, back, insets through `jni::refresh_host_insets`).
- Performance: no frame time, idle behaviour or cold start was measured.
- iOS build. The `aarch64-linux-android` build type-checks and was never run.
