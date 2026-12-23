//! Pet movement: walks along the floor of its monitor, crosses to neighbouring monitors
//! whose floors line up, turns around now and then, jumps when clicked, and can be picked
//! up and dropped with the mouse.

use std::time::Duration;

use crate::monitors::{Edge, Layout};

/// Largest floor height difference the pet steps across between monitors, in pixels.
pub const MAX_FLOOR_STEP: i32 = 64;

/// Chance of turning around at each random roll.
const TURN_CHANCE: f64 = 0.5;

/// Jump gravity in pixels per second squared. A 20 px jump lasts about 0.3 s.
const GRAVITY: f32 = 2000.0;
/// Gravity while thrown or dropped. Stronger than for jumps, so a throw follows the flick
/// instead of floating: a fall from the top of a 1080 px screen takes about 0.57 s.
const THROW_GRAVITY: f32 = 6500.0;

/// Share of sideways speed lost per second in the air when thrown.
const AIR_DRAG: f32 = 0.3;
/// Sideways slowing in pixels per second squared while sliding after a throw.
const GROUND_FRICTION: f32 = 6000.0;
/// Share of speed kept when bouncing off a wall.
const WALL_BOUNCE: f32 = 0.6;
/// Share of falling speed kept when bouncing off the floor, and the slowest fall that
/// still bounces.
const FLOOR_BOUNCE: f32 = 0.35;
const MIN_BOUNCE_SPEED: f32 = 250.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Facing {
    Left,
    Right,
}

impl Facing {
    fn sign(self) -> f32 {
        match self {
            Self::Left => -1.0,
            Self::Right => 1.0,
        }
    }

    fn flipped(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

/// Size and movement settings of the current pet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body {
    pub width: i32,
    pub height: i32,
    /// Pixels per second.
    pub speed: f32,
    /// Pixels to move the pet down (positive) or up (negative) from the floor.
    pub ground_offset: i32,
}

/// How high each jump goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum JumpMode {
    /// Always the configured height.
    #[default]
    Static,
    /// A random height from [`DYNAMIC_MIN_FRACTION`] of the configured height up to all of it.
    Dynamic,
}

impl JumpMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Static => "static",
            Self::Dynamic => "dynamic",
        }
    }
}

/// Smallest dynamic jump, as a share of the configured height, so no jump is invisible.
pub const DYNAMIC_MIN_FRACTION: f32 = 0.1;

/// App-wide behaviour settings, the same for every pet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Behavior {
    /// Jump height in pixels: the height of every jump, or the most in dynamic mode.
    /// 0 turns jumping off.
    pub jump_height: f32,
    pub jump_mode: JumpMode,
    /// A click in mid-air jumps again from the current height.
    pub double_jump: bool,
    /// A thrown or dropped pet bounces when it lands.
    pub bounce: bool,
    /// The pet rolls for a random turn every `turn_min_secs..=turn_max_secs` seconds.
    pub turn_min_secs: u64,
    pub turn_max_secs: u64,
}

/// Position and walking state. Positions are the window's top-left corner.
pub struct Pet {
    x: f32,
    y: i32,
    body: Body,
    behavior: Behavior,
    facing: Facing,
    /// Height above the floor while in the air, in pixels.
    lift: f32,
    /// Upward speed in pixels per second while in the air; negative when falling.
    rise_speed: f32,
    airborne: bool,
    /// Thrown or dropped: flying or sliding, not walking, until it comes to rest.
    thrown: bool,
    /// Sideways speed in pixels per second while thrown; negative is to the left.
    side_speed: f32,
    /// Index of the monitor whose floor the pet stands on.
    monitor: Option<usize>,
    /// Where the pet was picked up, `(monitor, x)`, while the user holds it.
    held_from: Option<(Option<usize>, f32)>,
    until_turn_check: Duration,
    rng: fastrand::Rng,
}

impl Pet {
    /// Places the pet at a random spot on the primary monitor, facing a random way.
    pub fn new(body: Body, behavior: Behavior, layout: &Layout, rng: fastrand::Rng) -> Self {
        let mut pet = Self {
            x: 0.0,
            y: 0,
            body,
            behavior,
            facing: Facing::Left,
            lift: 0.0,
            rise_speed: 0.0,
            airborne: false,
            thrown: false,
            side_speed: 0.0,
            monitor: None,
            held_from: None,
            until_turn_check: Duration::ZERO,
            rng,
        };
        pet.schedule_turn_check();
        pet.place_on(layout.home_index(), layout);
        pet
    }

