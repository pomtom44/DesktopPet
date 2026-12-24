// Release builds run without a console window; debug builds keep one for logs.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod app;
mod art;
mod autostart;
mod fun;
mod identify;
mod library;
mod logfile;
mod monitor_map;
mod monitors;
mod pet;
mod settings;
mod settings_window;
mod sprite;
mod tray;
mod update_ui;
mod updater;
mod window;

use std::cell::RefCell;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_LBUTTON, VK_RBUTTON,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DefWindowProcW, DestroyMenu, DestroyWindow, DispatchMessageW,
    GetCursorPos, GetMessageW, GetSystemMetrics, HMENU, KillTimer, MB_ICONERROR, MB_ICONWARNING,
    MB_OK, MESSAGEBOX_STYLE, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG, MessageBoxW,
    PostMessageW, PostQuitMessage, SM_CXDRAG, SM_CYDRAG, SM_SWAPBUTTON, SW_SHOWNOACTIVATE,
    SW_SHOWNORMAL, SetForegroundWindow, SetTimer, ShowWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD,
    TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE,
    WM_ENDSESSION, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_RBUTTONUP, WM_SETTINGCHANGE,
    WM_TIMER,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::app::App;

/// Animation timer. Windows rounds this to its timer resolution (about 15.6 ms by default).
const TICK_TIMER: usize = 1;
/// Checks once a minute whether an automatic update check is due.
const UPDATE_TIMER: usize = 2;
const UPDATE_TIMER_MS: u32 = 60_000;
const TICK_MS: u32 = 16;

/// Context menu command IDs. Pets use `CMD_PET_BASE + index`.
const CMD_QUIT: usize = 1;
const CMD_RANDOM: usize = 2;
const CMD_SETTINGS: usize = 3;
const CMD_QUIT_ALL: usize = 4;
const CMD_CLICK_THROUGH: usize = 5;
const CMD_ABOUT: usize = 6;
const CMD_TREAT: usize = 7;
const CMD_ADD_RANDOM: usize = 8;
const CMD_PET_BASE: usize = 1000;
/// "Add another pet" entries use `CMD_ADD_BASE + index`.
const CMD_ADD_BASE: usize = 2000;

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

