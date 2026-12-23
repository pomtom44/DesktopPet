//! When to check for updates, and what the user sees: the "update available" prompt,
//! error messages for manual checks, and the restart after installing.
//!
//! Network work runs on background threads. Each thread posts one message back to the pet
//! window ([`WM_CHECK_DONE`] or [`WM_INSTALL_DONE`]) carrying a boxed result.

use std::cell::Cell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Controls::{
    TASKDIALOG_BUTTON, TASKDIALOG_FLAGS, TASKDIALOGCONFIG, TASKDIALOGCONFIG_0, TD_INFORMATION_ICON,
    TDF_ALLOW_DIALOG_CANCELLATION, TaskDialogIndirect,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyWindow, IDYES, MB_ICONINFORMATION, MB_ICONWARNING, MB_YESNO, MessageBoxW, PostMessageW,
    WM_APP,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::logfile;
use crate::updater::{self, CURRENT_VERSION, Update};

/// A finished check. `lparam` holds a `Box<CheckDone>`.
pub const WM_CHECK_DONE: u32 = WM_APP + 1;
/// A finished install. `lparam` holds a `Box<Result<PathBuf, String>>`: the EXE to start.
pub const WM_INSTALL_DONE: u32 = WM_APP + 2;

/// First automatic check after launch, so startup stays quick.
const FIRST_CHECK_DELAY: Duration = Duration::from_secs(30);

const BUTTON_UPDATE: i32 = 100;
const BUTTON_LATER: i32 = 101;
const BUTTON_SKIP: i32 = 102;

pub struct CheckDone {
    manual: bool,
    result: Result<Option<Update>, String>,
}

thread_local! {
    static WINDOW: Cell<isize> = const { Cell::new(0) };
    static LAUNCHED: Cell<Option<Instant>> = const { Cell::new(None) };
    static LAST_CHECK: Cell<Option<Instant>> = const { Cell::new(None) };
    static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn window() -> HWND {
    HWND(WINDOW.get() as *mut _)
}

/// Remembers the pet window, which receives results, and the launch time.
pub fn init(hwnd: HWND) {
    WINDOW.set(hwnd.0 as isize);
    LAUNCHED.set(Some(Instant::now()));
}

/// Called every minute. Starts an automatic check when one is due.
pub fn on_timer() {
    let Some((auto_update, hours, _)) = crate::with_app(|app| app.update_prefs()) else {
        return;
    };
    if !auto_update || BUSY.get() {
        return;
    }
    let due = match (LAST_CHECK.get(), LAUNCHED.get()) {
        (Some(last), _) => last.elapsed() >= Duration::from_secs(hours * 3600),
        (None, Some(launched)) => launched.elapsed() >= FIRST_CHECK_DELAY,
        (None, None) => false,
    };
    if due {
        start_check(false);
    }
}

/// "Check now" in the Settings window. Always reports the result, and ignores a skipped
/// version.
pub fn check_now() {
    if BUSY.get() {
        message("An update check is already running.", false);
        return;
    }
    start_check(true);
}

fn start_check(manual: bool) {
    BUSY.set(true);
    LAST_CHECK.set(Some(Instant::now()));
    let hwnd = WINDOW.get();
    std::thread::spawn(move || {
        let done = Box::new(CheckDone {
            manual,
            result: updater::check(),
        });
        post(hwnd, WM_CHECK_DONE, Box::into_raw(done) as isize);
    });
}

fn post(hwnd: isize, msg: u32, payload: isize) {
    // SAFETY: posts to the pet window; the receiver takes ownership of the boxed payload.
    unsafe {
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), msg, WPARAM(0), LPARAM(payload));
    }
}

/// Handles [`WM_CHECK_DONE`].
///
/// # Safety
/// `lparam` must be the `Box<CheckDone>` posted by [`start_check`].
pub unsafe fn on_check_done(lparam: LPARAM) {
    // SAFETY: guaranteed by the caller.
    let done = unsafe { Box::from_raw(lparam.0 as *mut CheckDone) };
    BUSY.set(false);
    match done.result {
        Err(e) => {
            logfile::write(&format!("Update check failed: {e}"));
            if done.manual {
                message(&format!("Could not check for updates.\n\n{e}"), true);
            }
        }
        Ok(None) => {
            logfile::write("Update check: no newer version");
            if done.manual {
                message(
                    &format!("You have the latest version ({CURRENT_VERSION})."),
                    false,
                );
            }
        }
        Ok(Some(update)) => {
            logfile::write(&format!(
                "Update check: version {} available",
                update.version
            ));
            let skipped = crate::with_app(|app| app.update_prefs().2).flatten();
            if !done.manual && skipped.as_deref() == Some(update.version.as_str()) {
                return;
            }
            match ask(&update) {
                BUTTON_UPDATE => start_install(update),
                BUTTON_SKIP => {
                    crate::with_app(|app| app.skip_version(update.version.clone()));
                }
                _ => {}
            }
        }
    }
}

