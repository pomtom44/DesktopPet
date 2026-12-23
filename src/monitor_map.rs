//! The monitor picture in Settings: each monitor drawn to scale where Windows places it.
//! Click a monitor, or press Space on it, to allow or block the pet there.
//!
//! One picture exists at a time, inside the Settings window.

use std::cell::RefCell;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreateHatchBrush, CreatePen,
    CreateSolidBrush, DT_CENTER, DT_END_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DeleteDC,
    DeleteObject, DrawFocusRect, DrawTextW, Ellipse, EndPaint, FillRect, FrameRect, HDC, HFONT,
    HGDIOBJ, HS_BDIAGONAL, InvalidateRect, PAINTSTRUCT, PS_SOLID, SRCCOPY, SelectObject,
    SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    SetFocus, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent, VK_DOWN, VK_LEFT, VK_RIGHT, VK_SPACE,
    VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DLGC_WANTARROWS, DLGC_WANTCHARS, DefWindowProcW, GetClientRect, IDC_HAND, LoadCursorW,
    MB_ICONWARNING, RegisterClassW, SetWindowTextW, WM_DESTROY, WM_ERASEBKGND, WM_GETDLGCODE,
    WM_KEYDOWN, WM_KILLFOCUS, WM_LBUTTONDOWN, WM_MOUSEMOVE, WM_PAINT, WM_SETFOCUS, WNDCLASSW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::monitors::{Monitor, MonitorRef};

pub const CLASS_NAME: PCWSTR = w!("DesktopPetMonitorMap");

const HINT: &str = "Click a monitor to allow or block the pet there.";

const ON_WORK: COLORREF = rgb(0, 120, 215);
const ON_TASKBAR: COLORREF = rgb(0, 70, 130);
const OFF_WORK: COLORREF = rgb(222, 222, 222);
const OFF_HATCH: COLORREF = rgb(170, 170, 170);
const OFF_TASKBAR: COLORREF = rgb(150, 150, 150);
const BORDER: COLORREF = rgb(60, 60, 60);
const PET_MARK: COLORREF = rgb(255, 170, 0);

const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

struct Map {
    hwnd: HWND,
    monitors: Vec<Monitor>,
    /// Point on the floor under the pet, in screen pixels.
    pet_point: Option<(i32, i32)>,
    /// Label under the picture that describes the monitor under the mouse or in focus.
    status: HWND,
    font: HFONT,
    /// Monitor the keyboard acts on.
    focus: usize,
    hover: Option<usize>,
    has_focus: bool,
}

thread_local! {
    static MAP: RefCell<Option<Map>> = const { RefCell::new(None) };
}

/// Registers the window class. Call before creating the control.
pub fn register(instance: windows::Win32::Foundation::HINSTANCE) {
    // SAFETY: registers a class with a static name; fails harmlessly when already registered.
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        RegisterClassW(&raw const class);
    }
}

/// Gives the created control its monitors. `status` is the label that shows details.
pub fn init(
    hwnd: HWND,
    monitors: Vec<Monitor>,
    pet_point: Option<(i32, i32)>,
    status: HWND,
    font: HFONT,
) {
    let focus = monitors.iter().position(|m| m.primary).unwrap_or(0);
    MAP.with_borrow_mut(|map| {
        *map = Some(Map {
            hwnd,
            monitors,
            pet_point,
            status,
            font,
            focus,
            hover: None,
            has_focus: false,
        });
    });
    update_status();
}

/// Each monitor shown, and whether the pet may use it.
pub fn choices() -> Vec<(MonitorRef, bool)> {
    MAP.with_borrow(|map| {
        map.as_ref().map_or_else(Vec::new, |map| {
            map.monitors
                .iter()
                .map(|m| (MonitorRef::of(m), m.enabled))
                .collect()
        })
    })
}

/// Fits the monitors into the client area, keeping their proportions.
struct Projection {
    scale: f32,
    origin: (f32, f32),
    offset: (f32, f32),
}

