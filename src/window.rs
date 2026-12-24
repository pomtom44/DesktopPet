//! The pet's window: borderless, always on top, per-pixel alpha via `UpdateLayeredWindow`.
//!
//! Fully transparent pixels let mouse clicks through to whatever is behind the pet.

use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, HBITMAP, HDC,
    HGDIOBJ, SelectObject,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowExW,
    GWL_EXSTYLE, GetWindowLongPtrW, GetWindowRect, HWND_TOPMOST, IDC_ARROW, IsWindowVisible,
    LoadCursorW, RegisterClassW, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW,
    SetWindowLongPtrW, SetWindowPos, ULW_ALPHA, UpdateLayeredWindow, WNDCLASSW, WNDPROC,
    WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Error, PCWSTR, Result, w};

use crate::monitors::Edge;
use crate::pet::{Facing, Pose};
use crate::sprite::{Animation, Frame};

/// Window class of every pet window. Other running pets are found by it.
const CLASS_NAME: PCWSTR = w!("DesktopPetWindow");
/// Window class of small pictures that ignore the mouse, such as treats.
const PROP_CLASS_NAME: PCWSTR = w!("DesktopPetProp");

/// A picture drawn in code: top-down rows of premultiplied BGRA pixels.
pub struct Image {
    pub width: i32,
    pub height: i32,
    pub pixels: Vec<u8>,
}

/// A picture drawn over the pet, such as a heart. `x` and `y` place its top-left corner
/// relative to the middle of the pet's feet; negative `y` is above them.
pub struct Overlay<'a> {
    pub image: &'a Image,
    pub x: i32,
    pub y: i32,
    /// 0 is invisible, 1 fully drawn.
    pub alpha: f32,
}

/// How the pet is drawn this frame, beyond its animation.
pub struct Look<'a> {
    /// Width and height as a share of normal, around the middle of its feet.
    pub scale: (f32, f32),
    /// Shift in pixels, for a sway.
    pub offset: (i32, i32),
    pub overlays: Vec<Overlay<'a>>,
}

impl Look<'_> {
    #[cfg(test)]
    pub const PLAIN: Look<'static> = Look {
        scale: (1.0, 1.0),
        offset: (0, 0),
        overlays: Vec::new(),
    };

    fn is_unscaled(&self) -> bool {
        (self.scale.0 - 1.0).abs() < 0.01 && (self.scale.1 - 1.0).abs() < 0.01
    }
}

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

/// The screen rectangle `(left, top, right, bottom)` of each other visible pet window.
pub fn other_pet_rects(own: HWND) -> Vec<(i32, i32, i32, i32)> {
    other_pets(own)
        .into_iter()
        .filter_map(|hwnd| {
            let mut rect = RECT::default();
            // SAFETY: reads the position of a window that exists now; a failure is skipped.
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() {
                    return None;
                }
                GetWindowRect(hwnd, &raw mut rect).ok()?;
            }
            Some((rect.left, rect.top, rect.right, rect.bottom))
        })
        .collect()
}

unsafe extern "system" fn prop_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: default handling for a window with no behaviour of its own.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// A small always-on-top picture that the mouse passes through, such as a treat. The window
/// closes when this is dropped.
pub struct Prop {
    hwnd: HWND,
}

impl Prop {
    /// Shows `image` with its top-left corner at `(x, y)`.
    pub fn new(image: &Image, x: i32, y: i32) -> Result<Self> {
        // SAFETY: plain Win32 calls with valid, static arguments.
        let hwnd = unsafe {
            let instance = GetModuleHandleW(None)?;
            let class = WNDCLASSW {
                lpfnWndProc: Some(prop_proc),
                hInstance: instance.into(),
                lpszClassName: PROP_CLASS_NAME,
                ..Default::default()
            };
            // Fails harmlessly when already registered for an earlier prop.
            RegisterClassW(&raw const class);
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TOPMOST
                    | WS_EX_TOOLWINDOW
                    | WS_EX_NOACTIVATE
                    | WS_EX_TRANSPARENT,
                PROP_CLASS_NAME,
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
            )?
        };
        let prop = Self { hwnd };
        push_pixels(hwnd, (x, y), image)?;
        prop.move_to(x, y);
        Ok(prop)
    }

    /// Moves the picture's top-left corner to `(x, y)` and keeps it on top.
    pub fn move_to(&self, x: i32, y: i32) {
        // SAFETY: moves our own window.
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
    }
}

