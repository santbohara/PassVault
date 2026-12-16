//! The window itself: its size follows the screen, and its title bar follows the theme.
//!
//! The unlock and welcome screens are one narrow column, so they get a small window. Everything else (the
//! create form, the vault) uses the full size. When the user unlocks, the window grows back to the size it
//! had before, maximised or not; when the vault locks, it shrinks again. The decision ([`Memory::step`])
//! is plain arithmetic with its own tests; [`Fitter`] carries it out on the real window.
//!
//! What the window system does with these requests (a maximised window being restored, a size being
//! honoured) can only be seen on a real window, not in the in-memory windows the tests use.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::{WinitWindowAccessor as _, winit};
use slint::{ComponentHandle as _, LogicalSize, Timer};
use vault_ui::{AppWindow, Screen, Shell, Theme};

/// A window size in logical pixels (the scale of the screen is already taken out).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    /// A window that has not been shown yet reports no size; that is nothing worth remembering.
    fn is_usable(self) -> bool {
        self.width >= 1.0 && self.height >= 1.0
    }
}

/// The two sizes the interface asks for (`Shell.small-*` and `Shell.full-*`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Presets {
    pub small: Size,
    pub full: Size,
}

/// What to do with the window when the screen changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    /// The new screen wants the size the window already has.
    Keep,
    /// Take the window out of maximised state if it is, then make it this size.
    Shrink(Size),
    /// Make the window this size, then maximise it if it was maximised before.
    Grow { size: Size, maximize: bool },
}

/// Whether a screen is shown in the small window.
#[must_use]
pub fn wants_small(screen: Screen) -> bool {
    matches!(screen, Screen::Welcome | Screen::Unlock)
}

/// What the program remembers about the window while the small screens are showing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    /// Whether the window is in the small state (the one the first screen asks for).
    small: bool,
    /// The size of the window when the user left the full state. `None` until then, and when the window
    /// was maximised (its size then is the screen's, not one to go back to).
    full: Option<Size>,
    /// Whether the window was maximised when the user left the full state.
    maximized: bool,
}

impl Memory {
    /// The program starts on the unlock or welcome screen, in a window that is already small.
    #[must_use]
    pub fn starting_small() -> Self {
        Self {
            small: true,
            full: None,
            maximized: false,
        }
    }

    /// Decides what a change to a screen needs, given the window as it is now.
    pub fn step(&mut self, small: bool, now: Size, maximized: bool, presets: Presets) -> Step {
        if small == self.small {
            return Step::Keep;
        }
        self.small = small;
        if small {
            // Leaving the full state: remember how it looked.
            if !maximized && now.is_usable() {
                self.full = Some(now);
            }
            self.maximized = maximized;
            Step::Shrink(presets.small)
        } else {
            Step::Grow {
                size: self.full.unwrap_or(presets.full),
                maximize: self.maximized,
            }
        }
    }
}

/// Resizes the real window when the screen changes.
#[derive(Debug)]
pub struct Fitter {
    memory: Memory,
    /// Counts requests, so a resize that was overtaken by a newer screen change does nothing.
    latest: Rc<Cell<u32>>,
}

impl Default for Fitter {
    fn default() -> Self {
        Self {
            memory: Memory::starting_small(),
            latest: Rc::new(Cell::new(0)),
        }
    }
}

/// How long to wait between two looks at a window that is still being un-maximised, and how many looks.
const SETTLE_EVERY: Duration = Duration::from_millis(25);
const SETTLE_TRIES: u32 = 20;

impl Fitter {
    /// Call after the screen has changed.
    pub fn screen_changed(&mut self, ui: &AppWindow, screen: Screen) {
        let window = ui.window();
        if window.is_fullscreen() {
            return;
        }
        let shell = ui.global::<Shell>();
        let presets = Presets {
            small: Size {
                width: shell.get_small_width(),
                height: shell.get_small_height(),
            },
            full: Size {
                width: shell.get_full_width(),
                height: shell.get_full_height(),
            },
        };
        let now = window.size().to_logical(window.scale_factor());
        let now = Size {
            width: now.width,
            height: now.height,
        };
        let step = self
            .memory
            .step(wants_small(screen), now, window.is_maximized(), presets);
        let (size, maximize) = match step {
            Step::Keep => return,
            Step::Shrink(size) => {
                window.set_maximized(false);
                (size, false)
            }
            Step::Grow { size, maximize } => (size, maximize),
        };
        let ticket = self.latest.get().wrapping_add(1);
        self.latest.set(ticket);
        settle(
            ui.as_weak(),
            Rc::clone(&self.latest),
            ticket,
            size,
            maximize,
            0,
        );
    }
}