fn main() {
    logfile::init(&library::exe_dir().join("DesktopPet.log"));
    if let Ok(exe) = std::env::current_exe() {
        updater::remove_old_exe(&exe);
    }
    if let Err(message) = run() {
        logfile::write(&message);
        show_message(&message, MB_ICONERROR);
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let hwnd =
        window::create(Some(wndproc)).map_err(|e| format!("Could not create the window: {e}"))?;
    let (app, problems) = App::new(hwnd)?;
    update_ui::init(hwnd);
    APP.with_borrow_mut(|slot| *slot = Some(app));

    // SAFETY: `hwnd` is our live window; the message loop runs on this thread.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), TICK_TIMER, TICK_MS, None);
        SetTimer(Some(hwnd), UPDATE_TIMER, UPDATE_TIMER_MS, None);
    }
    if with_app(|app| app.settings().click_through) == Some(true) {
        apply_click_through(hwnd, true, false);
    }
    report_problems(&problems);
    // `DesktopPet.exe --settings` opens the Settings window at launch.
    if std::env::args().any(|arg| arg == "--settings") {
        open_settings(hwnd);
    }

    // SAFETY: standard message loop on the window's thread.
    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
            if settings_window::handle_dialog_message(&msg) || about::handle_dialog_message(&msg) {
                continue;
            }
            let _ = TranslateMessage(&raw const msg);
            DispatchMessageW(&raw const msg);
        }
    }

    APP.with_borrow_mut(Option::take);
    Ok(())
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TIMER if wparam.0 == UPDATE_TIMER => {
            update_ui::on_timer();
            LRESULT(0)
        }
        update_ui::WM_CHECK_DONE => {
            // SAFETY: only the update checker posts this message, with its boxed result.
            unsafe { update_ui::on_check_done(lparam) };
            LRESULT(0)
        }
        update_ui::WM_INSTALL_DONE => {
            // SAFETY: only the installer posts this message, with its boxed result.
            unsafe { update_ui::on_install_done(lparam) };
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TICK_TIMER => {
            poll_drag(hwnd);
            with_app(App::tick);
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let cursor = cursor_pos();
            if with_app(|app| app.press(cursor)).is_some() {
                // SAFETY: captures the mouse for our own window while the button is down,
                // so a drag keeps working when the cursor leaves the pet.
                unsafe {
                    SetCapture(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            // SAFETY: plain Win32 query.
            if unsafe { GetCapture() } == hwnd {
                let cursor = cursor_pos();
                with_app(|app| app.drag_to(cursor, drag_threshold()));
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            with_app(App::release);
            // SAFETY: releases our own capture.
            unsafe {
                let _ = ReleaseCapture();
            }
            LRESULT(0)
        }
        WM_ENDSESSION if wparam.0 != 0 => {
            // Windows is shutting down or signing out: the window may never be destroyed.
            with_app(App::save_last_spot);
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            show_menu(hwnd);
            LRESULT(0)
        }
        tray::WM_TRAY => {
            let mouse = (lparam.0 as u32) & 0xFFFF;
            if mouse == WM_LBUTTONUP || mouse == WM_RBUTTONUP {
                show_menu(hwnd);
            }
            LRESULT(0)
        }
        msg if msg == tray::taskbar_created() => {
            let wanted = with_app(|app| app.settings().click_through) == Some(true);
            tray::restore(hwnd, wanted);
            LRESULT(0)
        }
        WM_DISPLAYCHANGE | WM_SETTINGCHANGE => {
            with_app(App::refresh_layout);
            // SAFETY: forwarding the message unchanged.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_DESTROY => {
            with_app(App::save_last_spot);
            tray::hide(hwnd);
            // SAFETY: our own timer on our own window.
            unsafe {
                let _ = KillTimer(Some(hwnd), TICK_TIMER);
                let _ = KillTimer(Some(hwnd), UPDATE_TIMER);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn drag_threshold() -> (i32, i32) {
    // SAFETY: plain Win32 queries.
    unsafe { (GetSystemMetrics(SM_CXDRAG), GetSystemMetrics(SM_CYDRAG)) }
}

/// Follows a press on the pet every tick. Windows sends mouse messages to the pet only
/// while the cursor is over it, because the pet window never takes focus; a fast drag
/// leaves it at once. Reading the cursor and button directly keeps the drag going.
fn poll_drag(hwnd: HWND) {
    if with_app(|app| app.is_pressed()) != Some(true) {
        return;
    }
    // SAFETY: plain Win32 queries. The key state reads the physical button, so the
    // swapped-buttons setting picks which one is the primary.
    let down = unsafe {
        let button = if GetSystemMetrics(SM_SWAPBUTTON) != 0 {
            VK_RBUTTON
        } else {
            VK_LBUTTON
        };
        GetAsyncKeyState(i32::from(button.0)) < 0
    };
    if down {
        let cursor = cursor_pos();
        with_app(|app| app.drag_to(cursor, drag_threshold()));
    } else {
        with_app(App::release);
        // SAFETY: releases our own capture, if we still hold it.
        unsafe {
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
}

fn cursor_pos() -> (i32, i32) {
    let mut cursor = POINT::default();
    // SAFETY: writes the cursor position into a local.
    unsafe {
        let _ = GetCursorPos(&raw mut cursor);
    }
    (cursor.x, cursor.y)
}

/// Runs `f` on the app. Skipped if the app is missing or already borrowed, which happens
/// when a message arrives while a menu or message box is open.
pub(crate) fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|app| {
        let mut app = app.try_borrow_mut().ok()?;
        app.as_mut().map(f)
    })
}

/// Shows the right-click menu at the cursor and runs the chosen command.
#[allow(
    clippy::too_many_lines,
    reason = "one menu, built and then handled in order"
)]
fn show_menu(hwnd: HWND) {
    let Some(((names, current, random), click_through, treats)) = with_app(|app| {
        (
            app.pet_names(),
            app.settings().click_through,
            app.settings().treats,
        )
    }) else {
        return;
    };
    let others = window::other_pets(hwnd).len();

    // SAFETY: the menu is created, shown and destroyed here; `hwnd` is our live window.
    let command = unsafe {
        let Ok(menu) = CreatePopupMenu() else { return };
        let checked = |on: bool| {
            if on {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            }
        };
        append(menu, checked(random), CMD_RANDOM, &HSTRING::from("Random"));
        append(menu, MF_SEPARATOR, 0, &HSTRING::new());
        for (index, name) in names.iter().enumerate() {
            append(
                menu,
                checked(index == current),
                CMD_PET_BASE + index,
                &HSTRING::from(name.as_str()),
            );
        }
        append(menu, MF_SEPARATOR, 0, &HSTRING::new());
        if let Ok(add) = CreatePopupMenu() {
            append(add, MF_STRING, CMD_ADD_RANDOM, &HSTRING::from("Random"));
            append(add, MF_SEPARATOR, 0, &HSTRING::new());
            for (index, name) in names.iter().enumerate() {
                append(
                    add,
                    MF_STRING,
                    CMD_ADD_BASE + index,
                    &HSTRING::from(name.as_str()),
                );
            }
            // The menu owns the submenu from here and destroys it with itself.
            append(
                menu,
                MF_STRING | MF_POPUP,
                add.0 as usize,
                &HSTRING::from("Add another pet"),
            );
        }
        if treats {
            append(menu, MF_STRING, CMD_TREAT, &HSTRING::from("Drop a treat"));
        }
        append(menu, MF_SEPARATOR, 0, &HSTRING::new());
        append(
            menu,
            checked(click_through),
            CMD_CLICK_THROUGH,
            &HSTRING::from("Click-through (ignore the mouse)"),
        );
        append(menu, MF_STRING, CMD_SETTINGS, &HSTRING::from("Settings..."));
        append(menu, MF_STRING, CMD_ABOUT, &HSTRING::from("About / help"));
        append(menu, MF_SEPARATOR, 0, &HSTRING::new());
        append(menu, MF_STRING, CMD_QUIT, &HSTRING::from("Quit"));
        if others > 0 {
            let text = format!("Quit all ({} pets)", others + 1);
            append(menu, MF_STRING, CMD_QUIT_ALL, &HSTRING::from(text));
        }

        let mut cursor = POINT::default();
        let _ = GetCursorPos(&raw mut cursor);
        // Without this the menu does not close when clicking elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
            cursor.x,
            cursor.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        command.0 as usize
    };

    // The menu blocks the loop while open; do not let the pet jump ahead afterwards.
    with_app(App::resume);

    match command {
        CMD_QUIT => {
            // SAFETY: destroying our own window ends the message loop via WM_DESTROY.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        CMD_QUIT_ALL => {
            // Found again: pets may have started or closed while the menu was open.
            for other in window::other_pets(hwnd) {
                // SAFETY: asks another pet's window to close, as its own Quit does.
                unsafe {
                    let _ = PostMessageW(Some(other), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            // SAFETY: destroying our own window ends the message loop via WM_DESTROY.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        CMD_SETTINGS => open_settings(hwnd),
        CMD_ABOUT => open_about(),
        CMD_TREAT => {
            with_app(App::drop_treat);
        }
        CMD_ADD_RANDOM => add_pet(fastrand::usize(..names.len().max(1))),
        command if command >= CMD_ADD_BASE => add_pet(command - CMD_ADD_BASE),
        CMD_CLICK_THROUGH => {
            let on = !click_through;
            with_app(|app| app.set_click_through(on));
            apply_click_through(hwnd, on, on);
        }
        CMD_RANDOM => {
            with_app(App::select_random);
        }
        command if command >= CMD_PET_BASE => {
            if let Some(Err(e)) = with_app(|app| app.select_pet(command - CMD_PET_BASE)) {
                logfile::write(&e);
                show_message(&format!("Could not load that pet.\n\n{e}"), MB_ICONWARNING);
            }
        }
        _ => {}
    }
    with_app(App::resume);
}

fn append(
    menu: HMENU,
    flags: windows::Win32::UI::WindowsAndMessaging::MENU_ITEM_FLAGS,
    id: usize,
    text: &HSTRING,
) {
    // SAFETY: `menu` is a live menu; Windows copies the text.
    unsafe {
        let _ = AppendMenuW(menu, flags, id, text);
    }
}

/// Makes the pet ignore the mouse or take clicks again. While it ignores the mouse, its menu
/// is on a notification-area icon; `announce` also says so in a notification.
fn apply_click_through(hwnd: HWND, on: bool, announce: bool) {
    window::set_click_through(hwnd, on);
    if on {
        tray::show(hwnd, announce);
    } else {
        tray::hide(hwnd);
    }
}

fn open_settings(hwnd: HWND) {
    let Some(form) = with_app(|app| {
        let (pets, current_pet) = app.pet_choices();
        let (monitors, pet_point) = app.monitor_view();
        settings_window::Form {
            settings: app.settings().clone(),
            pets,
            current_pet,
            monitors,
            pet_point,
        }
    }) else {
        return;
    };
    settings_window::open(
        &form,
        settings_window::Handlers {
            save: Rc::new(move |settings| {
                let was = with_app(|app| app.settings().click_through).unwrap_or(false);
                let result = with_app(|app| app.apply_settings(settings))
                    .unwrap_or_else(|| Err("The app is busy. Try again.".into()));
                let now = with_app(|app| app.settings().click_through).unwrap_or(was);
                if now != was {
                    apply_click_through(hwnd, now, now);
                }
                result
            }),
            open_folder: Rc::new(|| {
                if let Some(dir) = with_app(|app| app.pets_dir().to_path_buf()) {
                    open_folder(&dir);
                }
            }),
            check_now: Rc::new(update_ui::check_now),
            identify: Rc::new(identify::show),
            open_github: Rc::new(open_github),
            about: Rc::new(open_about),
            reload: Rc::new(|| {
                let Some((problems, (pets, _))) = with_app(|app| (app.reload(), app.pet_choices()))
                else {
                    return Vec::new();
                };
                report_problems(&problems);
                pets
            }),
        },
    );
}

/// Starts another copy of the app showing the pet at `index` of the menu list.
fn add_pet(index: usize) {
    let Some(id) =
        with_app(|app| app.pet_choices().0.get(index).map(|(id, _)| id.clone())).flatten()
    else {
        return;
    };
    let started = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(["--new", "--pet", &id])
            .spawn()
    });
    if let Err(e) = started {
        let message = format!("Could not start another pet: {e}");
        logfile::write(&message);
        show_message(&message, MB_ICONWARNING);
    }
}

fn open_about() {
    about::open(open_github);
}

fn open_github() {
    open_url(updater::REPOSITORY_URL);
}

fn open_url(url: &str) {
    // SAFETY: opens the address in the default browser; the string outlives the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(url),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn open_folder(dir: &std::path::Path) {
    // SAFETY: opens the folder in Explorer; all strings outlive the call.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(dir.as_os_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

/// Lists pets that could not be loaded. They are skipped; the app keeps running.
fn report_problems(problems: &[String]) {
    if problems.is_empty() {
        return;
    }
    let message = format!(
        "Some pets could not be loaded and were skipped:\n\n{}\n\nFix the files, then choose \"Reload pets\" in Settings.",
        problems.join("\n")
    );
    show_message(&message, MB_ICONWARNING);
}

fn show_message(message: &str, icon: MESSAGEBOX_STYLE) {
    // SAFETY: modal message box with no owner.
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("DesktopPet"),
            MB_OK | icon,
        );
    }
}
