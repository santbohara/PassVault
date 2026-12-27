//! Starts the program: the window, the tray icon, and the event loop.

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::OsStr;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use slint::winit_030::{EventResult, WinitWindowAccessor as _, winit};
use slint::{CloseRequestResponse, ComponentHandle as _, Timer, TimerMode};
use vault_ui::{AppTray, AppWindow, TrayState};

use crate::app::{App, Closing, Config, install};
use crate::instance::{self, Claim};
use crate::settings::{Paths, Settings};
use crate::window::PlaceAtStart;

/// How often the running copy looks for another copy asking it to show its window.
const WAKE_EVERY: Duration = Duration::from_millis(300);

/// Builds everything and runs until the user quits.
///
/// # Errors
/// A message if the window system cannot be started.
pub fn run() -> Result<(), String> {
    // Only one copy runs per settings folder. A copy that finds another one running asks it to show its
    // window and ends here, before it builds anything.
    let settings_dir = Paths::detect()
        .settings_file
        .parent()
        .map(Path::to_path_buf);
    let guard = match settings_dir.as_deref().map(instance::claim) {
        Some(Ok(Claim::First(guard))) => Some(guard),
        Some(Ok(Claim::AlreadyRunning)) => {
            if let Some(dir) = settings_dir.as_deref() {
                let _ = instance::ask_to_show(dir);
            }
            return Ok(());
        }
        // The folder cannot hold the lock: start anyway rather than keep the user from their passwords.
        Some(Err(_)) | None => None,
    };

    let placed_ui = Rc::new(OnceCell::new());
    let placed_tray = Rc::new(OnceCell::new());
    let mut selector = slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(program_icon)
        .with_winit_custom_application_handler(PlaceAtStart {
            ui: Rc::clone(&placed_ui),
            tray: Rc::clone(&placed_tray),
        });
    if let Some(renderer) =
        default_renderer(cfg!(windows), std::env::var_os("SLINT_BACKEND").as_deref())
    {
        selector = selector.renderer_name(renderer.into());
    }
    selector
        .select()
        .map_err(|e| format!("cannot start the window system: {e}"))?;
    // The name by which Linux desktops match the window to `packaging/linux/passvault.desktop`, and so to
    // the icon in the title bar and taskbar. It has to be set this way: on Wayland a window hidden in the
    // tray is destroyed, and only this name is given again to the window Slint builds in its place.
    // Failing would only cost the icon, so it does not stop the program.
    let _ = slint::set_xdg_app_id("passvault");
    let ui = AppWindow::new().map_err(|e| format!("cannot open the window: {e}"))?;
    // Only set here, so this cannot fail.
    let _ = placed_ui.set(ui.as_weak());
    let app = Rc::new_cyclic(|me| RefCell::new(App::new(&ui, Config::system(), me.clone())));
    install(&app, &ui);

    // The tray icon is a separate component; it is only shown when the settings ask for it.
    let tray = AppTray::new().map_err(|e| format!("cannot create the tray icon: {e}"))?;
    let tray = Rc::new(tray);
    wire_tray(&app, &ui, &tray);
    // Until the screen's scale is known.
    crate::window::fit_tray_icon(&tray, 1.0);
    // As for the window above.
    let _ = placed_tray.set(tray.as_weak());

    // Window events: any input counts as activity, and minimising may lock.
    let activity = app.borrow().activity.clone();
    let clock = Box::new(crate::timefmt::now);
    let minimized_app = Rc::downgrade(&app);
    let was_minimized = Cell::new(false);
    let fresh_ui = ui.as_weak();
    let fresh = Cell::new(true);
    let scaled_tray = tray.as_weak();
    ui.window().on_winit_window_event(move |window, event| {
        use winit::event::WindowEvent as W;
        // The first event means the real window now exists (only the event loop creates it): finish
        // placing it, make the title bar follow the theme, and see what this window system can report.
        if fresh.get()
            && let Some(ui) = fresh_ui.upgrade()
            && ui.window().has_winit_window()
        {
            fresh.set(false);
            crate::window::centre(&ui);
            crate::window::sync_title_bar(&ui);
            update_minimize_hint(&ui);
            ui.window().with_winit_window(|w| {
                fit_icons(scaled_tray.upgrade().as_ref(), w, w.scale_factor());
            });
        }
        match event {
            // Moved to a screen with another scale, or the scale was changed: other pictures fit now.
            W::ScaleFactorChanged { scale_factor, .. } => {
                let scale = *scale_factor;
                window.with_winit_window(|w| {
                    fit_icons(scaled_tray.upgrade().as_ref(), w, scale);
                });
            }
            W::KeyboardInput { .. }
            | W::CursorMoved { .. }
            | W::MouseInput { .. }
            | W::MouseWheel { .. }
            | W::Touch(_) => {
                activity.set(clock());
            }
            W::Resized(_) | W::Focused(_) => {
                let minimized = window
                    .with_winit_window(slint::winit_030::winit::window::Window::is_minimized)
                    .flatten()
                    .unwrap_or(false);
                // A minimised window's size (that of its icon) is nothing to remember.
                if !minimized
                    && let W::Resized(size) = event
                    && let Some(app) = minimized_app.upgrade()
                    && let Ok(mut app) = app.try_borrow_mut()
                {
                    app.on_resized(size.width, size.height);
                }
                if minimized
                    && !was_minimized.get()
                    && let Some(app) = minimized_app.upgrade()
                    && let Ok(mut app) = app.try_borrow_mut()
                {
                    app.on_minimized();
                    if app.settings_minimize_to_tray() {
                        let _ = window.hide();
                    }
                }
                was_minimized.set(minimized);
            }
            _ => {}
        }
        EventResult::Propagate
    });

    // Closing the window: hide to the tray, or quit, or stay to ask about something that would be lost.
    let close_app = Rc::downgrade(&app);
    ui.window().on_close_requested(move || {
        let Some(app) = close_app.upgrade() else {
            return CloseRequestResponse::HideWindow;
        };
        let Ok(mut app) = app.try_borrow_mut() else {
            return CloseRequestResponse::KeepWindowShown;
        };
        match app.on_close_requested() {
            Closing::Quit => {
                let _ = slint::quit_event_loop();
                CloseRequestResponse::HideWindow
            }
            Closing::Hide => CloseRequestResponse::HideWindow,
            Closing::Stay => CloseRequestResponse::KeepWindowShown,
        }
    });

    let start_hidden = {
        let a = app.borrow();
        a.settings_start_minimized()
    };
    if !start_hidden {
        ui.show()
            .map_err(|e| format!("cannot show the window: {e}"))?;
    }
    // Another copy that was started asks for this window through the guard's request file. The timer keeps
    // the guard, and so the lock, until the program ends.
    let _wake = guard.map(|guard| {
        let timer = Timer::default();
        let ui = ui.as_weak();
        timer.start(TimerMode::Repeated, WAKE_EVERY, move || {
            if guard.take_request()
                && let Some(ui) = ui.upgrade()
            {
                bring_to_front(&ui);
            }
        });
        timer
    });
    // A visible tray icon keeps the loop alive while the window is hidden; quitting is explicit.
    let result = slint::run_event_loop_until_quit().map_err(|e| e.to_string());
    app.borrow_mut().shutdown();
    result
}

