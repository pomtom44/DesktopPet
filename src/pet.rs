//! Pet movement: walks along the floor of its monitor, crosses to neighbouring monitors
//! whose floors line up, turns around now and then, jumps when clicked, and can be picked
//! up and dropped with the mouse.
//!
//! At the edges of a floor it may fall to a lower monitor or climb to a higher one. An edge is
//! a wall (where the pet would turn around) or the end of a stretch of floor that passes over
//! a lower monitor, like a bridge. The pet never falls from the middle of a floor and never
//! climbs down.
//!
//! Base jumps: at a wall or a crossing to another monitor, the pet may climb part way up the
//! edge and leap off, falling back down in an arc.

use std::time::Duration;

use crate::monitors::{Edge, Layout};

/// Largest floor height difference the pet steps across between monitors, in pixels.
pub const MAX_FLOOR_STEP: i32 = 64;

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

/// How long a pet that climbed off the top of its screen stays out of sight before it walks
/// onto the higher floor, in milliseconds.
const VOID_WAIT_MS: std::ops::RangeInclusive<u64> = 1000..=2000;

/// Lowest base jump climb, in pixels, when the screen is tall enough.
const BASE_JUMP_MIN: i32 = 150;
/// Room kept between the top of a base jump climb and the top of the screen, in pixels.
const BASE_JUMP_TOP_MARGIN: i32 = 20;
/// Sideways and upward speed of the leap off the edge, in pixels per second.
const LEAP_SIDE_SPEED: std::ops::RangeInclusive<f32> = 350.0..=700.0;
const LEAP_RISE_SPEED: std::ops::RangeInclusive<f32> = 200.0..=600.0;

/// Extra sideways distance a falling pet covers past the edge of the floor it lands on, so it
/// lands fully on it.
const LANDING_MARGIN: f32 = 2.0;

/// A fall from at least this high, in pixels, leaves the pet dizzy (when turned on).
const DIZZY_DROP: f32 = 400.0;
/// How long dizziness lasts: this long after a fall of [`DIZZY_DROP`], one second more for
/// each further 300 pixels, and never longer than the most.
const DIZZY_MIN_SECS: f32 = 2.5;
const DIZZY_MAX_SECS: f32 = 6.0;
/// A dizzy pet walks at this share of its speed and staggers: it may turn every so often,
/// in milliseconds.
const DIZZY_SPEED: f32 = 0.35;
const DIZZY_TURN_MS: std::ops::RangeInclusive<u64> = 300..=900;
/// A pet walking to a target stops this close to it, in pixels.
const TARGET_REACHED: f32 = 4.0;
/// Least and most bounce speed off another pet's head, in pixels per second.
const HEAD_BOUNCE: std::ops::RangeInclusive<f32> = 500.0..=1400.0;

/// What the window shows: the pet walking one way, or climbing a wall on one side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pose {
    Walk(Facing),
    Climb(Edge),
}

/// A climb up the inside of a wall of the pet's monitor.
#[derive(Clone, Copy, Debug)]
struct Climb {
    /// The side of the monitor the wall is on.
    wall: Edge,
    /// Screen x of the wall.
    wall_x: i32,
    /// Screen y of the bottom of the climbing pet. It goes up as the pet climbs.
    bottom: f32,
    /// The floor at the top: its monitor, its y, and where the pet stands on it.
    target: usize,
    top: i32,
    target_x: f32,
    /// Set when the higher floor is above the top of the pet's screen, with a gap between the
    /// screens: the y of that top. The pet climbs out of sight, waits, then walks onto the
    /// higher floor from its edge.
    void_top: Option<i32>,
    /// Time left out of sight, once the pet has climbed off the top.
    wait: Option<Duration>,
    /// A base jump: at the top the pet leaps off this way instead of stepping onto a floor.
    leap: Option<Facing>,
}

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
    /// Chance, from 0 to 1, of turning around at each random roll.
    pub turn_chance: f32,
    /// Chance, from 0 to 1, of a base jump each time the pet reaches a wall or a crossing.
    pub base_jump_chance: f32,
    /// Gravity as a share of normal: 1 is normal, below 1 floatier, above 1 heavier.
    pub gravity: f32,
    /// Chance, from 0 to 1, of falling to a lower monitor each time the pet reaches an edge
    /// with one below.
    pub fall_chance: f32,
    /// Chance, from 0 to 1, of climbing each time the pet reaches a wall with a higher floor
    /// above.
    pub climb_chance: f32,
    /// A big fall leaves the pet dizzy for a few seconds.
    pub dizzy: bool,
}

/// Somewhere the pet walks to instead of wandering: a treat, the cursor or another pet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Screen x the pet's center walks to.
    pub x: f32,
    /// Walking speed as a share of normal.
    pub speed: f32,
}

