//! "Identify": shows each monitor's display number in a large box on that monitor for a
//! few seconds, so the monitor picture in Settings can be matched to the real screens.

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DT_CENTER, DT_SINGLELINE, DT_VCENTER, DeleteObject,
    DrawTextW, EndPaint, FW_SEMIBOLD, FillRect, HGDIOBJ, PAINTSTRUCT, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetClientRect,
    GetWindowLongPtrW, IDC_ARROW, KillTimer, LoadCursorW, RegisterClassW, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WM_DESTROY, WM_LBUTTONDOWN, WM_PAINT, WM_TIMER, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{PCWSTR, w};

use crate::monitors::Layout;

const CLASS_NAME: PCWSTR = w!("DesktopPetIdentify");
const CLOSE_TIMER: usize = 1;
const SHOW_MS: u32 = 3000;
/// Box size and distance from the monitor's top-left corner, at 96 DPI.
const BOX: i32 = 150;
const MARGIN: i32 = 40;

thread_local! {
    /// Boxes on screen now, closed early if Identify is pressed again.
    static OPEN: RefCell<Vec<HWND>> = const { RefCell::new(Vec::new()) };
}

/// Shows the number boxes. Pressing again restarts them.
pub fn show() {
    close_all();
    let layout = Layout::query();
    for (index, monitor) in layout.monitors.iter().enumerate() {
        if let Some(hwnd) = create(
            monitor.number(index),
            monitor.bounds.left,
            monitor.bounds.top,
        ) {
            OPEN.with_borrow_mut(|open| open.push(hwnd));
        }
    }
}

fn close_all() {
    let open = OPEN.with_borrow_mut(std::mem::take);
    for hwnd in open {
        // SAFETY: destroys a box we created; a box already gone just fails.
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn create(number: u32, left: i32, top: i32) -> Option<HWND> {
    // SAFETY: Win32 window creation on the UI thread with static strings.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // Fails harmlessly when already registered.
        RegisterClassW(&raw const class);
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            CLASS_NAME,
            w!("DesktopPet display number"),
            WS_POPUP,
            left + MARGIN,
            top + MARGIN,
            BOX,
            BOX,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, number as isize);
        // Created on its monitor, so the window now has that monitor's DPI.
        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let scale = |v: i32| v * dpi / 96;
        let _ = SetWindowPos(
            hwnd,
            None,
            left + scale(MARGIN),
            top + scale(MARGIN),
            scale(BOX),
            scale(BOX),
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), CLOSE_TIMER, SHOW_MS, None);
        Some(hwnd)
    }
}

fn paint(hwnd: HWND) {
    // SAFETY: standard WM_PAINT handling on our own window; every GDI object made here is
    // deleted here.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &raw mut ps);
        let mut rect = RECT::default();
        let _ = GetClientRect(hwnd, &raw mut rect);
        let background = CreateSolidBrush(COLORREF(0x0020_2020));
        FillRect(dc, &raw const rect, background);
        let _ = DeleteObject(background.into());

        let dpi = GetDpiForWindow(hwnd).max(96) as i32;
        let font = CreateFontW(
            -(110 * dpi / 96),
            0,
            0,
            0,
            FW_SEMIBOLD.0 as i32,
            0,
            0,
            0,
            windows::Win32::Graphics::Gdi::DEFAULT_CHARSET,
            windows::Win32::Graphics::Gdi::OUT_DEFAULT_PRECIS,
            windows::Win32::Graphics::Gdi::CLIP_DEFAULT_PRECIS,
            windows::Win32::Graphics::Gdi::CLEARTYPE_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old = SelectObject(dc, HGDIOBJ(font.0));
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        let number = GetWindowLongPtrW(hwnd, GWLP_USERDATA);
        let mut text: Vec<u16> = number.to_string().encode_utf16().collect();
        DrawTextW(
            dc,
            &mut text,
            &raw mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = EndPaint(hwnd, &raw const ps);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        // Closes after the timeout, or when clicked.
        WM_TIMER | WM_LBUTTONDOWN => {
            // SAFETY: closes our own window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            // SAFETY: our own timer on our own window.
            unsafe {
                let _ = KillTimer(Some(hwnd), CLOSE_TIMER);
            }
            OPEN.with(|open| {
                if let Ok(mut open) = open.try_borrow_mut() {
                    open.retain(|&h| h != hwnd);
                }
            });
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