    /// Puts the pet on the floor of monitor `index`, `offset` pixels from its left edge.
    /// Returns `false`, changing nothing, when that monitor is missing or not allowed.
    pub fn place_at(&mut self, index: usize, offset: i32, layout: &Layout) -> bool {
        let Some(monitor) = layout.get(index).filter(|m| m.enabled) else {
            return false;
        };
        self.monitor = Some(index);
        self.x = (monitor.bounds.left + offset) as f32;
        self.keep_inside(layout);
        self.snap_to_floor(layout);
        true
    }

    /// The monitor the pet is on and its distance from that monitor's left edge.
    pub fn spot(&self, layout: &Layout) -> Option<(usize, i32)> {
        let index = self.monitor?;
        Some((index, self.x() - layout.get(index)?.bounds.left))
    }

    /// The point on the floor under the pet's center, in screen pixels.
    pub fn floor_point(&self, layout: &Layout) -> Option<(i32, i32)> {
        let monitor = layout.get(self.monitor?)?;
        Some((self.center() as i32, monitor.floor()))
    }

    pub fn is_held(&self) -> bool {
        self.held_from.is_some()
    }

    /// The user picked the pet up. It stops walking and jumping until dropped.
    pub fn pick_up(&mut self) {
        if self.held_from.is_none() {
            self.held_from = Some((self.monitor, self.x));
        }
        self.lift = 0.0;
        self.rise_speed = 0.0;
        self.airborne = false;
        self.thrown = false;
        self.side_speed = 0.0;
    }

    /// Moves the held pet so its window's top-left corner is at `(x, y)`.
    pub fn move_held(&mut self, x: i32, y: i32) {
        if self.held_from.is_some() {
            self.x = x as f32;
            self.y = y;
        }
    }

    /// Lets go of the pet without throwing it.
    #[cfg(test)]
    pub fn drop(&mut self, layout: &Layout) {
        self.throw(layout, (0.0, 0.0));
    }

    /// Lets go of the pet moving at `velocity` (pixels per second, `y` down). Over an
    /// allowed monitor it flies from there and lands on a floor; anywhere else it goes
    /// back to where it was picked up.
    pub fn throw(&mut self, layout: &Layout, velocity: (f32, f32)) {
        let Some((from_monitor, from_x)) = self.held_from.take() else {
            return;
        };
        let middle = self.y + self.body.height / 2;
        let target = layout
            .index_at(self.center() as i32, middle)
            .filter(|&i| layout.monitors[i].enabled);
        let Some(index) = target else {
            self.monitor = from_monitor;
            self.x = from_x;
            self.keep_inside(layout);
            self.snap_to_floor(layout);
            return;
        };
        self.monitor = Some(index);
        self.keep_inside(layout);
        let standing_y =
            layout.monitors[index].floor() - self.body.height + self.body.ground_offset;
        // Let go below the floor (on the taskbar): start from the floor instead.
        self.lift = (standing_y - self.y).max(0) as f32;
        self.rise_speed = -velocity.1;
        self.side_speed = velocity.0;
        self.airborne = self.lift > 0.0 || self.rise_speed > 0.0;
        if !self.airborne {
            self.rise_speed = 0.0;
        }
        self.thrown = self.airborne || self.side_speed != 0.0;
        if self.side_speed != 0.0 {
            self.facing = if self.side_speed < 0.0 {
                Facing::Left
            } else {
                Facing::Right
            };
        }
        self.snap_to_floor(layout);
    }

    pub fn x(&self) -> i32 {
        self.x.round() as i32
    }

    pub fn y(&self) -> i32 {
        self.y
    }

    pub fn facing(&self) -> Facing {
        self.facing
    }

    /// Changes jump and turn settings. The next random turn is re-timed with the new range.
    pub fn set_behavior(&mut self, behavior: Behavior) {
        if behavior != self.behavior {
            self.behavior = behavior;
            self.schedule_turn_check();
        }
    }

    /// Switches to a pet of another size or speed, keeping its center where it is.
    pub fn set_body(&mut self, body: Body, layout: &Layout) {
        let center = self.center();
        self.body = body;
        self.x = center - body.width as f32 / 2.0;
        self.keep_inside(layout);
        self.snap_to_floor(layout);
    }

    /// Finds the pet's monitor again after the monitor layout or the allowed monitors
    /// changed. A pet on a monitor that is gone or not allowed moves to the home monitor.
    pub fn relocate(&mut self, layout: &Layout) {
        if self.is_held() {
            return;
        }
        let feet = self.y + self.body.height - self.body.ground_offset - 1;
        match layout
            .index_at(self.center() as i32, feet)
            .filter(|&i| layout.monitors[i].enabled)
        {
            Some(index) => {
                self.monitor = Some(index);
                self.keep_inside(layout);
                self.snap_to_floor(layout);
            }
            None => self.place_on(layout.home_index(), layout),
        }
    }

