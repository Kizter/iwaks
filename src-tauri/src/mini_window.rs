//! Puts the mini player window where `mini` says, and tells it what the user did.
//!
//! Nothing here holds the lock while it touches the window: moving it sends
//! messages to the main thread, which may want the lock itself.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use iwaks_library::db::Library;
use tauri::window::Color;
use tauri::{AppHandle, Emitter, LogicalSize, Manager, Monitor, State, WebviewWindow, WindowEvent};

use crate::mini::{self, MiniAction, Rect, Screen, Shape, Stored};
use crate::{main_window, read_setting, AppState};

const LABEL: &str = "mini";
/// How long the window has to be still before its place counts.
const STILL: Duration = Duration::from_millis(250);
/// `--surface` of both themes in `App.css`, for the moment before the page is there.
const LIGHT: Color = Color(0xfa, 0xf9, 0xf5, 0xff);
const DARK: Color = Color(0x1e, 0x1e, 0x1c, 0xff);

pub struct MiniState {
    window: Mutex<mini::Window>,
    /// It opened because the main window was minimized.
    automatic: AtomicBool,
    /// Counts moves and resizes.
    moves: AtomicU64,
    /// Someone is waiting for the window to be still.
    waiting: AtomicBool,
    saving: Mutex<()>,
}

impl MiniState {
    pub fn new(db_path: &std::path::Path) -> Self {
        let stored = Stored::read(read_setting(db_path, mini::SETTING));
        Self {
            window: Mutex::new(mini::Window::new(stored)),
            automatic: AtomicBool::new(false),
            moves: AtomicU64::new(0),
            waiting: AtomicBool::new(false),
            saving: Mutex::new(()),
        }
    }
}

fn text(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn warn(what: &str, e: impl std::fmt::Display) {
    iwaks_log::line(
        iwaks_log::Level::Warn,
        &format!("mini player: could not {what} ({e})"),
    );
}

/// "Text size" in the accessibility settings of Windows. WebView2 enlarges the
/// whole page by it, on top of the scale of the screen.
#[cfg(windows)]
fn text_scale() -> f64 {
    windows::UI::ViewManagement::UISettings::new()
        .and_then(|settings| settings.TextScaleFactor())
        .ok()
        .filter(|factor| (1.0..=2.25).contains(factor))
        .unwrap_or(1.0)
}

#[cfg(not(windows))]
fn text_scale() -> f64 {
    1.0
}

/// Without the scale of the screen, which the window adds itself.
fn min_size() -> LogicalSize<f64> {
    let scale = text_scale();
    LogicalSize::new(mini::MIN_SIZE.0 * scale, mini::MIN_SIZE.1 * scale)
}

/// The scale is the one of the page, `devicePixelRatio`.
fn screen(monitor: &Monitor, text_scale: f64) -> Screen {
    let area = monitor.work_area();
    Screen {
        area: Rect {
            x: area.position.x,
            y: area.position.y,
            width: area.size.width as i32,
            height: area.size.height as i32,
        },
        scale: monitor.scale_factor() * text_scale,
    }
}

/// All screens, and the one with the main window, or with the mini player when
/// that is all there is.
fn screens(app: &AppHandle) -> Result<(Vec<Screen>, Screen), String> {
    let window = app
        .get_webview_window(main_window::LABEL)
        .or_else(|| app.get_webview_window(LABEL))
        .ok_or("no window")?;
    let text_scale = text_scale();
    let all: Vec<_> = window
        .available_monitors()
        .map_err(text)?
        .iter()
        .map(|monitor| screen(monitor, text_scale))
        .collect();
    let home = match window.current_monitor().map_err(text)? {
        Some(monitor) => screen(&monitor, text_scale),
        None => *all.first().ok_or("no screen")?,
    };
    Ok((all, home))
}

/// What the user sees of the window, without its invisible borders.
fn visible(window: &WebviewWindow) -> Result<Rect, String> {
    let at = window.inner_position().map_err(text)?;
    let size = window.inner_size().map_err(text)?;
    Ok(Rect {
        x: at.x,
        y: at.y,
        width: size.width as i32,
        height: size.height as i32,
    })
}

/// Moves and resizes in one step, so a window that grows upwards does not jump.
#[cfg(windows)]
fn place(window: &WebviewWindow, to: Rect) -> Result<(), String> {
    use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOZORDER};

    // A screen with another scale changes the borders, and Windows then resizes
    // the window once more.
    for _ in 0..3 {
        let now = visible(window)?;
        if now == to {
            break;
        }
        let at = window.outer_position().map_err(text)?;
        let size = window.outer_size().map_err(text)?;
        let handle = window.hwnd().map_err(text)?;
        // SAFETY: the handle is of a live window; a closed one gives an error.
        unsafe {
            SetWindowPos(
                handle,
                None,
                to.x - (now.x - at.x),
                to.y - (now.y - at.y),
                to.width + size.width as i32 - now.width,
                to.height + size.height as i32 - now.height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )
        }
        .map_err(text)?;
    }
    Ok(())
}

