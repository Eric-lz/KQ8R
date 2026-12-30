# King's Quest: Mask of Eternity reimplementation in Rust

A fan rewrite of *King's Quest: Mask of Eternity* (Sierra, 1998) in Rust,
to make it run well on modern computers and, later, to improve its
controls, graphics and gameplay.

> [!IMPORTANT]
> This project requires an original copy of *King's Quest: Mask of Eternity* to run.
> It will not start without one. It will not modify any of the original game's files,
> only read them. **This repository contains no game files.**

Unofficial fan project, not affiliated with or endorsed by the game's owners.

The code is written with AI coding agents (Claude Code and Antigravity);
see [CREDITS.md](CREDITS.md).

## Current state

This branch adds a Modern camera and Xbox-style controller input to Enhanced launches, with hardware testing pending.

A rough picture of how far the project has come.
The detailed plans are in [docs/DESIGN.md](docs/DESIGN.md), and
the full list of what works is in [docs/FEATURES.md](docs/FEATURES.md).

This branch has an [optional Daventry ground lighting prototype](docs/PATH-TRACING.md#try-it-in-daventry).

| Milestone | What it means | Status |
| --- | --- | --- |
| M0 | Read the game's files | ✅ Done |
| M1 | See Daventry | ✅ Done |
| M2 | Walk Connor around Daventry | ✅ Done |
| M3 | Daventry comes alive | ✅ Done |
| M4 | Talk, listen, use the menus | ✅ Done |
| M5 | Fight | ✅ Done |
| M6 | Match the original | ✅ Done |
| M7 | Improve on the original | 🟡 In progress |

### Done

- **M0 – Reading the game's files.** Terrain, buildings, textures and
  colour palettes are read straight from the game's files.
- **M1 – Seeing Daventry.** Ground, buildings, trees and objects are
  drawn with the correct lighting and distance fog. All 12 worlds load.
- **M2 – Walking around.** Connor's movement is complete: walking,
  running, jumping, falling, colliding with the world.
- **M3 – Daventry comes alive.** Doors, chests, items, animated scenery, SFX and music,
  cutscenes and the third-person camera work.
- **M4 – Talk, listen, use the menus.** Speech with captions, HUD and inventory,
  NPCs and conversations, help popups, main menu and submenus, saving and loading, and video cutscenes.
- **M5 – Fight.** Creature AI, weapons, melee and ranged combat, item drops, corpses,
  health itemsm, and timed potions work.
- **M6 – Match the original.** All 12 worlds, puzzles, bosses, rope climbing, magic map,
  world travel, first-person mode, movies, saving/loading, and official 1.03 patches are
  implemented and the full main quest from intro to credits works.

### Next

- **Bug fixing & playthrough verification:** Fix edge-case bugs found during live playthroughs
  and complete remaining eye/ear checks across all worlds.
- **M7 – Improve on the original.** The improvements this project was started for:
  better controls, better graphics and gameplay fixes (enhanced menus, optional adjustable cameras, smooth animations, widescreen HUD).

## Running a prebuilt release

1. **Download** a [prebuilt release](https://github.com/Eric-lz/KQ8R/releases);
2. **Extract** it into your existing *King's Quest: Mask of Eternity* install folder;
3. **Launch** it.

> [!NOTE]
> Saves, settings, and logs stay inside `kq8r/` unless the folder is read-only,
> in which case `%LOCALAPPDATA%\KQ8R\` or `%APPDATA%\KQ8R\` on Windows,
> `$XDG_DATA_HOME/kq8r/` or `~/.local/share/kq8r/` on Linux).

## Building from source

You will need:

- Windows (only tested on Windows 11, should work on Linux).
- [Rust](https://www.rust-lang.org/tools/install), stable, with the MSVC
  toolchain (the default on Windows).
- *King's Quest: Mask of Eternity*, installed in a `MASK` folder inside this repository.
  A fresh GOG install works.

> [!TIP]
> If your game is installed elsewhere, add `--game <folder>` when launching the game,
> or set the `KQ8_GAME_DIR` environment variable.
> *Tested only with GOG.com copy*

<!-- comment to stop markdown linting warning -->

> [!NOTE]
> To run the *original* game on Windows 11 we use the
> [KQ8FixWin11](https://github.com/SegMash/KQ8FixWin11) compatibility
> fix (also used as a no-CD patch), because the GOG.com release does not work
> out of the box on Windows 11.

## Try it

Open a terminal in this folder and run:

```sh
cargo play
```

If you want to experience the game as close to the original as possible, you can run it with `--original`,
which disables all enhancements:

```sh
cargo play --original
# or

```

To spawn Connor directly in a specific world, e.g. in the Swamp, run:

```sh
cargo play --world swamp
```

Other worlds:
`Swamp, DeadCity, Gnome, Barren, IceWorld, Snowexit,
temple1–temple4, CastleD`

There are other launch options, you can find them in
[docs/FEATURES.md](docs/FEATURES.md#launch-options-viewer), or by running:

```sh
cargo play --help
```

### Command console

While the game runs, you can go back to the terminal you started the game from
and use console commands. Type `help` to get a list of commands.

### Key bindings

Choose **Options → Enhancements → 3rd-Person Camera** to cycle through Original, Enhanced and Modern.
In **Options → Controls**, adjust sensitivity, press Tab to switch lists, scroll with the wheel or D-pad, and select a keyboard action to rebind it.
In **Options → Graphics**, choose a screen shape and resolution, anti-aliasing and anisotropic filtering.
Controller prompts appear beside the crosshair and a gold border marks the selected item.
Launching with `--original` disables the new camera and controller input.

| Modern camera | Action |
| --- | --- |
| Mouse / wheel | Look around / zoom |
| WASD or movement keys | Move relative to the camera |
| Left click / E | Attack or use an item / interact even with a weapon drawn |
| F / X | Draw or put away a weapon / return the held item |
| Z, middle or right click | Switch between aiming and the inventory pointer |
| Home | Center behind Connor |

A gold ring indicates an interaction within reach, gray indicates a distant target and red indicates a combat target.

| Xbox-style controller | Action |
| --- | --- |
| Left / right stick | Move / look |
| A / X | Jump / interact |
| Y / D-pad up | Draw or put away a weapon / switch weapons |
| RT / LT + RT | Attack / heavy melee attack |
| B | Return a held item or open and close inventory |
| D-pad, A, X in inventory | Select, use or describe an item |
| LB / RB / D-pad down | Select previous or next consumable / use it |
| Left stick press / D-pad right | Toggle run / bottom bar |
| Right stick press / double press | Center view / toggle first person |
| View / Start | Map / menu |
| Left stick and A on map | Point and drag, with LB and RB to change pages |
| Right stick and triggers on map | Pan and zoom |
| D-pad or left stick, A, B in menus | Navigate or point, confirm, go back |

The camera, controller and menu changes build on [ksavila's fork](https://github.com/ksavila/KQ8-REA) and the graphics work in [rpmasse's fork](https://github.com/rpmasse/KQ8-REA).
The new modules are `resolution.rs` in core and `controls_page.rs`, `anti_alias.rs` and `anisotropic.rs` in the viewer.

- **]** cycles unlit colour, face direction, position and normal lighting with the optional Daventry `--pt-surfaces` diagnostic (requires the `path-tracing` build).
- **]** compares traced and original terrain lighting in Daventry when launched with the optional `path-tracing` feature and `--path-tracing`.

| Debug key | What it does |
| --- | --- |
| F3 | Test: god mode on / off (Connor can't be hurt or die from a fall) |
| F4 | Test: creatures' AI off / on (they don't notice or attack Connor) |
| F5 | Free flying camera (W/A/S/D, Q/E, right mouse to look) and back. Connor's movement controls pause while flying. |
| F6 | Teleport Connor to the camera's current position (exiting free camera if active) |
| F7 / F8 | Test: lift Connor high / a little and let him fall |
| F9 | Show hidden/unused objects (real bounding boxes for traps/triggers, cubes for point markers) |
| F10 | Visual debug menu (item grid by category, AI, god mode, hidden objects, haze, water floor, map & teleports) |
| F12 | Show / hide on-screen debug text |

Remapping keys is possible through the Options menu in-game.

## How the work is done

To keep the rewrite our own, this project is developed in two separate
sessions:

- One session studies the original game's files and program,
 and writes its behaviour in plain-language notes in
[docs/behaviour/](docs/behaviour/);
- The other session writes Rust code from those notes only,
and has **no access to the original game's files**. Every rule
records where it came from in
[docs/provenance/README.md](docs/provenance/README.md). More in
[docs/DESIGN.md](docs/DESIGN.md#working-method-for-studying-the-original).

## How the repository is organised

The code is a Cargo *workspace*: one repository holding several Rust
packages, called *crates*.

```text
crates/
  kq8-data/     reads the game's files (archives, images, models, ground,
                object lists, scripts) into plain data
  kq8-core/     the game's rules, without drawing (Connor's movement,
                camera, scripts, doors, chests, traps, items, sound rules,
                speech queues)
  kq8-audio/    plays sounds: our mixer and the sound card (cpal)
  kq8-viewer/   the window: draws a world and runs the rules; also our
                test tool (H and U keys, free camera, test options)
  kq8-cli/      the `kq8` command-line tool for the file checks above
  kq8-pt-lab/   optional ray tracing helper and standalone lighting test