    /// Starts a jump. In mid-air, jumps again from the current height when double jump is
    /// on. Ignored when jumping is turned off.
    pub fn jump(&mut self) {
        if self.is_held() {
            return;
        }
        let max = self.behavior.jump_height;
        if max <= 0.0 || (self.airborne && !self.behavior.double_jump) {
            return;
        }
        let height = match self.behavior.jump_mode {
            JumpMode::Static => max,
            JumpMode::Dynamic => {
                max * (DYNAMIC_MIN_FRACTION + (1.0 - DYNAMIC_MIN_FRACTION) * self.rng.f32())
            }
        };
        // The launch speed that rises exactly `height` above where the pet is now.
        self.rise_speed = (2.0 * self.gravity() * height).sqrt();
        self.airborne = true;
    }

    /// Advances the pet by `dt`. Returns `true` when the pet turned around at random
    /// (not when it bounced off a screen edge).
    pub fn update(&mut self, dt: Duration, layout: &Layout) -> bool {
        if self.is_held() {
            return false;
        }
        let mut turned = false;
        if self.thrown {
            self.fly(dt, layout);
        } else {
            turned = self.random_turn(dt);
            self.walk(dt, layout);
        }
        self.advance_jump(dt);
        if self.thrown && !self.airborne && self.side_speed == 0.0 {
            // Came to rest: back to walking.
            self.thrown = false;
        }
        self.snap_to_floor(layout);
        turned
    }

    /// Sideways movement while thrown: air drag in flight, friction when sliding. Passes
    /// over to allowed monitors beyond an edge; bounces off edges with no monitor beyond,
    /// or a monitor that is turned off. The walls go up forever, so the pet cannot fly
    /// over them through the open top of the screen.
    fn fly(&mut self, dt: Duration, layout: &Layout) {
        let Some(index) = self.monitor else { return };
        let Some(monitor) = layout.get(index) else {
            return;
        };
        let secs = dt.as_secs_f32();
        if self.airborne {
            self.side_speed *= (-AIR_DRAG * secs).exp();
        } else {
            let slowing = GROUND_FRICTION * secs;
            self.side_speed = if self.side_speed.abs() <= slowing {
                0.0
            } else {
                self.side_speed - slowing * self.side_speed.signum()
            };
        }
        if self.side_speed == 0.0 {
            return;
        }
        self.x += self.side_speed * secs;

        let edge = if self.side_speed > 0.0 {
            Edge::Right
        } else {
            Edge::Left
        };
        let at_wall = match edge {
            Edge::Right => self.x + self.body.width as f32 > monitor.work.right as f32,
            Edge::Left => self.x < monitor.work.left as f32,
        };
        if !at_wall {
            return;
        }
        // Where the pet's feet are, and where they would be above the next floor.
        let feet = monitor.floor() - self.lift.round() as i32;
        let next = layout
            .flight_neighbor(index, edge, feet)
            .filter(|&i| layout.monitors[i].enabled)
            .map(|i| {
                (
                    i,
                    self.lift + (layout.monitors[i].floor() - monitor.floor()) as f32,
                )
            })
            // A floor above the pet's feet is a wall too.
            .filter(|&(_, lift)| lift >= 0.0);
        if let Some((next, lift)) = next {
            let center = self.center();
            let crossed = match edge {
                Edge::Right => center >= monitor.bounds.right as f32,
                Edge::Left => center < monitor.bounds.left as f32,
            };
            if crossed {
                self.monitor = Some(next);
                self.lift = lift;
                if lift > 0.0 && !self.airborne {
                    // Slid off onto a lower floor: falls.
                    self.airborne = true;
                    self.rise_speed = 0.0;
                }
            }
        } else {
            self.x = match edge {
                Edge::Right => self.max_x(monitor.work.right),
                Edge::Left => monitor.work.left as f32,
            };
            self.side_speed = -self.side_speed * WALL_BOUNCE;
            self.facing = self.facing.flipped();
        }
    }

    /// Moves along the jump arc. Exact for constant gravity, so the peak does not depend on
    /// the tick length. Landing is always on the floor.
    fn advance_jump(&mut self, dt: Duration) {
        if !self.airborne {
            return;
        }
        let dt = dt.as_secs_f32();
        let gravity = self.gravity();
        self.lift += self.rise_speed * dt - gravity * dt * dt / 2.0;
        self.rise_speed -= gravity * dt;
        if self.lift <= 0.0 {
            self.lift = 0.0;
            let impact = -self.rise_speed;
            if self.thrown && self.behavior.bounce && impact > MIN_BOUNCE_SPEED {
                self.rise_speed = impact * FLOOR_BOUNCE;
            } else {
                self.rise_speed = 0.0;
                self.airborne = false;
            }
        }
    }

