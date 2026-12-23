//! Application state and the per-tick update.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::core::Result;

use crate::autostart;
use crate::library::{self, DEFAULT_PET, LoadedPet, PetEntry};
use crate::logfile;
use crate::monitors::{Layout, Monitor, MonitorRef};
use crate::pet::{Behavior, Body, Pet};
use crate::settings::{LastSpot, Settings, StartSpot};
use crate::sprite::Animation;
use crate::window::{self, Poses, Surface};

/// Longest step simulated in one tick, so the pet does not jump after sleep or a blocked loop.
const MAX_STEP: Duration = Duration::from_millis(100);

/// Cursor movement over this last stretch of a drag sets the throw speed. Short, so the
/// pet leaves at the cursor's speed when the button is released.
const THROW_WINDOW: Duration = Duration::from_millis(50);
/// No cursor movement for this long before letting go makes it a plain drop.
const STILL_BEFORE_DROP: Duration = Duration::from_millis(80);
/// Slower than this, in pixels per second, letting go is a plain drop.
const MIN_THROW_SPEED: f32 = 300.0;
/// Fastest throw at the default strength, in pixels per second. Scales with the strength.
const MAX_THROW_SPEED: f32 = 2000.0;
/// Default share of the cursor's speed the pet leaves with (`throw_strength` 70). Below 1,
/// so a flick feels like a toss.
const THROW_SCALE: f32 = 0.7;

/// The throw speed from recent cursor positions: the movement over the last
/// [`THROW_WINDOW`] times `scale`, or nothing when too slow or too few samples.
fn throw_velocity(samples: &VecDeque<(Instant, (i32, i32))>, scale: f32) -> (f32, f32) {
    let (Some(&(t1, p1)), Some(&(t0, p0))) = (samples.back(), samples.front()) else {
        return (0.0, 0.0);
    };
    let secs = t1.duration_since(t0).as_secs_f32();
    if secs < 0.01 {
        return (0.0, 0.0);
    }
    let v = ((p1.0 - p0.0) as f32 / secs, (p1.1 - p0.1) as f32 / secs);
    let speed = v.0.hypot(v.1);
    if speed < MIN_THROW_SPEED {
        return (0.0, 0.0);
    }
    let scaled = speed * scale;
    let max = MAX_THROW_SPEED * scale / THROW_SCALE;
    let factor = scale * (max / scaled).min(1.0);
    (v.0 * factor, v.1 * factor)
}

/// How often to push the window back above other topmost windows.
const RAISE_INTERVAL: Duration = Duration::from_secs(1);

/// The current pet's graphics.
struct Sprite {
    /// Right-facing copy, used for frame timing. Both directions share timing.
    animation: Animation,
    surface: Surface,
}

impl Sprite {
    fn new(loaded: &LoadedPet) -> std::result::Result<Self, String> {
        // Climbing uses the walk animation turned on its side, feet against the wall.
        let climb_right = loaded.right.rotated_anticlockwise();
        let climb_left = climb_right.mirrored();
        let surface = Surface::new(&Poses {
            right: &loaded.right,
            left: &loaded.left,
            climb_right: &climb_right,
            climb_left: &climb_left,
        })
        .map_err(|e| format!("could not create the pet graphics: {e}"))?;
        Ok(Self {
            animation: loaded.right.clone(),
            surface,
        })
    }
}

fn behavior_of(settings: &Settings) -> Behavior {
    Behavior {
        jump_height: settings.jump_height,
        jump_mode: settings.jump_mode,
        double_jump: settings.double_jump,
        bounce: settings.bounce,
        turn_min_secs: settings.turn_min_secs,
        turn_max_secs: settings.turn_max_secs,
        turn_chance: settings.turn_chance as f32 / 100.0,
        base_jump_chance: settings.base_jump_chance as f32 / 100.0,
        gravity: settings.gravity as f32 / 100.0,
        fall_chance: settings.fall_chance as f32 / 100.0,
        climb_chance: settings.climb_chance as f32 / 100.0,
    }
}

fn body_of(loaded: &LoadedPet) -> Body {
    Body {
        width: loaded.right.width() as i32,
        height: loaded.right.height() as i32,
        speed: loaded.config.speed,
        ground_offset: loaded.config.ground_offset,
    }
}

