# Changelog

## 2.0.0 (in progress)

- Rewrite in Rust. Replaces the Python and tkinter version (1.x, last release V9).
- Transparent always-on-top pet window with per-pixel alpha (no more black color key).
- Pets stand on top of the taskbar. Empty space around each GIF is trimmed.
- Pets cross only to neighbouring monitors with a floor within 64 px, so they no longer
  teleport on uneven monitor layouts.
- `pets` folder next to the EXE, created with four starter pets and example `pet.toml` files on
  first launch. All pets load from this folder, so they can be edited or replaced.
- `pet.toml` settings: name, facing, speed, scale, ground offset, background removal.
- Background removal for GIFs without transparency.
- Right-click menu: Random, pet picker, Settings..., Quit.
- `DesktopPet.log` next to the EXE. Broken pets are skipped and reported.
- GIF frame timing comes from each GIF, not a fixed 50 ms.
- Chosen pet is saved in `settings.toml` next to the EXE and restored on the next launch.
- Pet starts at a random spot on the primary monitor, facing a random way.
- Left-click the pet to jump (smooth arc, keeps walking).
- Random mode in the menu: changes to a random pet on each random turn, as in V9.
- `settings.toml` options from the V9 config: `jump_height`, `turn_min_secs`, `turn_max_secs`.
  The file is created with comments on first launch.
- Settings window for pet, Random mode, jump height and turn timing, with Open pets folder and
  Reload pets buttons. `--settings` opens it at launch.
- Jump modes: static (always the set height) or dynamic (random, 10% to 100% of the set
  height). Jump height has no upper limit.
- Double jump: click in mid-air to jump again from the current height; the pet always lands
  on the floor. On by default, `double_jump` in settings.
- **Quit all** in the right-click menu when more than one copy is running.
- Drag and drop: drag the pet to any allowed monitor and let go; it falls to the floor.
  An invalid spot (gap, off-screen, turned-off monitor) sends it back to where it was.
- Throwing: flick the pet to throw it at the cursor's speed. Passes over to allowed monitors,
  bounces off walls and turned-off monitors (walls reach above the open top), bounces on
  landing (`bounce` setting), then slides to a stop.
- Monitor picker in Settings: a picture of the monitor layout to allow or block the pet per
  monitor, with Identify to show display numbers on screen. Saved as `disabled_monitors`.
- Start spot: primary monitor or where the pet was last (`start`, `last_spot`).
- Auto-updater for 2.x releases: checks GitHub every 4 hours (configurable), asks before
  installing, verifies the SHA-256 hash, swaps the EXE and restarts. Check now, version and
  GitHub page in Settings.