#[cfg(not(windows))]
fn place(window: &WebviewWindow, to: Rect) -> Result<(), String> {
    window
        .set_size(tauri::PhysicalSize::new(to.width, to.height))
        .map_err(text)?;
    window
        .set_position(tauri::PhysicalPosition::new(to.x, to.y))
        .map_err(text)
}

/// The user still holds the edge or the window.
#[cfg(windows)]
fn holding() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON, VK_RBUTTON};

    // Both, because the buttons can be swapped.
    // SAFETY: only reads the state of the keys.
    [VK_LBUTTON, VK_RBUTTON]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0.into()) } < 0)
}

#[cfg(not(windows))]
fn holding() -> bool {
    false
}

/// Create the window if it does not exist yet. It loads the same page with the
/// shape in the address; `main.tsx` picks the mini player then.
/// Opening by itself, it must not take the keyboard from another app.
fn open(app: &AppHandle, focus: bool) -> Result<(), String> {
    if app.get_webview_window(LABEL).is_some() {
        return Ok(());
    }
    let state = app.state::<AppState>();
    let (all, home) = screens(app)?;
    let (rect, shape) = {
        let mut window = state.mini.window.lock().unwrap();
        (window.open(&all, home), window.stored.shape)
    };
    let page = match shape {
        Shape::Compact => "index.html#mini",
        Shape::Square => "index.html#mini-square",
    };
    let window = tauri::WebviewWindowBuilder::new(app, LABEL, tauri::WebviewUrl::App(page.into()))
        .title("Iwaks Mini Player")
        // Its size comes from `place` below.
        .min_inner_size(min_size().width, min_size().height)
        .resizable(true)
        .maximizable(false)
        .always_on_top(true)
        .decorations(false)
        // Otherwise rows of the queue cannot be dragged.
        .disable_drag_drop_handler()
        .background_color(if main_window::is_dark(app) {
            DARK
        } else {
            LIGHT
        })
        .visible(false)
        .focused(focus)
        .build()
        .map_err(text)?;
    if let Err(e) = place(&window, rect) {
        warn("place it", e);
    }
    let handle = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Moved(_)
        | WindowEvent::Resized(_)
        | WindowEvent::ScaleFactorChanged { .. } => moved(&handle),
        // The last window: the main one comes back instead.
        WindowEvent::CloseRequested { api, .. } if main_window::is_away(&handle) => {
            api.prevent_close();
            main_window::show_or_quit(&handle);
        }
        _ => {}
    });
    window.show().map_err(text)?;
    if focus {
        let _ = window.set_focus();
    }
    Ok(())
}

/// Wait until the window is still, then remember its place.
fn moved(app: &AppHandle) {
    let mini = &app.state::<AppState>().mini;
    mini.moves.fetch_add(1, Ordering::SeqCst);
    if mini.waiting.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let mini = &app.state::<AppState>().mini;
        loop {
            let before = mini.moves.load(Ordering::SeqCst);
            std::thread::sleep(STILL);
            if before == mini.moves.load(Ordering::SeqCst) && !holding() {
                break;
            }
        }
        mini.waiting.store(false, Ordering::SeqCst);
        let inner = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Err(e) = settle(&inner) {
                warn("keep its place", e);
            }
        });
    });
}

fn settle(app: &AppHandle) -> Result<(), String> {
    let Some(window) = app.get_webview_window(LABEL) else {
        return Ok(());
    };
    if window.is_minimized().map_err(text)? {
        return Ok(());
    }
    let (now, screen) = here(app, &window)?;
    let (settled, above) = {
        let state = app.state::<AppState>();
        let mut mini = state.mini.window.lock().unwrap();
        (mini.settle(now, &screen), mini.is_above())
    };
    if let Some(rect) = settled {
        // The text size may be smaller than when the window was made.
        window.set_min_size(Some(min_size())).map_err(text)?;
        place(&window, rect)?;
        app.emit_to(LABEL, "mini-above", above).map_err(text)?;
        save(app);
    }
    Ok(())
}

/// Where the window is, brought back if no screen shows it any more.
fn here(app: &AppHandle, window: &WebviewWindow) -> Result<(Rect, Screen), String> {
    let now = visible(window)?;
    let (all, home) = screens(app)?;
    Ok(match mini::screen_of(&now, &all) {
        Some(screen) => (now, screen),
        None => (mini::inside(now, &home.area), home),
    })
}