/// A left mouse button press on the pet, until it is released.
struct Press {
    /// Cursor position at the press, in screen pixels.
    start: (i32, i32),
    /// Cursor position minus the window's top-left corner, at the press.
    grab: (i32, i32),
    /// The cursor moved far enough to pick the pet up.
    dragging: bool,
    /// Recent cursor positions while dragging, for the throw speed.
    trail: VecDeque<(Instant, (i32, i32))>,
}

pub struct App {
    hwnd: HWND,
    layout: Layout,
    pets_dir: PathBuf,
    settings: Settings,
    settings_path: PathBuf,
    pets: Vec<PetEntry>,
    current: usize,
    pet: Pet,
    sprite: Sprite,
    frame: usize,
    frame_elapsed: Duration,
    last_tick: Instant,
    last_raise: Instant,
    press: Option<Press>,
}

impl App {
    /// Prepares the pets folder and loads the starting pet. Also returns problems with
    /// individual pets, which do not stop the app.
    pub fn new(hwnd: HWND) -> std::result::Result<(Self, Vec<String>), String> {
        let pets_dir = library::exe_dir().join(library::PETS_DIR);
        let mut problems = Vec::new();
        match library::seed_starters(&pets_dir) {
            Ok(true) => logfile::write(&format!("Created starter pets in {}", pets_dir.display())),
            Ok(false) => {}
            Err(e) => problems.push(format!(
                "Could not create starter pets in {}: {e}",
                pets_dir.display()
            )),
        }

        let (pets, found_problems) = library::discover(&pets_dir);
        problems.extend(found_problems);
        if pets.is_empty() {
            return Err(format!(
                "No pets found in {}.\n\n{}",
                pets_dir.display(),
                problems.join("\n")
            ));
        }

        // The saved pet first, then the default pet, then the first in the list.
        let settings_path = Settings::default_path();
        let settings = Settings::load(&settings_path);
        let saved = settings.pet.as_deref();
        let mut rng = fastrand::Rng::new();
        let preferred = if settings.random {
            rng.usize(..pets.len())
        } else {
            saved
                .and_then(|id| pets.iter().position(|p| p.id == id))
                .or_else(|| pets.iter().position(|p| p.id == DEFAULT_PET))
                .unwrap_or(0)
        };
        let (current, loaded) = load_first_working(&pets, preferred, &mut problems)
            .ok_or_else(|| format!("No pet could be loaded.\n\n{}", problems.join("\n")))?;
        let sprite = Sprite::new(&loaded)?;
        let mut layout = Layout::query();
        layout.set_disabled(&settings.disabled_monitors);
        let mut pet = Pet::new(body_of(&loaded), behavior_of(&settings), &layout, rng);
        if settings.start == StartSpot::Last
            && let Some(spot) = &settings.last_spot
            && let Some(index) = layout.find(&spot.monitor)
        {
            // Stays at the random primary spot if that monitor is now turned off.
            pet.place_at(index, spot.x, &layout);
        }
        let now = Instant::now();

        let app = Self {
            hwnd,
            layout,
            pets_dir,
            settings,
            settings_path,
            pets,
            current,
            pet,
            sprite,
            frame: 0,
            frame_elapsed: Duration::ZERO,
            last_tick: now,
            last_raise: now,
            press: None,
        };
        app.present()
            .map_err(|e| format!("Could not show the pet window: {e}"))?;
        if app.settings.start_with_windows
            && let Err(e) = autostart::enable()
        {
            // Points the entry at this EXE, in case it moved.
            logfile::write(&e);
        }
        // Writes the file on first launch, and adds settings new in this version.
        app.save_settings();
        for problem in &problems {
            logfile::write(problem);
        }
        Ok((app, problems))
    }

    pub fn pets_dir(&self) -> &std::path::Path {
        &self.pets_dir
    }

    /// Pet names for the menu, the index of the current one, and whether Random is on.
    pub fn pet_names(&self) -> (Vec<String>, usize, bool) {
        (
            self.pets.iter().map(|p| p.name.clone()).collect(),
            self.current,
            self.settings.random,
        )
    }