impl Projection {
    fn new(monitors: &[Monitor], client: RECT, pad: i32) -> Self {
        let left = monitors.iter().map(|m| m.bounds.left).min().unwrap_or(0);
        let top = monitors.iter().map(|m| m.bounds.top).min().unwrap_or(0);
        let right = monitors.iter().map(|m| m.bounds.right).max().unwrap_or(1);
        let bottom = monitors.iter().map(|m| m.bounds.bottom).max().unwrap_or(1);
        let (width, height) = ((right - left).max(1) as f32, (bottom - top).max(1) as f32);
        let avail_w = (client.right - client.left - 2 * pad).max(1) as f32;
        let avail_h = (client.bottom - client.top - 2 * pad).max(1) as f32;
        let scale = (avail_w / width).min(avail_h / height);
        let offset = (
            client.left as f32 + pad as f32 + (avail_w - width * scale) / 2.0,
            client.top as f32 + pad as f32 + (avail_h - height * scale) / 2.0,
        );
        Self {
            scale,
            origin: (left as f32, top as f32),
            offset,
        }
    }

    fn point(&self, x: i32, y: i32) -> (i32, i32) {
        (
            (self.offset.0 + (x as f32 - self.origin.0) * self.scale).round() as i32,
            (self.offset.1 + (y as f32 - self.origin.1) * self.scale).round() as i32,
        )
    }

    fn rect(&self, r: crate::monitors::Rect) -> RECT {
        let (left, top) = self.point(r.left, r.top);
        let (right, bottom) = self.point(r.right, r.bottom);
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }
}

fn client_rect(hwnd: HWND) -> RECT {
    let mut rect = RECT::default();
    // SAFETY: reads our own window's client area into a local.
    unsafe {
        let _ = GetClientRect(hwnd, &raw mut rect);
    }
    rect
}

fn dpi_scale(hwnd: HWND, v: i32) -> i32 {
    // SAFETY: reads the DPI of our own window.
    v * unsafe { GetDpiForWindow(hwnd) }.max(96) as i32 / 96
}

impl Map {
    fn projection(&self) -> Projection {
        Projection::new(
            &self.monitors,
            client_rect(self.hwnd),
            dpi_scale(self.hwnd, 8),
        )
    }

    /// Monitor drawn at client point `(x, y)`.
    fn hit(&self, x: i32, y: i32) -> Option<usize> {
        let projection = self.projection();
        self.monitors.iter().position(|m| {
            let r = projection.rect(m.bounds);
            (r.left..r.right).contains(&x) && (r.top..r.bottom).contains(&y)
        })
    }

    /// Allows or blocks the pet on monitor `index`. The last allowed monitor stays on.
    fn toggle(&mut self, index: usize) -> Result<(), &'static str> {
        let Some(monitor) = self.monitors.get(index) else {
            return Ok(());
        };
        let others_on = self
            .monitors
            .iter()
            .enumerate()
            .any(|(i, m)| i != index && m.enabled);
        if monitor.enabled && !others_on {
            return Err("At least one monitor must stay on.");
        }
        self.monitors[index].enabled = !monitor.enabled;
        Ok(())
    }

    /// The nearest monitor from the focused one in the arrow key's direction.
    fn neighbour(&self, key: u16) -> Option<usize> {
        let center = |m: &Monitor| {
            (
                i64::from(m.bounds.left + m.bounds.right) / 2,
                i64::from(m.bounds.top + m.bounds.bottom) / 2,
            )
        };
        let from = center(self.monitors.get(self.focus)?);
        self.monitors
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != self.focus)
            .filter_map(|(i, m)| {
                let (x, y) = center(m);
                let (dx, dy) = (x - from.0, y - from.1);
                let ahead = match key {
                    k if k == VK_LEFT.0 => dx < 0 && dx.abs() >= dy.abs(),
                    k if k == VK_RIGHT.0 => dx > 0 && dx.abs() >= dy.abs(),
                    k if k == VK_UP.0 => dy < 0 && dy.abs() >= dx.abs(),
                    k if k == VK_DOWN.0 => dy > 0 && dy.abs() >= dx.abs(),
                    _ => false,
                };
                ahead.then_some((i, dx * dx + dy * dy))
            })
            .min_by_key(|&(_, distance)| distance)
            .map(|(i, _)| i)
    }

    fn describe(&self, index: usize) -> String {
        let monitor = &self.monitors[index];
        let number = monitor.number(index);
        let size = format!("{} × {}", monitor.bounds.width(), monitor.bounds.height());
        let primary = self.monitors.iter().position(|m| m.primary);
        let place = match primary {
            Some(p) if p == index => "primary display".to_string(),
            Some(p) => {
                let (here, main) = (monitor.bounds, self.monitors[p].bounds);
                let relation = if here.right <= main.left {
                    "left of"
                } else if here.left >= main.right {
                    "right of"
                } else if here.bottom <= main.top {
                    "above"
                } else if here.top >= main.bottom {
                    "below"
                } else {
                    "next to"
                };
                format!("{relation} Display {}", self.monitors[p].number(p))
            }
            None => String::new(),
        };
        let state = if monitor.enabled {
            "Pet allowed"
        } else {
            "Pet blocked"
        };
        format!("Display {number}: {size}, {place}. {state}.")
    }
}

