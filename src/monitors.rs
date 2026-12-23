//! Monitor layout: full bounds and work areas (the part not covered by the taskbar).

use windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW,
};
use windows::core::BOOL;

/// Monitors whose edges are this close count as touching.
const EDGE_TOLERANCE: i32 = 2;

/// A screen rectangle in physical pixels. `right` and `bottom` are exclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

impl From<RECT> for Rect {
    fn from(r: RECT) -> Self {
        Self::new(r.left, r.top, r.right, r.bottom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub bounds: Rect,
    pub work: Rect,
    pub primary: bool,
    /// Windows device name, such as `\\.\DISPLAY1`.
    pub device: String,
    /// The user allows the pet on this monitor (the monitor picker in Settings).
    pub enabled: bool,
}

impl Monitor {
    /// The y the pet stands on: the top of the taskbar, or the screen bottom without one.
    pub fn floor(&self) -> i32 {
        self.work.bottom
    }

    /// The display number shown to the user: the number in the device name, as Windows
    /// uses it, or the position in the list when the name has none.
    pub fn number(&self, index: usize) -> u32 {
        let digits: String = self
            .device
            .chars()
            .rev()
            .take_while(char::is_ascii_digit)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect();
        digits.parse().unwrap_or(index as u32 + 1)
    }
}

/// Identifies a monitor in `settings.toml`. Windows can list monitors in a different order
/// after a change, so monitors are matched by device name and position, not by index.
#[derive(Clone, Debug, PartialEq, Eq, serde::Deserialize)]
pub struct MonitorRef {
    pub device: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl MonitorRef {
    pub fn of(monitor: &Monitor) -> Self {
        Self {
            device: monitor.device.clone(),
            left: monitor.bounds.left,
            top: monitor.bounds.top,
            width: monitor.bounds.width(),
            height: monitor.bounds.height(),
        }
    }

    fn same_rect(&self, monitor: &Monitor) -> bool {
        let b = monitor.bounds;
        (self.left, self.top, self.width, self.height) == (b.left, b.top, b.width(), b.height())
    }

    /// The reference as a TOML inline table.
    pub fn to_toml(&self) -> String {
        format!(
            "{{ device = {}, left = {}, top = {}, width = {}, height = {} }}",
            toml::Value::String(self.device.clone()),
            self.left,
            self.top,
            self.width,
            self.height
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Left,
    Right,
}

/// The set of connected monitors.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    pub monitors: Vec<Monitor>,
}

impl Layout {
    /// Reads the current monitor layout from Windows.
    pub fn query() -> Self {
        let mut monitors: Vec<Monitor> = Vec::new();
        // SAFETY: the callback only runs during this call, and `monitors` outlives it.
        unsafe {
            let _ = EnumDisplayMonitors(
                None,
                None,
                Some(enum_monitor),
                LPARAM(std::ptr::from_mut(&mut monitors) as isize),
            );
        }
        Self { monitors }
    }

    pub fn get(&self, index: usize) -> Option<&Monitor> {
        self.monitors.get(index)
    }

    /// The monitor `monitor_ref` means: same device and position, else same position,
    /// else same device name.
    pub fn find(&self, monitor_ref: &MonitorRef) -> Option<usize> {
        let ms = &self.monitors;
        ms.iter()
            .position(|m| m.device == monitor_ref.device && monitor_ref.same_rect(m))
            .or_else(|| ms.iter().position(|m| monitor_ref.same_rect(m)))
            .or_else(|| ms.iter().position(|m| m.device == monitor_ref.device))
    }

    /// Turns off the listed monitors and turns on all others. If that leaves none on,
    /// the primary stays on, so the pet always has somewhere to be.
    pub fn set_disabled(&mut self, disabled: &[MonitorRef]) {
        for monitor in &mut self.monitors {
            monitor.enabled = true;
        }
        for monitor_ref in disabled {
            if let Some(index) = self.find(monitor_ref) {
                self.monitors[index].enabled = false;
            }
        }
        if !self.monitors.iter().any(|m| m.enabled)
            && let Some(index) = self.primary_index()
        {
            self.monitors[index].enabled = true;
        }
    }

    /// Where the pet starts by default: the primary monitor if allowed, else the first
    /// allowed monitor.
    pub fn home_index(&self) -> Option<usize> {
        self.primary_index()
            .filter(|&i| self.monitors[i].enabled)
            .or_else(|| self.monitors.iter().position(|m| m.enabled))
            .or_else(|| self.primary_index())
    }

    pub fn primary_index(&self) -> Option<usize> {
        self.monitors
            .iter()
            .position(|m| m.primary)
            .or((!self.monitors.is_empty()).then_some(0))
    }

    /// The monitor that contains the point.
    pub fn index_at(&self, x: i32, y: i32) -> Option<usize> {
        self.monitors.iter().position(|m| m.bounds.contains(x, y))
    }

    /// The monitor beyond `edge` of monitor `index` for a pet in flight whose feet are at
    /// `feet_y`: the touching monitor at that height, or the topmost touching one when the
    /// pet is above them all. `None` means a wall. Allowed or not is the caller's question.
    pub fn flight_neighbor(&self, index: usize, edge: Edge, feet_y: i32) -> Option<usize> {
        let current = self.monitors.get(index)?;
        let touching: Vec<(usize, &Monitor)> = self
            .monitors
            .iter()
            .enumerate()
            .filter(|&(i, _)| i != index)
            .filter(|(_, m)| match edge {
                Edge::Right => (m.bounds.left - current.bounds.right).abs() <= EDGE_TOLERANCE,
                Edge::Left => (m.bounds.right - current.bounds.left).abs() <= EDGE_TOLERANCE,
            })
            .collect();
        touching
            .iter()
            .find(|(_, m)| (m.bounds.top..m.bounds.bottom).contains(&feet_y))
            .or_else(|| {
                touching
                    .iter()
                    .filter(|(_, m)| feet_y < m.bounds.top)
                    .min_by_key(|(_, m)| m.bounds.top)
            })
            .map(|&(i, _)| i)
    }

    /// Allowed monitors other than `index` whose side touches `edge` of monitor `index`.
    fn beside(&self, index: usize, edge: Edge) -> impl Iterator<Item = (usize, &Monitor)> {
        let current = self.monitors.get(index);
        self.monitors.iter().enumerate().filter(move |&(i, m)| {
            let Some(c) = current else { return false };
            i != index
                && m.enabled
                && match edge {
                    Edge::Right => (m.bounds.left - c.bounds.right).abs() <= EDGE_TOLERANCE,
                    Edge::Left => (m.bounds.right - c.bounds.left).abs() <= EDGE_TOLERANCE,
                }
        })
    }

    /// The monitor the pet can walk onto past `edge` of monitor `index`: it must be allowed,
    /// touch that edge and have a floor within `max_step` pixels. When several qualify, the closest
    /// floor wins.
    pub fn neighbor(&self, index: usize, edge: Edge, max_step: i32) -> Option<usize> {
        let floor = self.monitors.get(index)?.floor();
        self.beside(index, edge)
            .map(|(i, m)| (i, (m.floor() - floor).abs()))
            .filter(|&(_, step)| step <= max_step)
            .min_by_key(|&(_, step)| step)
            .map(|(i, _)| i)
    }

    /// The allowed monitor beyond `edge` whose floor is the nearest one below this monitor's
    /// floor: where a pet stepping off that edge lands.
    pub fn lower_beside(&self, index: usize, edge: Edge) -> Option<usize> {
        let floor = self.monitors.get(index)?.floor();
        self.beside(index, edge)
            .filter(|(_, m)| m.floor() > floor)
            .min_by_key(|(_, m)| m.floor())
            .map(|(i, _)| i)
    }

    /// The allowed monitor beyond `edge` whose floor is the nearest one above this monitor's
    /// floor: where a pet climbing that edge gets to.
    pub fn higher_beside(&self, index: usize, edge: Edge) -> Option<usize> {
        let floor = self.monitors.get(index)?.floor();
        self.beside(index, edge)
            .filter(|(_, m)| m.floor() < floor)
            .max_by_key(|(_, m)| m.floor())
            .map(|(i, _)| i)
    }

    /// The allowed monitor right under monitor `index` (touching its bottom edge) whose
    /// work area holds the span `left..right`.
    pub fn below(&self, index: usize, left: i32, right: i32) -> Option<usize> {
        let current = self.monitors.get(index)?;
        self.monitors
            .iter()
            .enumerate()
            .filter(|&(i, m)| {
                i != index
                    && m.enabled
                    && (m.bounds.top - current.bounds.bottom).abs() <= EDGE_TOLERANCE
                    && m.work.left <= left
                    && right <= m.work.right
            })
            .min_by_key(|(_, m)| m.floor())
            .map(|(i, _)| i)
    }

    /// The allowed monitor right over monitor `index` (touching its top edge) whose work area
    /// holds the span `left..right`.
    pub fn above(&self, index: usize, left: i32, right: i32) -> Option<usize> {
        let current = self.monitors.get(index)?;
        self.monitors
            .iter()
            .enumerate()
            .filter(|&(i, m)| {
                i != index
                    && m.enabled
                    && (m.bounds.bottom - current.bounds.top).abs() <= EDGE_TOLERANCE
                    && m.work.left <= left
                    && right <= m.work.right
            })
            .max_by_key(|(_, m)| m.floor())
            .map(|(i, _)| i)
    }

    /// For a pet in the air at `edge` of monitor `index` with its feet at `feet_y`: an
    /// allowed monitor above this one that reaches past that edge, with its floor at or
    /// below the feet. The pet carries on over that floor instead of meeting a wall.
    pub fn floor_past_wall(&self, index: usize, edge: Edge, feet_y: i32) -> Option<usize> {
        let current = self.monitors.get(index)?;
        let wall = match edge {
            Edge::Right => current.bounds.right,
            Edge::Left => current.bounds.left,
        };
        self.monitors
            .iter()
            .enumerate()
            .filter(|&(i, m)| {
                i != index
                    && m.enabled
                    && m.bounds.left + EDGE_TOLERANCE < wall
                    && wall < m.bounds.right - EDGE_TOLERANCE
                    && m.bounds.bottom <= current.bounds.top + EDGE_TOLERANCE
                    && m.floor() >= feet_y
            })
            .max_by_key(|(_, m)| m.floor())
            .map(|(i, _)| i)
    }

    /// The first floor higher than monitor `index`'s floor that a falling pet's feet pass
    /// while going from `from_y` down to `to_y` at screen column `x`. Only allowed monitors
    /// count. Floors are one-way: a rising pet passes up through them.
    pub fn floor_between(&self, index: usize, x: i32, from_y: f32, to_y: f32) -> Option<usize> {
        let floor = self.monitors.get(index)?.floor();
        self.monitors
            .iter()
            .enumerate()
            .filter(|&(i, m)| {
                let y = m.floor() as f32;
                i != index
                    && m.enabled
                    && m.floor() < floor
                    && (m.work.left..m.work.right).contains(&x)
                    && from_y < y
                    && y <= to_y
            })
            .min_by_key(|(_, m)| m.floor())
            .map(|(i, _)| i)
    }
}

unsafe extern "system" fn enum_monitor(
    monitor: HMONITOR,
    _hdc: HDC,
    _clip: *mut RECT,
    data: LPARAM,
) -> BOOL {
    // SAFETY: `data` is the `&mut Vec<Monitor>` passed by `Layout::query`.
    let monitors = unsafe { &mut *(data.0 as *mut Vec<Monitor>) };
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    // SAFETY: `info` is a valid MONITORINFOEXW with `cbSize` set, which Windows accepts
    // in place of a MONITORINFO.
    if unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast::<MONITORINFO>()) }.as_bool() {
        let name = &info.szDevice;
        let len = name.iter().position(|&c| c == 0).unwrap_or(name.len());
        monitors.push(Monitor {
            bounds: info.monitorInfo.rcMonitor.into(),
            work: info.monitorInfo.rcWork.into(),
            primary: info.monitorInfo.dwFlags & 1 != 0, // MONITORINFOF_PRIMARY
            device: String::from_utf16_lossy(&name[..len]),
            enabled: true,
        });
    }
    TRUE
}

#[cfg(test)]
pub mod tests {
    use super::*;

    pub fn monitor(bounds: Rect, floor: i32, primary: bool) -> Monitor {
        Monitor {
            bounds,
            work: Rect::new(bounds.left, bounds.top, bounds.right, floor),
            primary,
            device: String::new(),
            enabled: true,
        }
    }

    fn named(bounds: Rect, floor: i32, primary: bool, number: u32) -> Monitor {
        Monitor {
            device: format!("\\\\.\\DISPLAY{number}"),
            ..monitor(bounds, floor, primary)
        }
    }

    /// A real four-monitor layout, in the order Windows listed it:
    /// one monitor below the primary, and one at each side of the primary.
    pub fn four_monitor_layout() -> Layout {
        Layout {
            monitors: vec![
                named(Rect::new(0, 1080, 1920, 2280), 2232, false, 3), // 0: below primary
                named(Rect::new(1920, -108, 3840, 1092), 1044, false, 2), // 1: right
                named(Rect::new(0, 0, 1920, 1080), 1032, true, 1),     // 2: primary
                named(Rect::new(-1920, -114, 0, 1086), 1038, false, 4), // 3: left
            ],
        }
    }

    /// A primary with a monitor at its left, and a smaller monitor under the middle of it.
    /// The primary's floor is a bridge over the small monitor.
    pub fn bridge_layout() -> Layout {
        Layout {
            monitors: vec![
                monitor(Rect::new(0, 0, 1920, 1080), 1032, true), // 0: primary
                monitor(Rect::new(600, 1080, 1400, 1680), 1640, false), // 1: small, under it
                monitor(Rect::new(-1920, 0, 0, 1080), 1032, false), // 2: left
            ],
        }
    }

    /// Two monitors of the same size, one on top of the other.
    pub fn stacked_layout() -> Layout {
        Layout {
            monitors: vec![
                monitor(Rect::new(0, 0, 1920, 1080), 1032, true), // 0: top
                monitor(Rect::new(0, 1080, 1920, 2160), 2112, false), // 1: bottom
            ],
        }
    }

    /// Two monitors side by side, the right one 300 px lower.
    pub fn step_layout() -> Layout {
        Layout {
            monitors: vec![
                monitor(Rect::new(0, 0, 1920, 1080), 1032, true), // 0: left, higher
                monitor(Rect::new(1920, 300, 3840, 1380), 1332, false), // 1: right, lower
            ],
        }
    }

    #[test]
    fn monitors_below_and_above_hold_the_span() {
        let layout = bridge_layout();
        assert_eq!(layout.below(0, 600, 700), Some(1));
        assert_eq!(layout.below(0, 599, 700), None, "partly over it");
        assert_eq!(layout.below(0, 1300, 1400), Some(1));
        assert_eq!(layout.below(2, -500, -400), None);
        assert_eq!(layout.above(1, 1300, 1400), Some(0));
        assert_eq!(layout.above(0, 0, 100), None);

        let mut off = bridge_layout();
        off.monitors[1].enabled = false;
        assert_eq!(off.below(0, 600, 700), None, "turned off");
    }

    #[test]
    fn floors_beside_a_wall() {
        let layout = step_layout();
        assert_eq!(layout.neighbor(0, Edge::Right, 64), None, "too big a step");
        assert_eq!(layout.lower_beside(0, Edge::Right), Some(1));
        assert_eq!(layout.higher_beside(0, Edge::Right), None);
        assert_eq!(layout.higher_beside(1, Edge::Left), Some(0));
        assert_eq!(layout.lower_beside(1, Edge::Left), None);
    }

    #[test]
    fn floor_past_wall_only_where_a_monitor_above_reaches_past_it() {
        let layout = bridge_layout();
        // The small monitor's walls are inside the primary: above its floor, no wall.
        assert_eq!(layout.floor_past_wall(1, Edge::Right, 900), Some(0));
        assert_eq!(layout.floor_past_wall(1, Edge::Left, 900), Some(0));
        assert_eq!(
            layout.floor_past_wall(1, Edge::Right, 1200),
            None,
            "below it"
        );
        // Same-size stacked monitors share their walls.
        assert_eq!(stacked_layout().floor_past_wall(1, Edge::Right, 500), None);
    }

    #[test]
    fn falling_feet_land_on_the_first_higher_floor() {
        let layout = stacked_layout();
        assert_eq!(layout.floor_between(1, 500, 1000.0, 1040.0), Some(0));
        assert_eq!(
            layout.floor_between(1, 500, 1032.0, 1040.0),
            None,
            "starts on it"
        );
        assert_eq!(
            layout.floor_between(1, 500, 1040.0, 1100.0),
            None,
            "below it"
        );
        assert_eq!(
            layout.floor_between(0, 500, 2000.0, 2200.0),
            None,
            "only higher floors"
        );
        assert_eq!(
            layout.floor_between(1, 5000, 1000.0, 1040.0),
            None,
            "not over it"
        );
    }

    #[test]
    fn primary_is_found_or_falls_back_to_first() {
        assert_eq!(four_monitor_layout().primary_index(), Some(2));
        let layout = Layout {
            monitors: vec![monitor(Rect::new(0, 0, 100, 100), 100, false)],
        };
        assert_eq!(layout.primary_index(), Some(0));
        assert_eq!(Layout::default().primary_index(), None);
    }

    #[test]
    fn point_lookup_uses_both_axes() {
        let layout = four_monitor_layout();
        assert_eq!(layout.index_at(100, 500), Some(2));
        assert_eq!(layout.index_at(100, 1500), Some(0));
        assert_eq!(layout.index_at(-100, 500), Some(3));
        assert_eq!(layout.index_at(5000, 500), None);
    }

    #[test]
    fn top_row_is_connected() {
        let layout = four_monitor_layout();
        assert_eq!(layout.neighbor(2, Edge::Left, 64), Some(3));
        assert_eq!(layout.neighbor(2, Edge::Right, 64), Some(1));
        assert_eq!(layout.neighbor(3, Edge::Right, 64), Some(2));
        assert_eq!(layout.neighbor(1, Edge::Left, 64), Some(2));
        assert_eq!(layout.neighbor(3, Edge::Left, 64), None);
        assert_eq!(layout.neighbor(1, Edge::Right, 64), None);
    }

    #[test]
    fn monitor_below_primary_is_an_island() {
        let layout = four_monitor_layout();
        assert_eq!(layout.neighbor(0, Edge::Left, 64), None);
        assert_eq!(layout.neighbor(0, Edge::Right, 64), None);
    }

    #[test]
    fn large_floor_step_blocks_crossing() {
        let layout = four_monitor_layout();
        assert_eq!(layout.neighbor(2, Edge::Right, 5), None);
        assert_eq!(layout.neighbor(2, Edge::Left, 6), Some(3));
    }

    #[test]
    fn display_numbers_come_from_device_names() {
        let layout = four_monitor_layout();
        let numbers: Vec<u32> = (0..4).map(|i| layout.monitors[i].number(i)).collect();
        assert_eq!(numbers, [3, 2, 1, 4]);
        assert_eq!(monitor(Rect::new(0, 0, 10, 10), 10, true).number(5), 6);
    }

    #[test]
    fn monitors_are_found_by_device_and_position() {
        let layout = four_monitor_layout();
        let below = MonitorRef::of(&layout.monitors[0]);
        assert_eq!(layout.find(&below), Some(0));

        // Renamed by Windows but in the same place: position wins.
        let renamed = MonitorRef {
            device: "\\\\.\\DISPLAY9".into(),
            ..below.clone()
        };
        assert_eq!(layout.find(&renamed), Some(0));

        // Moved but same name: the name still finds it.
        let moved = MonitorRef {
            left: 50,
            ..below.clone()
        };
        assert_eq!(layout.find(&moved), Some(0));

        // Names swapped: the position decides, not the stale name.
        let swapped = MonitorRef {
            device: layout.monitors[1].device.clone(),
            ..below
        };
        assert_eq!(layout.find(&swapped), Some(0));

        let gone = MonitorRef {
            device: "\\\\.\\DISPLAY9".into(),
            left: 9999,
            top: 0,
            width: 10,
            height: 10,
        };
        assert_eq!(layout.find(&gone), None);
    }

    #[test]
    fn disabled_monitor_is_a_wall_and_not_home() {
        let mut layout = four_monitor_layout();
        layout.set_disabled(&[MonitorRef::of(&layout.monitors[1])]);
        assert!(!layout.monitors[1].enabled);
        assert_eq!(layout.neighbor(2, Edge::Right, 64), None);
        assert_eq!(layout.neighbor(2, Edge::Left, 64), Some(3));
        assert_eq!(layout.home_index(), Some(2));

        layout.set_disabled(&[MonitorRef::of(&layout.monitors[2])]);
        assert!(layout.monitors[1].enabled, "turned back on");
        assert_eq!(
            layout.home_index(),
            Some(0),
            "first allowed when primary is off"
        );
    }

    #[test]
    fn all_disabled_keeps_primary_on() {
        let mut layout = four_monitor_layout();
        let all: Vec<MonitorRef> = layout.monitors.iter().map(MonitorRef::of).collect();
        layout.set_disabled(&all);
        let enabled: Vec<bool> = layout.monitors.iter().map(|m| m.enabled).collect();
        assert_eq!(enabled, [false, false, true, false]);
        assert_eq!(layout.home_index(), Some(2));
    }

    #[test]
    fn flight_neighbor_picks_monitor_at_pet_height() {
        let layout = four_monitor_layout();
        assert_eq!(layout.flight_neighbor(2, Edge::Right, 1000), Some(1));
        assert_eq!(layout.flight_neighbor(2, Edge::Left, 1000), Some(3));
        // High above the top: the walls of the top row still lead to the side monitors.
        assert_eq!(layout.flight_neighbor(2, Edge::Right, -3000), Some(1));
        // No monitor beyond: a wall, at any height.
        assert_eq!(layout.flight_neighbor(1, Edge::Right, 1000), None);
        assert_eq!(layout.flight_neighbor(1, Edge::Right, -3000), None);
        assert_eq!(layout.flight_neighbor(0, Edge::Right, 2000), None);
        // Over the bottom monitor's side, beside the right monitor's bottom edge: nothing.
        assert_eq!(layout.flight_neighbor(0, Edge::Right, 1500), None);
    }
}
