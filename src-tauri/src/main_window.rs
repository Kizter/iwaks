//! The main window goes while the mini player is open, because its page takes
//! most of the memory. Playback, downloads and scans do not live in it.
//!
//! It is asked first (`main-leaving`): the page answers with `main_left` and what
//! it wants to find again, or not at all while something would be lost.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::Duration;

use tauri::window::Color;
use tauri::{AppHandle, Emitter, Manager, State, Theme, WebviewWindow, WindowEvent};

use crate::{mini_window, read_setting, AppState, SETTING_THEME};

pub const LABEL: &str = "main";
/// `--bg` of both themes in `App.css`, for the moment before the page is there.
const LIGHT: Color = Color(0xf5, 0xf4, 0xed, 0xff);
const DARK: Color = Color(0x14, 0x14, 0x13, 0xff);

#[derive(Default)]
pub struct MainState {
    /// The window is going to make room, not to quit.
    leaving: AtomicBool,
    /// It is gone for that reason, so Iwaks goes on without it.
    away: AtomicBool,
    /// It was asked because it was minimized, and must still be.
    minimized: AtomicBool,
    /// What the page wants to find again. Only its own business.
    page: Mutex<Option<String>>,
    place: Mutex<Option<Place>>,
    /// The page was asked, and nobody wanted the window since.
    asked: AtomicBool,
    /// One change at a time: two clicks must not make two windows.
    changing: Mutex<()>,
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn warn(what: &str, e: impl std::fmt::Display) {
    iwaks_log::line(
        iwaks_log::Level::Warn,
        &format!("main window: could not {what} ({e})"),
    );
}

/// Whether a new window starts dark. `system` follows a window that is there.
pub fn is_dark(app: &AppHandle) -> bool {
    match read_setting(&app.state::<AppState>().db_path, SETTING_THEME).as_deref() {
        Some("dark") => true,
        Some("light") => false,
        _ => app
            .webview_windows()
            .values()
            .find_map(|window| window.theme().ok())
            .is_some_and(|theme| theme == Theme::Dark),
    }
}

/// Where the window was, also when it is minimized or maximized now.
#[cfg(windows)]
#[derive(Clone, Copy)]
struct Place(windows::Win32::UI::WindowsAndMessaging::WINDOWPLACEMENT);

#[cfg(windows)]
impl Place {
    fn of(window: &WebviewWindow) -> Result<Self, String> {
        use windows::Win32::UI::WindowsAndMessaging::{GetWindowPlacement, WINDOWPLACEMENT};

        let mut place = WINDOWPLACEMENT {
            length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
            ..Default::default()
        };
        let handle = window.hwnd().map_err(text)?;
        // SAFETY: `place` is valid and says how large it is; the handle of a
        // closed window gives an error.
        unsafe { GetWindowPlacement(handle, &mut place) }.map_err(text)?;
        Ok(Self(place))
    }

    /// For a window that is still hidden. Windows keeps it on a screen.
    fn apply(self, window: &WebviewWindow) -> Result<(), String> {
        use windows::Win32::UI::WindowsAndMessaging::{
            SetWindowPlacement, SW_HIDE, SW_SHOWMAXIMIZED, SW_SHOWMINIMIZED, WPF_RESTORETOMAXIMIZED,
        };

        let mut place = self.0;
        let was = place.showCmd as i32;
        let maximized = was == SW_SHOWMAXIMIZED.0
            || (was == SW_SHOWMINIMIZED.0 && place.flags.contains(WPF_RESTORETOMAXIMIZED));
        place.showCmd = SW_HIDE.0 as u32;
        let handle = window.hwnd().map_err(text)?;
        // Twice, because a screen with another scale resizes it on arrival.
        for _ in 0..2 {
            // SAFETY: as in `of`.
            unsafe { SetWindowPlacement(handle, &place) }.map_err(text)?;
        }
        if maximized {
            window.maximize().map_err(text)?;
        }
        Ok(())
    }
}

#[cfg(not(windows))]
#[derive(Clone, Copy)]
struct Place;

#[cfg(not(windows))]
impl Place {
    fn of(_: &WebviewWindow) -> Result<Self, String> {
        Ok(Self)
    }