    /// Left button pressed on the pet at screen point `cursor`: the pet holds still, and
    /// the press becomes a drag once the cursor moves. A click jumps on release.
    pub fn press(&mut self, cursor: (i32, i32)) {
        self.pet.set_paused(true);
        self.press = Some(Press {
            start: cursor,
            grab: (cursor.0 - self.pet.x(), cursor.1 - self.pet.y()),
            dragging: false,
            trail: VecDeque::new(),
        });
    }

    /// The left button went down on the pet and is not released yet.
    pub fn is_pressed(&self) -> bool {
        self.press.is_some()
    }

    /// The cursor moved while the button is down. Once it moves more than `threshold`
    /// pixels from the press, the pet is picked up and follows the cursor.
    pub fn drag_to(&mut self, cursor: (i32, i32), threshold: (i32, i32)) {
        let Some(press) = self.press.as_mut() else {
            return;
        };
        if !press.dragging {
            let moved = (
                (cursor.0 - press.start.0).abs(),
                (cursor.1 - press.start.1).abs(),
            );
            if moved.0 <= threshold.0 && moved.1 <= threshold.1 {
                return;
            }
            press.dragging = true;
            self.pet.pick_up();
        }
        let now = Instant::now();
        if press.trail.back().map(|&(_, p)| p) != Some(cursor) {
            press.trail.push_back((now, cursor));
        }
        while press
            .trail
            .front()
            .is_some_and(|&(t, _)| now.duration_since(t) > THROW_WINDOW)
            && press.trail.len() > 1
        {
            press.trail.pop_front();
        }
        self.pet
            .move_held(cursor.0 - press.grab.0, cursor.1 - press.grab.1);
        let _ = self.present();
    }

    /// The button was released. Drops or throws a held pet; a click without a drag jumps.
    pub fn release(&mut self) {
        self.pet.set_paused(false);
        let Some(press) = self.press.take() else {
            self.resume();
            return;
        };
        if press.dragging {
            // Holding still before letting go is a plain drop, not a throw.
            let stale = press
                .trail
                .back()
                .is_none_or(|&(t, _)| t.elapsed() > STILL_BEFORE_DROP);
            let velocity = if stale {
                (0.0, 0.0)
            } else {
                throw_velocity(&press.trail, self.settings.throw_strength as f32 / 100.0)
            };
            self.pet.throw(&self.layout, velocity);
            let _ = self.present();
        } else {
            self.pet.jump();
        }
        self.resume();
    }

    /// The connected monitors, with whether the pet may use each, and the point on the
    /// floor under the pet.
    pub fn monitor_view(&self) -> (Vec<Monitor>, Option<(i32, i32)>) {
        (
            self.layout.monitors.clone(),
            self.pet.floor_point(&self.layout),
        )
    }

    /// Saves where the pet is, for `start = "last"`. Reads the file first, so changes made
    /// by another running copy are kept.
    pub fn save_last_spot(&mut self) {
        let Some((index, x)) = self.pet.spot(&self.layout) else {
            return;
        };
        let spot = LastSpot {
            monitor: MonitorRef::of(&self.layout.monitors[index]),
            x,
        };
        let mut on_disk = Settings::load(&self.settings_path);
        on_disk.last_spot = Some(spot.clone());
        self.settings.last_spot = Some(spot);
        if let Err(e) = on_disk.save(&self.settings_path) {
            logfile::write(&e);
        }
    }

    /// Turns Random mode on and switches to a random pet now. Choosing a pet turns it off.
    pub fn select_random(&mut self) {
        self.settings.random = true;
        self.save_settings();
        self.switch_to_random_pet();
    }

    /// Switches to a random pet other than the current one. Pets that fail to load are
    /// logged and skipped.
    fn switch_to_random_pet(&mut self) {
        let mut candidates: Vec<usize> = (0..self.pets.len())
            .filter(|&i| i != self.current)
            .collect();
        fastrand::shuffle(&mut candidates);
        for index in candidates {
            match self.pets[index].load() {
                Ok(loaded) => match self.apply(index, &loaded) {
                    Ok(()) => return,
                    Err(e) => logfile::write(&format!("{}: {e}", self.pets[index].id)),
                },
                Err(e) => logfile::write(&format!("{}: {e}", self.pets[index].id)),
            }
        }
    }

