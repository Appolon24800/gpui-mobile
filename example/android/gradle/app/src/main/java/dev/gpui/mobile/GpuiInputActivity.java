package dev.gpui.mobile;

import android.app.NativeActivity;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

/** NativeActivity with a UI-thread InputConnection for multistage IMEs
 *  ({@link GpuiIme}) and a system back callback the app enables when it can go back. */
public class GpuiInputActivity extends NativeActivity {
    private final GpuiIme ime = new GpuiIme(this);

    /** Whether the app handles the system back action right now. */
    private boolean backEnabled;
    private OnBackInvokedCallback predictiveBack;

    @Override protected void onCreate(Bundle state) {
        // NativeActivity's dlopen alone does not register JNI native methods.
        try {
            String library = getPackageManager().getActivityInfo(getComponentName(),
                    PackageManager.GET_META_DATA).metaData.getString("android.app.lib_name");
            if (library != null) System.loadLibrary(library);
        } catch (PackageManager.NameNotFoundException error) {
            throw new IllegalStateException(error);
        }
        super.onCreate(state);
    }

    public void gpuiShowKeyboard(int keyboardType, long session) {
        ime.show(keyboardType, session);
    }

    /** The keyboard's text assistance for the focused input. `autocapitalize`: 0 none,
     *  1 words, 2 sentences, 3 characters. `action`: 0 unspecified, 1 enter, 2 done, 3 go,
     *  4 next, 5 previous, 6 search, 7 send. */
    public void gpuiConfigureIme(int autocorrect, int autocapitalize, int suggestions, int action) {
        ime.configure(autocorrect, autocapitalize, suggestions, action);
    }

    /** Whether the app handles the system back action. On Android 13 and later, and when the
     *  manifest sets `enableOnBackInvokedCallback`, the Activity registers for back only while
     *  the app handles it, so the system previews leaving the app the rest of the time. */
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

    @Override protected void onDestroy() {
        if (predictiveBack != null) {
            getOnBackInvokedDispatcher().unregisterOnBackInvokedCallback(predictiveBack);
            predictiveBack = null;
        }
        super.onDestroy();
    }

    private static native void nativeBack();

    public void gpuiHideKeyboard(long session) {
        ime.hide(session);
    }

    public void gpuiResetComposition(long session) {
        ime.resetComposition(session);
    }

    /** Native hands over the focused document after a change. */
    public void gpuiPublishImeState(String text, int start, int end, int composingStart, int composingEnd) {
        ime.publish(text, start, end, composingStart, composingEnd);
    }

    static native void nativeIme(long session, int kind, String text, int start, int end);
}
