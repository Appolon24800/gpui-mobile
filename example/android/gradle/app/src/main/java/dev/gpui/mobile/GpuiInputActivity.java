package dev.gpui.mobile;

import android.app.NativeActivity;
import android.content.pm.PackageManager;
import android.os.Build;
import android.os.Bundle;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.TextUtils;
import android.text.TextWatcher;
import android.view.KeyEvent;
import android.view.ViewGroup;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputConnectionWrapper;
import android.view.inputmethod.InputMethodManager;
import android.widget.EditText;
import android.window.OnBackInvokedCallback;
import android.window.OnBackInvokedDispatcher;

/** NativeActivity with a UI-thread InputConnection for multistage IMEs. */
public class GpuiInputActivity extends NativeActivity {
    private InputProxy input;

    /** The keyboard's class and variation, from the last show request. */
    private int keyboardClass = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE;
    /** The focused input's text assistance, from the last configure request. */
    private boolean autocorrect;
    private int autocapitalize = 2;
    private boolean suggestions;
    private int inputAction = EditorInfo.IME_ACTION_UNSPECIFIED;

    /** Whether the app handles the system back action right now. */
    private boolean backEnabled;
    private OnBackInvokedCallback predictiveBack;

    /** The focused document as native last published it. Offsets are UTF-16 units. */
    private static final class Document {
        final String text;
        final int start;
        final int end;
        final int composingStart;
        final int composingEnd;

        Document(String text, int start, int end, int composingStart, int composingEnd) {
            this.text = text;
            this.start = Math.max(0, Math.min(start, text.length()));
            this.end = Math.max(this.start, Math.min(end, text.length()));
            this.composingStart = composingStart;
            this.composingEnd = composingEnd;
        }

        /** `text` from `from`, moved back onto a code point boundary. */
        private int floor(int from) {
            while (from > 0 && from < text.length() && Character.isLowSurrogate(text.charAt(from))) from--;
            return from;
        }

        /** `text` up to `to`, moved forward onto a code point boundary. */
        private int ceil(int to) {
            while (to > 0 && to < text.length() && Character.isLowSurrogate(text.charAt(to))) to++;
            return to;
        }

        CharSequence before(int length) {
            return text.substring(floor(Math.max(0, start - length)), start);
        }

        CharSequence after(int length) {
            return text.substring(end, ceil(Math.min(text.length(), end + length)));
        }

        CharSequence selected() {
            return text.substring(start, end);
        }

    }

    /** The published document; read on the UI thread only, written on it too. */
    private Document document = new Document("", 0, 0, -1, -1);

