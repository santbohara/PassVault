//! Starts the program: the window, the tray icon, and the event loop.

use std::cell::RefCell;
use std::rc::Rc;

use slint::winit_030::{EventResult, WinitWindowAccessor as _, winit};
use slint::{CloseRequestResponse, ComponentHandle as _};
use vault_ui::{AppTray, AppWindow, TrayState};

use crate::app::{App, Config, install};
use crate::settings::Settings;

/// Builds everything and runs until the user quits.
///
/// # Errors
/// A message if the window system cannot be started.
pub fn run() -> Result<(), String> {
    slint::BackendSelector::new()
        .backend_name("winit".into())
        .with_winit_window_attributes_hook(name_window)
        .select()
        .map_err(|e| format!("cannot start the window system: {e}"))?;
    let ui = AppWindow::new().map_err(|e| format!("cannot open the window: {e}"))?;
    let app = Rc::new_cyclic(|me| RefCell::new(App::new(&ui, Config::system(), me.clone())));
    install(&app, &ui);

    // The tray icon is a separate component; it is only shown when the settings ask for it.
    let tray = AppTray::new().map_err(|e| format!("cannot create the tray icon: {e}"))?;
    let tray = Rc::new(tray);
    wire_tray(&app, &ui, &tray);

    // Window events: any input counts as activity, and minimising may lock.
    let activity = app.borrow().activity.clone();
    let clock = Box::new(crate::timefmt::now);
    let minimized_app = Rc::downgrade(&app);
    let was_minimized = std::cell::Cell::new(false);
    ui.window().on_winit_window_event(move |window, event| {
        use winit::event::WindowEvent as W;
        match event {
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

    // Closing the window: hide to the tray, or quit.
    let close_app = Rc::downgrade(&app);
    ui.window().on_close_requested(move || {
        let Some(app) = close_app.upgrade() else {
            return CloseRequestResponse::HideWindow;
        };
        let Ok(mut app) = app.try_borrow_mut() else {
            return CloseRequestResponse::KeepWindowShown;
        };
        if app.on_close_requested() {
            let _ = slint::quit_event_loop();
            CloseRequestResponse::HideWindow
        } else {
            CloseRequestResponse::HideWindow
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
    // The window system's own window exists only once the window is shown; the title bar follows the theme.
    crate::window::sync_title_bar(&ui);
    update_minimize_hint(&ui);
    // A visible tray icon keeps the loop alive while the window is hidden; quitting is explicit.
    let result = slint::run_event_loop_until_quit().map_err(|e| e.to_string());
    app.borrow_mut().shutdown();
    result
}

/// Names the window "passvault" so the desktop can match it to `packaging/linux/passvault.desktop` and
/// show that file's icon in the taskbar. Only the Linux window systems (Wayland and X11) have such a
/// name; winit does not even compile their extension traits on Windows or macOS.
#[cfg(all(unix, not(target_vendor = "apple")))]
fn name_window(attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
    WindowAttributesExtX11::with_name(
        WindowAttributesExtWayland::with_name(attrs, "passvault", "passvault"),
        "passvault",
        "passvault",
    )
}

/// Windows and macOS take the window's identity from the program itself, so there is nothing to set.
#[cfg(not(all(unix, not(target_vendor = "apple"))))]
fn name_window(attrs: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    attrs
}

fn wire_tray(app: &Rc<RefCell<App>>, ui: &AppWindow, tray: &Rc<AppTray>) {
    let state = tray.global::<TrayState>();
    let show_window = {
        let ui = ui.as_weak();
        move || {
            if let Some(ui) = ui.upgrade() {
                let _ = ui.show();
                crate::window::sync_title_bar(&ui);
                update_minimize_hint(&ui);
                ui.window().with_winit_window(|w| {
                    w.set_minimized(false);
                    w.focus_window();
                });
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
        let show = show_window;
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
            if let Some(app) = app.upgrade()
                && let Ok(mut app) = app.try_borrow_mut()
            {
                app.shutdown();
            }
            let _ = slint::quit_event_loop();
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
        let ui = ui.as_weak();
        a.hooks.hide_window = Some(Box::new(move || {
            if let Some(ui) = ui.upgrade() {
                let _ = ui.hide();
            }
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