/// Sets the size once the window is ready for it.
///
/// Slint passes the new minimum size of the window to the window system a moment after the screen
/// changes, and some systems refuse a size below the old minimum or while the window is still maximised.
/// So the resize waits one turn of the event loop (after Slint's own update), and then, if the window
/// system still reports the window as maximised, a few more short turns.
fn settle(
    ui: slint::Weak<AppWindow>,
    latest: Rc<Cell<u32>>,
    ticket: u32,
    size: Size,
    maximize: bool,
    tries: u32,
) {
    let wait = if tries == 0 {
        Duration::ZERO
    } else {
        SETTLE_EVERY
    };
    Timer::single_shot(wait, move || {
        if latest.get() != ticket {
            return;
        }
        let Some(strong) = ui.upgrade() else { return };
        let window = strong.window();
        let still_maximized = window
            .with_winit_window(winit::window::Window::is_maximized)
            .unwrap_or(false);
        if still_maximized && !maximize && tries < SETTLE_TRIES {
            settle(ui, latest, ticket, size, maximize, tries + 1);
            return;
        }
        window.set_size(LogicalSize::new(size.width, size.height));
        if maximize {
            window.set_maximized(true);
        }
    });
}

/// Makes the window's title bar match the theme the user chose: light, dark, or (for "system") whatever
/// the desktop uses. Without this the title bar keeps the shade it was created with.
///
/// The title bar belongs to the window system, so this only does something once the window has been
/// shown; call it after every `show()` as well as when the theme changes.
pub fn sync_title_bar(ui: &AppWindow) {
    let theme = match ui.global::<Theme>().get_mode() {
        1 => Some(winit::window::Theme::Light),
        2 => Some(winit::window::Theme::Dark),
        _ => None,
    };
    let _ = ui.window().with_winit_window(|w| w.set_theme(theme));
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: Size = Size {
        width: 460.0,
        height: 660.0,
    };
    const FULL: Size = Size {
        width: 1040.0,
        height: 680.0,
    };
    const PRESETS: Presets = Presets {
        small: SMALL,
        full: FULL,
    };
    const BIG: Size = Size {
        width: 1400.0,
        height: 900.0,
    };

    #[test]
    fn only_the_gate_is_small() {
        assert!(wants_small(Screen::Welcome));
        assert!(wants_small(Screen::Unlock));
        assert!(!wants_small(Screen::Create));
        assert!(!wants_small(Screen::Vault));
    }

    #[test]
    fn the_first_screen_changes_nothing() {
        let mut m = Memory::starting_small();
        assert_eq!(m.step(true, SMALL, false, PRESETS), Step::Keep);
        assert_eq!(m.step(true, SMALL, false, PRESETS), Step::Keep);
    }

    #[test]
    fn the_first_unlock_opens_the_default_full_size() {
        let mut m = Memory::starting_small();
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: FULL,
                maximize: false
            }
        );
        // Moving between full screens (create, then the vault) leaves the window alone.
        assert_eq!(m.step(false, FULL, false, PRESETS), Step::Keep);
    }

    #[test]
    fn locking_shrinks_and_unlocking_restores_the_size_the_user_had() {
        let mut m = Memory::starting_small();
        m.step(false, SMALL, false, PRESETS);
        assert_eq!(m.step(true, BIG, false, PRESETS), Step::Shrink(SMALL));
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: BIG,
                maximize: false
            }
        );
    }

    #[test]
    fn a_maximised_window_is_maximised_again_afterwards() {
        let mut m = Memory::starting_small();
        m.step(false, SMALL, false, PRESETS);
        let screen = Size {
            width: 1920.0,
            height: 1080.0,
        };
        assert_eq!(m.step(true, screen, true, PRESETS), Step::Shrink(SMALL));
        // Its maximised size is not one to go back to, so the window comes back at the default size
        // underneath, maximised.
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: FULL,
                maximize: true
            }
        );
    }

    #[test]
    fn the_size_before_maximising_is_kept() {
        let mut m = Memory::starting_small();
        m.step(false, SMALL, false, PRESETS);
        m.step(true, BIG, false, PRESETS);
        m.step(false, SMALL, false, PRESETS);
        // The user maximises the window, then locks.
        let screen = Size {
            width: 1920.0,
            height: 1080.0,
        };
        m.step(true, screen, true, PRESETS);
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: BIG,
                maximize: true
            }
        );
    }

    #[test]
    fn maximised_is_forgotten_once_the_user_restores_the_window() {
        let mut m = Memory::starting_small();
        m.step(false, SMALL, false, PRESETS);
        m.step(true, BIG, true, PRESETS);
        m.step(false, SMALL, false, PRESETS);
        // Back in the full state the user un-maximises it, then locks again.
        m.step(true, BIG, false, PRESETS);
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: BIG,
                maximize: false
            }
        );
    }

    #[test]
    fn a_window_with_no_size_yet_is_not_remembered() {
        let mut m = Memory::starting_small();
        m.step(false, SMALL, false, PRESETS);
        let nothing = Size {
            width: 0.0,
            height: 0.0,
        };
        m.step(true, nothing, false, PRESETS);
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: FULL,
                maximize: false
            }
        );
    }

    #[test]
    fn the_create_form_and_back_to_the_welcome_screen() {
        // Welcome -> create (full) -> cancel -> welcome (small) -> create again.
        let mut m = Memory::starting_small();
        assert!(matches!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow { .. }
        ));
        let resized = Size {
            width: 900.0,
            height: 800.0,
        };
        assert_eq!(m.step(true, resized, false, PRESETS), Step::Shrink(SMALL));
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: resized,
                maximize: false
            }
        );
    }
}
