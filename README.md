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

A rough picture of how far the project has come.
The detailed plans are in [docs/DESIGN.md](docs/DESIGN.md), and
the full list of what works is in [docs/FEATURES.md](docs/FEATURES.md).

| Milestone | What it means | Status |
| --- | --- | --- |
| M0 | Read the game's files | ✅ Done |
| M1 | See Daventry | ✅ Done |
| M2 | Walk Connor around Daventry | ✅ Done |
| M3 | Daventry comes alive | ✅ Done |
| M4 | Talk, listen, use the menus | ✅ Done |
| M5 | Fight | ✅ Done |
| M6 | Match the original | 🟡 Under way |
| M7 | Improve on the original | ⬜ Not started |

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
- **M6 – So far.** Rope climbing, the magic map, world travel
  with persistent world state, world-specific puzzles and scripts, and bosses
  across the other worlds are implemented.

### Next

- **M6 – Match the original:** Implement remaining scripts/puzzles across all 12 worlds,
  fix save/load bugs, and complete a live playthrough, checking for bugs and missed details.

### Later

- **M7 – Improve on the original.** The improvements this project was started for:
  better controls, better graphics and gameplay fixes.
  (First improvement is already implemented: smooth animation with `--smooth`.)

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

This opens the main menu (pick **New** and a difficulty to start in
Daventry with its opening scene). To skip the menu and jump straight into
Daventry, add `--skip-menu`:

```sh
cargo play --skip-menu
```

To spawn Connor directly in a specific world, e.g. in the Swamp, run:

```sh
cargo play --world swamp
```

Other worlds:
`Swamp, DeadCity, Gnome, Barren, IceWorld, Snowexit,
temple1–temple4, CastleD`

For smoother animation (drawn between the original's 15 frames a second,
and blended across a change of movement), add `--smooth`;
type `smooth` in the console to switch it while playing
(`smooth join 0` turns animation blending off).

There are other launch options, you can find them in
[docs/FEATURES.md](docs/FEATURES.md#launch-options-viewer), or by running:

```sh
cargo play --help
```

### Command console

While the game runs, you can go back to the terminal you started the game from
and use console commands. Type `help` to get a list of commands.

### Key bindings

Follows original game's default keybindings, plus extra debugging keys.

| Debug key | What it does |
| --- | --- |
| F6 | Switch UI between centered (4:3) or widescreen |
| F | Free flying camera (W/A/S/D, Q/E, right mouse to look) and back |
| F5 | Teleport Connor to the camera's current position (exiting free camera if active) |
| H | Show hidden/unused objects (real bounding boxes for traps/triggers, cubes for point markers) |
| U | Show the ground under the water |
| F7 | Light of the ground and objects |
| F8 | Haze (distance fog) on / off |
| F9 | Dynamic lights on / off |
| G / B | Test: lift Connor high / a little and let him fall |
| F3 | Test: god mode on / off (Connor can't be hurt or die from a fall) |
| F4 | Test: creatures' AI off / on (they don't notice or attack Connor) |
| F10 | Visual debug menu (item grid by category, AI, god mode, hidden objects, map & teleports) |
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
