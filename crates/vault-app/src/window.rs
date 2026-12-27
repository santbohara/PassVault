//! The window itself: its size follows the screen, and its title bar follows the theme.
//!
//! The unlock and welcome screens are one narrow column, so they get a small window. Everything else (the
//! create form, the vault) uses the full size. When the user unlocks, the window grows back to the size it
//! had before, maximised or not; when the vault locks, it shrinks again. The decision ([`Memory::step`])
//! is plain arithmetic with its own tests; [`Fitter`] carries it out on the real window.
//!
//! The window is also kept in the middle of the screen: when the program starts, when it is brought back from
//! the tray or by a second copy, and whenever the size changes between the small and the full state.
//! [`centred`] is the arithmetic; [`centre`] carries it out, and [`PlaceAtStart`] does it for a window that
//! does not exist yet. (Wayland lets a program choose its size but not its place; the desktop decides, so
//! there this does nothing.)
//!
//! A minimised window is never resized: Windows throws the new size away. A vault that locks while the
//! window is minimised leaves it at its size, so it comes back exactly where it was.
//!
//! The size the user gave the window is followed all the time ([`Fitter::note`]), not only when the vault
//! locks: a maximised window cannot say how big it was before. It is also kept between runs.
//!
//! What the window system does with these requests (a maximised window being restored, a size being
//! honoured) can only be seen on a real window, not in the in-memory windows the tests use.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use slint::winit_030::{CustomApplicationHandler, EventResult, WinitWindowAccessor as _, winit};
use slint::{ComponentHandle as _, LogicalSize, Timer};
use vault_ui::{AppTray, AppWindow, Screen, Shell, Theme, TrayState};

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

    /// Whether two sizes are the same to the eye (rounding between physical and logical pixels aside).
    fn is_near(self, other: Self) -> bool {
        (self.width - other.width).abs() < 2.0 && (self.height - other.height).abs() < 2.0
    }

    /// No larger than `limit` in either direction: a size remembered from a big monitor must not hang off
    /// a small one.
    #[must_use]
    pub fn within(self, limit: Self) -> Self {
        Self {
            width: self.width.min(limit.width),
            height: self.height.min(limit.height),
        }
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
    /// The size the user last gave the window in the full state. `None` until there is one. A maximised
    /// window does not count: its size is the screen's, not one to go back to.
    full: Option<Size>,
    /// Whether the window was maximised when it was last seen in the full state.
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

    /// Like [`Memory::starting_small`], with what was remembered from the last run.
    #[must_use]
    pub fn restored(full: Option<Size>, maximized: bool) -> Self {
        Self {
            small: true,
            full: full.filter(|size| size.is_usable()),
            maximized,
        }
    }

    /// The window has this size now. Only the full state is worth remembering.
    pub fn note(&mut self, now: Size, maximized: bool) {
        if self.small || !now.is_usable() {
            return;
        }
        self.maximized = maximized;
        if !maximized {
            self.full = Some(now);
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
    /// Sizes reported before this moment belong to a resize of our own that is still under way.
    quiet_until: Option<Instant>,
    /// The size to give the window when the user un-maximises it, if it was this program that maximised it
    /// (after unlocking). Some window systems then only remember the small window it grew from.
    unmaximised: Option<Size>,
    /// The window is being minimised. Wayland never says that a window is, so it has to be told.
    leaving: bool,
}

impl Default for Fitter {
    fn default() -> Self {
        Self::new(Memory::starting_small())
    }
}

/// How long to wait between two looks at a window that is still being un-maximised, and how many looks.
const SETTLE_EVERY: Duration = Duration::from_millis(25);
const SETTLE_TRIES: u32 = 20;
/// How long after a screen change the reported sizes are still those of our own resizing.
const QUIET: Duration = Duration::from_millis(700);
/// How long a window system that places windows itself (Wayland) gets to take in one change before the next.
/// Two at once look like one to it, and it then forgets where the window was.
const BREATH: Duration = Duration::from_millis(60);

impl Fitter {
    /// Starts from what is remembered of the last run.
    #[must_use]
    pub fn new(memory: Memory) -> Self {
        Self {
            memory,
            latest: Rc::new(Cell::new(0)),
            quiet_until: None,
            unmaximised: None,
            leaving: false,
        }
    }

    /// Screen changes while the window is on its way out do not resize it: it comes back as it was left,
    /// and in the same place.
    pub fn set_leaving(&mut self, leaving: bool) {
        self.leaving = leaving;
    }

    /// The size to open the vault at next time, and whether maximised.
    #[must_use]
    pub fn remembered(&self) -> (Option<Size>, bool) {
        (self.memory.full, self.memory.maximized)
    }

    /// The window system reported a new inner size, in physical pixels: remember it, if it is one the user
    /// chose. (The interface hears of it only after this, so asking `ui` would give the size before.)
    pub fn note(&mut self, ui: &AppWindow, width: u32, height: u32) {
        if self.quiet_until.is_some_and(|until| Instant::now() < until) || is_minimized(ui) {
            return;
        }
        let window = ui.window();
        let maximized = window
            .with_winit_window(winit::window::Window::is_maximized)
            .unwrap_or(false);
        let size = slint::PhysicalSize::new(width, height).to_logical(window.scale_factor());
        let now = Size {
            width: size.width,
            height: size.height,
        };
        if !maximized
            && !self.memory.small
            && let Some(wanted) = self.unmaximised.take()
            && !now.is_near(wanted)
        {
            // Un-maximised by the user, and the window system went back to some size of its own.
            self.quiet_until = Some(Instant::now() + QUIET);
            window.set_size(LogicalSize::new(wanted.width, wanted.height));
            centre_with(ui, Some(wanted));
            self.memory.note(wanted, false);
            return;
        }
        self.memory.note(now, maximized);
    }

    /// Call after the screen has changed.
    pub fn screen_changed(&mut self, ui: &AppWindow, screen: Screen) {
        let window = ui.window();
        // Nothing is remembered or resized while minimised, so the window comes back as it was left.
        if self.leaving || window.is_fullscreen() || is_minimized(ui) {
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
        let step = self.memory.step(
            wants_small(screen),
            size_of(window),
            window.is_maximized(),
            presets,
        );
        let was_maximized = window.is_maximized();
        self.unmaximised = None;
        let (size, maximize) = match step {
            Step::Keep => return,
            Step::Shrink(size) => {
                window.set_maximized(false);
                (size, false)
            }
            Step::Grow { size, maximize } => {
                let size = screen_size(ui).map_or(size, |screen| size.within(screen));
                self.unmaximised = maximize.then_some(size);
                (size, maximize)
            }
        };
        self.quiet_until = Some(Instant::now() + QUIET);
        let ticket = self.latest.get().wrapping_add(1);
        self.latest.set(ticket);
        settle(
            ui.as_weak(),
            Rc::clone(&self.latest),
            ticket,
            size,
            maximize,
            was_maximized && places_itself(ui),
            0,
        );
    }
}

/// The window's size without its frame, in logical pixels.
fn size_of(window: &slint::Window) -> Size {
    let size = window.size().to_logical(window.scale_factor());
    Size {
        width: size.width,
        height: size.height,
    }
}

/// The size of the monitor the window is on, in logical pixels, if the window system says.
fn screen_size(ui: &AppWindow) -> Option<Size> {
    ui.window()
        .with_winit_window(|w| {
            let monitor = w.current_monitor().or_else(|| w.primary_monitor())?;
            let size = monitor.size().to_logical::<f32>(monitor.scale_factor());
            Some(Size {
                width: size.width,
                height: size.height,
            })
        })
        .flatten()
        .filter(|size| size.is_usable())
}

/// Whether the window system decides where windows go (Wayland); a program cannot ask or say where it is.
fn places_itself(ui: &AppWindow) -> bool {
    ui.window()
        .with_winit_window(|w| w.outer_position().is_err())
        .unwrap_or(false)
}

/// Sets the size once the window is ready for it.
///
/// Slint passes the new minimum size of the window to the window system a moment after the screen
/// changes, and some systems refuse a size below the old minimum or while the window is still maximised.
/// So the resize waits one turn of the event loop (after Slint's own update), and then, if the window
/// system still reports the window as maximised, a few more short turns.
///
/// `pause` asks for one [`BREATH`] once the window is no longer maximised, before it is resized: a window
/// system that places windows itself shrinks a window around its middle, but only if it saw it at its
/// normal size first.
#[allow(clippy::too_many_arguments)] // it calls itself again with everything it was given
fn settle(
    ui: slint::Weak<AppWindow>,
    latest: Rc<Cell<u32>>,
    ticket: u32,
    size: Size,
    maximize: bool,
    pause: bool,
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
        if is_minimized(&strong) {
            return;
        }
        let window = strong.window();
        let still_maximized = window
            .with_winit_window(winit::window::Window::is_maximized)
            .unwrap_or(false);
        if still_maximized && !maximize && tries < SETTLE_TRIES {
            settle(ui, latest, ticket, size, maximize, pause, tries + 1);
            return;
        }
        if pause {
            Timer::single_shot(BREATH, move || {
                settle(ui, latest, ticket, size, maximize, false, 0);
            });
            return;
        }
        window.set_size(LogicalSize::new(size.width, size.height));
        // A window that grew or shrank from its top-left corner would sit off-centre. Before maximising, so
        // that "restore" later brings it back to the middle too.
        centre_with(&strong, Some(size));
        if maximize && places_itself(&strong) {
            // Let it see the normal size first, so that is what "restore" goes back to.
            Timer::single_shot(BREATH, move || {
                if latest.get() == ticket
                    && let Some(ui) = ui.upgrade()
                {
                    ui.window().set_maximized(true);
                }
            });
        } else if maximize {
            window.set_maximized(true);
        }
    });
}

/// Where the top-left corner of a window goes to sit in the middle of a monitor. All values are physical
/// pixels. A window larger than the monitor is put at the monitor's corner rather than half off it.
#[must_use]
pub fn centred(monitor_origin: (i32, i32), monitor: (u32, u32), window: (u32, u32)) -> (i32, i32) {
    let offset =
        |monitor: u32, window: u32| i32::try_from(monitor.saturating_sub(window) / 2).unwrap_or(0);
    (
        monitor_origin.0.saturating_add(offset(monitor.0, window.0)),
        monitor_origin.1.saturating_add(offset(monitor.1, window.1)),
    )
}

/// Puts the window in the middle of the monitor it is on (or the main one, if that is not known).
///
/// A maximised or full-screen window already fills the screen and is left alone.
pub fn centre(ui: &AppWindow) {
    centre_with(ui, None);
}

/// Like [`centre`], for a window that is about to have this inner size. Some window systems only report a new
/// size a moment after it was asked for, so the size to centre is worked out from the request, not read back.
fn centre_with(ui: &AppWindow, inner: Option<Size>) {
    let window = ui.window();
    let scale = window.scale_factor();
    let wanted = inner.map(|size| LogicalSize::new(size.width, size.height).to_physical(scale));
    let _ = window.with_winit_window(|w| {
        if w.is_maximized() || w.fullscreen().is_some() {
            return;
        }
        let Some(monitor) = w.current_monitor().or_else(|| w.primary_monitor()) else {
            return;
        };
        let outer = w.outer_size();
        let outer = match wanted {
            // The frame (title bar and borders) is what the window has on top of its inner size.
            Some(inner) => {
                let now = w.inner_size();
                (
                    inner.width + outer.width.saturating_sub(now.width),
                    inner.height + outer.height.saturating_sub(now.height),
                )
            }
            None => (outer.width, outer.height),
        };
        let origin = monitor.position();
        let size = monitor.size();
        let (x, y) = centred((origin.x, origin.y), (size.width, size.height), outer);
        w.set_outer_position(winit::dpi::PhysicalPosition::new(x, y));
    });
}

/// The frame Windows puts around a window (borders and title bar), in logical pixels, on top of the inner
/// size. Other systems differ a little; [`centre`] corrects the place once the window exists.
const FRAME: (f32, f32) = (15.0, 38.0);

/// Chooses the middle of the main monitor for the window before the window system creates it.
///
/// Slint creates the real window only once the event loop runs, so [`centre`] has nothing to move before
/// then. Moving it afterwards shows: the window appears in one place and jumps to another.
pub struct PlaceAtStart {
    /// The interface, filled in once it has been built.
    pub ui: Rc<OnceCell<slint::Weak<AppWindow>>>,
    /// The tray icon, filled in the same way.
    pub tray: Rc<OnceCell<slint::Weak<AppTray>>>,
}

impl std::fmt::Debug for PlaceAtStart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlaceAtStart").finish_non_exhaustive()
    }
}