    fn gravity(&self) -> f32 {
        if self.thrown { THROW_GRAVITY } else { GRAVITY }
    }

    fn center(&self) -> f32 {
        self.x + self.body.width as f32 / 2.0
    }

    /// Puts the pet at a random spot on the monitor's floor, facing a random way.
    fn place_on(&mut self, index: Option<usize>, layout: &Layout) {
        self.monitor = index;
        if let Some(monitor) = index.and_then(|i| layout.get(i)) {
            let left = monitor.work.left;
            let right = (monitor.work.right - self.body.width).max(left);
            self.x = self.rng.i32(left..=right) as f32;
            self.facing = if self.rng.bool() {
                Facing::Left
            } else {
                Facing::Right
            };
        }
        self.snap_to_floor(layout);
    }

    fn random_turn(&mut self, dt: Duration) -> bool {
        match self.until_turn_check.checked_sub(dt) {
            Some(left) if !left.is_zero() => {
                self.until_turn_check = left;
                false
            }
            _ => {
                self.schedule_turn_check();
                let turn = self.rng.f64() < TURN_CHANCE;
                if turn {
                    self.facing = self.facing.flipped();
                }
                turn
            }
        }
    }

    fn schedule_turn_check(&mut self) {
        let Behavior {
            turn_min_secs,
            turn_max_secs,
            ..
        } = self.behavior;
        let secs = self
            .rng
            .u64(turn_min_secs..=turn_max_secs.max(turn_min_secs));
        self.until_turn_check = Duration::from_secs(secs.max(1));
    }

    fn walk(&mut self, dt: Duration, layout: &Layout) {
        let Some(index) = self.monitor else { return };
        let Some(monitor) = layout.get(index) else {
            return;
        };

        self.x += self.facing.sign() * self.body.speed * dt.as_secs_f32();
        let left_neighbor = layout.neighbor(index, Edge::Left, MAX_FLOOR_STEP);
        let right_neighbor = layout.neighbor(index, Edge::Right, MAX_FLOOR_STEP);

        // Hand over to the neighbour once the pet's center crosses the edge.
        let center = self.center();
        if let Some(next) = right_neighbor.filter(|_| center >= monitor.bounds.right as f32) {
            self.monitor = Some(next);
            return;
        }
        if let Some(next) = left_neighbor.filter(|_| center < monitor.bounds.left as f32) {
            self.monitor = Some(next);
            return;
        }

        // Turn around at edges with nowhere to go.
        if left_neighbor.is_none() && self.x <= monitor.work.left as f32 {
            self.x = monitor.work.left as f32;
            self.facing = Facing::Right;
        } else if right_neighbor.is_none() && self.x >= self.max_x(monitor.work.right) {
            self.x = self.max_x(monitor.work.right);
            self.facing = Facing::Left;
        }
    }

    /// Clamps the pet inside its monitor after a size or layout change.
    fn keep_inside(&mut self, layout: &Layout) {
        if let Some(monitor) = self.monitor.and_then(|i| layout.get(i)) {
            let max_x = self.max_x(monitor.work.right).max(monitor.work.left as f32);
            self.x = self.x.clamp(monitor.work.left as f32, max_x);
        }
    }

    fn max_x(&self, right: i32) -> f32 {
        (right - self.body.width) as f32
    }

    fn snap_to_floor(&mut self, layout: &Layout) {
        if let Some(monitor) = self.monitor.and_then(|i| layout.get(i)) {
            let lift = self.lift.round() as i32;
            self.y = monitor.floor() - self.body.height + self.body.ground_offset - lift;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitors::tests::four_monitor_layout;

    const BEHAVIOR: Behavior = Behavior {
        jump_height: 20.0,
        jump_mode: JumpMode::Static,
        double_jump: true,
        bounce: true,
        turn_min_secs: 10,
        turn_max_secs: 30,
    };

    const BODY: Body = Body {
        width: 100,
        height: 50,
        speed: 100.0,
        ground_offset: 0,
    };

    /// A pet on the primary monitor, facing left, so tests start from a known direction.
    fn pet() -> Pet {
        let mut pet = Pet::new(
            BODY,
            BEHAVIOR,
            &four_monitor_layout(),
            fastrand::Rng::with_seed(1),
        );
        pet.facing = Facing::Left;
        pet
    }

    /// Walks in steps of 10 ms without random turns.
    fn walk_for(pet: &mut Pet, secs: f32) {
        let layout = four_monitor_layout();
        for _ in 0..(secs * 100.0) as u32 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(10), &layout);
        }
    }