    fn apply(self, _: &WebviewWindow) -> Result<(), String> {
        Ok(())
    }
}

/// The mini player follows the window, and closing the window quits Iwaks.
pub fn watch(app: &AppHandle, window: &WebviewWindow) {
    let app = app.clone();
    window.on_window_event(move |event| match event {
        // Re-check the actual minimize state after the transition settles, see
        // `mini_window::sync`.
        WindowEvent::Resized(_) => mini_window::sync(&app),
        WindowEvent::Destroyed => {
            let state = &app.state::<AppState>().main;
            if state.leaving.swap(false, Ordering::SeqCst) {
                return;
            }
            mini_window::close(&app);
            app.exit(0);
        }
        _ => {}
    });
}

/// The mini player is there: ask the page whether the window can go.
/// `minimized`: because the user minimized it.
pub fn ask_to_leave(app: &AppHandle, minimized: bool) {
    let state = &app.state::<AppState>().main;
    state.minimized.store(minimized, Ordering::SeqCst);
    state.asked.store(true, Ordering::SeqCst);
    if let Err(e) = app.emit_to(LABEL, "main-leaving", ()) {
        warn("ask it to leave", e);
    }
}

/// The page has nothing to lose, and hands over what it wants to find again.
#[tauri::command]
pub fn main_left(app: AppHandle, page: String) -> Result<(), String> {
    let inner = app.clone();
    app.run_on_main_thread(move || {
        if let Err(e) = leave(&inner, page) {
            warn("close it", e);
        }
    })
    .map_err(text)
}

fn leave(app: &AppHandle, page: String) -> Result<(), String> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    let state = &app.state::<AppState>().main;
    // Someone is bringing it to the front right now.
    let Some(_one) = try_changing(app) else {
        return Ok(());
    };
    // The user may have been faster: the mini player is closed again, or the
    // window is back. A file dialog disables the window it belongs to.
    if !state.asked.swap(false, Ordering::SeqCst)
        || !mini_window::is_open(app)
        || (state.minimized.load(Ordering::SeqCst) && !window.is_minimized().map_err(text)?)
        || !window.is_enabled().map_err(text)?
    {
        return Ok(());
    }
    *state.place.lock().unwrap() = match Place::of(&window) {
        Ok(place) => Some(place),
        Err(e) => {
            warn("remember its place", e);
            None
        }
    };
    *state.page.lock().unwrap() = Some(page);
    state.leaving.store(true, Ordering::SeqCst);
    state.away.store(true, Ordering::SeqCst);
    window.destroy().map_err(|e| {
        state.leaving.store(false, Ordering::SeqCst);
        state.away.store(false, Ordering::SeqCst);
        text(e)
    })
}

/// What the page handed over when it left, once.
#[tauri::command]
pub fn main_returned(state: State<'_, AppState>) -> Option<String> {
    state.main.page.lock().unwrap().take()
}

/// Bring the window to the front, and make it again if it is gone. The mini
/// player closes. Never on the main thread, where making a window deadlocks.
pub fn show(app: &AppHandle) -> Result<(), String> {
    let state = &app.state::<AppState>().main;
    let _one = changing(app);
    state.asked.store(false, Ordering::SeqCst);
    // It is still listed until it is really gone.
    for _ in 0..200 {
        if !state.leaving.load(Ordering::SeqCst) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let window = match app.get_webview_window(LABEL) {
        Some(window) => window,
        None => create(app)?,
    };
    // Making it can fail without an error. The mini player stays then.
    window.scale_factor().map_err(text)?;
    state.away.store(false, Ordering::SeqCst);
    window.unminimize().map_err(text)?;
    window.show().map_err(text)?;
    window.set_focus().map_err(text)?;
    mini_window::close(app);
    Ok(())
}

/// Wait for the turn to open or close windows. Never on the main thread, which
/// whoever has the turn may be waiting for.
pub fn changing(app: &AppHandle) -> MutexGuard<'_, ()> {
    let state = &app.state::<AppState>().inner().main;
    // A failed attempt must not spoil the next one.
    state.changing.lock().unwrap_or_else(|e| e.into_inner())
}

/// For the main thread: `None` when it is someone else's turn.
pub fn try_changing(app: &AppHandle) -> Option<MutexGuard<'_, ()>> {
    match app.state::<AppState>().inner().main.changing.try_lock() {
        Ok(turn) => Some(turn),
        Err(TryLockError::Poisoned(e)) => Some(e.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Whether the mini player is all there is, or will be in a moment.
pub fn is_away(app: &AppHandle) -> bool {
    app.state::<AppState>().main.away.load(Ordering::SeqCst)
}

/// The user closes the mini player while it is all there is. When the window
/// cannot be made, closing quits, or there would be no way out.
pub fn show_or_quit(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let shown = catch_unwind(AssertUnwindSafe(|| show(&app)));
        if let Err(e) = shown.unwrap_or_else(|_| Err("it panicked".into())) {
            warn("open it", e);
            if is_away(&app) {
                app.exit(1);
            }
        }
    });
}

/// `show`, for where the main thread must not wait.
pub fn show_soon(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(e) = show(&app) {
            warn("open it", e);
        }
    });
}

fn create(app: &AppHandle) -> Result<WebviewWindow, String> {
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == LABEL)
        .ok_or("not in the config")?;
    let window = tauri::WebviewWindowBuilder::from_config(app, config)
        .map_err(text)?
        .background_color(if is_dark(app) { DARK } else { LIGHT })
        .visible(false)
        .build()
        .map_err(text)?;
    watch(app, &window);
    let place = *app.state::<AppState>().main.place.lock().unwrap();
    if let Some(Err(e)) = place.map(|place| place.apply(&window)) {
        warn("put it back in its place", e);
    }
    Ok(window)
}

/// Bring back the main window instead of the mini player.
#[tauri::command(async)]
pub fn open_main(app: AppHandle) -> Result<(), String> {
    show(&app)
}