    /// Switches to the pet at `index` and remembers it for the next launch.
    /// On failure the current pet stays.
    pub fn select_pet(&mut self, index: usize) -> std::result::Result<(), String> {
        let entry = self.pets.get(index).ok_or("That pet no longer exists.")?;
        let loaded = entry.load()?;
        self.apply(index, &loaded)?;
        self.settings.pet = Some(self.pets[index].id.clone());
        self.settings.random = false;
        self.save_settings();
        Ok(())
    }

    /// `(auto_update, update_hours, skipped_version)`.
    pub fn update_prefs(&self) -> (bool, u64, Option<String>) {
        (
            self.settings.auto_update,
            self.settings.update_hours,
            self.settings.skipped_version.clone(),
        )
    }

    /// Stops automatic checks from offering `version` again.
    pub fn skip_version(&mut self, version: String) {
        self.settings.skipped_version = Some(version);
        self.save_settings();
    }

    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// `(folder name, menu name)` of every pet, and the folder name of the current one.
    pub fn pet_choices(&self) -> (Vec<(String, String)>, String) {
        (
            self.pets
                .iter()
                .map(|p| (p.id.clone(), p.name.clone()))
                .collect(),
            self.pets[self.current].id.clone(),
        )
    }

    /// Applies settings from the Settings window and saves them. If the chosen pet cannot be
    /// loaded, nothing changes.
    pub fn apply_settings(&mut self, new: Settings) -> std::result::Result<(), String> {
        if new.start_with_windows && !self.settings.start_with_windows {
            autostart::enable()?;
        } else if !new.start_with_windows && self.settings.start_with_windows {
            autostart::disable();
        }
        if !new.random
            && let Some(id) = new.pet.as_deref()
            && id != self.pets[self.current].id
        {
            let index = self
                .pets
                .iter()
                .position(|p| p.id == id)
                .ok_or("That pet no longer exists.")?;
            let loaded = self.pets[index].load()?;
            self.apply(index, &loaded)?;
        }
        let turn_random_on = new.random && !self.settings.random;
        self.pet.set_behavior(behavior_of(&new));
        self.layout.set_disabled(&new.disabled_monitors);
        self.pet.relocate(&self.layout);
        self.settings = new;
        if turn_random_on {
            self.switch_to_random_pet();
        }
        self.save_settings();
        Ok(())
    }

    /// Turns click-through on or off and saves it. The window style and tray icon are the
    /// caller's job.
    pub fn set_click_through(&mut self, on: bool) {
        self.settings.click_through = on;
        self.save_settings();
    }

    /// Saves settings. A failure is only logged: the app works the same without the file.
    fn save_settings(&self) {
        if let Err(e) = self.settings.save(&self.settings_path) {
            logfile::write(&e);
        }
    }

    /// Re-reads the pets folder and reloads the current pet, so edits show up.
    /// Returns problems with individual pets.
    pub fn reload(&mut self) -> Vec<String> {
        let current_id = self.pets[self.current].id.clone();
        let (pets, mut problems) = library::discover(&self.pets_dir);
        if pets.is_empty() {
            problems.push("No pets found; keeping the current pet.".into());
            return problems;
        }

        let preferred = pets.iter().position(|p| p.id == current_id).unwrap_or(0);
        match load_first_working(&pets, preferred, &mut problems) {
            Some((index, loaded)) => {
                self.pets = pets;
                if let Err(e) = self.apply(index, &loaded) {
                    problems.push(e);
                }
            }
            None => problems.push("No pet could be loaded; keeping the current pet.".into()),
        }
        for problem in &problems {
            logfile::write(problem);
        }
        problems
    }

    fn apply(&mut self, index: usize, loaded: &LoadedPet) -> std::result::Result<(), String> {
        self.sprite = Sprite::new(loaded)?;
        self.current = index;
        self.frame = 0;
        self.frame_elapsed = Duration::ZERO;
        self.pet.set_body(body_of(loaded), &self.layout);
        let _ = self.present();
        Ok(())
    }

    /// Advances movement and animation to the current time and redraws.
    pub fn tick(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).min(MAX_STEP);
        self.last_tick = now;

