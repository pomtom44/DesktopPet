# DesktopPet 2.0

A small animated pet that walks around your Windows desktop.
Version 2 is a rewrite in Rust. It replaces the Python version (V1 to V9).

> Status: early. Pets walk along the bottom of your screens. Right-click a pet for the menu.

## Features so far

- Starts at a random spot on the primary monitor, facing a random way, or where it was when
  the app last closed (`start` setting).
- Transparent, always-on-top pet with smooth per-pixel alpha. Clicks pass through empty areas.
- Stands on top of the taskbar. Empty space around each GIF is trimmed automatically.
- Walks onto a neighbouring monitor only when its floor is within 64 px. Otherwise it turns
  around, so odd monitor layouts do not make it teleport.
- Turns sometimes at random (every 10–30 s by default, 50% chance).
- Left-click the pet to make it jump. Static mode always jumps the set height; dynamic mode
  picks a random height, from a tenth of the set height up to all of it. No upper limit.
- Double jump: click the pet again in mid-air to jump higher from where it is. It always
  falls back down to the floor.
- Drag the pet with the left mouse button and let go to drop it on any monitor it may use.
  It falls to that monitor's floor. Let go over a gap, off-screen or over a monitor that is
  turned off, and it goes back to where you picked it up.
- Flick it to throw it. It leaves at the cursor's speed, flies under gravity, passes over to
  allowed monitors, and bounces off screen edges with no monitor beyond and off monitors
  that are turned off. Those walls go all the way up; the top of the screen is open. It
  bounces on landing (can be turned off), slides to a stop and walks on.
- Clicks while it falls or flies work as double jumps.
- Monitor picker in Settings: a picture of your monitors as Windows arranges them, with the
  taskbar and the pet's position. Click a monitor (or Tab to it and press Space) to allow or
  block the pet there. **Identify** shows each display's number on the real screens.
  A turned-off monitor is a wall. At least one monitor stays on.
- Random mode: changes to a random pet each time it turns around at random.
- Follows display and taskbar changes while running.
- Right-click menu: Random, pick a pet, Settings..., Quit. When more than one copy of
  DesktopPet runs, **Quit all** closes every pet at once.
- Settings window: pet (or Random), jump height and mode, double jump, bounce, turn timing,
  monitors, start spot, update checks, Open pets folder, Reload pets, Identify, Check now,
  GitHub page.
  `DesktopPet.exe --settings` opens it at launch.
- Remembers the chosen pet and Random mode between launches, in `settings.toml` next to the EXE.

## Settings

Right-click the pet and choose **Settings...** to change these. They are stored in
`settings.toml` next to the EXE, created on first launch with a comment on each setting.
You can also edit the file by hand while the app is closed.

| Setting | Default | Meaning |
|---|---|---|
| `pet` | duck | Selected pet: the folder name in the pets folder |
| `random` | `false` | Change to a random pet on each random turn |
| `jump_height` | `20` | Jump height in pixels, or the most in dynamic mode. 0 turns jumping off. No upper limit |
| `jump_mode` | `"static"` | `"static"`: every jump is `jump_height`. `"dynamic"`: a random height, 10% to 100% of `jump_height` |
| `double_jump` | `true` | Click in mid-air to jump again from the current height |
| `bounce` | `true` | A thrown or dropped pet bounces when it lands |
| `turn_min_secs`, `turn_max_secs` | `10`, `30` | Seconds between chances for a random turn |
| `auto_update` | `true` | Check GitHub for new 2.x versions |
| `update_hours` | `4` | Hours between update checks (1 to 168) |
| `skipped_version` | none | A version you chose to skip |
| `disabled_monitors` | `[]` | Monitors the pet may not use, by device name and position. Set with the monitor picture in Settings |
| `start` | `"primary"` | `"primary"`, or `"last"` to start where the pet was when the app closed |
| `last_spot` | none | Where the pet was when the app last closed. Written by the app |

Values out of range are replaced with defaults and noted in `DesktopPet.log`.
- Problems with a pet are listed in a message box and in `DesktopPet.log`; the pet is skipped.

## Pets

Pets live in the `pets` folder next to `DesktopPet.exe`. On first launch the app creates it with
four starter pets: duck, dog, goat and goose. They load from that folder like any other pet, so
you can edit or replace them.

```
pets/
  duck/
    walk.gif    the walking animation (required)
    pet.toml    settings (optional)
```

