//! Copying secrets to the clipboard, and taking them back.
//!
//! The clipboard is the weakest link in any password manager: other programs can read it, and some
//! operating systems keep a history of it. So a copied secret is
//!
//! * marked "do not store in history / do not sync" where the platform supports that, and
//! * cleared after a delay, **but only if the clipboard still holds what we put there**, so something
//!   the user copied afterwards is never destroyed.
//!
//! The real clipboard sits behind the [`Clipboard`] trait so the timing logic can be tested exactly.

use std::time::{Duration, Instant};

use vault_core::Secret;
use zeroize::Zeroizing;

/// What the clipboard holds right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// Text.
    Text(String),
    /// Nothing, or something that is not text (a picture, files). Never something PassVault put there.
    NotText,
    /// The clipboard would not say.
    Unreadable,
}

/// What the logic needs from a clipboard.
pub trait Clipboard {
    /// Puts `text` on the clipboard. `hidden` asks the system to keep it out of clipboard history.
    ///
    /// # Errors
    /// A short description if the clipboard is unavailable.
    fn put(&mut self, text: &str, hidden: bool) -> Result<(), String>;

    /// What the clipboard holds.
    fn content(&mut self) -> Content;

    /// Empties the clipboard.
    ///
    /// # Errors
    /// A short description if the clipboard is unavailable.
    fn wipe(&mut self) -> Result<(), String>;
}

impl Clipboard for Box<dyn Clipboard> {
    fn put(&mut self, text: &str, hidden: bool) -> Result<(), String> {
        (**self).put(text, hidden)
    }
    fn content(&mut self) -> Content {
        (**self).content()
    }
    fn wipe(&mut self) -> Result<(), String> {
        (**self).wipe()
    }
}

/// The operating system's clipboard.
///
/// On Linux the program that set the clipboard must stay alive to serve it, so the connection is created
/// once and kept.
#[derive(Default)]
pub struct SystemClipboard {
    inner: Option<arboard::Clipboard>,
}

impl std::fmt::Debug for SystemClipboard {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SystemClipboard")
            .field("connected", &self.inner.is_some())
            .finish()
    }
}

impl SystemClipboard {
    /// A clipboard that connects on first use.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn get(&mut self) -> Result<&mut arboard::Clipboard, String> {
        if self.inner.is_none() {
            self.inner = Some(arboard::Clipboard::new().map_err(|e| e.to_string())?);
        }
        self.inner
            .as_mut()
            .ok_or_else(|| "the clipboard is not available".to_owned())
    }
}

impl Clipboard for SystemClipboard {
    fn put(&mut self, text: &str, hidden: bool) -> Result<(), String> {
        #[cfg(target_os = "macos")]
        use arboard::SetExtApple as _;
        #[cfg(target_os = "linux")]
        use arboard::SetExtLinux as _;
        #[cfg(windows)]
        use arboard::SetExtWindows as _;

        let clipboard = self.get()?;
        let set = clipboard.set();
        let result = if hidden {
            #[cfg(target_os = "linux")]
            let set = set.exclude_from_history();
            #[cfg(target_os = "macos")]
            let set = set.exclude_from_history();
            #[cfg(windows)]
            let set = set
                .exclude_from_monitoring()
                .exclude_from_cloud()
                .exclude_from_history();
            set.text(text.to_owned())
        } else {
            set.text(text.to_owned())
        };
        result.map_err(|e| e.to_string())
    }

    fn content(&mut self) -> Content {
        match self.get().map(arboard::Clipboard::get_text) {
            Ok(Ok(text)) => Content::Text(text),
            Ok(Err(arboard::Error::ContentNotAvailable)) => Content::NotText,
            Ok(Err(_)) | Err(_) => Content::Unreadable,
        }
    }

    fn wipe(&mut self) -> Result<(), String> {
        self.get()?.clear().map_err(|e| e.to_string())
    }
}

/// What happened when the clear timer fired.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cleared {
    /// There was nothing to do.
    Nothing,
    /// The clipboard still held our secret and was emptied.
    Wiped,
    /// The clipboard holds something else now; it was left alone.
    LeftAlone,
}