/// Off the main thread, because a scan can keep the library busy for seconds.
fn save(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let state = app.state::<AppState>();
        let _one_at_a_time = state.mini.saving.lock().unwrap();
        let stored = state.mini.window.lock().unwrap().stored.clone();
        let saved = serde_json::to_string(&stored)
            .map_err(text)
            .and_then(|raw| {
                Library::open(&state.db_path.to_string_lossy())
                    .and_then(|lib| lib.set_setting(mini::SETTING, &raw))
                    .map_err(text)
            });
        if let Err(e) = saved {
            warn("save its place", e);
        }
    });
}

/// Change the window as `change` says. Returns whether the panel is above.
fn change(
    app: &AppHandle,
    change: impl FnOnce(&mut mini::Window, Rect, &Screen) -> Rect,
) -> Result<bool, String> {
    let window = app.get_webview_window(LABEL).ok_or("no mini player")?;
    let (now, screen) = here(app, &window)?;
    let (to, above) = {
        let state = app.state::<AppState>();
        let mut mini = state.mini.window.lock().unwrap();
        (change(&mut mini, now, &screen), mini.is_above())
    };
    place(&window, to)?;
    Ok(above)
}

#[tauri::command]
pub fn set_mini_shape(app: AppHandle, shape: Shape) -> Result<bool, String> {
    let above = change(&app, |mini, now, screen| mini.set_shape(shape, now, screen))?;
    save(&app);
    Ok(above)
}

/// Make room for lyrics, the queue or playlists, or take it back.
#[tauri::command]
pub fn set_mini_panel(app: AppHandle, open: bool) -> Result<bool, String> {
    change(&app, |mini, now, screen| mini.set_panel(open, now, screen))
}

/// The page became larger or smaller inside its window: another text size.
#[tauri::command]
pub fn mini_rescaled(app: AppHandle) {
    moved(&app);
}

/// Whether that room would be above the player.
#[tauri::command]
pub fn mini_opens_above(app: AppHandle) -> Result<bool, String> {
    let window = app.get_webview_window(LABEL).ok_or("no mini player")?;
    let (now, screen) = here(&app, &window)?;
    let state = app.state::<AppState>();
    let mini = state.mini.window.lock().unwrap();
    Ok(mini.opens_above(now, &screen))
}

/// Without asking, as `CloseRequested` can bring back the main window.
pub fn close(app: &AppHandle) {
    if let Some(mini) = app.get_webview_window(LABEL) {
        let _ = mini.destroy();
    }
}

pub fn is_open(app: &AppHandle) -> bool {
    app.get_webview_window(LABEL).is_some()
}

/// Open the mini player when the main window is minimized, close that one when
/// the main window comes back. `Resized` also fires for an ordinary resize, which
/// must leave a mini player the user opened alone.
///
/// The open/close is **deferred off the window-event callback**: creating a
/// WebView2 window synchronously inside `Resized` (which Windows fires mid
/// minimize-transition) blocks the main thread's loop → the main app becomes
/// unclickable and the mini window arrives as a white, not-responding screen.
/// We wait for the transition to settle, re-check `is_minimized()`, then run
/// the create/close on the main loop via `run_on_main_thread`.
pub fn sync(app: &AppHandle) {
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(300));
        let inner = handle.clone();
        let _ = handle.run_on_main_thread(move || {
            // The button is opening or closing something: that one counts.
            let Some(turn) = main_window::try_changing(&inner) else {
                return;
            };
            // Gone to make room for the mini player, which stays then.
            if main_window::is_away(&inner) {
                return;
            }
            let Some(main) = inner.get_webview_window(main_window::LABEL) else {
                return;
            };
            let minimized = main.is_minimized().unwrap_or(false);
            let automatic = &inner.state::<AppState>().mini.automatic;
            let exists = inner.get_webview_window(LABEL).is_some();
            match mini::next(minimized, exists, automatic.load(Ordering::Relaxed)) {
                MiniAction::Open => match open(&inner, false) {
                    Ok(()) => automatic.store(true, Ordering::Relaxed),
                    Err(e) => warn("open it", e),
                },
                MiniAction::Close => close(&inner),
                MiniAction::Keep => {}
            }
            drop(turn);
            if minimized {
                main_window::ask_to_leave(&inner, true);
            }
        });
    });
}

/// The button of the player bar.
/// `async` keeps it off the main thread: creating a window from a synchronous
/// command deadlocks on Windows and freezes the whole app.
#[tauri::command(async)]
pub fn toggle_mini_player(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let turn = main_window::changing(&app);
    state.mini.automatic.store(false, Ordering::Relaxed);
    match app.get_webview_window(LABEL) {
        Some(mini) if mini.is_minimized().unwrap_or(false) => {
            mini.unminimize().map_err(text)?;
            mini.set_focus().map_err(text)
        }
        // Not just `close`: the main window may be leaving this very moment.
        Some(_) => {
            drop(turn);
            main_window::show(&app)
        }
        None => {
            open(&app, true)?;
            drop(turn);
            main_window::ask_to_leave(&app, false);
            Ok(())
        }
    }
}