/// Shows details of the monitor under the mouse, else the focused one, else a hint.
fn update_status() {
    let Some((status, text)) = MAP.with_borrow(|map| {
        let map = map.as_ref()?;
        let index = map.hover.or(map.has_focus.then_some(map.focus));
        let text = index.map_or_else(|| HINT.to_string(), |i| map.describe(i));
        Some((map.status, text))
    }) else {
        return;
    };
    set_status(status, &text);
}

fn set_status(status: HWND, text: &str) {
    // SAFETY: sets the text of the label in the Settings window.
    unsafe {
        let _ = SetWindowTextW(status, &HSTRING::from(text));
    }
}

fn redraw(hwnd: HWND) {
    // SAFETY: asks for a repaint of our own window.
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

fn toggle(index: usize) {
    let result = MAP.with_borrow_mut(|map| {
        let map = map.as_mut()?;
        map.focus = index;
        Some((map.hwnd, map.status, map.toggle(index)))
    });
    match result {
        Some((hwnd, _, Ok(()))) => {
            redraw(hwnd);
            update_status();
        }
        Some((hwnd, status, Err(message))) => {
            redraw(hwnd);
            // SAFETY: plays the warning sound.
            unsafe {
                let _ = MessageBeep(MB_ICONWARNING);
            }
            set_status(status, message);
        }
        None => {}
    }
}

/// Draws a filled rectangle.
fn fill(dc: HDC, rect: &RECT, color: COLORREF) {
    // SAFETY: draws into a valid DC; the brush is deleted here.
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, rect, brush);
        let _ = DeleteObject(brush.into());
    }
}

fn frame(dc: HDC, rect: &RECT, color: COLORREF, width: i32) {
    // SAFETY: draws into a valid DC; the brush is deleted here.
    unsafe {
        let brush = CreateSolidBrush(color);
        for i in 0..width {
            let r = RECT {
                left: rect.left + i,
                top: rect.top + i,
                right: rect.right - i,
                bottom: rect.bottom - i,
            };
            FrameRect(dc, &raw const r, brush);
        }
        let _ = DeleteObject(brush.into());
    }
}

/// The work area as drawn inside `outer`. A taskbar is only a few pixels at this scale,
/// so it is drawn at least `strip` thick.
fn drawn_work(monitor: &Monitor, outer: RECT, work: RECT, strip: i32) -> RECT {
    let (b, w) = (monitor.bounds, monitor.work);
    RECT {
        left: if w.left > b.left {
            work.left.max(outer.left + strip)
        } else {
            outer.left
        },
        top: if w.top > b.top {
            work.top.max(outer.top + strip)
        } else {
            outer.top
        },
        right: if w.right < b.right {
            work.right.min(outer.right - strip)
        } else {
            outer.right
        },
        bottom: if w.bottom < b.bottom {
            work.bottom.min(outer.bottom - strip)
        } else {
            outer.bottom
        },
    }
}