    /** Native hands over the focused document after a change (see gpui-mobile's
     *  `text_input::publish`). The keyboard's `InputConnection` reads it. */
    public void gpuiPublishImeState(String text, int start, int end, int composingStart, int composingEnd) {
        runOnUiThread(() -> document = new Document(text, start, end, composingStart, composingEnd));
    }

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
        runOnUiThread(() -> {
            if (input == null) {
                input = new InputProxy();
                input.setAlpha(0f);
                input.setPadding(0, 0, 0, 0);
                addContentView(input, new ViewGroup.LayoutParams(1, 1));
            }
            input.reset(session);
            switch (keyboardType) {
                case 1: keyboardClass = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS; break;
                case 2: keyboardClass = InputType.TYPE_CLASS_PHONE; break;
                case 3: keyboardClass = InputType.TYPE_CLASS_NUMBER; break;
                case 4: keyboardClass = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_URI; break;
                case 5: keyboardClass = InputType.TYPE_CLASS_NUMBER | InputType.TYPE_NUMBER_FLAG_DECIMAL; break;
                default: keyboardClass = InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_MULTI_LINE; break;
            }
            applyInputType();
            input.requestFocus();
            InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            imm.restartInput(input);
            imm.showSoftInput(input, InputMethodManager.SHOW_IMPLICIT);
        });
    }

    /** The keyboard's text assistance for the focused input. `autocapitalize`: 0 none,
     *  1 words, 2 sentences, 3 characters. `action`: 0 unspecified, 1 enter, 2 done, 3 go,
     *  4 next, 5 previous, 6 search, 7 send. */
    public void gpuiConfigureIme(int autocorrect, int autocapitalize, int suggestions, int action) {
        runOnUiThread(() -> {
            this.autocorrect = autocorrect != 0;
            this.autocapitalize = autocapitalize;
            this.suggestions = suggestions != 0;
            this.inputAction = inputAction(action);
            if (input == null) return;
            applyInputType();
            ((InputMethodManager) getSystemService(INPUT_METHOD_SERVICE)).restartInput(input);
        });
    }

    private static int inputAction(int action) {
        switch (action) {
            case 2: return EditorInfo.IME_ACTION_DONE;
            case 3: return EditorInfo.IME_ACTION_GO;
            case 4: return EditorInfo.IME_ACTION_NEXT;
            case 5: return EditorInfo.IME_ACTION_PREVIOUS;
            case 6: return EditorInfo.IME_ACTION_SEARCH;
            case 7: return EditorInfo.IME_ACTION_SEND;
            default: return EditorInfo.IME_ACTION_UNSPECIFIED;
        }
    }

    private void applyInputType() {
        int type = keyboardClass;
        if ((type & InputType.TYPE_MASK_CLASS) == InputType.TYPE_CLASS_TEXT) {
            if (autocorrect) type |= InputType.TYPE_TEXT_FLAG_AUTO_CORRECT;
            if (!suggestions) type |= InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            switch (autocapitalize) {
                case 1: type |= InputType.TYPE_TEXT_FLAG_CAP_WORDS; break;
                case 2: type |= InputType.TYPE_TEXT_FLAG_CAP_SENTENCES; break;
                case 3: type |= InputType.TYPE_TEXT_FLAG_CAP_CHARACTERS; break;
                default: break;
            }
        }
        input.setInputType(type);
        input.setImeOptions(inputAction | EditorInfo.IME_FLAG_NO_EXTRACT_UI);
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
        runOnUiThread(() -> {
            if (input == null) return;
            input.reset(session);
            InputMethodManager imm = (InputMethodManager) getSystemService(INPUT_METHOD_SERVICE);
            imm.hideSoftInputFromWindow(input.getWindowToken(), 0);
            input.clearFocus();
        });
    }

    public void gpuiResetComposition(long session) {
        runOnUiThread(() -> {
            if (input == null) return;
            input.reset(session);
            ((InputMethodManager) getSystemService(INPUT_METHOD_SERVICE)).restartInput(input);
        });
    }

    private final class InputProxy extends EditText {
        private long session;
        private int depth;
        private boolean marked;

        InputProxy() {
            super(GpuiInputActivity.this);
            addTextChangedListener(new TextWatcher() {
                public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
                public void onTextChanged(CharSequence s, int start, int before, int count) {}
                public void afterTextChanged(Editable text) {
                    // Hardware keyboards edit the widget directly, outside its
                    // InputConnection. IME mutations are batched by depth below.
                    if (depth == 0) { depth++; endEdit(); }
                }
            });
        }

        @Override public boolean onKeyDown(int code, KeyEvent event) {
            if (code == KeyEvent.KEYCODE_DEL && getText().length() == 0 && !marked) {
                nativeIme(session, 3, "", 1, 0);
                return true;
            }
            return super.onKeyDown(code, event);
        }

        void reset(long nextSession) {
            depth++;
            getText().clear();
            marked = false;
            session = nextSession;
            depth = 0;
        }

        private void endEdit() {
            if (--depth != 0) return;
            Editable text = getText();
            boolean composing = BaseInputConnection.getComposingSpanStart(text) >= 0;
            if (composing || marked || text.length() > 0) {
                nativeIme(session, composing ? 0 : 1, text.toString(),
                        Math.max(0, Selection.getSelectionStart(text)),
                        Math.max(0, Selection.getSelectionEnd(text)));
                marked = composing;
                if (!composing) {
                    depth++;
                    text.clear();
                    depth--;
                }
            }
        }

        @Override public boolean onKeyPreIme(int code, KeyEvent event) {
            if (code == KeyEvent.KEYCODE_BACK && event.getAction() == KeyEvent.ACTION_UP) {
                nativeIme(session, 4, "", 0, 0);
            }
            return super.onKeyPreIme(code, event);
        }

        @Override public InputConnection onCreateInputConnection(EditorInfo info) {
            InputConnection connection = super.onCreateInputConnection(info);
            if (connection == null) return null;
            // The proxy's own text is empty; the keyboard starts from the document.
            info.initialSelStart = document.start;
            info.initialSelEnd = document.end;
            final long connectionSession = session;
            return new InputConnectionWrapper(connection, false) {
                @Override public CharSequence getTextBeforeCursor(int length, int flags) {
                    return document.before(length);
                }
                @Override public CharSequence getTextAfterCursor(int length, int flags) {
                    return document.after(length);
                }
                @Override public CharSequence getSelectedText(int flags) {
                    return document.selected();
                }
                @Override public int getCursorCapsMode(int reqModes) {
                    return TextUtils.getCapsMode(document.text, document.start, reqModes);
                }
                @Override public boolean beginBatchEdit() {
                    if (connectionSession != session) return false;
                    depth++;
                    return super.beginBatchEdit();
                }
                @Override public boolean endBatchEdit() {
                    if (connectionSession != session) return false;
                    boolean result = super.endBatchEdit();
                    if (depth > 0) endEdit();
                    return result;
                }
                @Override public boolean setComposingText(CharSequence text, int cursor) {
                    if (connectionSession != session) return false;
                    depth++;
                    try { return super.setComposingText(text, cursor); }
                    finally { endEdit(); }
                }
                @Override public boolean setComposingRegion(int start, int end) {
                    if (connectionSession != session) return false;
                    depth++;
                    try { return super.setComposingRegion(start, end); }
                    finally { endEdit(); }
                }
                @Override public boolean finishComposingText() {
                    if (connectionSession != session) return false;
                    depth++;
                    try { return super.finishComposingText(); }
                    finally { endEdit(); }
                }
                @Override public boolean commitText(CharSequence text, int cursor) {
                    if (connectionSession != session) return false;
                    depth++;
                    try { return super.commitText(text, cursor); }
                    finally { endEdit(); }
                }
                @Override public boolean setSelection(int start, int end) {
                    if (connectionSession != session) return false;
                    depth++;
                    try { return super.setSelection(start, end); }
                    finally { endEdit(); }
                }
                @Override public boolean deleteSurroundingText(int before, int after) {
                    if (connectionSession != session) return false;
                    if (getText().length() == 0 && !marked) {
                        nativeIme(session, 2, "", before, after);
                        return true;
                    }
                    depth++;
                    try { return super.deleteSurroundingText(before, after); }
                    finally { endEdit(); }
                }
                @Override public boolean deleteSurroundingTextInCodePoints(int before, int after) {
                    if (connectionSession != session) return false;
                    if (getText().length() == 0 && !marked) {
                        nativeIme(session, 3, "", before, after);
                        return true;
                    }
                    depth++;
                    try { return super.deleteSurroundingTextInCodePoints(before, after); }
                    finally { endEdit(); }
                }
                @Override public boolean sendKeyEvent(KeyEvent event) {
                    if (connectionSession != session) return false;
                    if (event.getKeyCode() == KeyEvent.KEYCODE_DEL) {
                        if (event.getAction() == KeyEvent.ACTION_DOWN) deleteSurroundingText(1, 0);
                        return true;
                    }
                    if (event.getKeyCode() == KeyEvent.KEYCODE_ENTER) {
                        if (event.getAction() == KeyEvent.ACTION_DOWN) commitText("\n", 1);
                        return true;
                    }
                    return super.sendKeyEvent(event);
                }
                @Override public boolean performEditorAction(int action) {
                    if (connectionSession != session) return false;
                    if (action == EditorInfo.IME_ACTION_DONE) {
                        finishComposingText();
                        nativeIme(session, 4, "", 0, 0);
                        return true;
                    }
                    return commitText("\n", 1);
                }
            };
        }
    }

    private static native void nativeIme(long session, int kind, String text, int start, int end);
}