    #[test]
    fn starts_at_random_spot_on_primary_floor() {
        let layout = four_monitor_layout();
        let mut spots = std::collections::HashSet::new();
        let mut facings = std::collections::HashSet::new();
        for seed in 0..50 {
            let pet = Pet::new(BODY, BEHAVIOR, &layout, fastrand::Rng::with_seed(seed));
            assert_eq!(pet.monitor, Some(2));
            assert!((0..=1820).contains(&pet.x()), "inside the primary monitor");
            assert_eq!(pet.y(), 1032 - 50);
            spots.insert(pet.x());
            facings.insert(pet.facing());
        }
        assert!(spots.len() > 40, "spots vary");
        assert_eq!(facings.len(), 2, "both directions occur");
    }

    #[test]
    fn pet_wider_than_monitor_still_places() {
        let layout = four_monitor_layout();
        let wide = Body {
            width: 5000,
            ..BODY
        };
        let pet = Pet::new(wide, BEHAVIOR, &layout, fastrand::Rng::with_seed(3));
        assert_eq!(pet.x(), 0);
    }

    #[test]
    fn walks_at_its_speed() {
        let mut pet = pet();
        pet.x = 1820.0;
        pet.facing = Facing::Left;
        walk_for(&mut pet, 1.0);
        assert_eq!(pet.x(), 1720);
    }