/// The renderer to ask Slint for, or `None` to let Slint choose.
///
/// On Windows PassVault draws on the processor. Slint's other choice is OpenGL, and creating an OpenGL
/// context makes Windows load the graphics card's own driver library. When that library is missing or
/// broken (an incomplete or generic driver, a remote desktop session, a virtual machine) Windows itself
/// shows "`LoadLibrary` failed with error 126: The specified module could not be found." and the program
/// never gets a window. That dialog comes from the operating system, before any of our code can react, so
/// the only reliable fix is to not ask for OpenGL there. The screens are simple enough that the processor
/// draws them at full speed; the cost is that the soft shadows under pop-ups are not drawn.
///
/// Anyone whose graphics driver works can still switch the graphics card on again by setting
/// `SLINT_BACKEND=femtovg` (Slint's own variable). If `SLINT_BACKEND` is set to anything but an empty
/// value, the choice is left to Slint entirely. Other systems keep Slint's default, which is OpenGL with
/// the software renderer as the fallback.
fn default_renderer(windows: bool, slint_backend: Option<&OsStr>) -> Option<&'static str> {
    let chosen_by_user = slint_backend.is_some_and(|value| !value.is_empty());
    (windows && !chosen_by_user).then_some("software")
}

/// Cuts the tray picture and the window's icons for a screen with this scale.
fn fit_icons(tray: Option<&AppTray>, window: &winit::window::Window, scale: f64) {
    if let Some(tray) = tray {
        crate::window::fit_tray_icon(tray, scale);
    }
    crate::window::fit_window_icons(window, scale);
}

/// Windows keeps two icons per window: the small one in the title bar, and the big one that the taskbar
/// and Alt+Tab draw. Both come from the program's own icon (number 1 in
/// `packaging/windows/passvault.rc`); once the window exists they are cut again for its screen's scale
/// (see `window::fit_window_icons`).
#[cfg(windows)]
fn program_icon(attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use winit::platform::windows::{IconExtWindows as _, WindowAttributesExtWindows as _};
    let icon = winit::window::Icon::from_resource(1, None).ok();
    attrs.with_window_icon(icon.clone()).with_taskbar_icon(icon)
}

/// Elsewhere the taskbar uses the window's icon (the interface's `icon`) or, on Linux, the desktop file's.
#[cfg(not(windows))]
fn program_icon(attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    attrs
}