fn draw(map: &Map, dc: HDC, client: RECT) {
    let s = |v: i32| dpi_scale(map.hwnd, v);
    // SAFETY: reads a system colour.
    let background = unsafe {
        COLORREF(windows::Win32::Graphics::Gdi::GetSysColor(
            windows::Win32::Graphics::Gdi::COLOR_WINDOW,
        ))
    };
    fill(dc, &client, background);
    frame(dc, &client, rgb(180, 180, 180), 1);

    let projection = map.projection();
    let gap = s(2);
    for (index, monitor) in map.monitors.iter().enumerate() {
        let shrink = |r: RECT| RECT {
            left: r.left + gap,
            top: r.top + gap,
            right: r.right - gap,
            bottom: r.bottom - gap,
        };
        let outer = shrink(projection.rect(monitor.bounds));
        let work = drawn_work(monitor, outer, projection.rect(monitor.work), s(4));
        // The taskbar shows as the darker part outside the work area.
        if monitor.enabled {
            fill(dc, &outer, ON_TASKBAR);
            fill(dc, &work, ON_WORK);
        } else {
            fill(dc, &outer, OFF_TASKBAR);
            // SAFETY: hatch brush drawn into a valid DC and deleted here.
            unsafe {
                let hatch = CreateHatchBrush(HS_BDIAGONAL, OFF_HATCH);
                SetBkColor(dc, OFF_WORK);
                FillRect(dc, &raw const work, hatch);
                let _ = DeleteObject(hatch.into());
            }
        }
        let hovered = map.hover == Some(index);
        frame(dc, &outer, BORDER, if hovered { s(2) } else { 1 });

        let mut label = monitor.number(index).to_string();
        if monitor.primary {
            label.push_str(" ★");
        }
        if !monitor.enabled {
            label.push_str(" (off)");
        }
        let mut text: Vec<u16> = label.encode_utf16().collect();
        let mut text_rect = work;
        // SAFETY: draws text into a valid DC with the dialog font.
        unsafe {
            let old = SelectObject(dc, HGDIOBJ(map.font.0));
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(
                dc,
                if monitor.enabled {
                    rgb(255, 255, 255)
                } else {
                    rgb(40, 40, 40)
                },
            );
            DrawTextW(
                dc,
                &mut text,
                &raw mut text_rect,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            SelectObject(dc, old);
        }

        if map.has_focus && map.focus == index {
            let focus = RECT {
                left: outer.left + s(3),
                top: outer.top + s(3),
                right: outer.right - s(3),
                bottom: outer.bottom - s(3),
            };
            // SAFETY: draws the keyboard focus rectangle into a valid DC.
            unsafe {
                SetTextColor(dc, rgb(0, 0, 0));
                SetBkColor(dc, rgb(255, 255, 255));
                let _ = DrawFocusRect(dc, &raw const focus);
            }
        }
    }

    // The pet: a dot standing on its floor.
    if let Some((x, y)) = map.pet_point {
        let (px, py) = projection.point(x, y);
        let r = s(4);
        // SAFETY: draws an ellipse into a valid DC; the pen and brush are deleted here.
        unsafe {
            let brush = CreateSolidBrush(PET_MARK);
            let pen = CreatePen(PS_SOLID, 1, BORDER);
            let old_brush = SelectObject(dc, HGDIOBJ(brush.0));
            let old_pen = SelectObject(dc, HGDIOBJ(pen.0));
            let _ = Ellipse(dc, px - r, py - 2 * r, px + r, py);
            SelectObject(dc, old_brush);
            SelectObject(dc, old_pen);
            let _ = DeleteObject(brush.into());
            let _ = DeleteObject(pen.into());
        }
    }
}

/// Paints through an off-screen bitmap, so the picture does not flicker.
fn paint(hwnd: HWND) {
    // SAFETY: standard WM_PAINT handling; every GDI object made here is deleted here.
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &raw mut ps);
        let client = client_rect(hwnd);
        let (w, h) = (client.right, client.bottom);
        let memory = CreateCompatibleDC(Some(dc));
        let bitmap = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(memory, HGDIOBJ(bitmap.0));
        MAP.with_borrow(|map| {
            if let Some(map) = map.as_ref() {
                draw(map, memory, client);
            } else {
                fill(memory, &client, rgb(255, 255, 255));
            }
        });
        let _ = BitBlt(dc, 0, 0, w, h, Some(memory), 0, 0, SRCCOPY);
        SelectObject(memory, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        let _ = EndPaint(hwnd, &raw const ps);
    }
}