To add a pet, make a new folder with a `walk.gif`, then choose **Reload pets** in Settings.
Every `pet.toml` setting is optional; the starter files list them all with comments:

| Setting | Default | Meaning |
|---|---|---|
| `name` | folder name | Name in the menu |
| `facing` | `"right"` | Which way the animal faces in the GIF |
| `speed` | `70` | Pixels per second |
| `scale` | `1.0` | Size multiplier (0.1 to 8), sharp pixel scaling |
| `ground_offset` | `0` | Pixels down (positive) or up (negative) |
| `background` | `"auto"` | `"auto"`, `"none"` or `"#RRGGBB"`: remove a solid background |
| `background_tolerance` | `24` | How close a color must be to count as background |
| `alpha_threshold` | `8` | Pixels this transparent or more count as empty when trimming |

Background removal only clears background connected to the GIF's edges, so the same color
inside the animal stays. With `"auto"` it runs only on GIFs that have no transparency.

If the `pets` folder is deleted, or has no pet folders, the starters are created again.

## Requirements

- Windows 10 or 11, 64-bit.
- [Rust](https://rustup.rs/) through rustup. The `rust-toolchain.toml` file pins the toolchain, and rustup installs it on first build.
- Microsoft C++ Build Tools (MSVC), used as the linker. Visual Studio Build Tools 2019 or later works.

## Build

All builds run locally.

```powershell
.\build.ps1        # format check, clippy, tests, then release build
.\build.ps1 -Fast  # release build only
```

Output goes to `dist\`: `DesktopPet.exe` and `DesktopPet.exe.sha256`.
The EXE is a single file. It needs no Python, .NET or VC++ Redistributable.

For development:

```sh
cargo run  # debug build, with a console window for logs
```

## Release

1. Update the version in `Cargo.toml` and `assets/app.manifest`, and add an entry to `CHANGELOG.md`.
2. Run `.\build.ps1`.
3. Create a GitHub Release with the tag `v<version>`, for example `v2.1.0`.
4. Upload `dist\DesktopPet.exe` and `dist\DesktopPet.exe.sha256` with exactly those names.

The auto-updater only offers a release that:

- has a tag `vX.Y.Z` with the same major version (2.x) and a higher version number,
- is not a draft or pre-release,
- has both files above. The EXE must match the hash, or nothing is installed.

Version 1 clients (V1 to V10) check the `version` file on the `main` branch instead. Leave that
file at its current value, so they never try to install version 2. Moving from V1 to V2 is a
manual download.

## Updates

- Checks GitHub every 4 hours by default, starting 30 seconds after launch. Change or turn it off
  in Settings, which also has **Check now**.
- Asks first: **Update now**, **Later** or **Skip this version**.
- Downloads the new EXE next to the current one, checks its SHA-256 hash, swaps it in and
  restarts. The previous EXE is kept as `DesktopPet.exe.old` until the new version starts and
  deletes it. Pets and settings are not touched.
- Uses Windows' own HTTPS (WinHTTP, with the system proxy and certificates) and hashing.
  Only a `DesktopPet/<version>` user agent is sent.
- Automatic checks fail quietly and write to `DesktopPet.log`. Check now shows errors.

## Project layout

```
assets/
  app.manifest      Windows manifest: DPI awareness, no admin, modern controls
  icon.ico          App icon, embedded into the EXE by build.rs
  pets/<name>/      Starter pets, written to the pets folder on first launch
src/main.rs         Entry point, message loop, right-click menu
src/app.rs          App state and per-tick update
src/pet.rs          Walking, turning, monitor crossing, jumps, drops and throws
src/library.rs      Pets folder: starter pets, pet.toml, loading
src/logfile.rs      DesktopPet.log
src/settings.rs     settings.toml: choices saved between launches
src/settings_window.rs  Settings window
src/monitor_map.rs  Monitor picture in Settings
src/identify.rs     Display numbers shown by Identify
src/updater.rs      Update check, download, hash check, EXE swap
src/update_ui.rs    Update schedule, prompt, restart
src/sprite.rs       GIF decoding, background removal, trimming, scaling
src/window.rs       Layered window and GDI bitmaps
src/monitors.rs     Monitor bounds, work areas, device names, allowed monitors
build.rs            Embeds the icon, manifest and version info
build.ps1           Local build script: checks, release build, dist\ output
.cargo/config.toml  Static C runtime
```
