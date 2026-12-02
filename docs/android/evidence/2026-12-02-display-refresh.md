# Android refresh rate and lifecycle checks

Ubuntu VM, 2026-12-02. gpui-mobile commits `63dc10c`, `d529288` and `873a533` on
`sonora/android`.

## Display refresh rate

NDK 28.2.13676358 declares `AChoreographer_registerRefreshRateCallback` in
`android/choreographer.h` from API 30. The two query names the platform used before this
change are absent from that header. The callback provides the initial interval in nanoseconds
and reports subsequent display mode changes. The pacing code resolves it at runtime, so the
library can still load on older Android versions. The choreographer still supplies vsyncs
there. The pacer uses its 16.667 ms fallback for the deadline when there is no rate report.

`llvm-readelf --dyn-syms` on the x86_64 minimal `.so` lists the two existing direct imports,
`AChoreographer_getInstance` and `AChoreographer_postFrameCallback`. The new callback name is
present only as a lookup string. `adb shell dumpsys display` reports one mode on `sonora_core`
at 1080 × 2400 and 60 Hz. A successful launch on this AVD can confirm the initial callback.
It takes a device with more than one mode to confirm a rate change.

## NativeActivity event loop

The nonblocking polls in `run_event_loop` can dequeue a lifecycle event after its handler
already ran in that iteration. The next iteration now processes queued lifecycle work before
blocking, and delivers `Disconnected` before asking GPUI to quit. The manual `poll_events`
entry point also delivers the phase and handles quit after Android's poll returns.

Android may resume an Activity before it attaches its replacement surface. Both rendering
loops now require an attached surface before taking a pending frame. A retained window and
renderer keep the texture atlas and resume rendering on the new surface.

## Build checks

Used Rust 1.100.0, NDK 28.2.13676358, four Cargo jobs and the shared build lock. The 46
existing host tests passed with `cargo +1.100.0 test --locked --lib`. The Android checks used
`cargo +1.100.0 check --locked --target <target> --features a11y`. ARM64 and x86_64 both
passed with all three changes.

The application lane was using the API 35 device during these checks. Display mode changes,
the NativeActivity pause, resume and destroy sequence, and surface recreation still need
device verification.
