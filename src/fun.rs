//! Playful extras around the pet: squash and stretch, a dizzy sway, petting with hearts,
//! sleeping when the computer is idle, chasing the cursor and other pets, bumping into and
//! hopping over other pets, bouncing off their heads, and treats.
//!
//! [`Fun::before_update`] runs before the pet moves each tick and steers it;
//! [`Fun::after_update`] runs after and reacts to what happened; [`Fun::look`] says how to
//! draw the pet this frame.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

use crate::art;
use crate::logfile;
use crate::monitors::Layout;
use crate::pet::{Facing, Pet, Target};
use crate::settings::Settings;
use crate::window::{self, Image, Look, Overlay, Prop};

/// How long a landing squash and a takeoff stretch last.
const SQUASH_TIME: Duration = Duration::from_millis(220);
const STRETCH_TIME: Duration = Duration::from_millis(180);
/// Landings lower than this many pixels do not squash.
const SQUASH_MIN_DROP: f32 = 12.0;

/// Petting: direction changes of the cursor over the pet, each after moving at least
/// [`WIGGLE_TRAVEL`] pixels, within [`WIGGLE_WINDOW`].
const WIGGLE_TRAVEL: i32 = 8;
const WIGGLE_COUNT: usize = 4;
const WIGGLE_WINDOW: Duration = Duration::from_millis(1500);
const PETTED_REST: Duration = Duration::from_millis(2500);
const PETTING_COOLDOWN: Duration = Duration::from_secs(3);

/// A heart rises this far over this long; a sleep Z the same.
const HEART_RISE: f32 = 40.0;
const HEART_TIME: Duration = Duration::from_millis(1300);
const Z_RISE: f32 = 34.0;
const Z_TIME: Duration = Duration::from_millis(2400);
const Z_EVERY: Duration = Duration::from_millis(900);
/// The hop when a sleeping pet wakes up, in pixels.
const WAKE_HOP: f32 = 25.0;

/// The cursor is near the floor when it is at most this far above it, or this far below
/// (over the taskbar), and this close sideways.
const NEAR_ABOVE: i32 = 220;
const NEAR_BELOW: i32 = 80;
const NEAR_SIDE: i32 = 600;
/// Chases of the cursor and of other pets: how often to roll, and how long they last.
const CURSOR_ROLL_EVERY: Duration = Duration::from_millis(2500);
const PET_ROLL_EVERY: Duration = Duration::from_secs(3);
const CHASE_SECS: std::ops::RangeInclusive<u64> = 4..=7;
const CURSOR_CHASE_SPEED: f32 = 1.6;
const PET_CHASE_SPEED: f32 = 1.5;
const PET_CHASE_REACH: i32 = 700;
/// Jumping at a cursor held above the pet's head: how long it must hover there first, the
/// lowest reach when the jump height is small, and the time between jumps.
const CATCH_HOVER: Duration = Duration::from_millis(350);
const CATCH_MIN_REACH: f32 = 60.0;
const CATCH_COOLDOWN: Duration = Duration::from_millis(1500);

/// Other pets: how often to look for them, how close in height floors count as the same,
/// how far into another pet a bump reaches, and the time between bumps.
const OTHERS_EVERY: Duration = Duration::from_millis(100);
const SAME_FLOOR: i32 = 12;
const BUMP_DEPTH: i32 = 12;
const BUMP_COOLDOWN: Duration = Duration::from_millis(2500);
/// Sideways push when bouncing off another pet's head, in pixels per second.
const HEAD_PUSH: f32 = 250.0;

/// Treats: most at once, how long one stays, falling gravity, the running speed to one,
/// how close counts as reaching it, and the rest while eating.
const MAX_TREATS: usize = 5;
const TREAT_LIFETIME: Duration = Duration::from_secs(90);
const TREAT_GRAVITY: f32 = 1600.0;
const TREAT_SPEED: f32 = 1.8;
const TREAT_REACH: f32 = 6.0;
const EATING_REST: Duration = Duration::from_secs(2);
/// A treat lands at least this far from the pet when there is room.
const TREAT_MIN_DISTANCE: i32 = 200;

