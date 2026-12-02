# Host startup and surface callbacks

Checked on `appolon-truenas-vm` with Rust 1.100.0 and Android NDK 28.2.13676358.

- The x86_64 minimal debug library built at `0628509`. Gradle `assembleDebug` succeeded with
  `-Pabi=x86_64 -PnativeLibraryName=gpui_mobile_minimal`.
- `aapt dump xmltree` on that APK showed `android.app.lib_name` under `GpuiActivity` only.
  `GpuiHostActivity.onCreate` reads that key from its own activity metadata before calling
  `System.loadLibrary`. Its first launch could therefore fail before calling Rust.
- With the manifest change in `8e9a16a`, Gradle `:app:processDebugMainManifest` resolved
  `android.app.lib_name=gpui_mobile_minimal` under both Activities. The NDK's `llvm-nm -D`
  confirmed the debug library exports `ANativeActivity_onCreate` and
  `Java_dev_gpui_mobile_GpuiHostActivity_nativeStart`.
- `6e73e6f` gives each surface-destroy command its own acknowledgement. The renderer releases
  the old surface before sending it. The GPUI window and its atlas survive, even when Android
  reuses the native window's address. Startup binds the asset source to the same call that
  supplies the launch callback. The x86_64 Android check passed with `--features a11y`.

A fresh launch, rapid surface recreation, and density changes still need device checks. To launch
the example through the same kind of Activity that Sonora uses, run the bound device command with
`open dev.gpui.mobile.example --activity dev.gpui.mobile.GpuiHostActivity --relaunch` after
installing the rebuilt APK. The application lane and a separate platform run share `sonora_core`.