impl CustomApplicationHandler for PlaceAtStart {
    fn resumed(&mut self, event_loop: &winit::event_loop::ActiveEventLoop) -> EventResult {
        let monitor = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next());
        // A program that starts in the tray has no window to ask, so the screen says which size fits.
        if let Some(tray) = self.tray.get().and_then(slint::Weak::upgrade)
            && let Some(monitor) = monitor.as_ref()
        {
            fit_tray_icon(&tray, monitor.scale_factor());
        }
        if let Some(ui) = self.ui.get().and_then(slint::Weak::upgrade)
            && let Some(monitor) = monitor
        {
            let shell = ui.global::<Shell>();
            let (width, height) = if wants_small(shell.get_screen()) {
                (shell.get_small_width(), shell.get_small_height())
            } else {
                (shell.get_full_width(), shell.get_full_height())
            };
            let outer: winit::dpi::PhysicalSize<u32> =
                winit::dpi::LogicalSize::new(width + FRAME.0, height + FRAME.1)
                    .to_physical(monitor.scale_factor());
            let origin = monitor.position();
            let size = monitor.size();
            let (x, y) = centred(
                (origin.x, origin.y),
                (size.width, size.height),
                (outer.width, outer.height),
            );
            ui.window().set_position(slint::PhysicalPosition::new(x, y));
        }
        EventResult::Propagate
    }
}

