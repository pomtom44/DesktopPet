//! The `pets` folder next to the EXE: one sub-folder per pet, each with `walk.gif` and an
//! optional `pet.toml`. The starter pets are written there on first launch, then loaded
//! from disk like any other pet, so they can be edited.

use std::fs;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::sprite::{Animation, Background, Processing, SCALE_RANGE};

pub const PETS_DIR: &str = "pets";
pub const WALK_GIF: &str = "walk.gif";
pub const CONFIG_FILE: &str = "pet.toml";

/// Pet picked at startup when it exists.
pub const DEFAULT_PET: &str = "duck";

const SPEED_RANGE: std::ops::RangeInclusive<f32> = 1.0..=2000.0;

struct Starter {
    id: &'static str,
    gif: &'static [u8],
    config: &'static str,
}

macro_rules! starter {
    ($id:literal) => {
        Starter {
            id: $id,
            gif: include_bytes!(concat!("../assets/pets/", $id, "/walk.gif")),
            config: include_str!(concat!("../assets/pets/", $id, "/pet.toml")),
        }
    };
}

const STARTERS: [Starter; 4] = [
    starter!("duck"),
    starter!("dog"),
    starter!("goat"),
    starter!("goose"),
];

/// The folder that holds the EXE. Falls back to the working folder.
pub fn exe_dir() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
}

/// Writes the starter pets when the pets folder is missing or has no pet folders.
/// Returns whether it wrote them. Existing files are never overwritten.
pub fn seed_starters(dir: &Path) -> std::io::Result<bool> {
    let has_pets = dir.is_dir()
        && fs::read_dir(dir)?
            .filter_map(Result::ok)
            .any(|entry| entry.path().is_dir());
    if has_pets {
        return Ok(false);
    }
    for starter in &STARTERS {
        let pet_dir = dir.join(starter.id);
        fs::create_dir_all(&pet_dir)?;
        write_new(&pet_dir.join(WALK_GIF), starter.gif)?;
        write_new(&pet_dir.join(CONFIG_FILE), starter.config.as_bytes())?;
    }
    Ok(true)
}

fn write_new(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if path.exists() {
        Ok(())
    } else {
        fs::write(path, bytes)
    }
}

/// Which way the animal faces in its GIF.
#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceFacing {
    #[default]
    Right,
    Left,
}

/// Settings from `pet.toml`. Every key is optional.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub struct PetConfig {
    pub name: Option<String>,
    pub facing: SourceFacing,
    pub speed: f32,
    pub scale: f32,
    pub ground_offset: i32,
    pub background: String,
    pub background_tolerance: u8,
    pub alpha_threshold: u8,
}

impl Default for PetConfig {
    fn default() -> Self {
        let processing = Processing::default();
        Self {
            name: None,
            facing: SourceFacing::Right,
            speed: 70.0,
            scale: processing.scale,
            ground_offset: 0,
            background: "auto".into(),
            background_tolerance: processing.background_tolerance,
            alpha_threshold: processing.alpha_threshold,
        }
    }
}

impl PetConfig {
    pub fn parse(text: &str) -> Result<Self, String> {
        let config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        config.processing()?;
        if !SPEED_RANGE.contains(&config.speed) {
            return Err(format!(
                "speed must be between {} and {}",
                SPEED_RANGE.start(),
                SPEED_RANGE.end()
            ));
        }
        if !SCALE_RANGE.contains(&config.scale) {
            return Err(format!(
                "scale must be between {} and {}",
                SCALE_RANGE.start(),
                SCALE_RANGE.end()
            ));
        }
        Ok(config)
    }

    pub fn processing(&self) -> Result<Processing, String> {
        Ok(Processing {
            background: parse_background(&self.background)?,
            background_tolerance: self.background_tolerance,
            alpha_threshold: self.alpha_threshold,
            scale: self.scale,
        })
    }
}

fn parse_background(value: &str) -> Result<Background, String> {
    let value = value.trim();
    match value.to_ascii_lowercase().as_str() {
        "auto" => return Ok(Background::Auto),
        "none" => return Ok(Background::Keep),
        _ => {}
    }
    let invalid = || format!(r##"background must be "auto", "none" or "#RRGGBB", not "{value}""##);
    let hex = value.strip_prefix('#').ok_or_else(invalid)?;
    if hex.len() != 6 {
        return Err(invalid());
    }
    let channel = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| invalid());
    Ok(Background::Color([channel(0)?, channel(2)?, channel(4)?]))
}

/// A pet found in the pets folder.
#[derive(Clone, Debug)]
pub struct PetEntry {
    /// Folder name.
    pub id: String,
    /// Name for the menu.
    pub name: String,
    pub dir: PathBuf,
    pub config: PetConfig,
}

/// Animations for both directions, plus the pet's settings.
pub struct LoadedPet {
    pub right: Animation,
    pub left: Animation,
    pub config: PetConfig,
}