/// Asks whether to install. Returns the chosen button.
fn ask(update: &Update) -> i32 {
    let title = w!("DesktopPet update");
    let instruction = HSTRING::from(format!("DesktopPet {} is available", update.version));
    let content = HSTRING::from(format!(
        "You have version {CURRENT_VERSION}.\n\nUpdating downloads the new DesktopPet.exe from GitHub, checks it, and restarts the pet. Your pets and settings stay as they are."
    ));
    let buttons = [
        TASKDIALOG_BUTTON {
            nButtonID: BUTTON_UPDATE,
            pszButtonText: w!("Update now"),
        },
        TASKDIALOG_BUTTON {
            nButtonID: BUTTON_LATER,
            pszButtonText: w!("Later"),
        },
        TASKDIALOG_BUTTON {
            nButtonID: BUTTON_SKIP,
            pszButtonText: w!("Skip this version"),
        },
    ];
    let config = TASKDIALOGCONFIG {
        cbSize: size_of::<TASKDIALOGCONFIG>() as u32,
        dwFlags: TASKDIALOG_FLAGS(TDF_ALLOW_DIALOG_CANCELLATION.0),
        pszWindowTitle: title,
        Anonymous1: TASKDIALOGCONFIG_0 {
            pszMainIcon: TD_INFORMATION_ICON,
        },
        pszMainInstruction: PCWSTR(instruction.as_ptr()),
        pszContent: PCWSTR(content.as_ptr()),
        cButtons: buttons.len() as u32,
        pButtons: buttons.as_ptr(),
        nDefaultButton: BUTTON_UPDATE,
        ..Default::default()
    };
    let mut pressed = BUTTON_LATER;
    // SAFETY: `config` and everything it points to live until the dialog closes.
    let shown =
        unsafe { TaskDialogIndirect(&raw const config, Some(&raw mut pressed), None, None) };
    if shown.is_ok() {
        return pressed;
    }
    // Fallback without the task dialog: a plain Yes/No question.
    let text = HSTRING::from(format!(
        "DesktopPet {} is available. You have version {CURRENT_VERSION}.\n\nUpdate now? The pet restarts; your pets and settings stay.",
        update.version
    ));
    // SAFETY: modal message box with no owner.
    let answer = unsafe { MessageBoxW(None, &text, title, MB_YESNO | MB_ICONINFORMATION) };
    if answer == IDYES {
        BUTTON_UPDATE
    } else {
        BUTTON_LATER
    }
}

fn start_install(update: Update) {
    let Ok(exe) = std::env::current_exe() else {
        message("Could not find DesktopPet.exe to update.", true);
        return;
    };
    BUSY.set(true);
    let hwnd = WINDOW.get();
    std::thread::spawn(move || {
        // The path is taken before the swap: afterwards it names the new EXE.
        let result: Box<Result<PathBuf, String>> =
            Box::new(updater::install(&update, &exe).map(|()| exe));
        post(hwnd, WM_INSTALL_DONE, Box::into_raw(result) as isize);
    });
}

/// Handles [`WM_INSTALL_DONE`]: starts the new version and closes this one.
///
/// # Safety
/// `lparam` must be the `Box<Result<PathBuf, String>>` posted by [`start_install`].
pub unsafe fn on_install_done(lparam: LPARAM) {
    // SAFETY: guaranteed by the caller.
    let result = unsafe { Box::from_raw(lparam.0 as *mut Result<PathBuf, String>) };
    BUSY.set(false);
    let exe = match *result {
        Ok(exe) => exe,
        Err(e) => {
            logfile::write(&format!("Update failed: {e}"));
            message(&format!("The update did not install.\n\n{e}"), true);
            return;
        }
    };
    logfile::write("Update installed; restarting");
    let started = std::process::Command::new(&exe).spawn();
    if let Err(e) = started {
        logfile::write(&format!("Could not start the new version: {e}"));
        message(
            "The update is installed. Start DesktopPet again to use the new version.",
            false,
        );
    }
    // SAFETY: closing the pet window ends this process's message loop.
    unsafe {
        let _ = DestroyWindow(window());
    }
}

fn message(text: &str, warning: bool) {
    let icon = if warning {
        MB_ICONWARNING
    } else {
        MB_ICONINFORMATION
    };
    // SAFETY: modal message box with no owner.
    unsafe {
        MessageBoxW(None, &HSTRING::from(text), w!("DesktopPet update"), icon);
    }
}
