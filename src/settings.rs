//! User choices that last between launches, stored in `settings.toml` next to the EXE.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::library;
use crate::logfile;
use crate::monitors::MonitorRef;
use crate::pet::JumpMode;

pub const SETTINGS_FILE: &str = "settings.toml";

/// Allowed seconds between random turn rolls.
const TURN_RANGE: std::ops::RangeInclusive<u64> = 1..=3600;

/// Allowed throw strengths, in percent of the cursor's speed.
const THROW_RANGE: std::ops::RangeInclusive<u32> = 10..=200;

/// Allowed gravity, in percent of normal.
const GRAVITY_RANGE: std::ops::RangeInclusive<u32> = 25..=400;

/// Allowed turn, fall and climb chances, in percent.
const CHANCE_RANGE: std::ops::RangeInclusive<u32> = 0..=100;

/// Allowed hours between update checks (one hour to one week).
const UPDATE_RANGE: std::ops::RangeInclusive<u64> = 1..=168;
/// Minutes without mouse or keyboard use before the pet falls asleep. 0 never sleeps.
const SLEEP_RANGE: std::ops::RangeInclusive<u64> = 0..=240;

/// Where the pet appears when the app starts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StartSpot {
    /// A random spot on the primary monitor (or the first allowed monitor).
    #[default]
    Primary,
    /// Where the pet was when the app last closed.
    Last,
}

impl StartSpot {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Last => "last",
        }
    }
}

/// Where the pet was when the app closed.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LastSpot {
    pub monitor: MonitorRef,
    /// Pixels from the monitor's left edge to the pet's left edge.
    pub x: i32,
}

/// Unknown keys are ignored, so older and newer versions can share the file.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools, reason = "independent on/off settings")]
pub struct Settings {
    /// Folder name of the selected pet.
    pub pet: Option<String>,
    /// Switch to a random pet each time the pet turns around at random.
    pub random: bool,
    /// Jump height in pixels: every jump in static mode, the most in dynamic mode.
    /// 0 turns jumping off. No upper limit.
    pub jump_height: f32,
    pub jump_mode: JumpMode,
    /// Clicking the pet in mid-air jumps again from its current height.
    pub double_jump: bool,
    /// A thrown or dropped pet bounces when it lands.
    pub bounce: bool,
    /// Holding the button on the pet without moving charges a launch of up to five times
    /// the jump height.
    pub hold_launch: bool,
    /// Seconds between chances for a random turn: a random value in this range.
    pub turn_min_secs: u64,
    pub turn_max_secs: u64,
    /// Percent chance of turning around at each random roll.
    pub turn_chance: u32,
    /// Share of the cursor's speed a thrown pet leaves with, in percent.
    pub throw_strength: u32,
    /// Gravity for jumps, throws and falls, in percent of normal.
    pub gravity: u32,
    /// Percent chance of a base jump at each wall or crossing.
    pub base_jump_chance: u32,
    /// Percent chance of falling to a lower monitor at each edge that has one below.
    pub fall_chance: u32,
    /// Percent chance of climbing at each wall that has a higher floor above.
    pub climb_chance: u32,
    /// A big fall or launch leaves the pet dizzy for a few seconds.
    pub dizzy: bool,
    /// The pet squashes when it lands and stretches when it jumps.
    pub squash: bool,
    /// Wiggling the cursor over the pet pets it: it stops and shows hearts.
    pub petting: bool,
    /// Pets from other running copies bump into each other, hop over each other and bounce
    /// off each other.
    pub meet_pets: bool,
    /// Percent chance, every few seconds, of chasing another pet on the same floor.
    pub chase_pets_chance: u32,
    /// "Drop a treat" in the menu.
    pub treats: bool,
    /// Percent chance, every few seconds, of chasing the cursor when it is near the floor.
    /// Also jumps at a cursor held just above its head. 0 turns both off.
    pub chase_cursor_chance: u32,
    /// Minutes without mouse or keyboard use before the pet falls asleep. 0 never sleeps.
    pub sleep_minutes: u64,
    /// Start this EXE when the user signs in to Windows.
    pub start_with_windows: bool,
    /// The pet ignores the mouse; clicks go to whatever is behind it. Its menu is then on a
    /// notification-area icon.
    pub click_through: bool,
    /// Check GitHub for new 2.x versions.
    pub auto_update: bool,
    /// Hours between automatic update checks.
    pub update_hours: u64,
    /// A version the user chose to skip. Automatic checks do not offer it again.
    pub skipped_version: Option<String>,
    /// Monitors the pet may not use.
    pub disabled_monitors: Vec<MonitorRef>,
    pub start: StartSpot,
    /// Saved when the app closes, for `start = "last"`.
    pub last_spot: Option<LastSpot>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            pet: None,
            random: false,
            jump_height: 150.0,
            jump_mode: JumpMode::Dynamic,
            double_jump: true,
            bounce: true,
            hold_launch: true,
            turn_min_secs: 10,
            turn_max_secs: 30,
            turn_chance: 50,
            throw_strength: 70,
            gravity: 100,
            base_jump_chance: 5,
            fall_chance: 10,
            climb_chance: 25,
            dizzy: true,
            squash: true,
            petting: true,
            meet_pets: true,
            chase_pets_chance: 10,
            treats: true,
            chase_cursor_chance: 20,
            sleep_minutes: 5,
            start_with_windows: false,
            click_through: false,
            auto_update: true,
            update_hours: 4,
            skipped_version: None,
            disabled_monitors: Vec::new(),
            start: StartSpot::Primary,
            last_spot: None,
        }
    }
}