/// Shows the window if it is hidden in the tray, restores it if it is minimised, and asks for focus. Used
/// by the tray icon and when another copy of the program was started.
///
/// A window that was out of sight comes back in the middle of the screen. One that is already up where the
/// user put it is only brought forward, not moved from under their hands.
fn bring_to_front(ui: &AppWindow) {
    let minimized = crate::window::is_minimized(ui);
    let was_up = ui.window().is_visible() && !minimized;
    // A hidden window still exists (except on Wayland), so it can be moved before it appears: no jump. A
    // minimised one reports the size of its icon, so it is moved after it is restored instead. A window
    // that started hidden does not exist yet; it was given its place when the event loop started.
    if !was_up && !minimized {
        crate::window::centre(ui);
    }
    let _ = ui.show();
    ui.window().with_winit_window(|w| {
        w.set_minimized(false);
        w.focus_window();
    });
    // A minimised window could not be moved until it was restored.
    if minimized {
        crate::window::centre(ui);
    }
    crate::window::sync_title_bar(ui);
}

fn wire_tray(app: &Rc<RefCell<App>>, ui: &AppWindow, tray: &Rc<AppTray>) {
    let state = tray.global::<TrayState>();
    let show_window = {
        let ui = ui.as_weak();
        move || {
            if let Some(ui) = ui.upgrade() {
                bring_to_front(&ui);
            }
        }
    };
    state.on_activated({
        let show = show_window.clone();
        move || show()
    });
    state.on_open({
        let show = show_window.clone();
        move || show()
    });
    state.on_lock({
        let app = Rc::downgrade(app);
        move || {
            if let Some(app) = app.upgrade()
                && let Ok(mut app) = app.try_borrow_mut()
            {
                app.lock(None);
            }
        }
    });
    state.on_generate({
        let app = Rc::downgrade(app);
        let show = show_window.clone();
        move || {
            show();
            if let Some(app) = app.upgrade()
                && let Ok(mut app) = app.try_borrow_mut()
            {
                app.show_generator_from_tray();
            }
        }
    });
    state.on_quit({
        let app = Rc::downgrade(app);
        move || {
            let Some(app) = app.upgrade() else { return };
            // Decided first, and the app let go of, because showing the window calls back into it.
            let closing = app.try_borrow_mut().map(|mut app| app.request_quit());
            match closing {
                Ok(Closing::Quit | Closing::Hide) => {
                    let _ = slint::quit_event_loop();
                }
                // It is asking something, or busy: the window has to be seen.
                Ok(Closing::Stay) | Err(_) => show_window(),
            }
        }
    });

    // Keep the tray in step with the settings and with whether a vault is open.
    let apply = {
        let tray = Rc::downgrade(tray);
        move |settings: &Settings| {
            if let Some(tray) = tray.upgrade() {
                tray.global::<TrayState>().set_visible(settings.tray_icon);
            }
        }
    };
    {
        let mut a = app.borrow_mut();
        apply(&a.settings);
        a.hooks.settings_changed = Some(Box::new(apply));
        let tray = Rc::downgrade(tray);
        a.hooks.open_changed = Some(Box::new(move |open| {
            if let Some(tray) = tray.upgrade() {
                tray.global::<TrayState>().set_can_lock(open);
            }
        }));
        let hidden = ui.as_weak();
        a.hooks.hide_window = Some(Box::new(move || {
            if let Some(ui) = hidden.upgrade() {
                let _ = ui.hide();
            }
        }));
        let ui = ui.as_weak();
        a.hooks.minimize_window = Some(Box::new(move || {
            if let Some(ui) = ui.upgrade() {
                ui.window().set_minimized(true);
            }
        }));
        a.hooks.quit = Some(Box::new(|| {
            let _ = slint::quit_event_loop();
        }));
    }
}

/// Wayland never tells a program that its window was minimised, so "lock when minimised" cannot work
/// there. The window system answers `None` to "is it minimised?" in that case, and the settings page then
/// says so instead of promising something that will not happen.
fn update_minimize_hint(ui: &AppWindow) {
    let unavailable = ui
        .window()
        .with_winit_window(|w| w.is_minimized().is_none())
        .unwrap_or(false);
    ui.global::<vault_ui::Prefs>().set_minimize_lock_note(
        if unavailable {
            "Not available here: this window system does not report minimising. Use the idle timer, or lock with Ctrl L."
        } else {
            ""
        }
        .into(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_draws_on_the_processor_so_a_broken_graphics_driver_cannot_stop_the_start() {
        assert_eq!(default_renderer(true, None), Some("software"));
        assert_eq!(
            default_renderer(true, Some(OsStr::new(""))),
            Some("software")
        );
    }

    #[test]
    fn other_systems_keep_slints_default() {
        assert_eq!(default_renderer(false, None), None);
        assert_eq!(default_renderer(false, Some(OsStr::new(""))), None);
    }

    #[test]
    fn a_renderer_chosen_with_slint_backend_is_never_overridden() {
        for value in ["femtovg", "winit-femtovg", "software", "winit"] {
            assert_eq!(default_renderer(true, Some(OsStr::new(value))), None);
            assert_eq!(default_renderer(false, Some(OsStr::new(value))), None);
        }
    }
}