impl PetEntry {
    /// Reads and processes the pet's GIF.
    pub fn load(&self) -> Result<LoadedPet, String> {
        let path = self.dir.join(WALK_GIF);
        let bytes = fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let walk = Animation::from_gif(&bytes, &self.config.processing()?)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        let mirrored = walk.mirrored();
        let (right, left) = match self.config.facing {
            SourceFacing::Right => (walk, mirrored),
            SourceFacing::Left => (mirrored, walk),
        };
        Ok(LoadedPet {
            right,
            left,
            config: self.config.clone(),
        })
    }
}

/// Lists the pets in `dir`, sorted by name. Folders that cannot be used are skipped and
/// described in the returned problems.
pub fn discover(dir: &Path) -> (Vec<PetEntry>, Vec<String>) {
    let mut pets = Vec::new();
    let mut problems = Vec::new();

    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) => {
            problems.push(format!("Cannot read {}: {e}", dir.display()));
            return (pets, problems);
        }
    };

    for entry in entries.filter_map(Result::ok) {
        let pet_dir = entry.path();
        if !pet_dir.is_dir() {
            continue;
        }
        let id = entry.file_name().to_string_lossy().into_owned();
        if !pet_dir.join(WALK_GIF).is_file() {
            problems.push(format!("{id}: no {WALK_GIF} in the folder"));
            continue;
        }
        let config_path = pet_dir.join(CONFIG_FILE);
        let config = match fs::read_to_string(&config_path) {
            Ok(text) => match PetConfig::parse(&text) {
                Ok(config) => config,
                Err(e) => {
                    problems.push(format!("{id}: {CONFIG_FILE}: {}", e.trim()));
                    continue;
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => PetConfig::default(),
            Err(e) => {
                problems.push(format!("{id}: {CONFIG_FILE}: {e}"));
                continue;
            }
        };
        let name = config
            .name
            .clone()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| id.clone());
        pets.push(PetEntry {
            id,
            name,
            dir: pet_dir,
            config,
        });
    }

    pets.sort_by_key(|p| p.name.to_lowercase());
    (pets, problems)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh, empty folder under the system temp folder.
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("desktoppet-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn starter_configs_parse() {
        for starter in &STARTERS {
            let config = PetConfig::parse(starter.config).unwrap();
            assert!(config.name.is_some(), "{} has a name", starter.id);
        }
    }

    #[test]
    fn empty_config_uses_defaults() {
        assert_eq!(PetConfig::parse("").unwrap(), PetConfig::default());
    }

    #[test]
    fn bad_config_values_are_rejected() {
        assert!(PetConfig::parse("speed = 0").is_err());
        assert!(PetConfig::parse("scale = 50.0").is_err());
        assert!(PetConfig::parse(r#"facing = "up""#).is_err());
        assert!(
            PetConfig::parse("colour = 1").is_err(),
            "unknown keys are typos"
        );
        assert!(PetConfig::parse(r##"background = "#12345""##).is_err());
        assert!(PetConfig::parse(r#"background = "white""#).is_err());
    }

    #[test]
    fn background_values() {
        assert_eq!(parse_background("Auto"), Ok(Background::Auto));
        assert_eq!(parse_background("none"), Ok(Background::Keep));
        assert_eq!(
            parse_background("#FF8000"),
            Ok(Background::Color([255, 128, 0]))
        );
    }

    #[test]
    fn seeds_once_and_loads_from_disk() {
        let dir = temp_dir("seed");
        assert!(seed_starters(&dir).unwrap());
        assert!(
            !seed_starters(&dir).unwrap(),
            "second launch leaves the folder alone"
        );

        // An edited config is kept.
        let duck_config = dir.join("duck").join(CONFIG_FILE);
        fs::write(&duck_config, "name = \"Edited\"\nspeed = 140\n").unwrap();
        assert!(!seed_starters(&dir).unwrap());

        let (pets, problems) = discover(&dir);
        assert!(problems.is_empty(), "{problems:?}");
        let names: Vec<_> = pets.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Dog", "Edited", "Goat", "Goose"]);

        let duck = pets.iter().find(|p| p.id == "duck").unwrap();
        let loaded = duck.load().unwrap();
        assert!((loaded.config.speed - 140.0).abs() < f32::EPSILON);
        assert_eq!(loaded.right.width(), loaded.left.width());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn broken_pets_are_reported_not_fatal() {
        let dir = temp_dir("broken");
        seed_starters(&dir).unwrap();
        fs::create_dir(dir.join("empty")).unwrap();
        fs::write(dir.join("goat").join(CONFIG_FILE), "speed = \"fast\"").unwrap();
        fs::write(dir.join("dog").join(WALK_GIF), b"not a gif").unwrap();

        let (pets, problems) = discover(&dir);
        assert_eq!(pets.len(), 3, "dog still listed; it fails only when loaded");
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(pets.iter().find(|p| p.id == "dog").unwrap().load().is_err());

        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_config_uses_folder_name() {
        let dir = temp_dir("noconfig");
        seed_starters(&dir).unwrap();
        fs::remove_file(dir.join("goose").join(CONFIG_FILE)).unwrap();
        let (pets, _) = discover(&dir);
        assert!(pets.iter().any(|p| p.name == "goose"));
        fs::remove_dir_all(&dir).unwrap();
    }
}