/// A rectangle on screen: `(left, top, right, bottom)`.
type Rect = (i32, i32, i32, i32);

#[derive(Clone, Copy)]
enum Squash {
    Land(f32),
    TakeOff,
}

/// What the pet is walking to.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Goal {
    Treat(u64),
    Cursor,
    Pet,
}

struct Treat {
    id: u64,
    prop: Prop,
    x: i32,
    y: f32,
    fall_speed: f32,
    floor: i32,
    landed: bool,
    /// The pet could not reach it.
    unreachable: bool,
    born: Instant,
}

/// What the pet needs from the app each tick.
pub struct Scene<'a> {
    pub pet: &'a mut Pet,
    pub layout: &'a Layout,
    pub settings: &'a Settings,
    /// The pet's window size in its current pose.
    pub size: (i32, i32),
    pub hwnd: HWND,
    /// The mouse button is down on the pet.
    pub pressed: bool,
}

impl Scene<'_> {
    fn rect(&self) -> Rect {
        let (x, y) = (self.pet.x(), self.pet.y());
        (x, y, x + self.size.0, y + self.size.1)
    }
}

pub struct Fun {
    rng: fastrand::Rng,
    /// Time base for the sleep breathing and the dizzy sway.
    epoch: Instant,
    heart: Image,
    z: Image,
    treat: Image,

    squash: Option<(Instant, Squash)>,
    /// Start time (may be ahead) and sideways offset of each heart.
    hearts: Vec<(Instant, i32)>,
    zs: Vec<Instant>,
    next_z: Instant,

    wiggle_last: Option<i32>,
    wiggle_dir: i32,
    wiggle_travel: i32,
    wiggles: VecDeque<Instant>,
    petting_ready: Instant,

    last_input: u32,
    input_at: Instant,

    goal: Option<Goal>,
    cursor_chase_until: Option<Instant>,
    next_cursor_roll: Instant,
    hover_since: Option<Instant>,
    catch_ready: Instant,

    others: Vec<Rect>,
    others_at: Instant,
    bump_ready: Instant,
    /// Until when, and the last known center of the pet being chased.
    pet_chase: Option<(Instant, i32)>,
    next_pet_roll: Instant,
    prev_bottom: i32,

    treats: Vec<Treat>,
    next_treat_id: u64,
}

impl Fun {
    pub fn new() -> Self {
        let now = Instant::now();
        Self {
            rng: fastrand::Rng::new(),
            epoch: now,
            heart: art::heart(),
            z: art::z(),
            treat: art::treat(),
            squash: None,
            hearts: Vec::new(),
            zs: Vec::new(),
            next_z: now,
            wiggle_last: None,
            wiggle_dir: 0,
            wiggle_travel: 0,
            wiggles: VecDeque::new(),
            petting_ready: now,
            last_input: 0,
            input_at: now,
            goal: None,
            cursor_chase_until: None,
            next_cursor_roll: now + CURSOR_ROLL_EVERY,
            hover_since: None,
            catch_ready: now,
            others: Vec::new(),
            others_at: now,
            bump_ready: now,
            pet_chase: None,
            next_pet_roll: now + PET_ROLL_EVERY,
            prev_bottom: 0,
            treats: Vec::new(),
            next_treat_id: 0,
        }
    }

    /// Steers the pet before it moves: sleep, petting, chases and bumps.
    pub fn before_update(&mut self, scene: &mut Scene, now: Instant) {
        if now >= self.others_at {
            self.others_at = now + OTHERS_EVERY;
            self.others = if scene.settings.meet_pets || scene.settings.chase_pets_chance > 0 {
                window::other_pet_rects(scene.hwnd)
            } else {
                Vec::new()
            };
        }
        self.sleep(scene, now);
        if scene.settings.petting {
            self.petting(scene, now);
        }
        if scene.pet.is_asleep() || scene.pressed {
            return;
        }
        self.steer(scene, now);
        if scene.settings.chase_cursor_chance > 0 {
            self.catch_cursor(scene, now);
        }
        if scene.settings.meet_pets {
            self.bump(scene, now);
        }
    }