/// Remembers what was copied and when to take it back.
#[derive(Debug)]
pub struct Keeper<C: Clipboard> {
    clipboard: C,
    held: Option<Secret>,
    deadline: Option<Instant>,
}

impl<C: Clipboard> Keeper<C> {
    /// Wraps a clipboard.
    pub fn new(clipboard: C) -> Self {
        Self {
            clipboard,
            held: None,
            deadline: None,
        }
    }

    /// The wrapped clipboard (for tests).
    pub fn clipboard(&mut self) -> &mut C {
        &mut self.clipboard
    }

    /// Copies a secret. It is hidden from clipboard history and, if `clear_after` is given, will be
    /// cleared by [`Keeper::tick`] after that long.
    ///
    /// # Errors
    /// A short description if the clipboard is unavailable.
    pub fn copy_secret(
        &mut self,
        text: &str,
        now: Instant,
        clear_after: Option<Duration>,
    ) -> Result<(), String> {
        self.clipboard.put(text, true)?;
        self.held = Some(Secret::new(text));
        self.deadline = clear_after.map(|d| now + d);
        Ok(())
    }

    /// Copies something that is not secret (a user name, an address). Not hidden, never auto-cleared.
    ///
    /// # Errors
    /// A short description if the clipboard is unavailable.
    pub fn copy_plain(&mut self, text: &str) -> Result<(), String> {
        self.clipboard.put(text, false)
    }