/// Which tray picture to use. Windows shrinks a large picture badly, so it gets the side, in pixels, that
/// its notification area draws at this screen scale. A Linux panel (0) and the macOS menu bar (18, its
/// size in points) scale one picture themselves, each with the air around it that suits it.
#[must_use]
pub fn tray_icon_size(windows: bool, apple: bool, scale: f64) -> i32 {
    if apple {
        return 18;
    }
    if !windows {
        return 0;
    }
    let wanted = (16.0 * scale).round();
    [16_u16, 20, 24, 32]
        .into_iter()
        .find(|&side| f64::from(side) >= wanted)
        .unwrap_or(64)
        .into()
}

/// Gives the tray the picture that fits a screen with this scale.
pub fn fit_tray_icon(tray: &AppTray, scale: f64) {
    let size = tray_icon_size(cfg!(windows), cfg!(target_vendor = "apple"), scale);
    tray.global::<TrayState>().set_icon_size(size);
}

/// Gives the window the title bar and taskbar pictures drawn for its screen's scale, out of the
/// program's own icon (number 1 in `packaging/windows/passvault.rc`).
#[cfg(windows)]
pub fn fit_window_icons(window: &winit::window::Window, scale: f64) {
    use winit::platform::windows::{IconExtWindows as _, WindowExtWindows as _};
    let icon = |side: u32| {
        let side = winit::dpi::LogicalSize::new(side, side).to_physical::<u32>(scale);
        winit::window::Icon::from_resource(1, Some(side)).ok()
    };
    window.set_window_icon(icon(16));
    window.set_taskbar_icon(icon(32));
}