    /// Reacts after the pet moved: landings, head bounces, treats, and blocked targets.
    pub fn after_update(&mut self, scene: &mut Scene, now: Instant, dt: Duration) {
        if let Some(drop) = scene.pet.take_landing()
            && drop >= SQUASH_MIN_DROP
        {
            self.squash = Some((now, Squash::Land((drop / 300.0).clamp(0.2, 1.0))));
        }
        if scene.pet.take_takeoff() {
            self.squash = Some((now, Squash::TakeOff));
        }
        if scene.pet.take_target_blocked() {
            match self.goal.take() {
                Some(Goal::Treat(id)) => {
                    if let Some(treat) = self.treats.iter_mut().find(|t| t.id == id) {
                        treat.unreachable = true;
                    }
                }
                Some(Goal::Cursor) => self.cursor_chase_until = None,
                Some(Goal::Pet) => self.pet_chase = None,
                None => {}
            }
        }
        let rect = scene.rect();
        if scene.settings.meet_pets {
            self.head_bounce(scene, rect);
        }
        self.prev_bottom = rect.3;
        self.update_treats(scene, now, dt);
        self.hearts
            .retain(|&(start, _)| now < start || now.duration_since(start) < HEART_TIME);
        self.zs.retain(|&start| now.duration_since(start) < Z_TIME);
    }

    /// Drops a treat onto the pet's floor, away from the pet when there is room.
    pub fn drop_treat(&mut self, pet: &Pet, layout: &Layout) {
        let Some((index, _)) = pet.spot(layout) else {
            return;
        };
        let Some(monitor) = layout.get(index) else {
            return;
        };
        let (width, height) = (self.treat.width, self.treat.height);
        let (left, right) = (monitor.work.left + 10, monitor.work.right - width - 10);
        if right < left {
            return;
        }
        let center = pet.floor_point(layout).map_or(0, |(x, _)| x);
        let mut x = self.rng.i32(left..=right);
        for _ in 0..10 {
            if (x + width / 2 - center).abs() >= TREAT_MIN_DISTANCE {
                break;
            }
            x = self.rng.i32(left..=right);
        }
        let y = monitor.bounds.top - height;
        match Prop::new(&self.treat, x, y) {
            Ok(prop) => {
                if self.treats.len() >= MAX_TREATS {
                    self.treats.remove(0);
                }
                self.next_treat_id += 1;
                self.treats.push(Treat {
                    id: self.next_treat_id,
                    prop,
                    x,
                    y: y as f32,
                    fall_speed: 0.0,
                    floor: monitor.floor(),
                    landed: false,
                    unreachable: false,
                    born: Instant::now(),
                });
            }
            Err(e) => logfile::write(&format!("Could not show a treat: {e}")),
        }
    }

    /// Keeps the treats above other windows, as the pet is.
    pub fn raise_treats(&self) {
        for treat in &self.treats {
            treat.prop.move_to(treat.x, treat.y.round() as i32);
        }
    }