        let turned = self.pet.update(dt, &self.layout);
        if turned && self.settings.random {
            self.switch_to_random_pet();
        }
        // A held or pressed pet keeps still, frame and all.
        if !self.pet.is_held() && self.press.is_none() {
            self.advance_frame(dt);
        }
        // A failed redraw is skipped; the next tick tries again.
        let _ = self.present();

        if now.duration_since(self.last_raise) >= RAISE_INTERVAL {
            self.last_raise = now;
            window::raise(self.hwnd);
        }
    }

    /// Re-reads monitors after a display or taskbar change.
    pub fn refresh_layout(&mut self) {
        self.layout = Layout::query();
        self.layout.set_disabled(&self.settings.disabled_monitors);
        self.pet.relocate(&self.layout);
    }

    /// Restarts timing after the loop was blocked, for example by the context menu.
    pub fn resume(&mut self) {
        self.last_tick = Instant::now();
    }

    fn advance_frame(&mut self, dt: Duration) {
        let frames = &self.sprite.animation.frames;
        self.frame_elapsed += dt;
        loop {
            let delay = frames[self.frame].delay;
            if self.frame_elapsed < delay {
                break;
            }
            self.frame_elapsed -= delay;
            self.frame = (self.frame + 1) % frames.len();
        }
    }

    fn present(&self) -> Result<()> {
        self.sprite.surface.present(
            self.hwnd,
            self.pet.x(),
            self.pet.y(),
            self.pet.pose(),
            self.frame,
        )
    }
}

/// Loads the pet at `preferred`, or else the next one that works.
fn load_first_working(
    pets: &[PetEntry],
    preferred: usize,
    problems: &mut Vec<String>,
) -> Option<(usize, LoadedPet)> {
    (0..pets.len())
        .map(|offset| (preferred + offset) % pets.len())
        .find_map(|index| match pets[index].load() {
            Ok(loaded) => Some((index, loaded)),
            Err(e) => {
                problems.push(format!("{}: {e}", pets[index].id));
                None
            }
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn trail(points: &[(u64, (i32, i32))]) -> VecDeque<(Instant, (i32, i32))> {
        let start = Instant::now();
        points
            .iter()
            .map(|&(ms, p)| (start + Duration::from_millis(ms), p))
            .collect()
    }

    #[test]
    fn throw_speed_comes_from_recent_movement() {
        let (vx, vy) = throw_velocity(&trail(&[(0, (0, 0)), (50, (50, -25))]), THROW_SCALE);
        assert!(
            (vx - 1000.0 * THROW_SCALE).abs() < 1.0 && (vy + 500.0 * THROW_SCALE).abs() < 1.0,
            "{vx} {vy}"
        );
    }

    #[test]
    fn slow_or_short_movement_is_a_drop() {
        assert_eq!(
            throw_velocity(&trail(&[(0, (0, 0)), (80, (5, 5))]), THROW_SCALE),
            (0.0, 0.0)
        );
        assert_eq!(
            throw_velocity(&trail(&[(0, (0, 0)), (5, (50, 0))]), THROW_SCALE),
            (0.0, 0.0)
        );
        assert_eq!(
            throw_velocity(&trail(&[(0, (0, 0))]), THROW_SCALE),
            (0.0, 0.0)
        );
    }

    #[test]
    fn throw_speed_is_capped() {
        let (vx, vy) = throw_velocity(&trail(&[(0, (0, 0)), (20, (4000, 0))]), THROW_SCALE);
        assert!((vx - MAX_THROW_SPEED).abs() < 1.0 && vy.abs() < 0.001);
    }

    #[test]
    fn throw_strength_scales_speed_and_cap() {
        let slow = trail(&[(0, (0, 0)), (50, (50, 0))]);
        let (weak, _) = throw_velocity(&slow, 0.35);
        let (strong, _) = throw_velocity(&slow, 1.4);
        assert!((weak - 350.0).abs() < 1.0, "{weak}");
        assert!((strong - 1400.0).abs() < 1.0, "{strong}");
        let fast = trail(&[(0, (0, 0)), (20, (4000, 0))]);
        let (capped, _) = throw_velocity(&fast, 1.4);
        assert!((capped - 2.0 * MAX_THROW_SPEED).abs() < 1.0, "{capped}");
    }
}
