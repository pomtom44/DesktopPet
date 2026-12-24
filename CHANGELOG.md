# Changelog

## 2.2.0

- Fun extras, each with its own setting: dizzy after big falls (`dizzy`), squash and stretch
  (`squash`), petting by wiggling the mouse (`petting`), pets meeting each other
  (`meet_pets`: bump, hop over, bounce off heads), chasing other pets (`chase_pets_chance`),
  treats from the menu (`treats`), chasing the mouse and jumping at it (`chase_cursor_chance`),
  and sleeping when the computer is idle (`sleep_minutes`).
- Add another pet: a menu item that starts another pet, random or chosen. Running the EXE
  again while a pet is running now does the same: the new pet starts on the primary monitor
  instead of on top of the first.
- The Settings window has two columns, with a new Fun section.
- Hold to launch (`hold_launch`, on by default): hold the button on the pet without moving.
  After a second it starts to shake, harder and harder up to five seconds. Let go and it
  launches straight up, 1 times the full jump height after 1 second up to 5 times at 5
  seconds. It leaves faster the longer it was held. Held for 6 seconds, it launches by itself.
- About / help window, from the right-click menu and Settings. It explains every setting,
  what the pet does on its own, and how to play with it: click to jump, double jump, drag
  and throw.
- Build: `build.ps1` now leaves only `DesktopPet.exe` and `DesktopPet.exe.sha256` in `dist\`,
  and deletes the cargo cache (`target\`) afterwards unless `-NoClean` is given.

## 2.1.0

- Falling: at the edge of a floor with a lower monitor below or beside it, the pet may step
  off and fall in an arc onto that monitor (10% chance each time, `fall_chance`). Edges are
  walls, and the ends of a floor that passes over a lower monitor, like a bridge. It never
  falls from the middle of a floor, and never onto a turned-off monitor.
- Climbing: at a wall with a higher floor above or beyond it, the pet may climb straight up
  and walk on from the top (25% chance each time, `climb_chance`). The walk animation is
  turned on its side for the climb. Pets only climb up; falling is the way down.
- Throws and jumps that come down onto a higher floor land there, and that monitor becomes
  the pet's floor. Floors are one-way: the pet passes up through them. A jump at a wall
  carries the pet onto a higher monitor beyond it when its feet clear that floor.
- Fall chance and climb chance in Settings (0 turns either off).
- Turn chance setting (`turn_chance`, default 50%; 0 never turns at random).
- Throw strength setting (`throw_strength`, default 70% of the cursor's speed, 10 to 200).
- Base jump (`base_jump_chance`, default 5%): at a wall or a crossing to another monitor,
  the pet may climb a random height up the edge and leap off, falling back down in an arc.
  From a wall it leaps away; from a crossing it leaps back or on across.
- Gravity setting (`gravity`, percent of normal, 25 to 400) for jumps, throws and falls.
  Jump height stays the same; lower gravity makes jumps and throws floatier.
- Climbing to a higher floor across a gap between screens: the pet climbs out of sight off
  the top of its screen, waits a second or two, then walks onto the higher floor from its
  edge. The pet no longer gets stuck on a lower monitor whose top is below the floor beside it.
- Start with Windows option (`start_with_windows`). Adds the EXE to the current user's
  startup list; turning it off removes only an entry that starts this copy.
- Click-through option (`click_through`, in the menu and Settings): the pet ignores the
  mouse so clicks go to whatever is behind it. While on, an icon in the notification area
  opens the pet's menu, so it can be turned off again.
- New default jump: dynamic, up to 150 px (was static 20 px). Existing `settings.toml` files
  keep their saved values.
- Fix: a click no longer makes the pet jump before a drag starts. The jump now happens when
  the button is released without dragging, and the pet holds still while the button is down.

## 2.0.0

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