    /// How to draw the pet now: squash, stretch, sleep pose, dizzy sway and overlays.
    /// `size` is the pet's window size in its current pose.
    pub fn look(&self, pet: &Pet, settings: &Settings, size: (i32, i32), now: Instant) -> Look<'_> {
        let secs = now.duration_since(self.epoch).as_secs_f32();
        let mut scale = (1.0, 1.0);
        if pet.is_asleep() {
            scale = (1.06, 0.86 + 0.02 * (secs * 2.0).sin());
        } else if settings.squash
            && let Some((start, squash)) = self.squash
        {
            let elapsed = now.duration_since(start);
            match squash {
                Squash::Land(amount) if elapsed < SQUASH_TIME => {
                    let k = amount * (1.0 - elapsed.as_secs_f32() / SQUASH_TIME.as_secs_f32());
                    scale = (1.0 + 0.28 * k, 1.0 - 0.28 * k);
                }
                Squash::TakeOff if elapsed < STRETCH_TIME => {
                    let k = 1.0 - elapsed.as_secs_f32() / STRETCH_TIME.as_secs_f32();
                    scale = (1.0 - 0.12 * k, 1.0 + 0.18 * k);
                }
                _ => {}
            }
        }
        let dizzy = pet.dizzy_secs();
        let offset = if dizzy > 0.0 {
            let fade = dizzy.min(1.0);
            (((secs * 10.0).sin() * 3.0 * fade).round() as i32, 0)
        } else {
            (0, 0)
        };