impl Drop for Prop {
    fn drop(&mut self) {
        // SAFETY: closes our own window.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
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
    /// The same frames as pixels, for drawing squashed or with overlays:
    /// right, left, climb right, climb left.
    animations: [Animation; 4],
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
            animations: [
                poses.right.clone(),
                poses.left.clone(),
                poses.climb_right.clone(),
                poses.climb_left.clone(),
            ],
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

    /// Moves the window so the pet's top-left corner is at (`x`, `y`) and shows `frame` in
    /// the given pose, drawn as `look` says.
    pub fn present(
        &self,
        hwnd: HWND,
        (x, y): (i32, i32),
        pose: Pose,
        frame: usize,
        look: &Look,
    ) -> Result<()> {
        let (bitmaps, cx, cy, index) = match pose {
            Pose::Walk(Facing::Right) => (&self.right, self.width, self.height, 0),
            Pose::Walk(Facing::Left) => (&self.left, self.width, self.height, 1),
            Pose::Climb(Edge::Right) => (&self.climb_right, self.height, self.width, 2),
            Pose::Climb(Edge::Left) => (&self.climb_left, self.height, self.width, 3),
        };
        let (x, y) = (x + look.offset.0, y + look.offset.1);
        if !look.is_unscaled() || !look.overlays.is_empty() {
            let frames = &self.animations[index].frames;
            let (image, left, top) = compose(&frames[frame % frames.len()], look);
            // The middle of the pet's feet stays where it is unscaled.
            let anchor = (x + cx / 2, y + cy);
            return push_pixels(hwnd, (anchor.0 + left, anchor.1 + top), &image);
        }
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

/// Draws `frame` scaled as `look` says, with its overlays. Returns the picture and where its
/// top-left corner is relative to the middle of the pet's feet.
fn compose(frame: &Frame, look: &Look) -> (Image, i32, i32) {
    let (w, h) = (frame.width as i32, frame.height as i32);
    let sw = ((w as f32 * look.scale.0).round() as i32).max(1);
    let sh = ((h as f32 * look.scale.1).round() as i32).max(1);
    // Bounds relative to the middle of the feet.
    let (mut left, mut top, mut right, mut bottom) = (-sw / 2, -sh, sw - sw / 2, 0);
    for overlay in &look.overlays {
        left = left.min(overlay.x);
        top = top.min(overlay.y);
        right = right.max(overlay.x + overlay.image.width);
        bottom = bottom.max(overlay.y + overlay.image.height);
    }
    let (cw, ch) = (right - left, bottom - top);
    let mut pixels = vec![0u8; (cw * ch * 4) as usize];

    // The pet, nearest-neighbour scaled, so pixel art stays sharp.
    let (ox, oy) = (-sw / 2 - left, -sh - top);
    for ty in 0..sh {
        let sy = (ty * h / sh) as usize;
        for tx in 0..sw {
            let sx = (tx * w / sw) as usize;
            let from = (sy * w as usize + sx) * 4;
            let to = (((oy + ty) * cw + ox + tx) * 4) as usize;
            pixels[to..to + 4].copy_from_slice(&frame.pixels[from..from + 4]);
        }
    }
    for overlay in &look.overlays {
        let alpha = overlay.alpha.clamp(0.0, 1.0);
        let image = overlay.image;
        for ty in 0..image.height {
            for tx in 0..image.width {
                let from = ((ty * image.width + tx) * 4) as usize;
                let to = (((overlay.y - top + ty) * cw + overlay.x - left + tx) * 4) as usize;
                let src_a = f32::from(image.pixels[from + 3]) * alpha / 255.0;
                for c in 0..4 {
                    let src = f32::from(image.pixels[from + c]) * alpha;
                    let dst = f32::from(pixels[to + c]);
                    pixels[to + c] = (src + dst * (1.0 - src_a)).round().min(255.0) as u8;
                }
            }
        }
    }
    (
        Image {
            width: cw,
            height: ch,
            pixels,
        },
        left,
        top,
    )
}

/// Shows `image` in the layered window `hwnd` with its top-left corner at `position`.
fn push_pixels(hwnd: HWND, (x, y): (i32, i32), image: &Image) -> Result<()> {
    // SAFETY: a memory DC and bitmap made, used and freed here; pointers are to locals.
    unsafe {
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(Error::from_thread());
        }
        let result = (|| {
            let bitmap = create_dib(dc, image.width, image.height, &image.pixels)?;
            let original = SelectObject(dc, bitmap.into());
            let position = POINT { x, y };
            let size = SIZE {
                cx: image.width,
                cy: image.height,
            };
            let source = POINT::default();
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let shown = UpdateLayeredWindow(
                hwnd,
                None,
                Some(&raw const position),
                Some(&raw const size),
                Some(dc),
                Some(&raw const source),
                COLORREF(0),
                Some(&raw const blend),
                ULW_ALPHA,
            );
            SelectObject(dc, original);
            let _ = DeleteObject(bitmap.into());
            shown
        })();
        let _ = DeleteDC(dc);
        result
    }
}

/// Copies a frame into a new top-down 32-bit DIB section.
fn create_bitmap(dc: HDC, frame: &Frame) -> Result<HBITMAP> {
    create_dib(dc, frame.width as i32, frame.height as i32, &frame.pixels)
}

/// Copies `pixels`, `width` x `height` premultiplied BGRA, into a new top-down 32-bit DIB.
fn create_dib(dc: HDC, width: i32, height: i32, pixels: &[u8]) -> Result<HBITMAP> {
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // negative = top-down rows
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut bits: *mut c_void = std::ptr::null_mut();
    // SAFETY: `info` describes a width x height 32 bpp bitmap, so `bits` points to exactly
    // `pixels.len()` bytes once the call succeeds.
    unsafe {
        let bitmap = CreateDIBSection(
            Some(dc),
            &raw const info,
            DIB_RGB_COLORS,
            &raw mut bits,
            None,
            0,
        )?;
        std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u8>(), pixels.len());
        Ok(bitmap)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> Frame {
        Frame {
            width,
            height,
            pixels: vec![255; (width * height * 4) as usize],
            delay: std::time::Duration::from_millis(100),
        }
    }

    #[test]
    fn squash_keeps_the_feet_in_place() {
        let look = Look {
            scale: (1.5, 0.5),
            ..Look::PLAIN
        };
        let (image, left, top) = compose(&frame(10, 20), &look);
        assert_eq!((image.width, image.height), (15, 10));
        assert_eq!(
            (left, top),
            (-7, -10),
            "centered on the feet, standing on them"
        );
    }

    #[test]
    fn overlays_grow_the_picture_and_blend() {
        let heart = Image {
            width: 2,
            height: 2,
            pixels: vec![
                0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255, 0, 0, 255, 255,
            ],
        };
        let look = Look {
            overlays: vec![Overlay {
                image: &heart,
                x: -1,
                y: -30,
                alpha: 0.5,
            }],
            ..Look::PLAIN
        };
        let (image, _, top) = compose(&frame(10, 20), &look);
        assert_eq!(top, -30);
        assert_eq!(image.height, 30);
        // Half-faded red over empty space, at x = -1 from the middle (column 4): premultiplied,
        // so half red and half alpha.
        let at = |x: i32, y: i32| &image.pixels[((y * image.width + x) * 4) as usize..][..4];
        assert_eq!(at(4, 0), &[0, 0, 128, 128]);
        assert_eq!(
            at(0, 29),
            &[255, 255, 255, 255],
            "the pet is still drawn below"
        );
    }
}
