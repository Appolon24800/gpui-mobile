//! Text access to Android's system clipboard without a Java helper in the host app.

use jni::{
    errors::Error,
    jni_sig, jni_str,
    objects::{JObject, JString},
    Env, JValue,
};

/// Replaces the system clipboard with a plain-text clip.
pub(crate) fn set_text(text: &str) -> Result<(), String> {
    with_manager(|env, manager| {
        let label = env.new_string("")?;
        let text = env.new_string(text)?;
        let class = env.find_class(jni_str!("android/content/ClipData"))?;
        let clip = env
            .call_static_method(
                &class,
                jni_str!("newPlainText"),
                jni_sig!(
                    "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;"
                ),
                &[JValue::Object(&label), JValue::Object(&text)],
            )?
            .l()?;
        env.call_method(
            manager,
            jni_str!("setPrimaryClip"),
            jni_sig!("(Landroid/content/ClipData;)V"),
            &[JValue::Object(&clip)],
        )?;
        Ok(())
    })
}

/// Reads the first item's text. Android can withhold the clip if the app lacks focus.
pub(crate) fn get_text() -> Result<Option<String>, String> {
    with_manager(|env, manager| {
        let clip = env
            .call_method(
                manager,
                jni_str!("getPrimaryClip"),
                jni_sig!("()Landroid/content/ClipData;"),
                &[],
            )?
            .l()?;
        if clip.is_null()
            || env
                .call_method(&clip, jni_str!("getItemCount"), jni_sig!("()I"), &[])?
                .i()?
                == 0
        {
            return Ok(None);
        }
        let item = env
            .call_method(
                &clip,
                jni_str!("getItemAt"),
                jni_sig!("(I)Landroid/content/ClipData$Item;"),
                &[JValue::Int(0)],
            )?
            .l()?;
        let text = env
            .call_method(
                &item,
                jni_str!("getText"),
                jni_sig!("()Ljava/lang/CharSequence;"),
                &[],
            )?
            .l()?;
        if text.is_null() {
            return Ok(None);
        }
        let text = env
            .call_method(
                &text,
                jni_str!("toString"),
                jni_sig!("()Ljava/lang/String;"),
                &[],
            )?
            .l()?;
        let text = env.cast_local::<JString>(text)?;
        Ok(Some(text.try_to_string(env)?))
    })
}

/// Runs a clipboard operation in a local JNI frame and clears any Java exception it returns.
fn with_manager<T>(
    use_manager: impl FnOnce(&mut Env, &JObject) -> Result<T, Error>,
) -> Result<T, String> {
    super::jni::with_env(|env| {
        let activity = super::jni::activity(env)?;
        let result = env.with_local_frame(16, |env| {
            let name = env.new_string("clipboard")?;
            let manager = env
                .call_method(
                    &activity,
                    jni_str!("getSystemService"),
                    jni_sig!("(Ljava/lang/String;)Ljava/lang/Object;"),
                    &[JValue::Object(&name)],
                )?
                .l()?;
            if manager.is_null() {
                return Err(Error::NullPtr("Android ClipboardManager"));
            }
            use_manager(env, &manager)
        });
        if env.exception_check() {
            env.exception_clear();
        }
        result.map_err(|error| error.to_string())
    })
}