        let (w, h) = size;
        let top = -((h as f32 * scale.1).round() as i32);
        let mut overlays = Vec::new();
        for &(start, dx) in &self.hearts {
            if now < start {
                continue;
            }
            let t = now.duration_since(start).as_secs_f32() / HEART_TIME.as_secs_f32();
            overlays.push(Overlay {
                image: &self.heart,
                x: dx - self.heart.width / 2,
                y: top - self.heart.height - 4 - (HEART_RISE * t).round() as i32,
                alpha: fade(t, 0.0, 0.6),
            });
        }
        for &start in &self.zs {
            let t = now.duration_since(start).as_secs_f32() / Z_TIME.as_secs_f32();
            overlays.push(Overlay {
                image: &self.z,
                x: w / 4 + (18.0 * t).round() as i32,
                y: top - self.z.height + 6 - (Z_RISE * t).round() as i32,
                alpha: fade(t, 0.15, 0.6),
            });
        }
        Look {
            scale,
            offset,
            overlays,
        }
    }

    /// Puts the pet to sleep after the set idle time, and wakes it with a hop on any input.
    fn sleep(&mut self, scene: &mut Scene, now: Instant) {
        let mut info = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            dwTime: 0,
        };
        // SAFETY: fills a local struct with its size set.
        if unsafe { GetLastInputInfo(&raw mut info) }.as_bool() && info.dwTime != self.last_input {
            self.last_input = info.dwTime;
            self.input_at = now;
        }
        let minutes = scene.settings.sleep_minutes;
        let tired =
            minutes > 0 && now.duration_since(self.input_at) >= Duration::from_secs(minutes * 60);
        let pet = &mut *scene.pet;
        if tired && !pet.is_asleep() && pet.is_grounded() && !scene.pressed {
            pet.set_asleep(true);
            pet.set_target(None);
            self.goal = None;
            self.next_z = now;
        } else if !tired && pet.is_asleep() {
            pet.set_asleep(false);
            pet.leap(WAKE_HOP, 0.0);
            self.zs.clear();
        }
        if pet.is_asleep() && now >= self.next_z {
            self.zs.push(now);
            self.next_z = now + Z_EVERY;
        }
    }

    /// Wiggling the cursor back and forth over the pet pets it.
    fn petting(&mut self, scene: &mut Scene, now: Instant) {
        let (left, top, right, bottom) = scene.rect();
        let (cx, cy) = cursor();
        let over = (left - 4..=right + 4).contains(&cx) && (top - 4..=bottom + 4).contains(&cy);
        if !over || scene.pressed {
            self.wiggle_last = None;
            self.wiggles.clear();
            return;
        }
        if let Some(last) = self.wiggle_last {
            let dx = cx - last;
            if dx != 0 {
                let dir = dx.signum();
                if dir != self.wiggle_dir {
                    if self.wiggle_travel >= WIGGLE_TRAVEL {
                        self.wiggles.push_back(now);
                    }
                    self.wiggle_dir = dir;
                    self.wiggle_travel = 0;
                }
                self.wiggle_travel += dx.abs();
            }
        }
        self.wiggle_last = Some(cx);
        while self
            .wiggles
            .front()
            .is_some_and(|&t| now.duration_since(t) > WIGGLE_WINDOW)
        {
            self.wiggles.pop_front();
        }
        if self.wiggles.len() >= WIGGLE_COUNT
            && now >= self.petting_ready
            && scene.pet.is_grounded()
        {
            self.wiggles.clear();
            self.petting_ready = now + PETTING_COOLDOWN;
            scene.pet.rest(PETTED_REST);
            self.add_hearts(3, scene.size.0, now);
        }
    }

    fn add_hearts(&mut self, count: u32, width: i32, now: Instant) {
        let spread = (width / 3).max(1);
        for i in 0..count {
            let start = now + Duration::from_millis(250 * u64::from(i));
            self.hearts.push((start, self.rng.i32(-spread..=spread)));
        }
    }

    /// Picks what the pet walks to: a treat first, then the cursor, then another pet.
    fn steer(&mut self, scene: &mut Scene, now: Instant) {
        let pet = &*scene.pet;
        let floor = pet.floor_point(scene.layout);
        let treat = floor.and_then(|(cx, floor)| {
            self.treats
                .iter()
                .filter(|t| t.landed && !t.unreachable)
                .min_by_key(|t| {
                    (
                        (t.floor - floor).abs() > 2,
                        (t.x + self.treat.width / 2 - cx).abs(),
                    )
                })
                .map(|t| (t.id, (t.x + self.treat.width / 2) as f32))
        });
        let goal = if let Some((id, x)) = treat {
            Some((
                Goal::Treat(id),
                Target {
                    x,
                    speed: TREAT_SPEED,
                },
            ))
        } else if let Some(x) = self.cursor_chase(scene, now) {
            Some((
                Goal::Cursor,
                Target {
                    x: x as f32,
                    speed: CURSOR_CHASE_SPEED,
                },
            ))
        } else {
            self.pet_chase_target(scene, now).map(|x| {
                (
                    Goal::Pet,
                    Target {
                        x: x as f32,
                        speed: PET_CHASE_SPEED,
                    },
                )
            })
        };
        self.goal = goal.map(|(g, _)| g);
        scene.pet.set_target(goal.map(|(_, t)| t));
    }

    /// The cursor's x while the pet chases it. Starts and ends chases.
    fn cursor_chase(&mut self, scene: &Scene, now: Instant) -> Option<i32> {
        let chance = scene.settings.chase_cursor_chance;
        if chance == 0 {
            self.cursor_chase_until = None;
            return None;
        }
        let (cx, cy) = cursor();
        let pet = &*scene.pet;
        let near = pet
            .floor_point(scene.layout)
            .zip(pet.spot(scene.layout))
            .is_some_and(|((x, floor), (index, _))| {
                scene.layout.index_at(cx, cy) == Some(index)
                    && cy >= floor - NEAR_ABOVE
                    && cy <= floor + NEAR_BELOW
                    && (cx - x).abs() <= NEAR_SIDE
            });
        if let Some(until) = self.cursor_chase_until {
            if near && now < until {
                return Some(cx);
            }
            self.cursor_chase_until = None;
        }
        if now >= self.next_cursor_roll {
            self.next_cursor_roll = now + CURSOR_ROLL_EVERY;
            if near && pet.is_grounded() && self.rng.u32(0..100) < chance {
                let secs = self.rng.u64(CHASE_SECS);
                self.cursor_chase_until = Some(now + Duration::from_secs(secs));
                return Some(cx);
            }
        }
        None
    }

    /// Jumps at a cursor held just above the pet's head.
    fn catch_cursor(&mut self, scene: &mut Scene, now: Instant) {
        let (left, top, right, _) = scene.rect();
        let (cx, cy) = cursor();
        let reach = scene.settings.jump_height.max(CATCH_MIN_REACH);
        let above = (left..=right).contains(&cx) && cy < top && (top - cy) as f32 <= reach;
        if !above {
            self.hover_since = None;
            return;
        }
        let since = *self.hover_since.get_or_insert(now);
        if now.duration_since(since) >= CATCH_HOVER
            && now >= self.catch_ready
            && scene.pet.is_grounded()
        {
            self.catch_ready = now + CATCH_COOLDOWN;
            scene.pet.jump();
        }
    }

    /// Other pets standing on the same floor as this one.
    fn same_floor(&self, rect: Rect) -> impl Iterator<Item = Rect> + '_ {
        self.others
            .iter()
            .copied()
            .filter(move |o| (o.3 - rect.3).abs() <= SAME_FLOOR)
    }

    /// The center of the pet being chased. Starts and ends chases.
    fn pet_chase_target(&mut self, scene: &Scene, now: Instant) -> Option<i32> {
        let chance = scene.settings.chase_pets_chance;
        if chance == 0 {
            self.pet_chase = None;
            return None;
        }
        let rect = scene.rect();
        let center = i32::midpoint(rect.0, rect.2);
        let width = rect.2 - rect.0;
        if let Some((until, last)) = self.pet_chase {
            let found = self
                .same_floor(rect)
                .min_by_key(|o| (i32::midpoint(o.0, o.2) - last).abs());
            if let Some(o) = found
                && now < until
            {
                let other = i32::midpoint(o.0, o.2);
                // Close enough: the chase ends and the pets meet.
                if (other - center).abs() > (width + o.2 - o.0) / 2 + 2 {
                    self.pet_chase = Some((until, other));
                    return Some(other);
                }
            }
            self.pet_chase = None;
            return None;
        }
        if now < self.next_pet_roll || !scene.pet.is_grounded() {
            return None;
        }
        self.next_pet_roll = now + PET_ROLL_EVERY;
        let nearest = self
            .same_floor(rect)
            .map(|o| i32::midpoint(o.0, o.2))
            .filter(|&other| (other - center).abs() <= PET_CHASE_REACH)
            .min_by_key(|&other| (other - center).abs())?;
        if self.rng.u32(0..100) >= chance {
            return None;
        }
        let secs = self.rng.u64(CHASE_SECS);
        self.pet_chase = Some((now + Duration::from_secs(secs), nearest));
        Some(nearest)
    }

    /// Walking into another pet on the same floor: turns around, or hops over it.
    fn bump(&mut self, scene: &mut Scene, now: Instant) {
        let pet = &*scene.pet;
        if now < self.bump_ready || !pet.is_grounded() || pet.is_still() {
            return;
        }
        let rect = scene.rect();
        let center = i32::midpoint(rect.0, rect.2);
        let facing = pet.facing();
        let hit = self.same_floor(rect).find(|o| {
            let other = i32::midpoint(o.0, o.2);
            match facing {
                Facing::Right => rect.2 >= o.0 && rect.2 <= o.0 + BUMP_DEPTH && other > center,
                Facing::Left => rect.0 <= o.2 && rect.0 >= o.2 - BUMP_DEPTH && other < center,
            }
        });
        let Some(o) = hit else { return };
        self.bump_ready = now + BUMP_COOLDOWN;
        if self.rng.bool() {
            scene.pet.turn_around();
        } else {
            let height = (o.3 - o.1) as f32 * 1.1 + 12.0;
            let distance = match facing {
                Facing::Right => o.2 + 6 - rect.0,
                Facing::Left => rect.2 - (o.0 - 6),
            };
            scene.pet.leap(height, distance as f32);
        }
    }

    /// Falling onto another pet's head bounces off it.
    fn head_bounce(&mut self, scene: &mut Scene, rect: Rect) {
        if !scene.pet.is_airborne() || scene.pet.rise_speed() >= 0.0 || self.prev_bottom == 0 {
            return;
        }
        let width = rect.2 - rect.0;
        let center = i32::midpoint(rect.0, rect.2);
        let hit = self.others.iter().find(|o| {
            let overlap = rect.2.min(o.2) - rect.0.max(o.0);
            overlap >= width.min(o.2 - o.0) / 3 && o.1 > self.prev_bottom && o.1 <= rect.3
        });
        if let Some(o) = hit {
            let side = (center - i32::midpoint(o.0, o.2)).signum();
            let side = if side == 0 {
                if self.rng.bool() { 1 } else { -1 }
            } else {
                side
            };
            scene.pet.bounce_off(side as f32 * HEAD_PUSH);
        }
    }

    /// Treats fall to the floor, expire, and get eaten when the pet reaches one.
    fn update_treats(&mut self, scene: &mut Scene, now: Instant, dt: Duration) {
        if !scene.settings.treats {
            self.treats.clear();
            return;
        }
        let dt = dt.as_secs_f32();
        let height = self.treat.height;
        let gravity = TREAT_GRAVITY * scene.settings.gravity as f32 / 100.0;
        for treat in &mut self.treats {
            if treat.landed {
                continue;
            }
            treat.fall_speed += gravity * dt;
            treat.y += treat.fall_speed * dt;
            if treat.y + height as f32 >= treat.floor as f32 {
                treat.y = (treat.floor - height) as f32;
                treat.landed = true;
            }
            treat.prop.move_to(treat.x, treat.y.round() as i32);
        }
        self.treats
            .retain(|t| now.duration_since(t.born) < TREAT_LIFETIME);

        let pet = &*scene.pet;
        let Some((cx, floor)) = pet.floor_point(scene.layout) else {
            return;
        };
        if !pet.is_grounded() {
            return;
        }
        let half = self.treat.width / 2;
        let eaten = self.treats.iter().position(|t| {
            t.landed
                && (t.floor - floor).abs() <= 2
                && ((t.x + half - cx) as f32).abs() <= TREAT_REACH
        });
        if let Some(index) = eaten {
            self.treats.remove(index);
            scene.pet.set_target(None);
            scene.pet.rest(EATING_REST);
            self.goal = None;
            self.add_hearts(2, scene.size.0, now);
        }
    }
}

