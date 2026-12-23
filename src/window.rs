//! The pet's window: borderless, always on top, per-pixel alpha via `UpdateLayeredWindow`.
//!
//! Fully transparent pixels let mouse clicks through to whatever is behind the pet.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, POINT, SIZE};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, FindWindowExW, GWL_EXSTYLE, GetWindowLongPtrW,
    HWND_TOPMOST, IDC_ARROW, LoadCursorW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
    SetWindowLongPtrW, SetWindowPos, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WNDPROC,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Error, PCWSTR, Result, w};

use crate::monitors::Edge;
use crate::pet::{Facing, Pose};
use crate::sprite::{Animation, Frame};

/// Window class of every pet window. Other running pets are found by it.
const CLASS_NAME: PCWSTR = w!("DesktopPetWindow");

/// Registers the window class and creates the (still hidden) pet window.
pub fn create(wndproc: WNDPROC) -> Result<HWND> {
    // SAFETY: plain Win32 calls with valid, static arguments.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class_name = CLASS_NAME;
        let class = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: wndproc,
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpszClassName: class_name,
            ..Default::default()
        };
        if RegisterClassW(&raw const class) == 0 {
            return Err(Error::from_thread());
        }

        CreateWindowExW(
            // Tool window: no taskbar button. No-activate: never steals focus.
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class_name,
            w!("DesktopPet"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
}

/// The windows of every other running pet (one per running copy of the app).
pub fn other_pets(own: HWND) -> Vec<HWND> {
    let mut found = Vec::new();
    let mut after = None;
    // SAFETY: walks top-level windows of our class; each call starts after the last match.
    while let Ok(hwnd) = unsafe { FindWindowExW(None, after, CLASS_NAME, None) } {
        if hwnd != own {
            found.push(hwnd);
        }
        after = Some(hwnd);
    }
    found
}

/// Makes the window ignore the mouse (`true`), so clicks go to whatever is behind it, or
/// take clicks again (`false`).
pub fn set_click_through(hwnd: HWND, on: bool) {
    let flag = WS_EX_TRANSPARENT.0 as isize;
    // SAFETY: reads and changes the extended style of our own window.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let new = if on { style | flag } else { style & !flag };
        if new != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, new);
        }
    }
}

/// Puts the window back on top of other topmost windows, such as the taskbar.
pub fn raise(hwnd: HWND) {
    // SAFETY: `hwnd` is our live window.
    unsafe {
        let _ = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

/// The animations for every pose: walking right and left, and climbing a wall on the
/// right and on the left.
pub struct Poses<'a> {
    pub right: &'a Animation,
    pub left: &'a Animation,
    pub climb_right: &'a Animation,
    pub climb_left: &'a Animation,
}

/// GDI bitmaps for every frame of every pose, ready to blit to the window.
pub struct Surface {
    dc: HDC,
    original: HGDIOBJ,
    right: Vec<HBITMAP>,
    left: Vec<HBITMAP>,
    climb_right: Vec<HBITMAP>,
    climb_left: Vec<HBITMAP>,
    /// Walking size; climbing swaps width and height.
    width: i32,
    height: i32,
}

impl Surface {
    pub fn new(poses: &Poses) -> Result<Self> {
        // SAFETY: creates a memory DC compatible with the screen.
        let dc = unsafe { CreateCompatibleDC(None) };
        if dc.is_invalid() {
            return Err(Error::from_thread());
        }
        let mut surface = Self {
            dc,
            original: HGDIOBJ::default(),
            right: Vec::new(),
            left: Vec::new(),
            climb_right: Vec::new(),
            climb_left: Vec::new(),
            width: poses.right.width() as i32,
            height: poses.right.height() as i32,
        };
        let bitmaps = |animation: &Animation| -> Result<Vec<HBITMAP>> {
            animation
                .frames
                .iter()
                .map(|f| create_bitmap(dc, f))
                .collect()
        };
        // On error, `Drop` frees whatever was created so far.
        surface.right = bitmaps(poses.right)?;
        surface.left = bitmaps(poses.left)?;
        surface.climb_right = bitmaps(poses.climb_right)?;
        surface.climb_left = bitmaps(poses.climb_left)?;
        // SAFETY: selects a bitmap we own; the returned original is restored in `Drop`.
        surface.original = unsafe { SelectObject(dc, surface.right[0].into()) };
        Ok(surface)
    }

    /// Moves the window to (`x`, `y`) and shows `frame` in the given pose.
    pub fn present(&self, hwnd: HWND, x: i32, y: i32, pose: Pose, frame: usize) -> Result<()> {
        let (bitmaps, cx, cy) = match pose {
            Pose::Walk(Facing::Right) => (&self.right, self.width, self.height),
            Pose::Walk(Facing::Left) => (&self.left, self.width, self.height),
            Pose::Climb(Edge::Right) => (&self.climb_right, self.height, self.width),
            Pose::Climb(Edge::Left) => (&self.climb_left, self.height, self.width),
        };
        let position = POINT { x, y };
        let size = SIZE { cx, cy };
        let source = POINT::default();
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        // SAFETY: the DC and bitmaps live as long as `self`; all pointers are to locals.
        unsafe {
            SelectObject(self.dc, bitmaps[frame % bitmaps.len()].into());
            UpdateLayeredWindow(
                hwnd,
                None,
                Some(&raw const position),
                Some(&raw const size),
                Some(self.dc),
                Some(&raw const source),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            )
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: restores the DC's original bitmap before deleting ours, then frees the DC.
        unsafe {
            if !self.original.is_invalid() {
                SelectObject(self.dc, self.original);
            }
            let all = self
                .right
                .drain(..)
                .chain(self.left.drain(..))
                .chain(self.climb_right.drain(..))
                .chain(self.climb_left.drain(..));
            for bitmap in all {
                let _ = DeleteObject(bitmap.into());
            }
            let _ = DeleteDC(self.dc);
        }
    }
}

/// Copies a frame into a new top-down 32-bit DIB section.
fn create_bitmap(dc: HDC, frame: &Frame) -> Result<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: frame.width as i32,
            biHeight: -(frame.height as i32), // negative = top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a width x height 32 bpp bitmap, so `bits` points to exactly
    // `frame.pixels.len()` bytes once the call succeeds.
    unsafe {
        let bitmap = CreateDIBSection(
            Some(dc),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )?;
        std::ptr::copy_nonoverlapping(frame.pixels.as_ptr(), bits.cast::<u8>(), frame.pixels.len());
        Ok(bitmap)
    }
}
