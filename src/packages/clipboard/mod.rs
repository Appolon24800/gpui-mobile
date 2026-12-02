//! Clipboard access for reading and writing text.
//!
//! Provides a cross-platform clipboard API backed by:
//! - Android: ClipboardManager via JNI
//! - iOS: UIPasteboard via Objective-C
//!
//! Feature-gated behind `clipboard`.

#[cfg(target_os = "android")]
use crate::android::clipboard;
#[cfg(target_os = "ios")]
mod ios;

/// Copy text to the clipboard.
pub fn set_text(text: &str) -> Result<(), String> {
    #[cfg(target_os = "ios")]
    {
        ios::set_text(text)
    }
    #[cfg(target_os = "android")]
    {
        clipboard::set_text(text)
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        let _ = text;
        Err("clipboard is only available on iOS and Android".into())
    }
}

/// Read text from the clipboard. Returns None if clipboard is empty or not text.
pub fn get_text() -> Result<Option<String>, String> {
    #[cfg(target_os = "ios")]
    {
        ios::get_text()
    }
    #[cfg(target_os = "android")]
    {
        Ok(clipboard::get_text()?.filter(|text| !text.is_empty()))
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        Err("clipboard is only available on iOS and Android".into())
    }
}

/// Check if the clipboard has text content.
pub fn has_text() -> Result<bool, String> {
    #[cfg(target_os = "ios")]
    {
        ios::has_text()
    }
    #[cfg(target_os = "android")]
    {
        Ok(clipboard::get_text()?.is_some())
    }
    #[cfg(not(any(target_os = "ios", target_os = "android")))]
    {
        Err("clipboard is only available on iOS and Android".into())
    }
}