/// 1 while `t` (0 to 1) is between `fade_in` and `fade_out`, rising and falling linearly
/// outside them.
fn fade(t: f32, fade_in: f32, fade_out: f32) -> f32 {
    if t < fade_in {
        t / fade_in
    } else if t > fade_out {
        ((1.0 - t) / (1.0 - fade_out)).max(0.0)
    } else {
        1.0
    }
}

fn cursor() -> (i32, i32) {
    let mut point = POINT::default();
    // SAFETY: writes the cursor position into a local.
    unsafe {
        let _ = GetCursorPos(&raw mut point);
    }
    (point.x, point.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fades_in_and_out() {
        assert!((fade(0.0, 0.2, 0.6)).abs() < 1e-6);
        assert!((fade(0.1, 0.2, 0.6) - 0.5).abs() < 1e-6);
        assert!((fade(0.4, 0.2, 0.6) - 1.0).abs() < 1e-6);
        assert!((fade(0.8, 0.2, 0.6) - 0.5).abs() < 1e-6);
        assert!((fade(1.0, 0.0, 0.6)).abs() < 1e-6);
    }

    #[test]
    fn same_floor_ignores_pets_at_other_heights() {
        let mut fun = Fun::new();
        fun.others = vec![(0, 0, 50, 100), (60, 50, 110, 108), (200, 0, 250, 300)];
        let mine = (300, 0, 350, 105);
        let found: Vec<Rect> = fun.same_floor(mine).collect();
        assert_eq!(found, vec![(0, 0, 50, 100), (60, 50, 110, 108)]);
    }
}
