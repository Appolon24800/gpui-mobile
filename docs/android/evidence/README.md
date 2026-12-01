# Evidence for the Sonora integration

Each file says what was run, where, and what came out. Nothing in this folder ran on a device
on 2026-12-01: the emulator could not start (see `2026-12-01-emulator-kvm.txt`), so every
runtime claim is open and listed under "Unverified" in `SONORA-STATUS.md`.

| File | What it shows |
| --- | --- |
| `2026-12-01-checks.txt` | `cargo check` on the host, `--all-targets`, `x86_64-linux-android` and `aarch64-linux-android` with the `a11y` feature, `cargo test --lib` (46 passed) and the clippy warnings (eight, all in files this branch did not touch), at `2bea878`. |
| `2026-12-01-builds.txt` | The minimal app's debug build for `x86_64-linux-android` and its APK; why the full example app cannot build. |
| `2026-12-01-patch-crates-io.txt` | `[patch.crates-io]` cannot replace `gpui-pre` with the fork. |
| `2026-12-01-emulator-kvm.txt` | The KVM permission that kept the emulator from starting, and its fix. |
