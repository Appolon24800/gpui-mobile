# Evidence for the Sonora integration

Each file says what was run, where, and what came out. Whether a runtime claim was observed
on a device is in `SONORA-STATUS.md`; what was only compiled is under "Unverified" there.

| File | What it shows |
| --- | --- |
| `2026-12-01-checks.txt` | `cargo check` on the host, `--all-targets`, `x86_64-linux-android` and `aarch64-linux-android` with the `a11y` feature, `cargo test --lib` (46 passed) and the clippy warnings (eight, all in files this branch did not touch), at `2bea878`. |
| `2026-12-01-builds.txt` | The minimal app's debug build for `x86_64-linux-android` and its APK; why the full example app cannot build. |
| `2026-12-01-patch-crates-io.txt` | `[patch.crates-io]` cannot replace `gpui-pre` with the fork. |
| `2026-12-01-emulator-kvm.txt` | The KVM permission that kept the emulator from starting, and its fix. |
| `2026-12-02-emulator-kvm.md` | Why the fix did not hold (`uaccess` rewrites the ACL), the rule that does, and the emulator's software rendering. |
| `2026-12-02-frames.md` | Frame pacing, idle redraws and cold start of the minimal app on the emulator, with the method. |

`2026-12-01-*` ran without a device: the emulator could not start that night.

## Frame measurement in the minimal app

`example/minimal` logs one line per rendered frame under the tag `gpui-minimal`:
`frame 1 first +T ms since android_main`, then `frame N I` with `I` the interval since the
previous render in milliseconds. `scripts/frame-intervals.py` summarizes them:

```sh
adb logcat -d -v threadtime -s gpui-minimal | python3 scripts/frame-intervals.py
python3 scripts/frame-intervals.py idle.log animation.log --start-frame 120 --end-frame 400
```

The displayed count is frames GPUI rendered, so a minute without input that adds no line
means no redraw. For presented frames, independently of GPUI, read the SurfaceView layer's
history from SurfaceFlinger (`adb shell dumpsys SurfaceFlinger --list`, then
`dumpsys SurfaceFlinger --latency '<layer>'`) as Sonora's `docs/android/PERFORMANCE.md` does.