    #[test]
    fn ground_offset_moves_pet_down() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.set_body(
            Body {
                ground_offset: 7,
                ..BODY
            },
            &layout,
        );
        assert_eq!(pet.y(), 1032 - 50 + 7);
    }

    #[test]
    fn crosses_to_connected_monitor_and_steps_floor() {
        let mut pet = pet();
        pet.x = 10.0;
        walk_for(&mut pet, 1.0);
        assert_eq!(pet.monitor, Some(3));
        assert_eq!(pet.y(), 1038 - 50);
        assert_eq!(pet.facing(), Facing::Left);
    }

    #[test]
    fn turns_at_outer_edge() {
        let mut pet = pet();
        pet.monitor = Some(3);
        pet.x = -1910.0;
        walk_for(&mut pet, 0.5);
        assert_eq!(pet.facing(), Facing::Right);
        assert!(pet.x() >= -1920);
    }

    #[test]
    fn stays_on_island_monitor() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.monitor = Some(0);
        pet.x = 5.0;
        pet.snap_to_floor(&layout);
        walk_for(&mut pet, 1.0);
        assert_eq!(pet.monitor, Some(0));
        assert_eq!(pet.facing(), Facing::Right);
        assert_eq!(pet.y(), 2232 - 50);

        pet.facing = Facing::Right;
        pet.x = 1815.0;
        walk_for(&mut pet, 1.0);
        assert_eq!(pet.monitor, Some(0));
        assert_eq!(pet.facing(), Facing::Left);
        assert!(pet.x() <= 1820);
    }

    #[test]
    fn set_body_keeps_center() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.x = 500.0;
        pet.set_body(Body { width: 50, ..BODY }, &layout);
        assert_eq!(pet.x(), 525);
    }

    #[test]
    fn relocate_finds_monitor_after_layout_change() {
        let mut layout = four_monitor_layout();
        let mut pet = pet();
        pet.monitor = Some(0);
        pet.x = 500.0;
        pet.snap_to_floor(&layout);

        // The monitor list changes order; the pet stays on the same physical monitor.
        layout.monitors.reverse();
        pet.relocate(&layout);
        assert_eq!(pet.monitor, Some(3));
        assert_eq!(pet.y(), 2232 - 50);

        // Its monitor is unplugged: back to the primary monitor.
        layout.monitors.remove(3);
        pet.relocate(&layout);
        assert_eq!(pet.monitor, layout.primary_index());
    }

    #[test]
    fn random_turn_rolls_after_timer() {
        let mut pet = pet();
        let mut turned = false;
        for _ in 0..20 {
            pet.until_turn_check = Duration::from_millis(1);
            let before = pet.facing();
            pet.random_turn(Duration::from_millis(5));
            turned |= pet.facing() != before;
            assert!(pet.until_turn_check >= Duration::from_secs(BEHAVIOR.turn_min_secs));
        }
        assert!(turned);
    }

    #[test]
    fn random_turn_is_reported() {
        let mut pet = pet();
        let mut reported = 0;
        let mut turned = 0;
        for _ in 0..40 {
            pet.until_turn_check = Duration::from_millis(1);
            let before = pet.facing();
            if pet.random_turn(Duration::from_millis(5)) {
                reported += 1;
            }
            if pet.facing() != before {
                turned += 1;
            }
        }
        assert_eq!(reported, turned);
        assert!(reported > 0);
    }

    #[test]
    fn edge_bounce_is_not_a_random_turn() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.monitor = Some(3);
        pet.x = -1919.0;
        pet.until_turn_check = Duration::from_secs(60);
        assert!(!pet.update(Duration::from_millis(50), &layout));
        assert_eq!(pet.facing(), Facing::Right);
    }

    #[test]
    fn jump_rises_to_height_and_lands() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        let ground = pet.y();
        pet.jump();
        let mut highest = 0;
        for _ in 0..100 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(5), &layout);
            highest = highest.max(ground - pet.y());
        }
        assert!((19..=20).contains(&highest), "peak {highest}");
        assert_eq!(pet.y(), ground, "back on the floor");
        assert!(!pet.airborne);
    }

    /// Runs a pet in place through the air in 5 ms steps, calling `click` before each step.
    /// Returns the highest lift and whether it landed.
    fn fly(pet: &mut Pet, steps: u32, mut click: impl FnMut(u32, &mut Pet)) -> (i32, bool) {
        let layout = four_monitor_layout();
        // Standing still keeps the pet on one monitor, so the floor stays the same.
        pet.body.speed = 0.0;
        let ground = pet.y();
        let mut highest = 0;
        for step in 0..steps {
            click(step, pet);
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(5), &layout);
            highest = highest.max(ground - pet.y());
        }
        (highest, pet.y() == ground && !pet.airborne)
    }

    #[test]
    fn double_jump_rises_from_current_height_and_lands_on_floor() {
        let mut pet = pet();
        pet.jump();
        // Second click near the top of the first jump (peak is at about 0.14 s).
        let (highest, landed) = fly(&mut pet, 400, |step, pet| {
            if step == 28 {
                pet.jump();
            }
        });
        assert!(
            (38..=40).contains(&highest),
            "about two jump heights, got {highest}"
        );
        assert!(landed, "falls back to the floor");
    }

    #[test]
    fn repeated_clicks_keep_climbing() {
        let mut pet = pet();
        pet.jump();
        let (highest, landed) = fly(&mut pet, 600, |step, pet| {
            if step == 28 || step == 56 {
                pet.jump();
            }
        });
        assert!(highest >= 58, "three jumps stacked, got {highest}");
        assert!(landed);
    }

    #[test]
    fn click_in_air_is_ignored_without_double_jump() {
        let layout = four_monitor_layout();
        let behavior = Behavior {
            double_jump: false,
            ..BEHAVIOR
        };
        let mut pet = Pet::new(BODY, behavior, &layout, fastrand::Rng::with_seed(1));
        pet.facing = Facing::Left;
        pet.jump();
        let (highest, landed) = fly(&mut pet, 200, |step, pet| {
            if step == 28 {
                pet.jump();
            }
        });
        assert!(
            (19..=20).contains(&highest),
            "single jump only, got {highest}"
        );
        assert!(landed);
    }

    #[test]
    fn dynamic_jumps_vary_within_range() {
        let layout = four_monitor_layout();
        let behavior = Behavior {
            jump_height: 100.0,
            jump_mode: JumpMode::Dynamic,
            ..BEHAVIOR
        };
        let mut pet = Pet::new(BODY, behavior, &layout, fastrand::Rng::with_seed(7));
        let mut peaks = Vec::new();
        for _ in 0..12 {
            pet.jump();
            let (highest, landed) = fly(&mut pet, 400, |_, _| {});
            assert!(landed);
            peaks.push(highest);
        }
        assert!(peaks.iter().all(|&p| (9..=100).contains(&p)), "{peaks:?}");
        let distinct: std::collections::HashSet<_> = peaks.iter().collect();
        assert!(distinct.len() > 6, "heights vary: {peaks:?}");
    }

    #[test]
    fn very_high_jump_still_lands() {
        let layout = four_monitor_layout();
        let behavior = Behavior {
            jump_height: 5000.0,
            ..BEHAVIOR
        };
        let mut pet = Pet::new(BODY, behavior, &layout, fastrand::Rng::with_seed(1));
        pet.jump();
        let (highest, landed) = fly(&mut pet, 1200, |_, _| {});
        assert!(highest > 4990, "peak {highest}");
        assert!(landed);
    }

    #[test]
    fn zero_jump_height_disables_jumping() {
        let layout = four_monitor_layout();
        let behavior = Behavior {
            jump_height: 0.0,
            ..BEHAVIOR
        };
        let mut pet = Pet::new(BODY, behavior, &layout, fastrand::Rng::with_seed(1));
        pet.jump();
        assert!(!pet.airborne);
    }

    #[test]
    fn turn_timing_follows_behavior() {
        let layout = four_monitor_layout();
        let behavior = Behavior {
            turn_min_secs: 2,
            turn_max_secs: 3,
            ..BEHAVIOR
        };
        let mut pet = Pet::new(BODY, behavior, &layout, fastrand::Rng::with_seed(1));
        for _ in 0..20 {
            pet.schedule_turn_check();
            assert!((2..=3).contains(&pet.until_turn_check.as_secs()));
        }
    }

    #[test]
    fn held_pet_stays_where_put() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.pick_up();
        pet.move_held(300, 400);
        walk_for(&mut pet, 1.0);
        pet.jump();
        pet.update(Duration::from_millis(10), &layout);
        assert_eq!((pet.x(), pet.y()), (300, 400));
    }

    #[test]
    fn dropped_pet_falls_to_floor_of_monitor_below_it() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.pick_up();
        // Over the monitor below the primary, high up.
        pet.move_held(500, 1200);
        pet.drop(&layout);
        assert_eq!(pet.monitor, Some(0));
        assert!(pet.airborne);
        assert_eq!(pet.y(), 1200, "falls from where it was let go");
        pet.body.speed = 0.0;
        let mut steps = 0;
        while pet.airborne && steps < 2000 {
            pet.update(Duration::from_millis(5), &layout);
            steps += 1;
        }
        assert!(
            !pet.airborne,
            "landed after {steps} steps, lift {} speed {}",
            pet.lift, pet.rise_speed
        );
        assert_eq!(pet.y(), 2232 - 50);
        assert_eq!(pet.x(), 500);
    }

    #[test]
    fn click_while_falling_after_drop_jumps_again() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.pick_up();
        pet.move_held(500, 400);
        pet.drop(&layout);
        let before = pet.y();
        pet.jump();
        pet.update(Duration::from_millis(20), &layout);
        assert!(pet.y() < before, "rises instead of falling");
    }

    #[test]
    fn dropped_on_taskbar_stands_on_floor() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.pick_up();
        pet.move_held(500, 1040);
        pet.drop(&layout);
        assert_eq!(pet.monitor, Some(2));
        assert!(!pet.airborne);
        assert_eq!(pet.y(), 1032 - 50);
    }

    #[test]
    fn dropped_in_gap_or_on_disabled_monitor_goes_back() {
        let mut layout = four_monitor_layout();
        let mut pet = pet();
        let start = (pet.x(), pet.y(), pet.monitor);

        pet.pick_up();
        pet.move_held(5000, 300); // off every monitor
        pet.drop(&layout);
        assert_eq!((pet.x(), pet.y(), pet.monitor), start);

        layout.set_disabled(&[crate::monitors::MonitorRef::of(&layout.monitors[0])]);
        pet.pick_up();
        pet.move_held(500, 1500); // over the monitor that is turned off
        pet.drop(&layout);
        assert_eq!((pet.x(), pet.y(), pet.monitor), start);
        assert!(!pet.is_held());
    }

    #[test]
    fn starts_on_first_allowed_monitor_when_primary_is_off() {
        let mut layout = four_monitor_layout();
        layout.set_disabled(&[crate::monitors::MonitorRef::of(&layout.monitors[2])]);
        let pet = Pet::new(BODY, BEHAVIOR, &layout, fastrand::Rng::with_seed(3));
        assert_eq!(pet.monitor, Some(0));
        assert_eq!(pet.y(), 2232 - 50);
    }

    #[test]
    fn relocate_moves_pet_off_disabled_monitor() {
        let mut layout = four_monitor_layout();
        let mut pet = pet();
        assert!(pet.place_at(1, 400, &layout));
        layout.set_disabled(&[crate::monitors::MonitorRef::of(&layout.monitors[1])]);
        pet.relocate(&layout);
        assert_eq!(pet.monitor, Some(2));
    }

    #[test]
    fn place_at_restores_saved_spot() {
        let mut layout = four_monitor_layout();
        let mut pet = pet();
        assert!(pet.place_at(3, 700, &layout));
        assert_eq!((pet.x(), pet.y()), (-1920 + 700, 1038 - 50));
        assert_eq!(pet.spot(&layout), Some((3, 700)));
        assert!(
            pet.place_at(3, 99_999, &layout),
            "clamped inside the monitor"
        );
        assert_eq!(pet.x(), -100);
        assert!(!pet.place_at(7, 0, &layout), "missing monitor");
        layout.set_disabled(&[crate::monitors::MonitorRef::of(&layout.monitors[3])]);
        assert!(!pet.place_at(3, 0, &layout), "monitor turned off");
    }

    /// A pet held at `(x, y)` and thrown with `velocity`.
    fn thrown_pet(layout: &Layout, x: i32, y: i32, velocity: (f32, f32)) -> Pet {
        let mut pet = pet();
        pet.pick_up();
        pet.move_held(x, y);
        pet.throw(layout, velocity);
        pet
    }

    /// Runs until the throw is over (at most `secs`). Returns the monitors visited.
    fn settle(pet: &mut Pet, layout: &Layout, secs: f32) -> Vec<usize> {
        let mut visited = Vec::new();
        for _ in 0..(secs * 200.0) as u32 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(5), layout);
            if let Some(m) = pet.monitor
                && visited.last() != Some(&m)
            {
                visited.push(m);
            }
            if !pet.thrown {
                break;
            }
        }
        visited
    }

    #[test]
    fn throw_flies_sideways_lands_and_slides_to_a_stop() {
        let layout = four_monitor_layout();
        let mut pet = thrown_pet(&layout, 300, 700, (800.0, -400.0));
        assert!(pet.thrown && pet.airborne);
        assert_eq!(pet.facing, Facing::Right);
        settle(&mut pet, &layout, 5.0);
        assert!(!pet.thrown, "came to rest");
        assert_eq!(pet.y(), 1032 - 50, "on the primary floor");
        assert!(pet.x() > 500, "carried along, got {}", pet.x());
        // Walking again afterwards.
        let x = pet.x();
        walk_for(&mut pet, 0.5);
        assert_ne!(pet.x(), x);
    }

    #[test]
    fn throw_passes_over_to_allowed_monitor() {
        let layout = four_monitor_layout();
        let mut pet = thrown_pet(&layout, 1700, 500, (1500.0, -800.0));
        let visited = settle(&mut pet, &layout, 6.0);
        assert_eq!(visited, [2, 1]);
        assert_eq!(pet.y(), 1044 - 50, "on the right monitor's floor");
    }

    #[test]
    fn throw_bounces_off_edge_with_no_monitor_beyond() {
        let layout = four_monitor_layout();
        let mut pet = thrown_pet(&layout, 3500, 500, (2000.0, 0.0));
        settle(&mut pet, &layout, 6.0);
        assert_eq!(pet.monitor, Some(1));
        assert!(pet.x() <= 3840 - 100, "stayed inside");
        assert!(pet.x() < 3740, "bounced back left, got {}", pet.x());
    }

    #[test]
    fn wall_goes_up_past_the_open_top() {
        let layout = four_monitor_layout();
        // Thrown hard upwards and right on the right monitor: flies far above its top,
        // but still meets the wall at its right edge.
        let mut pet = thrown_pet(&layout, 3500, 500, (600.0, -3000.0));
        let mut highest = pet.y();
        for _ in 0..1200 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(5), &layout);
            highest = highest.min(pet.y());
            assert!(pet.x() <= 3840 - 100, "never past the wall");
        }
        assert!(highest < -100, "flew above the screen top, got {highest}");
        assert_eq!(pet.monitor, Some(1));
    }

    #[test]
    fn throw_bounces_off_turned_off_monitor() {
        let mut layout = four_monitor_layout();
        layout.set_disabled(&[crate::monitors::MonitorRef::of(&layout.monitors[1])]);
        let mut pet = thrown_pet(&layout, 1700, 500, (1500.0, -800.0));
        let visited = settle(&mut pet, &layout, 6.0);
        assert_eq!(visited, [2]);
        assert!(pet.x() <= 1920 - 100);
    }

    #[test]
    fn landing_bounces_only_when_turned_on() {
        let layout = four_monitor_layout();
        let count_landings = |bounce: bool| {
            let mut pet = thrown_pet(&layout, 800, 300, (0.0, 0.0));
            pet.behavior.bounce = bounce;
            let mut landings = 0;
            let mut was_down = false;
            for _ in 0..1000 {
                pet.until_turn_check = Duration::from_secs(60);
                pet.update(Duration::from_millis(5), &layout);
                let down = pet.lift == 0.0;
                if down && !was_down {
                    landings += 1;
                }
                was_down = down;
                if !pet.thrown {
                    break;
                }
            }
            landings
        };
        assert!(count_landings(true) >= 2, "bounces");
        assert_eq!(count_landings(false), 1, "lands once");
    }

    #[test]
    fn throw_from_gap_goes_back() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        let start = (pet.x(), pet.y());
        pet.pick_up();
        pet.move_held(5000, 300);
        pet.throw(&layout, (1500.0, -500.0));
        assert_eq!((pet.x(), pet.y()), start);
        assert!(!pet.thrown);
    }
}