fn mouse_point(lparam: LPARAM) -> (i32, i32) {
    (
        i32::from((lparam.0 & 0xFFFF) as u16 as i16),
        i32::from(((lparam.0 >> 16) & 0xFFFF) as u16 as i16),
    )
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_GETDLGCODE => LRESULT((DLGC_WANTARROWS | DLGC_WANTCHARS) as isize),
        WM_LBUTTONDOWN => {
            // SAFETY: focuses our own control.
            unsafe {
                let _ = SetFocus(Some(hwnd));
            }
            let (x, y) = mouse_point(lparam);
            if let Some(index) = MAP.with_borrow(|m| m.as_ref().and_then(|m| m.hit(x, y))) {
                toggle(index);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (x, y) = mouse_point(lparam);
            let changed = MAP.with_borrow_mut(|m| {
                let m = m.as_mut()?;
                let hover = m.hit(x, y);
                (hover != m.hover).then(|| m.hover = hover)
            });
            if changed.is_some() {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                // SAFETY: asks for WM_MOUSELEAVE on our own window.
                unsafe {
                    let _ = TrackMouseEvent(&raw mut track);
                }
                redraw(hwnd);
                update_status();
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            MAP.with_borrow_mut(|m| {
                if let Some(m) = m.as_mut() {
                    m.hover = None;
                }
            });
            redraw(hwnd);
            update_status();
            LRESULT(0)
        }
        WM_SETFOCUS | WM_KILLFOCUS => {
            MAP.with_borrow_mut(|m| {
                if let Some(m) = m.as_mut() {
                    m.has_focus = msg == WM_SETFOCUS;
                }
            });
            redraw(hwnd);
            update_status();
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let key = (wparam.0 & 0xFFFF) as u16;
            if key == VK_SPACE.0 {
                if let Some(index) = MAP.with_borrow(|m| m.as_ref().map(|m| m.focus)) {
                    toggle(index);
                }
            } else if let Some(next) =
                MAP.with_borrow(|m| m.as_ref().and_then(|m| m.neighbour(key)))
            {
                MAP.with_borrow_mut(|m| {
                    if let Some(m) = m.as_mut() {
                        m.focus = next;
                    }
                });
                redraw(hwnd);
                update_status();
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            MAP.with_borrow_mut(Option::take);
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitors::tests::four_monitor_layout;

    fn map() -> Map {
        Map {
            hwnd: HWND::default(),
            monitors: four_monitor_layout().monitors,
            pet_point: None,
            status: HWND::default(),
            font: HFONT::default(),
            focus: 2,
            hover: None,
            has_focus: false,
        }
    }

    #[test]
    fn projection_keeps_layout_shape_inside_area() {
        let monitors = four_monitor_layout().monitors;
        let client = RECT {
            left: 0,
            top: 0,
            right: 328,
            bottom: 150,
        };
        let p = Projection::new(&monitors, client, 8);
        let rects: Vec<RECT> = monitors.iter().map(|m| p.rect(m.bounds)).collect();
        for r in &rects {
            assert!(
                r.left >= 8 && r.right <= 320 && r.top >= 8 && r.bottom <= 142,
                "{r:?}"
            );
        }
        // Primary sits between left and right, the bottom monitor under the primary.
        let (below, right, primary, left) = (rects[0], rects[1], rects[2], rects[3]);
        assert!(left.right <= primary.left + 1 && primary.right <= right.left + 1);
        assert_eq!(below.left, primary.left);
        assert!(below.top >= primary.bottom - 1);
        // Same size monitors draw the same size.
        assert!((primary.right - primary.left - (left.right - left.left)).abs() <= 1);
    }

    #[test]
    fn arrows_move_between_monitors_by_position() {
        let mut map = map();
        assert_eq!(map.neighbour(VK_LEFT.0), Some(3));
        assert_eq!(map.neighbour(VK_RIGHT.0), Some(1));
        assert_eq!(map.neighbour(VK_DOWN.0), Some(0));
        assert_eq!(map.neighbour(VK_UP.0), None);
        map.focus = 0;
        assert_eq!(map.neighbour(VK_UP.0), Some(2));
    }

    #[test]
    fn last_allowed_monitor_cannot_be_turned_off() {
        let mut map = map();
        for i in [0, 1, 3] {
            map.toggle(i).unwrap();
        }
        assert!(map.toggle(2).is_err());
        assert!(map.monitors[2].enabled);
        map.toggle(0).unwrap();
        assert!(map.monitors[0].enabled, "turned back on");
        map.toggle(2).unwrap();
        assert!(!map.monitors[2].enabled, "now another is on");
    }

    #[test]
    fn descriptions_name_size_and_place() {
        let mut map = map();
        assert_eq!(
            map.describe(0),
            "Display 3: 1920 × 1200, below Display 1. Pet allowed."
        );
        assert_eq!(
            map.describe(2),
            "Display 1: 1920 × 1080, primary display. Pet allowed."
        );
        map.monitors[3].enabled = false;
        assert_eq!(
            map.describe(3),
            "Display 4: 1920 × 1200, left of Display 1. Pet blocked."
        );
    }
}