/// Position and walking state. Positions are the window's top-left corner.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent states of one pet"
)]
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
    /// The mouse button is down on the pet: it stops walking and climbing until released.
    paused: bool,
    climb: Option<Climb>,
    until_turn_check: Duration,
    /// Time left being dizzy, and until its next stagger.
    dizzy_left: Duration,
    stagger_in: Duration,
    /// Where the pet walks to, if anywhere.
    target: Option<Target>,
    /// The pet turned at a wall while walking to its target: it cannot get there.
    target_blocked: bool,
    /// Time left standing still: eating, being petted.
    rest_left: Duration,
    asleep: bool,
    /// Highest lift since leaving the floor, for the height of the next landing.
    peak_lift: f32,
    /// The height of the last landing, until taken.
    landing: Option<f32>,
    /// The pet left the floor by jumping, until taken.
    took_off: bool,
    /// In a hop from [`Pet::leap`]: lands where it aimed, without bouncing or sliding.
    hopping: bool,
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
            paused: false,
            climb: None,
            until_turn_check: Duration::ZERO,
            dizzy_left: Duration::ZERO,
            stagger_in: Duration::ZERO,
            target: None,
            target_blocked: false,
            rest_left: Duration::ZERO,
            asleep: false,
            peak_lift: 0.0,
            landing: None,
            took_off: false,
            hopping: false,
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

    /// The mouse button went down on the pet (`true`) or was released (`false`). While it is
    /// down the pet stops walking and climbing; jumps and falls carry on.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    pub fn is_climbing(&self) -> bool {
        self.climb.is_some()
    }

    /// In the air: jumping, falling or thrown.
    pub fn is_airborne(&self) -> bool {
        self.airborne
    }

    /// On the floor and walking normally: not held, climbing, thrown or in the air.
    pub fn is_grounded(&self) -> bool {
        !self.is_held() && !self.is_climbing() && !self.thrown && !self.airborne
    }

    /// Upward speed in pixels per second; negative while falling.
    pub fn rise_speed(&self) -> f32 {
        self.rise_speed
    }

    /// Seconds of dizziness left; 0 when not dizzy.
    pub fn dizzy_secs(&self) -> f32 {
        self.dizzy_left.as_secs_f32()
    }

    /// Walks towards `target` instead of wandering, or wanders again with `None`.
    pub fn set_target(&mut self, target: Option<Target>) {
        self.target = target;
    }

    /// Whether the pet gave up on its target because a wall was in the way. Clears it.
    pub fn take_target_blocked(&mut self) -> bool {
        std::mem::take(&mut self.target_blocked)
    }

    /// Stands still for `time`, then walks on.
    pub fn rest(&mut self, time: Duration) {
        self.rest_left = self.rest_left.max(time);
    }

    /// Lies down to sleep (`true`) or wakes up. A sleeping pet does not walk.
    pub fn set_asleep(&mut self, asleep: bool) {
        self.asleep = asleep;
    }

    pub fn is_asleep(&self) -> bool {
        self.asleep
    }

    /// Standing still on the floor: resting, asleep, or at its target. Its animation stops.
    pub fn is_still(&self) -> bool {
        let at_target = self
            .target
            .is_some_and(|t| (t.x - self.center()).abs() <= TARGET_REACHED);
        self.is_grounded() && (self.asleep || !self.rest_left.is_zero() || at_target)
    }

    /// The height fallen in the last landing, in pixels, if it landed since the last call.
    pub fn take_landing(&mut self) -> Option<f32> {
        self.landing.take()
    }

    /// Whether the pet jumped off the floor since the last call.
    pub fn take_takeoff(&mut self) -> bool {
        std::mem::take(&mut self.took_off)
    }

    /// Turns around on the spot.
    pub fn turn_around(&mut self) {
        if self.climb.is_none() {
            self.facing = self.facing.flipped();
        }
    }

    /// Leaps from the floor `height` pixels up and `distance` pixels the way it faces, as a
    /// throw: used to hop over another pet. Works with jumping turned off.
    pub fn leap(&mut self, height: f32, distance: f32) {
        if !self.is_grounded() || height <= 0.0 {
            return;
        }
        self.thrown = true;
        let gravity = self.gravity();
        self.rise_speed = (2.0 * gravity * height).sqrt();
        let flight = 2.0 * self.rise_speed / gravity;
        self.side_speed = self.facing.sign() * distance / flight;
        self.airborne = true;
        self.took_off = true;
        self.hopping = true;
    }

    /// Bounces up off another pet's head while falling, pushed `push` pixels per second
    /// sideways. Ignored unless falling.
    pub fn bounce_off(&mut self, push: f32) {
        if !self.airborne || self.rise_speed >= 0.0 || self.is_held() || self.is_climbing() {
            return;
        }
        self.rise_speed = (-self.rise_speed * 0.8).clamp(*HEAD_BOUNCE.start(), *HEAD_BOUNCE.end());
        self.side_speed = push;
        self.hopping = false;
        self.thrown = true;
        if push != 0.0 {
            self.facing = if push < 0.0 {
                Facing::Left
            } else {
                Facing::Right
            };
        }
    }

    /// The user picked the pet up. It stops walking and jumping until dropped.
    pub fn pick_up(&mut self) {
        self.climb = None;
        if self.held_from.is_none() {
            self.held_from = Some((self.monitor, self.x));
        }
        self.lift = 0.0;
        self.rise_speed = 0.0;
        self.airborne = false;
        self.thrown = false;
        self.side_speed = 0.0;
        self.peak_lift = 0.0;
        self.asleep = false;
        self.hopping = false;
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

    /// Left edge of the window. A climbing pet is turned on its side, against the wall.
    pub fn x(&self) -> i32 {
        match self.climb {
            Some(climb) => match climb.wall {
                Edge::Right => climb.wall_x - self.body.height + self.body.ground_offset,
                Edge::Left => climb.wall_x - self.body.ground_offset,
            },
            None => self.x.round() as i32,
        }
    }

    /// Top edge of the window.
    pub fn y(&self) -> i32 {
        match self.climb {
            Some(climb) => climb.bottom.round() as i32 - self.body.width,
            None => self.y,
        }
    }

    pub fn facing(&self) -> Facing {
        self.facing
    }

    pub fn pose(&self) -> Pose {
        match self.climb {
            Some(climb) => Pose::Climb(climb.wall),
            None => Pose::Walk(self.facing),
        }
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
        self.climb = None;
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
        self.climb = None;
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
        if self.is_held() || self.is_climbing() {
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
        self.took_off = !self.airborne;
        self.airborne = true;
    }

    /// Launches straight up `multiplier` times the jump height, whatever the jump mode. Used
    /// for a charged launch from the floor, so it is ignored in the air, while held or
    /// climbing, and when jumping is turned off.
    pub fn launch(&mut self, multiplier: f32) {
        if self.is_held() || self.is_climbing() || self.airborne {
            return;
        }
        let height = self.behavior.jump_height * multiplier;
        if height <= 0.0 {
            return;
        }
        self.rise_speed = (2.0 * self.gravity() * height).sqrt();
        self.airborne = true;
        self.took_off = true;
    }

    /// Advances the pet by `dt`. Returns `true` when the pet turned around at random
    /// (not when it bounced off a screen edge).
    pub fn update(&mut self, dt: Duration, layout: &Layout) -> bool {
        if self.is_held() {
            return false;
        }
        self.dizzy_left = self.dizzy_left.saturating_sub(dt);
        if self.climb.is_some() {
            if !self.paused {
                self.advance_climb(dt, layout);
            }
            return false;
        }
        let mut turned = false;
        if self.thrown {
            self.fly(dt, layout);
        } else if !self.paused && !self.asleep {
            if self.rest_left.is_zero() {
                if self.target.is_none() {
                    turned = self.random_turn(dt);
                }
                self.stagger(dt);
                self.walk(dt, layout);
            } else {
                self.rest_left = self.rest_left.saturating_sub(dt);
            }
        }
        self.advance_jump(dt, layout);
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
        } else if let Some(up) = layout.floor_past_wall(index, edge, feet) {
            // High above a floor that reaches past this wall: carries on over that floor.
            self.lift -= (monitor.floor() - layout.monitors[up].floor()) as f32;
            self.monitor = Some(up);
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
    /// the tick length. Lands on the first floor the pet's feet come down onto: its own, or a
    /// higher one it rose above.
    fn advance_jump(&mut self, dt: Duration, layout: &Layout) {
        if !self.airborne {
            return;
        }
        let dt = dt.as_secs_f32();
        let gravity = self.gravity();
        let lift_before = self.lift;
        self.lift += self.rise_speed * dt - gravity * dt * dt / 2.0;
        self.rise_speed -= gravity * dt;
        self.peak_lift = self.peak_lift.max(self.lift);
        if self.rise_speed < 0.0
            && let Some(index) = self.monitor
            && let Some(monitor) = layout.get(index)
        {
            let floor = monitor.floor() as f32;
            if let Some(up) = layout.floor_between(
                index,
                self.center() as i32,
                floor - lift_before,
                floor - self.lift,
            ) {
                self.lift -= (monitor.floor() - layout.monitors[up].floor()) as f32;
                self.monitor = Some(up);
            }
        }
        if self.lift <= 0.0 {
            self.lift = 0.0;
            self.landed();
            let impact = -self.rise_speed;
            if std::mem::take(&mut self.hopping) {
                self.side_speed = 0.0;
                self.rise_speed = 0.0;
                self.airborne = false;
            } else if self.thrown && self.behavior.bounce && impact > MIN_BOUNCE_SPEED {
                self.rise_speed = impact * FLOOR_BOUNCE;
            } else {
                self.rise_speed = 0.0;
                self.airborne = false;
            }
        }
    }

    fn gravity(&self) -> f32 {
        let base = if self.thrown { THROW_GRAVITY } else { GRAVITY };
        base * self.behavior.gravity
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
                let turn = self.roll(self.behavior.turn_chance);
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
        let grounded = !self.airborne;
        let dizzy = !self.dizzy_left.is_zero();
        let mut speed = self.body.speed;
        if let Some(target) = self.target {
            let ahead = target.x - self.center();
            if ahead.abs() <= TARGET_REACHED {
                return;
            }
            self.facing = if ahead < 0.0 {
                Facing::Left
            } else {
                Facing::Right
            };
            // Never walks past it.
            speed = (speed * target.speed).min(ahead.abs() / dt.as_secs_f32().max(1e-3));
        }
        if dizzy {
            speed *= DIZZY_SPEED;
        }
        let before_x = self.x;
        let before_below = self.monitor_below(layout);

        self.x += self.facing.sign() * speed * dt.as_secs_f32();

        // The ends of a stretch of floor over a lower monitor, like a bridge: one roll each
        // time the pet walks onto or off it. A dizzy pet does not risk it.
        if grounded && !dizzy {
            let after_below = self.monitor_below(layout);
            if after_below != before_below {
                if let Some(below) = before_below {
                    let after_x = self.x;
                    self.x = before_x;
                    if self.try_fall(below, layout) {
                        return;
                    }
                    self.x = after_x;
                }
                if let Some(below) = after_below
                    && self.try_fall(below, layout)
                {
                    return;
                }
            }
        }

        let left_neighbor = layout.neighbor(index, Edge::Left, MAX_FLOOR_STEP);
        let right_neighbor = layout.neighbor(index, Edge::Right, MAX_FLOOR_STEP);

        // Reaching a crossing to another monitor: a chance of a base jump first.
        if grounded {
            let width = self.body.width as f32;
            let (edge, neighbor, reached) = match self.facing {
                Facing::Right => {
                    let line = monitor.work.right as f32;
                    (
                        Edge::Right,
                        right_neighbor,
                        before_x + width < line && self.x + width >= line,
                    )
                }
                Facing::Left => {
                    let line = monitor.work.left as f32;
                    (Edge::Left, left_neighbor, before_x > line && self.x <= line)
                }
            };
            if !dizzy && neighbor.is_some() && reached && self.try_base_jump(edge, true, layout) {
                return;
            }
        }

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

        // A wall ahead: the edge the pet walks towards, with no monitor to step onto.
        let (edge, wall_x, at_wall) = match self.facing {
            Facing::Right => (
                Edge::Right,
                self.max_x(monitor.work.right),
                right_neighbor.is_none() && self.x >= self.max_x(monitor.work.right),
            ),
            Facing::Left => (
                Edge::Left,
                monitor.work.left as f32,
                left_neighbor.is_none() && self.x <= monitor.work.left as f32,
            ),
        };
        if !at_wall {
            return;
        }
        if !grounded && self.over_wall(index, edge, layout) {
            return;
        }
        self.x = wall_x;
        if grounded && !dizzy && self.at_wall(edge, layout) {
            return;
        }
        self.facing = self.facing.flipped();
        if self.target.take().is_some() {
            self.target_blocked = true;
        }
    }

    /// Lands on a floor: notes the height fallen, and makes the pet dizzy after a big fall.
    fn landed(&mut self) {
        let drop = std::mem::take(&mut self.peak_lift);
        if drop <= 0.0 {
            return;
        }
        self.landing = Some(drop);
        if self.behavior.dizzy && drop >= DIZZY_DROP {
            let secs = (DIZZY_MIN_SECS + (drop - DIZZY_DROP) / 300.0).min(DIZZY_MAX_SECS);
            self.dizzy_left = self.dizzy_left.max(Duration::from_secs_f32(secs));
            self.stagger_in = Duration::ZERO;
        }
    }

    /// A dizzy pet staggers: every so often it may lurch round the other way.
    fn stagger(&mut self, dt: Duration) {
        if self.dizzy_left.is_zero() || self.target.is_some() {
            return;
        }
        match self.stagger_in.checked_sub(dt) {
            Some(left) if !left.is_zero() => self.stagger_in = left,
            _ => {
                self.stagger_in = Duration::from_millis(self.rng.u64(DIZZY_TURN_MS));
                if self.rng.bool() {
                    self.facing = self.facing.flipped();
                }
            }
        }
    }

    /// A jumping pet at a wall whose feet are above a higher floor beyond it carries on onto
    /// that floor. Returns `true` when it does.
    fn over_wall(&mut self, index: usize, edge: Edge, layout: &Layout) -> bool {
        let Some(monitor) = layout.get(index) else {
            return false;
        };
        let feet = monitor.floor() - self.lift.round() as i32;
        if let Some(up) = layout.floor_past_wall(index, edge, feet) {
            self.lift -= (monitor.floor() - layout.monitors[up].floor()) as f32;
            self.monitor = Some(up);
            return true;
        }
        // Beside it: the pet goes on over that floor at once, walking onto it from its edge.
        let Some(up) = layout
            .higher_beside(index, edge)
            .filter(|&i| layout.monitors[i].floor() >= feet)
        else {
            return false;
        };
        self.lift -= (monitor.floor() - layout.monitors[up].floor()) as f32;
        self.monitor = Some(up);
        true
    }

    /// The pet reached a wall on foot. It may climb to a higher floor, or fall to a lower
    /// monitor beyond the wall or below it. Returns `true` when it does either.
    fn at_wall(&mut self, edge: Edge, layout: &Layout) -> bool {
        let Some(index) = self.monitor else {
            return false;
        };
        if let Some(climb) = self.climb_target(index, edge, layout)
            && self.roll(self.behavior.climb_chance)
        {
            self.climb = Some(climb);
            return true;
        }
        if let Some(lower) = layout.lower_beside(index, edge)
            && self.try_fall(lower, layout)
        {
            return true;
        }
        // The end of a floor over a lower monitor: turns, then steps off.
        if let Some(below) = self.monitor_below(layout) {
            self.facing = self.facing.flipped();
            if self.try_fall(below, layout) {
                return true;
            }
            self.facing = self.facing.flipped();
        }
        self.try_base_jump(edge, false, layout)
    }

    /// Rolls the base jump chance at `edge` of the pet's monitor and, on success, starts
    /// climbing it. From a wall the pet leaps back away from it; from a crossing it leaps
    /// back or on across, at random.
    fn try_base_jump(&mut self, edge: Edge, crossing: bool, layout: &Layout) -> bool {
        let Some(monitor) = self.monitor.and_then(|i| layout.get(i)) else {
            return false;
        };
        let room = monitor.floor() - monitor.bounds.top - self.body.width - BASE_JUMP_TOP_MARGIN;
        if self.body.speed <= 0.0 || room <= 0 || !self.roll(self.behavior.base_jump_chance) {
            return false;
        }
        let height = self.rng.i32(BASE_JUMP_MIN.min(room)..=room);
        let away = match edge {
            Edge::Right => Facing::Left,
            Edge::Left => Facing::Right,
        };
        let leap = if crossing && self.rng.bool() {
            away.flipped()
        } else {
            away
        };
        let (wall_x, x) = match edge {
            Edge::Right => (monitor.work.right, monitor.work.right - self.body.width),
            Edge::Left => (monitor.work.left, monitor.work.left),
        };
        self.x = x as f32;
        self.climb = Some(Climb {
            wall: edge,
            wall_x,
            bottom: monitor.floor() as f32,
            target: self.monitor.unwrap_or_default(),
            top: monitor.floor() - height,
            target_x: x as f32,
            void_top: None,
            wait: None,
            leap: Some(leap),
        });
        true
    }

    /// The top of a base jump climb: leaps off the edge and falls in an arc.
    fn leap_off(&mut self, climb: Climb, facing: Facing, layout: &Layout) {
        let Some(monitor) = layout.get(climb.target) else {
            return;
        };
        self.monitor = Some(climb.target);
        self.x = climb.target_x;
        self.facing = facing;
        self.lift = (monitor.floor() as f32 - climb.bottom).max(0.0);
        let side = self.rng.f32() * (LEAP_SIDE_SPEED.end() - LEAP_SIDE_SPEED.start())
            + LEAP_SIDE_SPEED.start();
        let rise = self.rng.f32() * (LEAP_RISE_SPEED.end() - LEAP_RISE_SPEED.start())
            + LEAP_RISE_SPEED.start();
        self.side_speed = facing.sign() * side;
        self.rise_speed = rise;
        self.airborne = true;
        self.thrown = true;
        self.snap_to_floor(layout);
    }

    /// Where a climb up `edge` of monitor `index` leads: the higher floor beyond the wall,
    /// or the floor of a monitor right above. The nearer floor wins.
    fn climb_target(&self, index: usize, edge: Edge, layout: &Layout) -> Option<Climb> {
        let monitor = layout.get(index)?;
        if self.body.speed <= 0.0 {
            return None;
        }
        let width = self.body.width;
        let beside = layout
            .higher_beside(index, edge)
            .map(|i| (i, &layout.monitors[i]))
            // The pet fits on the floor above.
            .filter(|(_, m)| m.work.width() >= width)
            .map(|(i, m)| {
                // From out of sight it walks in from beyond the edge; otherwise it steps on.
                let unseen = m.floor() < monitor.bounds.top;
                let x = match (edge, unseen) {
                    (Edge::Right, false) => m.work.left,
                    (Edge::Right, true) => m.work.left - width,
                    (Edge::Left, false) => m.work.right - width,
                    (Edge::Left, true) => m.work.right,
                };
                (i, m.floor(), x as f32, unseen)
            });
        let left = self.x.round() as i32;
        // A monitor right above touches this one, so that climb is always in sight.
        let above = layout
            .above(index, left, left + width)
            .map(|i| (i, layout.monitors[i].floor(), self.x, false));
        let (target, top, target_x, unseen) = match (beside, above) {
            (Some(a), Some(b)) => {
                if a.1 >= b.1 {
                    a
                } else {
                    b
                }
            }
            (a, b) => a.or(b)?,
        };
        Some(Climb {
            wall: edge,
            wall_x: match edge {
                Edge::Right => monitor.work.right,
                Edge::Left => monitor.work.left,
            },
            bottom: monitor.floor() as f32,
            target,
            top,
            target_x,
            void_top: unseen.then_some(monitor.bounds.top),
            wait: None,
            leap: None,
        })
    }

    /// Climbs at walking speed. At the top the pet stands on the new floor and walks on.
    /// When the floor at the top is past a gap between screens, the pet climbs until it is
    /// off the top of its screen, waits out of sight for a second or two, then walks onto the
    /// higher floor from the edge on the side it climbed.
    fn advance_climb(&mut self, dt: Duration, layout: &Layout) {
        let Some(mut climb) = self.climb else { return };
        let arrived = if let Some(void_top) = climb.void_top {
            match climb.wait {
                None => {
                    climb.bottom -= self.body.speed * dt.as_secs_f32();
                    if climb.bottom <= void_top as f32 {
                        climb.bottom = void_top as f32;
                        let ms = self.rng.u64(VOID_WAIT_MS);
                        climb.wait = Some(Duration::from_millis(ms));
                    }
                    false
                }
                Some(left) => match left.checked_sub(dt) {
                    Some(left) if !left.is_zero() => {
                        climb.wait = Some(left);
                        false
                    }
                    _ => true,
                },
            }
        } else {
            climb.bottom -= self.body.speed * dt.as_secs_f32();
            climb.bottom <= climb.top as f32
        };
        if !arrived {
            self.climb = Some(climb);
            return;
        }
        self.climb = None;
        if let Some(facing) = climb.leap {
            self.leap_off(climb, facing, layout);
            return;
        }
        self.monitor = Some(climb.target);
        self.x = climb.target_x;
        if climb.void_top.is_some() {
            // Walks in from beyond the edge, facing the way it climbed.
            self.facing = match climb.wall {
                Edge::Right => Facing::Right,
                Edge::Left => Facing::Left,
            };
            self.lift = 0.0;
            self.snap_to_floor(layout);
            return;
        }
        self.lift = 0.0;
        self.keep_inside(layout);
        self.snap_to_floor(layout);
    }

    /// The allowed monitor right under the pet's monitor that the whole pet is over.
    fn monitor_below(&self, layout: &Layout) -> Option<usize> {
        let left = self.x.round() as i32;
        layout.below(self.monitor?, left, left + self.body.width)
    }

    /// Rolls the fall chance and, on success, steps off towards monitor `target`, which has a
    /// lower floor. Never falls where the pet would not land fully on it.
    fn try_fall(&mut self, target: usize, layout: &Layout) -> bool {
        let Some(side_speed) = self.fall_speed(target, layout) else {
            return false;
        };
        if !self.roll(self.behavior.fall_chance) {
            return false;
        }
        let (Some(from), Some(to)) = (self.monitor.and_then(|i| layout.get(i)), layout.get(target))
        else {
            return false;
        };
        self.lift = (to.floor() - from.floor()) as f32;
        self.monitor = Some(target);
        self.rise_speed = 0.0;
        self.airborne = true;
        self.thrown = true;
        self.side_speed = side_speed;
        true
    }

    /// The sideways speed for a fall onto monitor `target`: walking speed where there is room,
    /// and enough to land fully on it when it starts beyond the pet. `None` when the pet
    /// cannot land fully on it, or it is not lower.
    fn fall_speed(&self, target: usize, layout: &Layout) -> Option<f32> {
        let from = layout.get(self.monitor?)?;
        let to = layout.get(target)?;
        let drop = (to.floor() - from.floor()) as f32;
        if drop <= 0.0 {
            return None;
        }
        let secs = (2.0 * drop / (THROW_GRAVITY * self.behavior.gravity)).sqrt();
        let width = self.body.width as f32;
        let (needed, room) = match self.facing {
            Facing::Right => (
                to.work.left as f32 - self.x,
                to.work.right as f32 - width - self.x,
            ),
            Facing::Left => (
                self.x + width - to.work.right as f32,
                self.x - to.work.left as f32,
            ),
        };
        let needed = if needed > 0.0 {
            needed + LANDING_MARGIN
        } else {
            0.0
        };
        if room < needed {
            return None;
        }
        let travel = (self.body.speed * secs).min(room).max(needed);
        // Air drag slows the pet: it covers v (1 - e^(-k t)) / k in t seconds.
        let speed = travel * AIR_DRAG / (1.0 - (-AIR_DRAG * secs).exp());
        Some(self.facing.sign() * speed)
    }

    /// `true` with probability `chance`. A chance of 0 never succeeds and uses no random number.
    fn roll(&mut self, chance: f32) -> bool {
        chance > 0.0 && self.rng.f32() < chance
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
        turn_chance: 0.5,
        base_jump_chance: 0.0,
        gravity: 1.0,
        fall_chance: 0.0,
        climb_chance: 0.0,
        dizzy: false,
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

    /// Runs `pet` on the four-monitor layout in 10 ms steps without random turns.
    fn tick_for(pet: &mut Pet, secs: f32) {
        let layout = four_monitor_layout();
        for _ in 0..(secs * 100.0) as u32 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(10), &layout);
        }
    }

    #[test]
    fn big_fall_makes_the_pet_dizzy_and_slow() {
        let mut calm = pet();
        let mut pet = pet();
        pet.behavior.dizzy = true;
        pet.behavior.jump_height = 500.0;
        pet.launch(1.0);
        tick_for(&mut pet, 1.5);
        assert!(pet.dizzy_secs() > 1.0, "dizzy after a 500 px fall");
        assert!(pet.take_landing().is_some_and(|h| h > 450.0));

        calm.behavior.dizzy = true;
        calm.behavior.jump_height = 100.0;
        calm.launch(1.0);
        tick_for(&mut calm, 1.0);
        assert!(calm.dizzy_secs() <= 0.0, "a small hop is fine");
    }

    #[test]
    fn dizziness_needs_the_setting() {
        let mut pet = pet();
        pet.behavior.jump_height = 500.0;
        pet.launch(1.0);
        tick_for(&mut pet, 1.5);
        assert!(pet.dizzy_secs() <= 0.0);
    }

    #[test]
    fn walks_to_a_target_and_stops_there() {
        let mut pet = pet();
        let goal = pet.center() + 100.0;
        pet.set_target(Some(Target {
            x: goal,
            speed: 2.0,
        }));
        tick_for(&mut pet, 3.0);
        assert!(
            (pet.center() - goal).abs() <= TARGET_REACHED,
            "at {}",
            pet.center()
        );
        assert!(pet.is_still());
        assert_eq!(pet.facing(), Facing::Right);
    }

    #[test]
    fn a_wall_in_the_way_gives_up_the_target() {
        let layout = four_monitor_layout();
        // Near the left wall of the bottom monitor, which has no floor-level neighbour there.
        let mut pet = pet_on(&layout, 0, 5.0, Facing::Left, 0.0, 0.0);
        pet.set_target(Some(Target {
            x: -10_000.0,
            speed: 1.0,
        }));
        tick_for(&mut pet, 1.0);
        assert!(pet.take_target_blocked());
    }

    #[test]
    fn resting_and_sleeping_pets_stand_still() {
        let mut pet = pet();
        let x = pet.x();
        pet.rest(Duration::from_secs(1));
        tick_for(&mut pet, 0.5);
        assert_eq!(pet.x(), x);
        assert!(pet.is_still());
        tick_for(&mut pet, 1.0);
        assert_ne!(pet.x(), x, "walks on after resting");

        let x = pet.x();
        pet.set_asleep(true);
        tick_for(&mut pet, 1.0);
        assert_eq!(pet.x(), x);
        assert!(pet.is_still());
    }

    #[test]
    fn leap_carries_the_pet_the_distance() {
        let mut pet = pet();
        pet.body.speed = 0.0;
        let start = pet.x();
        pet.leap(100.0, 200.0);
        assert!(pet.take_takeoff());
        tick_for(&mut pet, 2.0);
        let moved = start - pet.x();
        assert!((180..=260).contains(&moved), "moved {moved}");
        assert!(pet.is_grounded());
    }

    #[test]
    fn bounces_off_a_head_only_while_falling() {
        let mut pet = pet();
        pet.bounce_off(100.0);
        assert!(!pet.is_airborne(), "on the floor: nothing");
        pet.launch(5.0);
        tick_for(&mut pet, 0.3);
        pet.rise_speed = -300.0;
        pet.bounce_off(-200.0);
        assert!(pet.rise_speed() >= 500.0);
        assert_eq!(pet.facing(), Facing::Left);
    }

    #[test]
    fn launch_rises_to_a_multiple_of_the_jump_height() {
        let layout = four_monitor_layout();
        let mut pet = pet();
        pet.behavior.jump_mode = JumpMode::Dynamic;
        let ground = pet.y();
        pet.launch(3.0);
        let mut highest = 0;
        for _ in 0..400 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(5), &layout);
            highest = highest.max(ground - pet.y());
        }
        assert!((58..=60).contains(&highest), "peak {highest}");
        assert_eq!(pet.y(), ground, "back on the floor");
    }

    #[test]
    fn launch_is_ignored_in_the_air_and_when_jumping_is_off() {
        let mut pet = pet();
        pet.behavior.jump_height = 0.0;
        pet.launch(5.0);
        assert!(!pet.is_airborne());
        pet.behavior.jump_height = 20.0;
        pet.jump();
        let speed = pet.rise_speed;
        pet.launch(5.0);
        assert!((pet.rise_speed - speed).abs() < f32::EPSILON);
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

    use crate::monitors::tests::{bridge_layout, stacked_layout, step_layout};

    /// A pet on monitor `index` of `layout` at `x`, facing `facing`, with these chances.
    fn pet_on(layout: &Layout, index: usize, x: f32, facing: Facing, fall: f32, climb: f32) -> Pet {
        let behavior = Behavior {
            fall_chance: fall,
            climb_chance: climb,
            ..BEHAVIOR
        };
        let mut pet = Pet::new(BODY, behavior, layout, fastrand::Rng::with_seed(5));
        pet.monitor = Some(index);
        pet.x = x;
        pet.facing = facing;
        pet.snap_to_floor(layout);
        pet
    }

    /// Runs in 10 ms steps without random turns. Returns the monitors visited.
    fn run(pet: &mut Pet, layout: &Layout, secs: f32) -> Vec<usize> {
        let mut visited = Vec::new();
        for _ in 0..(secs * 100.0) as u32 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(10), layout);
            if let Some(m) = pet.monitor
                && visited.last() != Some(&m)
            {
                visited.push(m);
            }
        }
        visited
    }

    fn standing_on(pet: &Pet, layout: &Layout, index: usize) -> bool {
        pet.monitor == Some(index)
            && !pet.airborne
            && !pet.is_climbing()
            && pet.y() == layout.monitors[index].floor() - BODY.height
    }

    #[test]
    fn falls_at_the_start_of_a_bridge_onto_the_monitor_below() {
        let layout = bridge_layout();
        let mut pet = pet_on(&layout, 0, 480.0, Facing::Right, 1.0, 0.0);
        run(&mut pet, &layout, 1.1);
        assert_eq!(pet.monitor, Some(0), "not yet fully over it");
        run(&mut pet, &layout, 0.15);
        assert_eq!(pet.monitor, Some(1), "stepped off once fully over it");
        assert!(pet.airborne);
        run(&mut pet, &layout, 3.0);
        assert!(standing_on(&pet, &layout, 1));
        assert!(
            (600..=1300).contains(&pet.x()),
            "fully on it, x {}",
            pet.x()
        );
    }

    #[test]
    fn never_falls_from_the_middle_of_a_bridge() {
        let layout = bridge_layout();
        let mut pet = pet_on(&layout, 0, 800.0, Facing::Right, 1.0, 0.0);
        run(&mut pet, &layout, 4.0);
        assert!(standing_on(&pet, &layout, 0), "still on the bridge");
        assert_eq!(pet.x(), 1200);
    }

    #[test]
    fn falls_at_the_far_end_of_a_bridge() {
        let layout = bridge_layout();
        let mut pet = pet_on(&layout, 0, 1250.0, Facing::Right, 1.0, 0.0);
        run(&mut pet, &layout, 0.6);
        assert!(pet.thrown, "stepped off");
        settle(&mut pet, &layout, 3.0);
        assert!(standing_on(&pet, &layout, 1));
        assert!(
            (1290..=1300).contains(&pet.x()),
            "dropped at the end, x {}",
            pet.x()
        );
    }

    #[test]
    fn no_fall_with_zero_chance_or_turned_off_monitor() {
        let layout = bridge_layout();
        let mut pet = pet_on(&layout, 0, 400.0, Facing::Right, 0.0, 0.0);
        run(&mut pet, &layout, 12.0);
        assert!(standing_on(&pet, &layout, 0), "walked the whole bridge");
        assert!(pet.x() > 1400);

        let mut off = bridge_layout();
        off.monitors[1].enabled = false;
        let mut pet = pet_on(&off, 0, 400.0, Facing::Right, 1.0, 1.0);
        run(&mut pet, &off, 12.0);
        assert!(standing_on(&pet, &off, 0));
    }

    #[test]
    fn falls_off_the_side_of_stacked_monitors_and_climbs_back() {
        let layout = stacked_layout();
        let mut pet = pet_on(&layout, 0, 1790.0, Facing::Right, 1.0, 0.0);
        run(&mut pet, &layout, 3.0);
        assert!(standing_on(&pet, &layout, 1), "fell at the wall");
        assert_eq!(pet.facing(), Facing::Left, "turned before stepping off");
        assert!((0..=1820).contains(&pet.x()));

        let mut pet = pet_on(&layout, 1, 1790.0, Facing::Right, 0.0, 1.0);
        run(&mut pet, &layout, 0.5);
        assert_eq!(pet.pose(), Pose::Climb(Edge::Right));
        assert_eq!(pet.x(), 1920 - BODY.height, "against the wall");
        let visited = run(&mut pet, &layout, 15.0);
        assert!(standing_on(&pet, &layout, 0), "climbed to the top floor");
        assert_eq!(visited, [1, 0]);
    }

    #[test]
    fn climbs_from_under_a_bridge_back_onto_it() {
        let layout = bridge_layout();
        let mut pet = pet_on(&layout, 1, 1250.0, Facing::Right, 0.0, 1.0);
        run(&mut pet, &layout, 0.6);
        assert!(pet.is_climbing());
        // 608 px at 100 px per second.
        run(&mut pet, &layout, 7.0);
        assert!(standing_on(&pet, &layout, 0));
        assert!(pet.x() >= 1290);
    }

    #[test]
    fn no_climb_to_a_turned_off_monitor() {
        let mut layout = stacked_layout();
        layout.monitors[0].enabled = false;
        let mut pet = pet_on(&layout, 1, 1790.0, Facing::Right, 0.0, 1.0);
        run(&mut pet, &layout, 1.0);
        assert!(!pet.is_climbing());
        assert_eq!(pet.facing(), Facing::Left, "turned at the wall");
    }

    #[test]
    fn steps_off_a_wall_onto_a_lower_monitor_beside_it() {
        let layout = step_layout();
        let mut pet = pet_on(&layout, 0, 1790.0, Facing::Right, 1.0, 0.0);
        run(&mut pet, &layout, 3.0);
        assert!(standing_on(&pet, &layout, 1));
        assert!(pet.x() >= 1920, "fully on the lower monitor, x {}", pet.x());
    }

    #[test]
    fn climbs_a_wall_onto_a_higher_monitor_beside_it() {
        let layout = step_layout();
        let mut pet = pet_on(&layout, 1, 1950.0, Facing::Left, 0.0, 1.0);
        run(&mut pet, &layout, 0.5);
        assert_eq!(pet.pose(), Pose::Climb(Edge::Left));
        assert_eq!(pet.x(), 1920);
        run(&mut pet, &layout, 5.0);
        assert!(standing_on(&pet, &layout, 0));
        assert!(pet.x() <= 1820, "walks on along the higher floor");
    }

    #[test]
    fn paused_pet_holds_still_and_does_not_climb() {
        let layout = stacked_layout();
        let mut pet = pet_on(&layout, 1, 1810.0, Facing::Right, 0.0, 1.0);
        pet.set_paused(true);
        run(&mut pet, &layout, 1.0);
        assert_eq!(pet.x(), 1810);
        pet.set_paused(false);
        run(&mut pet, &layout, 0.3);
        assert!(pet.is_climbing());
        pet.set_paused(true);
        let y = pet.y();
        run(&mut pet, &layout, 1.0);
        assert_eq!(pet.y(), y, "climb paused");
        pet.jump();
        assert!(!pet.airborne, "no jumping off a wall");
    }

    #[test]
    fn picking_up_a_climbing_pet_ends_the_climb() {
        let layout = stacked_layout();
        let mut pet = pet_on(&layout, 1, 1810.0, Facing::Right, 0.0, 1.0);
        run(&mut pet, &layout, 1.0);
        assert!(pet.is_climbing());
        pet.pick_up();
        assert!(!pet.is_climbing());
        pet.move_held(500, 1500);
        pet.drop(&layout);
        run(&mut pet, &layout, 3.0);
        assert!(standing_on(&pet, &layout, 1));
    }

    #[test]
    fn throw_up_onto_a_higher_floor_lands_there() {
        let layout = stacked_layout();
        let mut pet = pet_on(&layout, 1, 500.0, Facing::Right, 0.0, 0.0);
        pet.pick_up();
        pet.move_held(500, 1900);
        pet.throw(&layout, (0.0, -4500.0));
        let visited = settle(&mut pet, &layout, 5.0);
        assert_eq!(visited, [1, 0]);
        assert!(
            standing_on(&pet, &layout, 0),
            "new floor is the top monitor"
        );

        let mut off = stacked_layout();
        off.monitors[0].enabled = false;
        let mut pet = pet_on(&off, 1, 500.0, Facing::Right, 0.0, 0.0);
        pet.pick_up();
        pet.move_held(500, 1900);
        pet.throw(&off, (0.0, -4500.0));
        settle(&mut pet, &off, 5.0);
        assert!(
            standing_on(&pet, &off, 1),
            "passes through a turned-off floor"
        );
    }

    #[test]
    fn high_jump_from_below_lands_on_the_floor_above() {
        let layout = stacked_layout();
        let behavior = Behavior {
            jump_height: 1500.0,
            ..BEHAVIOR
        };
        let mut pet = pet_on(&layout, 1, 500.0, Facing::Right, 0.0, 0.0);
        pet.behavior = behavior;
        pet.body.speed = 0.0;
        pet.jump();
        run(&mut pet, &layout, 5.0);
        assert!(standing_on(&pet, &layout, 0));

        // A low jump falls back to its own floor.
        let mut pet = pet_on(&layout, 1, 500.0, Facing::Right, 0.0, 0.0);
        pet.body.speed = 0.0;
        pet.jump();
        run(&mut pet, &layout, 2.0);
        assert!(standing_on(&pet, &layout, 1));
    }

    #[test]
    fn throw_from_under_a_bridge_carries_over_its_walls() {
        let layout = bridge_layout();
        let mut pet = pet_on(&layout, 1, 1000.0, Facing::Right, 0.0, 0.0);
        pet.pick_up();
        pet.move_held(1000, 1500);
        pet.throw(&layout, (600.0, -3500.0));
        settle(&mut pet, &layout, 6.0);
        assert!(standing_on(&pet, &layout, 0), "landed on the bridge");
        assert!(
            pet.x() > 1400,
            "past the small monitor's wall, x {}",
            pet.x()
        );
    }

    #[test]
    fn jump_at_a_wall_carries_onto_a_higher_floor_beyond() {
        let layout = step_layout();
        let mut pet = pet_on(&layout, 1, 1960.0, Facing::Left, 0.0, 0.0);
        pet.behavior.jump_height = 400.0;
        pet.jump();
        run(&mut pet, &layout, 3.0);
        assert!(standing_on(&pet, &layout, 0), "on the higher floor");

        // Too low a jump turns at the wall as usual.
        let mut pet = pet_on(&layout, 1, 1925.0, Facing::Left, 0.0, 0.0);
        pet.behavior.jump_height = 100.0;
        pet.jump();
        run(&mut pet, &layout, 1.0);
        assert_eq!(pet.monitor, Some(1));
        assert_eq!(pet.facing(), Facing::Right);
    }

    /// Like `step_layout`, but the lower monitor's top is below the higher floor, so a climb
    /// between them passes a gap that is on no screen.
    fn gap_layout() -> Layout {
        use crate::monitors::{Rect, tests::monitor};
        Layout {
            monitors: vec![
                monitor(Rect::new(0, 0, 1920, 1080), 1032, true), // 0: left, higher
                monitor(Rect::new(1920, 1050, 3840, 2130), 2082, false), // 1: right, lower
            ],
        }
    }

    #[test]
    fn climb_through_a_gap_waits_out_of_sight_then_walks_in() {
        let layout = gap_layout();
        let mut pet = pet_on(&layout, 1, 1950.0, Facing::Left, 0.0, 1.0);
        run(&mut pet, &layout, 0.5);
        assert_eq!(pet.pose(), Pose::Climb(Edge::Left));
        // 1032 px up to the top of its screen at 100 px per second.
        run(&mut pet, &layout, 10.5);
        assert!(pet.is_climbing(), "waiting out of sight");
        assert!(pet.y() + BODY.width <= 1050, "fully above its screen");
        run(&mut pet, &layout, 2.1);
        assert!(
            standing_on(&pet, &layout, 0),
            "walked onto the higher floor"
        );
        assert_eq!(pet.facing(), Facing::Left);
        assert!(pet.x() < 1920, "coming in from the edge, x {}", pet.x());
        assert!(pet.x() > 1700, "walked in just now, x {}", pet.x());
    }

    fn with_base_jump(mut pet: Pet) -> Pet {
        pet.behavior.base_jump_chance = 1.0;
        pet
    }

    #[test]
    fn base_jump_at_a_wall_climbs_and_leaps_away() {
        let layout = bridge_layout();
        // Monitor 2's left side is a wall.
        let mut pet = with_base_jump(pet_on(&layout, 2, -1890.0, Facing::Left, 0.0, 0.0));
        run(&mut pet, &layout, 0.5);
        assert_eq!(pet.pose(), Pose::Climb(Edge::Left));
        let mut highest = i32::MAX;
        let mut leapt = false;
        for _ in 0..2000 {
            pet.until_turn_check = Duration::from_secs(60);
            pet.update(Duration::from_millis(10), &layout);
            highest = highest.min(pet.y());
            leapt |= pet.thrown;
            if leapt && !pet.thrown {
                break;
            }
        }
        assert!(leapt, "leapt off");
        assert!(
            highest <= 1032 - 150,
            "climbed at least 150 px, top {highest}"
        );
        assert!(highest >= 0, "stayed below the top of the screen");
        assert!(standing_on(&pet, &layout, 2), "back on its floor");
        assert!(
            pet.x() > -1920 + 50,
            "pushed away from the wall, x {}",
            pet.x()
        );
    }

    #[test]
    fn base_jump_at_a_crossing_lands_on_either_side() {
        let layout = bridge_layout();
        let mut sides = std::collections::HashSet::new();
        for seed in 0..12 {
            let mut pet = with_base_jump(pet_on(&layout, 2, -150.0, Facing::Right, 0.0, 0.0));
            pet.rng = fastrand::Rng::with_seed(seed);
            run(&mut pet, &layout, 0.6);
            assert_eq!(pet.pose(), Pose::Climb(Edge::Right), "climbs the crossing");
            assert_eq!(pet.x(), -BODY.height, "against the edge");
            for _ in 0..3000 {
                pet.until_turn_check = Duration::from_secs(60);
                pet.update(Duration::from_millis(10), &layout);
                if !pet.is_climbing() && !pet.thrown {
                    break;
                }
            }
            assert!(!pet.is_climbing() && !pet.airborne, "landed");
            sides.insert(pet.monitor);
        }
        assert_eq!(sides.len(), 2, "back and across both happen: {sides:?}");
    }

    #[test]
    fn gravity_changes_jump_time_not_height() {
        let timed = |gravity: f32| {
            let mut pet = pet();
            pet.behavior.gravity = gravity;
            pet.jump();
            let mut steps = 0;
            let (highest, landed) = fly(&mut pet, 2000, |_, p| {
                if p.airborne {
                    steps += 1;
                }
            });
            assert!(landed);
            (highest, steps)
        };
        let (normal_peak, normal_time) = timed(1.0);
        let (floaty_peak, floaty_time) = timed(0.25);
        assert!((19..=20).contains(&normal_peak) && (19..=20).contains(&floaty_peak));
        assert!(
            floaty_time > normal_time * 3 / 2,
            "{floaty_time} vs {normal_time}"
        );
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