docs/
  DESIGN.md     how the project works, and the roadmap
  FEATURES.md   what works and what doesn't, in detail
  milestones/   step-by-step plans of finished milestones
  behaviour/    notes on how the original game behaves, and open questions
  provenance/   where each piece of knowledge came from
  RESEARCH.md   existing tools and documentation for this game
.github/
  workflows/    GitHub Actions release packaging for Windows and Linux
MODLOG.md       every change, with how it was tested
```

Not in the repository: `MASK/` (the game),
`target/` (build output) and `kq8-artifacts/` (logs).

### Checking the game files

These developer checks scan your `MASK/` install (read-only) to verify that our
parsers cleanly decode every original asset type across all worlds — archives,
images, 3D models, terrain, lighting, buildings, items, audio, dialogue,
characters, maps, and saved games. Each command flags any malformed or
unrecognised data and writes a summary log to `kq8-artifacts/logs/`:

```sh
cargo run --release -- vol-verify
cargo run --release -- bitmap-verify
cargo run --release -- shape-verify
cargo run --release -- terrain-verify
cargo run --release -- lightmap-verify
cargo run --release -- lighting-verify
cargo run --release -- building-verify
cargo run --release -- item-verify
cargo run --release -- aud-verify
cargo run --release -- msg-verify
cargo run --release -- character-verify
cargo run --release -- map-verify
cargo run --release -- save-verify
```

Other debugging tools:

- `cargo run --release -- text <file>` prints one of the game's text files;
- `cargo run --release -- shape-parts <file>` prints a model's named parts;
- `cargo run --release -- script-coverage --out docs/SCRIPT-COVERAGE.md`
  lists what the game's scripts ask of the program and what we have built;
- `cargo play --model smlchest.KQS` shows one model on its own.

## Docs

- [STATUS.md](STATUS.md): current state of the project, used for session hand-over
- [MODLOG.md](MODLOG.md): change log
- [CREDITS.md](CREDITS.md): sources and licences
- [docs/DESIGN.md](docs/DESIGN.md): how the project works and the plan
- The [Daventry lighting experiment](docs/PATH-TRACING.md#lighting-statues-and-props) supports traced lighting on Connor, characters and world props on Vulkan and [soft shadows](docs/PATH-TRACING.md#object-shadows) from characters and opaque props.
- The optional [indirect light study](docs/PATH-TRACING.md#indirect-lighting-study) compares ray counts and filters in `crates/kq8-pt-lab/src/indirect_study.rs` and `indirect_study.wesl`.
- The [chandelier check](docs/PATH-TRACING.md#pub-chandelier-investigation) measures how much light the fixture blocks.
- The [pub GPU profiler](docs/PATH-TRACING.md#pub-gpu-profile) compares lighting costs and lamp shadow differences on a single frame with `KQ8_PT_PROFILE=1`.
- The optional [pub lighting study](docs/PATH-TRACING.md#inferring-lights-from-the-pub-map) tests source placement offline in `crates/kq8-viewer/src/path_tracing/pub_probe.rs`.
- Edit [plate.cfg](docs/PATH-TRACING.md#live-plate-settings) in `kq8-artifacts/user` to adjust plate shading live during the Daventry trial.
- **Ctrl+Shift+[** compares [experimental plate shading](docs/PATH-TRACING.md#plate-scale-trial) with basic highlights on Connor's plate-only skin.
- **Ctrl+Shift+]** toggles [metal highlights](docs/PATH-TRACING.md#connor-metal-highlights) on Connor's gear in third-person Daventry bounce mode.
- **Ctrl+Shift+Backslash** toggles experimental [water reflections](docs/PATH-TRACING.md#water-reflections) in Daventry bounce mode, off by default.
- **Ctrl+Backslash** switches [indirect lighting](docs/PATH-TRACING.md#live-indirect-filter) between four filtered rays and eight unfiltered rays in Daventry bounce mode.
- **Backslash** cycles [shadow fill](docs/PATH-TRACING.md#shadow-detail-under-the-balcony) in Daventry bounce mode and **Shift+Backslash** steps its strength.
- **Shift+]** cycles [bounce materials](docs/PATH-TRACING.md#compare-bounce-materials) in Daventry bounce mode.
- **[** and **Shift+[** cycle [Daventry bounce counts](docs/PATH-TRACING.md#compare-bounce-counts-in-the-pub) with `--pt-bounces 1`, and **Ctrl+[** toggles timing.
- **Ctrl+]** toggles [traced point lights](docs/PATH-TRACING.md#dynamic-point-lights) on Daventry terrain and buildings with `--pt-bounce --dynamic on`.
- **]** cycles direct sun, original maps and traced skylight with reflected light in [Daventry bounce mode](docs/PATH-TRACING.md#try-one-real-time-bounce) with `--pt-bounce` (optional path-tracing build).
- **]** compares real-time sunlight and original lighting with [`--pt-sun`](docs/PATH-TRACING.md#try-real-time-sunlight) in Daventry (optional path-tracing build, `kq8-pt-lab/src/sunlight.rs` and `sunlight.wesl`).
- The optional `--pt-rays` diagnostic checks Daventry geometry on the display GPU using `kq8-pt-lab/src/probe.rs` and `probe.wesl`.
- The optional [lighting reconstruction](docs/PATH-TRACING.md#fullscreen-lighting-reconstruction) adapts traced ground and building lighting to the window size (`crates/kq8-viewer/src/pt_reconstruction.wesl`).
- [Path tracing experiment](docs/PATH-TRACING.md) covers launch instructions, results and limitations.
- [docs/milestones/](docs/milestones/): step-by-step plans of finished milestones
- [docs/FEATURES.md](docs/FEATURES.md): what works, in detail
- [docs/SESSIONS.md](docs/SESSIONS.md): two session workflow, in detail
- [docs/RESEARCH.md](docs/RESEARCH.md): existing tools and documentation
- [docs/behaviour/QUESTIONS.md](docs/behaviour/QUESTIONS.md): open
  questions about the original's behaviour
- [docs/SCRIPT-COVERAGE.md](docs/SCRIPT-COVERAGE.md): what the game's
  scripts use, and what we have built (generated)
- [docs/provenance/README.md](docs/provenance/README.md): where each rule
  comes from and how it was checked
