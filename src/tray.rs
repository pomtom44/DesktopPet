//! Notification-area icon, shown while the pet ignores the mouse (click-through), so its
//! menu can still be reached. Clicking the icon opens the same menu as right-clicking the pet.

use std::cell::Cell;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, HICON, IDI_APPLICATION, IMAGE_ICON, LR_SHARED, LoadIconW, LoadImageW,
    RegisterWindowMessageW, SM_CXSMICON, SM_CYSMICON, WM_APP,
};
use windows::core::{PCWSTR, w};

/// Sent to the pet window when the user clicks the icon. `lparam` is the mouse message.
pub const WM_TRAY: u32 = WM_APP + 3;

/// The EXE's icon resource (see `build.rs`).
const ICON_RESOURCE: u16 = 1;
const TIP: &str = "DesktopPet: ignoring the mouse. Click for the menu.";
const INFO_TITLE: &str = "DesktopPet ignores the mouse";
const INFO: &str = "Clicks now go through the pet. Click this icon for its menu, and choose \
Click-through again to turn it off.";

thread_local! {
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
}

/// The message Explorer sends when the taskbar is created again, for example after Explorer
/// restarts. Icons must then be added again.
pub fn taskbar_created() -> u32 {
    TASKBAR_CREATED.with(|id| {
        if id.get() == 0 {
            // SAFETY: registers (or looks up) a system-wide message name.
            id.set(unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) });
        }
        id.get()
    })
}

fn copy_text(target: &mut [u16], text: &str) {
    let mut len = 0;
    for (slot, unit) in target.iter_mut().zip(text.encode_utf16()) {
        *slot = unit;
        len += 1;
    }
    let end = len.min(target.len() - 1);
    target[end] = 0;
}

fn icon() -> HICON {
    // SAFETY: loads our own icon resource at the small icon size; shared icons need no cleanup.
    unsafe {
        let instance = GetModuleHandleW(None).ok().map(Into::into);
        LoadImageW(
            instance,
            PCWSTR(ICON_RESOURCE as usize as *const u16),
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        )
        .map(|handle| HICON(handle.0))
        .or_else(|_| LoadIconW(None, IDI_APPLICATION))
        .unwrap_or_default()
    }
}

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut data = NOTIFYICONDATAW {
        cbSize: size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: 1,
        uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon(),
        ..Default::default()
    };
    copy_text(&mut data.szTip, TIP);
    data
}

/// Shows the icon. With `announce`, also shows a notification saying where the menu went.
pub fn show(hwnd: HWND, announce: bool) {
    let mut data = data(hwnd);
    if announce {
        data.uFlags |= NIF_INFO;
        data.dwInfoFlags = NIIF_INFO;
        copy_text(&mut data.szInfoTitle, INFO_TITLE);
        copy_text(&mut data.szInfo, INFO);
    }
    let message = if SHOWN.get() { NIM_MODIFY } else { NIM_ADD };
    // SAFETY: `data` describes an icon of our own window.
    if unsafe { Shell_NotifyIconW(message, &raw const data) }.as_bool() {
        SHOWN.set(true);
    }
}

/// Removes the icon, if shown.
pub fn hide(hwnd: HWND) {
    if !SHOWN.get() {
        return;
    }
    let data = data(hwnd);
    // SAFETY: removes our own window's icon.
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &raw const data);
    }
    SHOWN.set(false);
}

/// Adds the icon again after the taskbar was recreated, if it was shown.
pub fn restore(hwnd: HWND, wanted: bool) {
    if wanted {
        SHOWN.set(false);
        show(hwnd, false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cut_and_ended() {
        let mut buffer = [7u16; 4];
        copy_text(&mut buffer, "ab");
        assert_eq!(buffer[..3], [u16::from(b'a'), u16::from(b'b'), 0]);
        copy_text(&mut buffer, "abcdef");
        assert_eq!(buffer[3], 0, "always ends with NUL");
    }

    #[test]
    fn texts_fit_their_fields() {
        let data = NOTIFYICONDATAW::default();
        assert!(TIP.encode_utf16().count() < data.szTip.len());
        assert!(INFO.encode_utf16().count() < data.szInfo.len());
        assert!(INFO_TITLE.encode_utf16().count() < data.szInfoTitle.len());
    }
}