/// The Settings window's fields, as typed.
#[allow(clippy::struct_excessive_bools, reason = "independent on/off settings")]
pub struct FormInput<'a> {
    /// Folder name of the chosen pet. Kept from the current settings when Random is chosen.
    pub pet: Option<String>,
    pub random: bool,
    pub jump_height: &'a str,
    pub jump_mode: JumpMode,
    pub double_jump: bool,
    pub bounce: bool,
    pub hold_launch: bool,
    pub turn_min_secs: &'a str,
    pub turn_max_secs: &'a str,
    pub turn_chance: &'a str,
    pub throw_strength: &'a str,
    pub gravity: &'a str,
    pub base_jump_chance: &'a str,
    pub fall_chance: &'a str,
    pub climb_chance: &'a str,
    pub dizzy: bool,
    pub squash: bool,
    pub petting: bool,
    pub meet_pets: bool,
    pub chase_pets_chance: &'a str,
    pub treats: bool,
    pub chase_cursor_chance: &'a str,
    pub sleep_minutes: &'a str,
    pub start_with_windows: bool,
    pub click_through: bool,
    pub auto_update: bool,
    pub update_hours: &'a str,
    /// Each connected monitor, and whether the pet may use it.
    pub monitors: &'a [(MonitorRef, bool)],
    pub start: StartSpot,
}

fn range_error<T: std::fmt::Display>(what: &str, range: &std::ops::RangeInclusive<T>) -> String {
    format!(
        "{what} must be a whole number from {} to {}.",
        range.start(),
        range.end()
    )
}

impl Settings {
    pub fn default_path() -> PathBuf {
        library::exe_dir().join(SETTINGS_FILE)
    }

