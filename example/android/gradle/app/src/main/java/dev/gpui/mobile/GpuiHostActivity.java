package dev.gpui.mobile;

import android.app.Activity;
import android.content.pm.ActivityInfo;
import android.content.pm.PackageManager;
import android.content.res.Configuration;
import android.os.Build;
import android.os.Bundle;
import android.util.DisplayMetrics;
import android.view.MotionEvent;
import android.view.SurfaceHolder;
import android.view.SurfaceView;
import android.view.View;
import android.view.ViewGroup;
import android.view.WindowInsets;
import android.view.WindowInsetsController;
import android.widget.FrameLayout;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

/**
 * A plain Activity with a SurfaceView on gpui-mobile's host-driven entry point. The render
 * thread, and so the app, outlives this Activity: a recreated one hands in its new surface
 * and finds its state. The Rust library supplies {@code nativeStart}, which registers the
 * Activity and starts GPUI; the other native methods are gpui-mobile's. {@link GpuiInputActivity}
 * stays the reference for the {@code android-activity} path.
 */
public class GpuiHostActivity extends Activity
        implements SurfaceHolder.Callback, View.OnApplyWindowInsetsListener {
    /** Whether the native .so has been loaded via System.loadLibrary. */
    private static volatile boolean sNativeLibLoaded;

    private final GpuiIme ime = new GpuiIme(this);
    /** Whether the app handles the system back action right now. */
    private boolean backEnabled;
    private OnBackInvokedCallback predictiveBack;

    @Override protected void onCreate(Bundle state) {
        super.onCreate(state);
        if (!sNativeLibLoaded) {
            try {
                ActivityInfo info = getPackageManager().getActivityInfo(
                        getComponentName(), PackageManager.GET_META_DATA);
                String library = info.metaData.getString("android.app.lib_name");
                if (library != null) {
                    System.loadLibrary(library);
                    sNativeLibLoaded = true;
                }
            } catch (PackageManager.NameNotFoundException error) {
                throw new IllegalStateException(error);
            }
        }

        // Edge to edge: GPUI draws behind the system bars and pads its page by the
        // insets the platform reports. Without this the content view is inset once by
        // Android and once more by GPUI.
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            getWindow().setDecorFitsSystemWindows(false);
        } else {
            getWindow().getDecorView().setSystemUiVisibility(
                    View.SYSTEM_UI_FLAG_LAYOUT_STABLE
                            | View.SYSTEM_UI_FLAG_LAYOUT_HIDE_NAVIGATION
                            | View.SYSTEM_UI_FLAG_LAYOUT_FULLSCREEN);
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            // Dark icons on the example's light content.
            getWindow().getInsetsController().setSystemBarsAppearance(
                    WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS,
                    WindowInsetsController.APPEARANCE_LIGHT_STATUS_BARS
                            | WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS);
        }

        SurfaceView surface = new SurfaceView(this);
        surface.getHolder().addCallback(this);
        FrameLayout root = new FrameLayout(this);
        root.addView(surface, new ViewGroup.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT, ViewGroup.LayoutParams.MATCH_PARENT));
        root.setOnApplyWindowInsetsListener(this);
        setContentView(root);

        // Every creation: a recreated Activity is a new object, and the first call
        // starts GPUI's thread.
        nativeStart(this);
    }

    @Override public void surfaceCreated(SurfaceHolder holder) {
        nativeSurfaceCreated(holder.getSurface(), getResources().getDisplayMetrics().density);
    }

    @Override public void surfaceChanged(SurfaceHolder holder, int format, int width, int height) {
        nativeSurfaceCreated(holder.getSurface(), getResources().getDisplayMetrics().density);
    }

    @Override public void surfaceDestroyed(SurfaceHolder holder) {
        nativeSurfaceDestroyed();
    }

    @Override protected void onStart() {
        super.onStart();
        nativeLifecycle(1);
    }

    @Override protected void onResume() {
        super.onResume();
        nativeResumed();
        nativeLifecycle(2);
    }

    @Override protected void onPause() {
        nativeLifecycle(3);
        nativePaused();
        super.onPause();
    }

    @Override protected void onStop() {
        nativeLifecycle(4);
        super.onStop();
    }

    @Override protected void onDestroy() {
        if (predictiveBack != null) {
            getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(predictiveBack);
            predictiveBack = null;
        }
        nativeLifecycle(5);
        super.onDestroy();
    }

    /** Before Android 13 the system has no back callback: a press the app handles is its
     *  own, any other one leaves the Activity as usual. */
    @Override public void onBackPressed() {
        if (backEnabled) nativeBack();
        else super.onBackPressed();
    }

    @Override public void onTrimMemory(int level) {
        nativeTrimMemory(level);
    }

    /** This Activity handles configuration changes itself, so GPUI is told what moved:
     *  dark mode, the density, the font scale and the locale. */
    @Override public void onConfigurationChanged(Configuration config) {
        super.onConfigurationChanged(config);
        boolean dark = (config.uiMode & Configuration.UI_MODE_NIGHT_MASK) == Configuration.UI_MODE_NIGHT_YES;
        float density = config.densityDpi / (float) DisplayMetrics.DENSITY_DEFAULT;
        String locale = config.getLocales().isEmpty() ? null : config.getLocales().get(0).toLanguageTag();
        nativeConfiguration(dark, density, config.fontScale, locale);
    }

    @Override public WindowInsets onApplyWindowInsets(View view, WindowInsets insets) {
        nativeInsetsChanged();
        return insets;
    }

    @Override public boolean onTouchEvent(MotionEvent event) {
        int count = event.getPointerCount();
        int[] ids = new int[count];
        float[] xs = new float[count];
        float[] ys = new float[count];
        for (int i = 0; i < count; i++) {
            ids[i] = event.getPointerId(i);
            xs[i] = event.getX(i);
            ys[i] = event.getY(i);
        }
        return nativeMotion(event.getActionMasked(), event.getActionIndex(), ids, xs, ys);
    }

    // ── what native calls on the Activity ─────────────────────────────────────

    public void gpuiShowKeyboard(int keyboardType, long session) {
        ime.show(keyboardType, session);
    }

    public void gpuiConfigureIme(int autocorrect, int autocapitalize, int suggestions, int action) {
        ime.configure(autocorrect, autocapitalize, suggestions, action);
    }

    public void gpuiHideKeyboard(long session) {
        ime.hide(session);
    }

    public void gpuiResetComposition(long session) {
        ime.resetComposition(session);
    }

    public void gpuiPublishImeState(String text, int start, int end, int composingStart, int composingEnd) {
        ime.publish(text, start, end, composingStart, composingEnd);
    }

    /** Registers for the system back action only while the app handles it, so Android
     *  previews leaving the app the rest of the time. */
    public void gpuiSetBackEnabled(boolean enabled) {
        runOnUiThread(() -> {
            backEnabled = enabled;
            applyBackEnabled();
        });
    }

    private void applyBackEnabled() {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return;
        OnBackInvokedDispatcher dispatcher = getOnBackInvokedDispatcher();
        if (backEnabled && predictiveBack == null) {
            predictiveBack = () -> nativeBack();
            dispatcher.registerOnBackInvokedCallback(OnBackInvokedDispatcher.PRIORITY_DEFAULT, predictiveBack);
        } else if (!backEnabled && predictiveBack != null) {
            dispatcher.unregisterOnBackInvokedCallback(predictiveBack);
            predictiveBack = null;
        }
    }

    // ── native methods ────────────────────────────────────────────────────────

    private static native void nativeStart(Activity activity);
    private static native void nativeSurfaceCreated(android.view.Surface surface, float density);
    private static native void nativeSurfaceDestroyed();
    private static native void nativeResumed();
    private static native void nativePaused();
    private static native void nativeLifecycle(int phase);
    private static native void nativeTrimMemory(int level);
    private static native void nativeConfiguration(boolean dark, float density, float fontScale, String locale);
    private static native void nativeBack();
    private static native void nativeInsetsChanged();
    private static native boolean nativeMotion(int action, int actionIndex, int[] ids, float[] xs, float[] ys);
}