/// Elsewhere the window system scales the window's icon itself, or takes the desktop file's.
#[cfg(not(windows))]
pub fn fit_window_icons(_window: &winit::window::Window, _scale: f64) {}

/// Whether the window system says the window is minimised (a hidden window is not).
#[must_use]
pub fn is_minimized(ui: &AppWindow) -> bool {
    ui.window()
        .with_winit_window(winit::window::Window::is_minimized)
        .flatten()
        .unwrap_or(false)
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
    fn windows_gets_the_tray_picture_drawn_for_the_screen_scale() {
        for (scale, side) in [
            (1.0, 16),
            (1.25, 20),
            (1.5, 24),
            (1.75, 32),
            (2.0, 32),
            (3.0, 64),
        ] {
            assert_eq!(tray_icon_size(true, false, scale), side, "scale {scale}");
        }
    }

    #[test]
    fn linux_panels_and_the_macos_menu_bar_get_their_own_picture_at_any_scale() {
        for scale in [1.0, 2.0] {
            assert_eq!(tray_icon_size(false, false, scale), 0);
            assert_eq!(tray_icon_size(false, true, scale), 18);
        }
    }

    #[test]
    fn a_window_is_centred_on_its_monitor() {
        // A 1040 x 680 window on a 1920 x 1080 screen.
        assert_eq!(centred((0, 0), (1920, 1080), (1040, 680)), (440, 200));
        // Odd leftovers round down, so the window is never pushed past the middle.
        assert_eq!(centred((0, 0), (1921, 1081), (1040, 680)), (440, 200));
    }

    #[test]
    fn a_second_monitor_is_centred_on_its_own_area() {
        // Monitors can sit left of or above the main one, so their origin may be negative.
        assert_eq!(centred((1920, 0), (1280, 1024), (740, 560)), (2190, 232));
        assert_eq!(
            centred((-1600, -200), (1600, 900), (800, 600)),
            (-1200, -50)
        );
    }

    #[test]
    fn a_window_larger_than_the_monitor_sits_at_its_corner() {
        assert_eq!(centred((0, 0), (1024, 768), (1400, 900)), (0, 0));
        assert_eq!(centred((100, 50), (1024, 768), (1400, 700)), (100, 84));
    }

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
    fn the_size_before_maximising_is_followed_while_the_window_is_open() {
        let mut m = Memory::starting_small();
        m.step(false, SMALL, false, PRESETS);
        let screen = Size {
            width: 1920.0,
            height: 1080.0,
        };
        // The user resizes, then maximises, and only then locks: the window can no longer say how big it was.
        m.note(BIG, false);
        m.note(screen, true);
        m.step(true, screen, true, PRESETS);
        // The small unlock window's own size is not the user's choice.
        m.note(SMALL, false);
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: BIG,
                maximize: true
            }
        );
    }

    #[test]
    fn the_last_runs_size_is_used_for_the_first_unlock() {
        let mut m = Memory::restored(Some(BIG), true);
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: BIG,
                maximize: true
            }
        );
        // Nonsense from a damaged settings file is ignored.
        let nothing = Size {
            width: 0.0,
            height: 0.0,
        };
        let mut m = Memory::restored(Some(nothing), false);
        assert_eq!(
            m.step(false, SMALL, false, PRESETS),
            Step::Grow {
                size: FULL,
                maximize: false
            }
        );
    }

    #[test]
    fn a_remembered_size_never_exceeds_the_monitor() {
        let laptop = Size {
            width: 1280.0,
            height: 720.0,
        };
        assert_eq!(BIG.within(laptop), laptop);
        assert_eq!(FULL.within(laptop), FULL);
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