    /// When the next clear is due, if any.
    #[must_use]
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }

    /// Whether we are holding a secret that has not been taken back.
    #[must_use]
    pub fn is_holding(&self) -> bool {
        self.held.is_some()
    }

    /// Clears the clipboard if the delay has passed.
    pub fn tick(&mut self, now: Instant) -> Cleared {
        match self.deadline {
            Some(deadline) if now >= deadline => self.take_back(),
            _ => Cleared::Nothing,
        }
    }

    /// Takes the secret back now (when locking or quitting), if the clipboard still has it.
    pub fn take_back(&mut self) -> Cleared {
        let Some(held) = self.held.take() else {
            return Cleared::Nothing;
        };
        self.deadline = None;
        let still_ours = match self.clipboard.content() {
            Content::Text(now) => Zeroizing::new(now).as_str() == held.expose(),
            // The user copied a picture or a file since: it is theirs.
            Content::NotText => false,
            // If the clipboard cannot be read we cannot tell whether it is ours, so we clear it: losing
            // something the user copied is better than leaving a password behind.
            Content::Unreadable => true,
        };
        if still_ours {
            let _ = self.clipboard.wipe();
            Cleared::Wiped
        } else {
            Cleared::LeftAlone
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use super::{Clipboard, Content};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A clipboard held in memory, with a handle so tests can play the part of another program.
    #[derive(Debug, Default, Clone)]
    pub(crate) struct Fake {
        pub(crate) content: Rc<RefCell<Option<String>>>,
        pub(crate) hidden: Rc<RefCell<Vec<bool>>>,
        pub(crate) readable: Rc<RefCell<bool>>,
        pub(crate) broken: Rc<RefCell<bool>>,
    }

    impl Fake {
        pub(crate) fn new() -> Self {
            let f = Self::default();
            *f.readable.borrow_mut() = true;
            f
        }
        pub(crate) fn now(&self) -> Option<String> {
            self.content.borrow().clone()
        }
        pub(crate) fn other_program_copies(&self, text: &str) {
            *self.content.borrow_mut() = Some(text.to_owned());
        }
        pub(crate) fn other_program_copies_a_picture(&self) {
            *self.content.borrow_mut() = None;
        }
    }

    impl Clipboard for Fake {
        fn put(&mut self, text: &str, hidden: bool) -> Result<(), String> {
            if *self.broken.borrow() {
                return Err("no clipboard".into());
            }
            *self.content.borrow_mut() = Some(text.to_owned());
            self.hidden.borrow_mut().push(hidden);
            Ok(())
        }
        fn content(&mut self) -> Content {
            if *self.readable.borrow() {
                (self.content.borrow().clone()).map_or(Content::NotText, Content::Text)
            } else {
                Content::Unreadable
            }
        }
        fn wipe(&mut self) -> Result<(), String> {
            *self.content.borrow_mut() = None;
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::Fake;
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    #[test]
    fn secret_is_hidden_and_cleared_after_the_delay() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        let t0 = Instant::now();
        keeper.copy_secret("hunter2", t0, Some(12 * SEC)).unwrap();
        assert_eq!(fake.now().as_deref(), Some("hunter2"));
        assert_eq!(*fake.hidden.borrow(), vec![true]);
        assert_eq!(keeper.tick(t0 + 11 * SEC), Cleared::Nothing);
        assert_eq!(fake.now().as_deref(), Some("hunter2"));
        assert_eq!(keeper.tick(t0 + 12 * SEC), Cleared::Wiped);
        assert_eq!(fake.now(), None);
        assert!(!keeper.is_holding());
        assert_eq!(keeper.tick(t0 + 99 * SEC), Cleared::Nothing);
    }

    #[test]
    fn something_copied_later_is_left_alone() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        let t0 = Instant::now();
        keeper.copy_secret("hunter2", t0, Some(10 * SEC)).unwrap();
        fake.other_program_copies("my shopping list");
        assert_eq!(keeper.tick(t0 + 10 * SEC), Cleared::LeftAlone);
        assert_eq!(fake.now().as_deref(), Some("my shopping list"));
    }

    #[test]
    fn a_picture_copied_later_is_left_alone() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        let t0 = Instant::now();
        keeper.copy_secret("hunter2", t0, Some(10 * SEC)).unwrap();
        fake.other_program_copies_a_picture();
        assert_eq!(keeper.tick(t0 + 10 * SEC), Cleared::LeftAlone);
    }

    #[test]
    fn never_means_no_deadline_but_lock_still_takes_it_back() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        let t0 = Instant::now();
        keeper.copy_secret("hunter2", t0, None).unwrap();
        assert_eq!(keeper.deadline(), None);
        assert_eq!(keeper.tick(t0 + 9999 * SEC), Cleared::Nothing);
        assert_eq!(keeper.take_back(), Cleared::Wiped);
        assert_eq!(fake.now(), None);
    }

    #[test]
    fn unreadable_clipboard_is_cleared_to_be_safe() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        keeper
            .copy_secret("hunter2", Instant::now(), Some(SEC))
            .unwrap();
        *fake.readable.borrow_mut() = false;
        assert_eq!(keeper.take_back(), Cleared::Wiped);
        assert_eq!(fake.now(), None);
    }

    #[test]
    fn plain_copies_are_not_hidden_and_not_tracked() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        keeper.copy_plain("alex@example.com").unwrap();
        assert_eq!(*fake.hidden.borrow(), vec![false]);
        assert!(!keeper.is_holding());
        assert_eq!(keeper.take_back(), Cleared::Nothing);
        assert_eq!(fake.now().as_deref(), Some("alex@example.com"));
    }

    #[test]
    fn a_failed_copy_holds_nothing() {
        let fake = Fake::new();
        *fake.broken.borrow_mut() = true;
        let mut keeper = Keeper::new(fake);
        assert!(keeper.copy_secret("x", Instant::now(), Some(SEC)).is_err());
        assert!(!keeper.is_holding());
        assert_eq!(keeper.deadline(), None);
    }

    #[test]
    fn copying_a_new_secret_replaces_the_old_and_restarts_the_timer() {
        let fake = Fake::new();
        let mut keeper = Keeper::new(fake.clone());
        let t0 = Instant::now();
        keeper.copy_secret("first", t0, Some(10 * SEC)).unwrap();
        keeper
            .copy_secret("second", t0 + 8 * SEC, Some(10 * SEC))
            .unwrap();
        assert_eq!(keeper.tick(t0 + 10 * SEC), Cleared::Nothing);
        assert_eq!(keeper.tick(t0 + 18 * SEC), Cleared::Wiped);
    }
}
