//! A secret key copied to the clipboard does not stay there: after 60 seconds, when the wallet locks and when it
//! closes, the clipboard is emptied if it still holds that key. What the user copied in the meantime is left alone.
//! Only a hash of the key is kept for the comparison, never the key.

use zeroize::Zeroizing;

/// Seconds a copied key may stay in the clipboard.
pub const KEEP_SECS: f64 = 60.0;

pub struct SecretClip {
    hash: [u8; 32],
    pub until: f64,
}

impl SecretClip {
    /// Puts `secret` into the clipboard and remembers its hash.
    pub fn copy(ctx: &eframe::egui::Context, secret: &str, now: f64) -> SecretClip {
        ctx.copy_text(secret.to_owned());
        SecretClip { hash: *blake3::hash(secret.as_bytes()).as_bytes(), until: now + KEEP_SECS }
    }

    /// Empties the clipboard when it still holds the copied key.
    pub fn clear(&self) {
        let Ok(mut board) = arboard::Clipboard::new() else { return };
        let Ok(text) = board.get_text() else { return };
        let text = Zeroizing::new(text);
        if *blake3::hash(text.as_bytes()).as_bytes() == self.hash {
            let _ = board.set_text(String::new());
            let _ = board.clear();
        }
    }
}