    /// Reads the settings. A missing file gives defaults. An unreadable file, or values out
    /// of range, are logged and replaced with defaults.
    pub fn load(path: &Path) -> Self {
        let settings: Self = match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
                logfile::write(&format!(
                    "{}: {}; using default settings",
                    path.display(),
                    e.to_string().trim()
                ));
                Self::default()
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Self::default(),
            Err(e) => {
                logfile::write(&format!("{}: {e}; using default settings", path.display()));
                Self::default()
            }
        };
        let (settings, fixes) = settings.validated();
        for fix in fixes {
            logfile::write(&format!("{}: {fix}", path.display()));
        }
        settings
    }

    /// Builds settings from the Settings window's fields, keeping values the window does
    /// not show from `self`. Numbers must be whole numbers within range; the error message
    /// says what to fix.
    #[allow(
        clippy::too_many_lines,
        reason = "checks every field of the form in turn"
    )]
    pub fn with_form(&self, form: &FormInput) -> Result<Self, String> {
        let jump: u32 = form
            .jump_height
            .trim()
            .parse()
            .map_err(|_| "Jump height must be a whole number, 0 or more.".to_string())?;
        let jump = jump as f32;

        let turn_error = || {
            format!(
                "Turn times must be whole numbers from {} to {} seconds, and the first must not be larger than the second.",
                TURN_RANGE.start(),
                TURN_RANGE.end()
            )
        };
        let turn_min: u64 = form
            .turn_min_secs
            .trim()
            .parse()
            .map_err(|_| turn_error())?;
        let turn_max: u64 = form
            .turn_max_secs
            .trim()
            .parse()
            .map_err(|_| turn_error())?;
        if !TURN_RANGE.contains(&turn_min) || !TURN_RANGE.contains(&turn_max) || turn_min > turn_max
        {
            return Err(turn_error());
        }

        let percent = |text: &str, what: &str, range: &std::ops::RangeInclusive<u32>| {
            text.trim()
                .parse()
                .ok()
                .filter(|v| range.contains(v))
                .ok_or_else(|| range_error(what, range))
        };
        let turn_chance = percent(form.turn_chance, "Turn chance", &CHANCE_RANGE)?;
        let throw_strength = percent(form.throw_strength, "Throw strength", &THROW_RANGE)?;
        let gravity = percent(form.gravity, "Gravity", &GRAVITY_RANGE)?;
        let base_jump_chance = percent(form.base_jump_chance, "Base jump chance", &CHANCE_RANGE)?;
        let fall_chance = percent(form.fall_chance, "Fall chance", &CHANCE_RANGE)?;
        let climb_chance = percent(form.climb_chance, "Climb chance", &CHANCE_RANGE)?;
        let chase_pets_chance = percent(form.chase_pets_chance, "Chase pets", &CHANCE_RANGE)?;
        let chase_cursor_chance =
            percent(form.chase_cursor_chance, "Chase the mouse", &CHANCE_RANGE)?;
        let sleep_minutes: u64 = form
            .sleep_minutes
            .trim()
            .parse()
            .ok()
            .filter(|v| SLEEP_RANGE.contains(v))
            .ok_or_else(|| range_error("Sleep after (minutes)", &SLEEP_RANGE))?;

        let update_error = || range_error("Hours between update checks", &UPDATE_RANGE);
        let update_hours: u64 = form
            .update_hours
            .trim()
            .parse()
            .map_err(|_| update_error())?;
        if !UPDATE_RANGE.contains(&update_hours) {
            return Err(update_error());
        }

        if !form.monitors.is_empty() && !form.monitors.iter().any(|&(_, on)| on) {
            return Err("Leave at least one monitor turned on.".into());
        }
        // Monitors turned off earlier but not connected now stay turned off.
        let shown = |r: &MonitorRef| {
            form.monitors.iter().any(|(m, _)| {
                m.device == r.device
                    || (m.left, m.top, m.width, m.height) == (r.left, r.top, r.width, r.height)
            })
        };
        let mut disabled_monitors: Vec<MonitorRef> = self
            .disabled_monitors
            .iter()
            .filter(|r| !shown(r))
            .cloned()
            .collect();
        disabled_monitors.extend(
            form.monitors
                .iter()
                .filter(|(_, on)| !on)
                .map(|(m, _)| m.clone()),
        );

        Ok(Self {
            pet: form.pet.clone(),
            random: form.random,
            jump_height: jump,
            jump_mode: form.jump_mode,
            double_jump: form.double_jump,
            bounce: form.bounce,
            hold_launch: form.hold_launch,
            turn_min_secs: turn_min,
            turn_max_secs: turn_max,
            turn_chance,
            throw_strength,
            gravity,
            base_jump_chance,
            fall_chance,
            climb_chance,
            dizzy: form.dizzy,
            squash: form.squash,
            petting: form.petting,
            meet_pets: form.meet_pets,
            chase_pets_chance,
            treats: form.treats,
            chase_cursor_chance,
            sleep_minutes,
            start_with_windows: form.start_with_windows,
            click_through: form.click_through,
            auto_update: form.auto_update,
            update_hours,
            skipped_version: self.skipped_version.clone(),
            disabled_monitors,
            start: form.start,
            last_spot: self.last_spot.clone(),
        })
    }

    /// Replaces out-of-range values with defaults. Returns what was changed.
    #[allow(clippy::too_many_lines, reason = "checks every setting in turn")]
    fn validated(mut self) -> (Self, Vec<String>) {
        let defaults = Self::default();
        let mut fixes = Vec::new();
        if !(self.jump_height.is_finite() && self.jump_height >= 0.0) {
            fixes.push(format!(
                "jump_height must be 0 or more; using {}",
                defaults.jump_height
            ));
            self.jump_height = defaults.jump_height;
        }
        let turns_ok = TURN_RANGE.contains(&self.turn_min_secs)
            && TURN_RANGE.contains(&self.turn_max_secs)
            && self.turn_min_secs <= self.turn_max_secs;
        if !turns_ok {
            fixes.push(format!(
                "turn_min_secs and turn_max_secs must be between {} and {}, min not above max; using {} and {}",
                TURN_RANGE.start(),
                TURN_RANGE.end(),
                defaults.turn_min_secs,
                defaults.turn_max_secs
            ));
            self.turn_min_secs = defaults.turn_min_secs;
            self.turn_max_secs = defaults.turn_max_secs;
        }
        if !CHANCE_RANGE.contains(&self.turn_chance) {
            fixes.push(format!(
                "turn_chance must be between {} and {}; using {}",
                CHANCE_RANGE.start(),
                CHANCE_RANGE.end(),
                defaults.turn_chance
            ));
            self.turn_chance = defaults.turn_chance;
        }
        if !THROW_RANGE.contains(&self.throw_strength) {
            fixes.push(format!(
                "throw_strength must be between {} and {}; using {}",
                THROW_RANGE.start(),
                THROW_RANGE.end(),
                defaults.throw_strength
            ));
            self.throw_strength = defaults.throw_strength;
        }
        if !GRAVITY_RANGE.contains(&self.gravity) {
            fixes.push(format!(
                "gravity must be between {} and {}; using {}",
                GRAVITY_RANGE.start(),
                GRAVITY_RANGE.end(),
                defaults.gravity
            ));
            self.gravity = defaults.gravity;
        }
        if !CHANCE_RANGE.contains(&self.base_jump_chance) {
            fixes.push(format!(
                "base_jump_chance must be between {} and {}; using {}",
                CHANCE_RANGE.start(),
                CHANCE_RANGE.end(),
                defaults.base_jump_chance
            ));
            self.base_jump_chance = defaults.base_jump_chance;
        }
        if !CHANCE_RANGE.contains(&self.fall_chance) {
            fixes.push(format!(
                "fall_chance must be between {} and {}; using {}",
                CHANCE_RANGE.start(),
                CHANCE_RANGE.end(),
                defaults.fall_chance
            ));
            self.fall_chance = defaults.fall_chance;
        }
        if !CHANCE_RANGE.contains(&self.climb_chance) {
            fixes.push(format!(
                "climb_chance must be between {} and {}; using {}",
                CHANCE_RANGE.start(),
                CHANCE_RANGE.end(),
                defaults.climb_chance
            ));
            self.climb_chance = defaults.climb_chance;
        }
        for (name, value, default) in [
            (
                "chase_pets_chance",
                &mut self.chase_pets_chance,
                defaults.chase_pets_chance,
            ),
            (
                "chase_cursor_chance",
                &mut self.chase_cursor_chance,
                defaults.chase_cursor_chance,
            ),
        ] {
            if !CHANCE_RANGE.contains(value) {
                fixes.push(format!(
                    "{name} must be between {} and {}; using {default}",
                    CHANCE_RANGE.start(),
                    CHANCE_RANGE.end()
                ));
                *value = default;
            }
        }
        if !SLEEP_RANGE.contains(&self.sleep_minutes) {
            fixes.push(format!(
                "sleep_minutes must be between {} and {}; using {}",
                SLEEP_RANGE.start(),
                SLEEP_RANGE.end(),
                defaults.sleep_minutes
            ));
            self.sleep_minutes = defaults.sleep_minutes;
        }
        if !UPDATE_RANGE.contains(&self.update_hours) {
            fixes.push(format!(
                "update_hours must be between {} and {}; using {}",
                UPDATE_RANGE.start(),
                UPDATE_RANGE.end(),
                defaults.update_hours
            ));
            self.update_hours = defaults.update_hours;
        }
        (self, fixes)
    }

    /// The file text, with a comment for each setting.
    #[allow(
        clippy::too_many_lines,
        reason = "one file template, with a comment for each setting"
    )]
    fn to_text(&self) -> String {
        let quoted = |value: &str| toml::Value::String(value.to_string()).to_string();
        let pet = match &self.pet {
            Some(id) => format!("pet = {}", quoted(id)),
            None => "# pet = \"duck\"".to_string(),
        };
        let skipped = match &self.skipped_version {
            Some(version) => format!("skipped_version = {}", quoted(version)),
            None => "# skipped_version = \"2.1.0\"".to_string(),
        };
        let disabled = if self.disabled_monitors.is_empty() {
            "disabled_monitors = []".to_string()
        } else {
            let entries: Vec<String> = self
                .disabled_monitors
                .iter()
                .map(|m| format!("    {},", m.to_toml()))
                .collect();
            format!("disabled_monitors = [\n{}\n]", entries.join("\n"))
        };
        let last_spot = match &self.last_spot {
            Some(spot) => format!(
                "last_spot = {{ monitor = {}, x = {} }}",
                spot.monitor.to_toml(),
                spot.x
            ),
            None => "# last_spot = (written when the app closes)".to_string(),
        };
        format!(
            "\
# DesktopPet settings.
# The app saves your choices here. Edit this file while the app is closed,
# or use Settings in the pet's right-click menu.

# Selected pet: the folder name in the pets folder.
{pet}

# Switch to a random pet each time the pet turns around: true or false.
random = {random}

# Jump height in pixels when you left-click the pet. 0 turns jumping off.
# No upper limit.
jump_height = {jump_height:?}

# \"static\": every jump is jump_height.
# \"dynamic\": each jump is a random height, from a tenth of jump_height up to all of it.
jump_mode = \"{jump_mode}\"

# Click the pet again in mid-air to jump higher from where it is: true or false.
# It always falls back down to the floor.
double_jump = {double_jump}

# Drag the pet and let go to drop it; flick it to throw it.
# A thrown or dropped pet bounces when it lands: true or false.
bounce = {bounce}

# Hold the button on the pet without moving it: after a second it starts to shake, more
# and more up to five seconds. Let go and it launches 1 to 5 times the jump height,
# for how many seconds it was held. At 6 seconds it launches by itself: true or false.
hold_launch = {hold_launch}

# The pet may turn around at random. Seconds between chances,
# picked at random between these two values.
turn_min_secs = {turn_min_secs}
turn_max_secs = {turn_max_secs}

# Percent chance of turning around at each of those chances (0 to 100). 0 never turns.
turn_chance = {turn_chance}

# How hard a flick throws the pet: percent of the cursor's speed it leaves with (10 to 200).
throw_strength = {throw_strength}

# Gravity for jumps, throws and falls, in percent of normal (25 to 400).
# Lower is floatier, higher drops faster. Jump height stays the same.
gravity = {gravity}

# Base jump: at a wall or a crossing to another monitor, the pet may climb part way up the
# edge and leap off. Percent chance each time (0 to 100). 0 turns base jumps off.
base_jump_chance = {base_jump_chance}

# At the edge of a floor with a lower monitor below or beyond it, the pet may fall down.
# Percent chance each time it reaches such an edge (0 to 100). 0 turns falling off.
fall_chance = {fall_chance}

# At a wall with a higher floor above, the pet may climb up.
# Percent chance each time it reaches such a wall (0 to 100). 0 turns climbing off.
climb_chance = {climb_chance}

# A big fall, throw or launch leaves the pet dizzy for a few seconds: it staggers slowly
# and wobbles. true or false.
dizzy = {dizzy}

# The pet squashes flat when it lands and stretches tall when it jumps: true or false.
squash = {squash}

# Wiggle the mouse back and forth over the pet to pet it. It stops and shows hearts.
# true or false.
petting = {petting}

# Pets of other running copies notice each other: they bump and turn around, hop over each
# other, and bounce off one dropped on top. true or false.
meet_pets = {meet_pets}

# Percent chance, every few seconds, that the pet chases another pet on the same floor
# (0 to 100). 0 never chases.
chase_pets_chance = {chase_pets_chance}

# \"Drop a treat\" in the menu: a treat falls onto the floor and the pet runs to eat it.
# true or false.
treats = {treats}

# Percent chance, every few seconds, that the pet chases the mouse pointer when it is near
# the floor (0 to 100). It also jumps at a pointer held just above its head. 0 turns both off.
chase_cursor_chance = {chase_cursor_chance}

# Minutes without mouse or keyboard use before the pet lies down to sleep (0 to 240).
# 0 never sleeps. It wakes when you use the mouse or keyboard.
sleep_minutes = {sleep_minutes}

# Start the pet when you sign in to Windows: true or false.
start_with_windows = {start_with_windows}

# The pet ignores the mouse, so clicks go to whatever is behind it: true or false.
# Its menu is then on an icon in the notification area, next to the clock.
click_through = {click_through}

# Check GitHub for new versions: true or false. You are asked before anything installs.
auto_update = {auto_update}

# Hours between update checks (1 to 168).
update_hours = {update_hours}

# A version you chose to skip. Automatic checks will not offer it again.
{skipped}

# Monitors the pet may not use. Easiest to change with the monitor picture in Settings.
{disabled}

# Where the pet starts: \"primary\" (the primary monitor) or \"last\" (where it was when
# the app last closed).
start = \"{start}\"

# Where the pet was when the app last closed. The app writes this.
{last_spot}
",
            start = self.start.as_str(),
            random = self.random,
            jump_height = self.jump_height,
            jump_mode = self.jump_mode.as_str(),
            double_jump = self.double_jump,
            bounce = self.bounce,
            hold_launch = self.hold_launch,
            turn_min_secs = self.turn_min_secs,
            turn_max_secs = self.turn_max_secs,
            turn_chance = self.turn_chance,
            throw_strength = self.throw_strength,
            gravity = self.gravity,
            base_jump_chance = self.base_jump_chance,
            fall_chance = self.fall_chance,
            climb_chance = self.climb_chance,
            dizzy = self.dizzy,
            squash = self.squash,
            petting = self.petting,
            meet_pets = self.meet_pets,
            chase_pets_chance = self.chase_pets_chance,
            treats = self.treats,
            chase_cursor_chance = self.chase_cursor_chance,
            sleep_minutes = self.sleep_minutes,
            start_with_windows = self.start_with_windows,
            click_through = self.click_through,
            auto_update = self.auto_update,
            update_hours = self.update_hours,
        )
    }

    /// Writes the settings. Writes a temporary file first, so a crash never leaves a
    /// half-written file.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let temp = path.with_extension("toml.tmp");
        fs::write(&temp, self.to_text())
            .and_then(|()| fs::rename(&temp, path))
            .map_err(|e| format!("could not save {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("desktoppet-settings-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join(SETTINGS_FILE)
    }

    fn form<'a>(jump: &'a str, min: &'a str, max: &'a str, hours: &'a str) -> FormInput<'a> {
        FormInput {
            pet: Some("dog".into()),
            random: false,
            jump_height: jump,
            jump_mode: JumpMode::Dynamic,
            double_jump: false,
            bounce: false,
            hold_launch: false,
            turn_min_secs: min,
            turn_max_secs: max,
            turn_chance: "50",
            throw_strength: "70",
            gravity: "100",
            base_jump_chance: "5",
            fall_chance: "10",
            climb_chance: "25",
            dizzy: false,
            squash: false,
            petting: false,
            meet_pets: false,
            chase_pets_chance: "0",
            treats: false,
            chase_cursor_chance: "40",
            sleep_minutes: "0",
            start_with_windows: true,
            click_through: true,
            auto_update: true,
            update_hours: hours,
            monitors: &[],
            start: StartSpot::Last,
        }
    }

    fn monitor_ref(device: &str, left: i32) -> MonitorRef {
        MonitorRef {
            device: device.into(),
            left,
            top: 0,
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn round_trips() {
        let path = temp_path("roundtrip");
        let settings = Settings {
            pet: Some("goose".into()),
            random: true,
            jump_height: 35.5,
            jump_mode: JumpMode::Dynamic,
            double_jump: false,
            bounce: false,
            hold_launch: false,
            turn_min_secs: 2,
            turn_max_secs: 4,
            turn_chance: 0,
            throw_strength: 150,
            gravity: 60,
            base_jump_chance: 30,
            fall_chance: 0,
            climb_chance: 100,
            dizzy: false,
            squash: false,
            petting: false,
            meet_pets: false,
            chase_pets_chance: 70,
            treats: false,
            chase_cursor_chance: 0,
            sleep_minutes: 30,
            start_with_windows: true,
            click_through: true,
            auto_update: false,
            update_hours: 12,
            skipped_version: Some("2.3.0".into()),
            disabled_monitors: vec![
                monitor_ref("\\\\.\\DISPLAY2", 1920),
                monitor_ref("\\\\.\\DISPLAY3", -1920),
            ],
            start: StartSpot::Last,
            last_spot: Some(LastSpot {
                monitor: monitor_ref("\\\\.\\DISPLAY1", 0),
                x: 812,
            }),
        };
        settings.save(&path).unwrap();
        assert_eq!(Settings::load(&path), settings);

        // Saving again replaces the file.
        let changed = Settings {
            pet: Some("dog \"the\" pup".into()),
            ..Settings::default()
        };
        changed.save(&path).unwrap();
        assert_eq!(Settings::load(&path), changed);
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn missing_or_broken_file_gives_defaults() {
        let path = temp_path("broken");
        assert_eq!(Settings::load(&path), Settings::default());
        fs::write(&path, "pet = [not valid").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn older_file_gets_update_defaults() {
        let settings: Settings = toml::from_str("pet = \"duck\"\nfuture_option = 3\n").unwrap();
        assert_eq!(settings.pet.as_deref(), Some("duck"));
        assert!(settings.auto_update);
        assert_eq!(settings.update_hours, 4);
        assert_eq!(settings.jump_mode, JumpMode::Dynamic);
        assert!(settings.double_jump);
        assert_eq!((settings.fall_chance, settings.climb_chance), (10, 25));
        assert_eq!((settings.turn_chance, settings.throw_strength), (50, 70));
        assert_eq!((settings.gravity, settings.base_jump_chance), (100, 5));
        assert!(!settings.start_with_windows && !settings.click_through);
    }

    #[test]
    fn unknown_jump_mode_gives_defaults() {
        let path = temp_path("jumpmode");
        fs::write(&path, "jump_mode = \"bouncy\"\n").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }

    #[test]
    fn written_file_has_every_setting() {
        let text = Settings::default().to_text();
        for key in [
            "pet",
            "random",
            "jump_height",
            "jump_mode",
            "double_jump",
            "bounce",
            "hold_launch",
            "turn_min_secs",
            "turn_max_secs",
            "turn_chance",
            "throw_strength",
            "gravity",
            "base_jump_chance",
            "fall_chance",
            "climb_chance",
            "dizzy",
            "squash",
            "petting",
            "meet_pets",
            "chase_pets_chance",
            "treats",
            "chase_cursor_chance",
            "sleep_minutes",
            "start_with_windows",
            "click_through",
            "auto_update",
            "update_hours",
            "skipped_version",
            "disabled_monitors",
            "start",
            "last_spot",
        ] {
            assert!(text.contains(key), "{key} in file");
        }
        assert_eq!(
            toml::from_str::<Settings>(&text).unwrap(),
            Settings::default()
        );
    }

    #[test]
    fn out_of_range_values_fall_back() {
        let settings: Settings = toml::from_str(
            "jump_height = -5.0\nturn_min_secs = 40\nturn_max_secs = 10\nupdate_hours = 0\nfall_chance = 101\nclimb_chance = 500\nturn_chance = 101\nthrow_strength = 5\ngravity = 1000\nbase_jump_chance = 200\n",
        )
        .unwrap();
        let (repaired, fixes) = settings.validated();
        assert_eq!(fixes.len(), 9);
        assert_eq!(repaired.base_jump_chance, 5);
        assert_eq!(repaired.gravity, 100);
        assert_eq!((repaired.turn_chance, repaired.throw_strength), (50, 70));
        assert_eq!((repaired.fall_chance, repaired.climb_chance), (10, 25));
        let high: Settings = toml::from_str("jump_height = 100000.0\n").unwrap();
        assert!(high.validated().1.is_empty(), "no upper limit");
        assert!((repaired.jump_height - 150.0).abs() < f32::EPSILON);
        assert_eq!((repaired.turn_min_secs, repaired.turn_max_secs), (10, 30));
        assert_eq!(repaired.update_hours, 4);
    }

    #[test]
    fn form_values_are_checked() {
        let base = Settings {
            skipped_version: Some("2.5.0".into()),
            ..Settings::default()
        };
        let ok = base.with_form(&form(" 35 ", "5", "8", "12")).unwrap();
        assert_eq!(ok.pet.as_deref(), Some("dog"));
        assert!((ok.jump_height - 35.0).abs() < f32::EPSILON);
        assert_eq!(ok.jump_mode, JumpMode::Dynamic);
        assert!(!ok.double_jump);
        assert_eq!((ok.turn_min_secs, ok.turn_max_secs), (5, 8));
        assert_eq!(ok.update_hours, 12);
        assert_eq!(
            ok.skipped_version.as_deref(),
            Some("2.5.0"),
            "kept from base"
        );
        assert_eq!(ok.start, StartSpot::Last);

        assert!(
            base.with_form(&form("0", "1", "1", "1")).is_ok(),
            "0 turns jumping off"
        );
        assert!(base.with_form(&form("", "10", "30", "4")).is_err());
        assert!(
            base.with_form(&form("50000", "10", "30", "4")).is_ok(),
            "no upper limit"
        );
        assert!(base.with_form(&form("-1", "10", "30", "4")).is_err());
        assert!(base.with_form(&form("20", "0", "30", "4")).is_err());
        assert!(base.with_form(&form("20", "30", "10", "4")).is_err());
        assert!(base.with_form(&form("20", "10", "abc", "4")).is_err());
        assert!(base.with_form(&form("20", "10", "30", "0")).is_err());
        assert!(base.with_form(&form("20", "10", "30", "169")).is_err());

        let chances = |fall: &'static str, climb: &'static str| FormInput {
            fall_chance: fall,
            climb_chance: climb,
            ..form("20", "10", "30", "4")
        };
        let ok = base.with_form(&chances(" 0 ", "100")).unwrap();
        assert_eq!((ok.fall_chance, ok.climb_chance), (0, 100));
        assert!(base.with_form(&chances("101", "25")).is_err());
        assert!(base.with_form(&chances("10", "-1")).is_err());
        assert!(base.with_form(&chances("", "25")).is_err());

        let other = |turn: &'static str, throw: &'static str| FormInput {
            turn_chance: turn,
            throw_strength: throw,
            ..form("20", "10", "30", "4")
        };
        let ok = base.with_form(&other("0", "200")).unwrap();
        assert_eq!((ok.turn_chance, ok.throw_strength), (0, 200));
        assert!(ok.start_with_windows && ok.click_through);
        assert!(base.with_form(&other("101", "70")).is_err());
        assert!(base.with_form(&other("50", "9")).is_err());
        assert!(base.with_form(&other("50", "201")).is_err());

        let heavy = |gravity: &'static str| FormInput {
            gravity,
            ..form("20", "10", "30", "4")
        };
        assert_eq!(base.with_form(&heavy("400")).unwrap().gravity, 400);
        assert!(base.with_form(&heavy("24")).is_err());
        assert!(base.with_form(&heavy("401")).is_err());
    }

    #[test]
    fn form_monitor_choices_keep_unplugged_ones() {
        let unplugged = monitor_ref("\\\\.\\DISPLAY7", 5000);
        let base = Settings {
            disabled_monitors: vec![unplugged.clone(), monitor_ref("\\\\.\\DISPLAY2", 1920)],
            ..Settings::default()
        };
        let one = monitor_ref("\\\\.\\DISPLAY1", 0);
        let two = monitor_ref("\\\\.\\DISPLAY2", 1920);
        let three = monitor_ref("\\\\.\\DISPLAY3", -1920);
        let choices = [(one, true), (two, true), (three.clone(), false)];
        let input = FormInput {
            monitors: &choices,
            ..form("20", "10", "30", "4")
        };
        let saved = base.with_form(&input).unwrap();
        assert_eq!(
            saved.disabled_monitors,
            [unplugged, three],
            "2 turned back on"
        );

        let none_on = [(monitor_ref("\\\\.\\DISPLAY1", 0), false)];
        let input = FormInput {
            monitors: &none_on,
            ..form("20", "10", "30", "4")
        };
        assert!(base.with_form(&input).is_err(), "at least one stays on");
    }
}
