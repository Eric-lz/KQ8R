# Design

How this project works, in plain language. Updated when the architecture
changes, not on every commit.

## Goal

A Rust rewrite of *King's Quest: Mask of Eternity* (KQ8, Sierra 1998) that
reads every asset from the player's own installed copy at runtime. The repo
contains only our own source code; no game files, no decompiled code.

## Ground rules that shape the design

- **Game data is read, never written.** The game folder (`./MASK/` by
  default) is opened read-only. The original game unpacks the current world
  from `data/<World>/*.vol` onto the hard disk; we do not do that. We read
  the `.vol` archives directly into memory instead.
- **Runs directly on a fresh, unlaunched install.** Everything must work on a
  stock GOG 1.03 or original CD install in `MASK/` without ever launching the
  original game, unpacking world folders (`<World>/{kq,resource,8bit,8gui,English,sound}/`),
  or applying third-party patches. Optional support for patched files (such as
  `.avi` movies, `save4x6.pbm`, or `MASK/save/`) is a preference or fallback
  only, never a requirement.
- **Everything we produce goes to `kq8-artifacts/`** (logs, debug dumps).
  That folder is not in the `.gitignore` whitelist, so it is never committed.
  (Same idea as IW4L's `iw4l-artifacts/`.)
- **Log, don't look.** Every tool writes numbers (counts, sizes, offsets,
  timings) to a log so results can be checked without looking at the screen.
- **Match the original.** When a format detail is unclear, check it against
  the real files (and, later, the original `Mask.exe` in a disassembler kept
  outside the repo) rather than guessing.

## Working method for studying the original

Adopted from ai-game-modding-guides, guides 3 and 13 (not legal advice).

1. **Prefer the data files.** Learn formats from the game's own files and
   from community documentation before looking at `Mask.exe`.
2. **Record where every fact came from** in `docs/provenance/`.
3. **If disassembly is needed, split the work across two sessions.**
   Session A studies `Mask.exe` (in Ghidra, with all output kept outside the
   repo) and writes a behaviour description in its own words into
   `docs/behaviour/`. Session B, a fresh chat with no
   access to the disassembly, writes the Rust code from that description
   only. Not a legal safe harbour, but much better than one session
   doing both. Full rules and the prompts for each session:
   `docs/SESSIONS.md` (kept locally, not published).
4. **Never transcribe.** Describe *what* the original does (sizes, units,
   rules, timings), never *how its code is laid out* (struct field order,
   function structure).
5. **Do not reproduce the original's bugs, dead code, or unused fields**,
   such as the "TalkComplete" cutscene freeze that kqmoefix works around.
   Where we deliberately differ, say so in a code comment and in
   `docs/provenance/`.

## Repository layout

Modelled on IW4L (<https://github.com/vladtrc/iw4L>): a Cargo *workspace*
(one repo holding several Rust packages, called *crates*) under `crates/`.

```text
Cargo.toml            workspace definition
crates/
  kq8-data/           library: finds and reads game files (VOL archives,
                      models, terrain, object lists, scripts, ...)
  kq8-core/           library: the game's rules, no drawing (Connor, camera,
                      scripts and events, doors, chests, traps, items, ...);
                      named kq8-game until 2026-10-13
  kq8-cli/            the `kq8` command-line tool for checks and dumps
  kq8-audio/          sound output: our mixer and the sound card (cpal);
                      told what to play by kq8-core's sound rules (M3 3h-2)
  kq8-viewer/         the window (uses Bevy): draws a world and runs the
                      rules; also the developer's test tool (H key, free
                      camera, `--at`, `--click`, `--aim`, detailed logs)
docs/                 DESIGN.md (this file), RESEARCH.md (what exists online),
                      FEATURES.md (what works, in detail)
docs/milestones/      step-by-step plans of finished milestones (M1.md, ...)
docs/provenance/      where each piece of knowledge came from
docs/behaviour/       behaviour notes (session A) and QUESTIONS.md
kq8-artifacts/        logs and dumps (never committed)
reference/            third-party repos cloned for reading (never committed)
MASK/                 the game install (never committed)
```

Data flows game files → `kq8-data` → `kq8-core` → `kq8-viewer`. Open
decision (user): whether the game you play will be a separate program
later (e.g. `kq8-play`, using `kq8-data` and `kq8-core`, with the viewer
staying a test tool); B's recommendation, not decided.

More crates may come later (rendering). Asset *parsing*
stays in `kq8-data` so the engine never touches raw bytes directly. The
viewer follows that rule: `kq8-data` turns a model into a plain list of
triangles (positions, texture coordinates, material), and only the
viewer's `main.rs` knows about Bevy.

## Game data layout (as found in a fresh GOG 1.03 install)

| Where | What |
| --- | --- |
| `data/<World>/{kq,resource,8bit,8gui}.vol` | Packed world data, 12 worlds, 48 archives, 133 MB |
| `data/<World>/{English,KQ,Sound}/` | Loose files next to the archives (speech, messages, terrain/lighting, world audio) |
| `GAME/` | Shared data used by all worlds (`8Gui`, `Common`, `ENGLISH`, `Kq`, `patch`, `Resource`, `SOUND`) |
| `<world>/patch/` | Official 1.03 patch overrides (`barren`, `deadcity`, `iceworld`, `temple4`) |
| Root (`Options.cs`, `movekeys.kq`, `*.sae`, `W32*.dll`) | Default settings, key bindings, and movie files (`.avi` also present on GOG) |

Unpacked top-level `<world>/{kq,resource,8bit,8gui}/` folders do **not** exist on a fresh, unlaunched install and must never be required.

## VOL archive format

Learned from Nico Bendlin's MIT-licensed `kqmoevol` extractor (see
`CREDITS.md`) and confirmed against the real files:

- 8-byte signature: `RESLIST` followed by a zero byte.
- Then entries, one after the other. Each entry is:
  - 20-byte file name (ASCII, zero-terminated),
  - 4-byte little-endian offset of the *next* entry (from start of file),
  - the file data, compressed with PKWARE DCL "implode" (an old 1980s/90s
    compression method), running up to the next entry.
- The last entry's "next" offset equals the archive size.

Decompression uses the `explode` crate (MIT), a Rust port of Mark Adler's
`blast.c`.

## Roadmap

The goal is a fully playable game. That is a multi-month project; the
roadmap is built around **milestones you can see and test**, each made of
small, separately revertable steps. Steps are planned in detail only when
a milestone starts.

Who does what (see `docs/SESSIONS.md`, kept locally):

- **A** = study session: works out behaviour from `Mask.exe`, writes
  `docs/behaviour/*.md`. No code.
- **B** = implementation session: writes Rust from data files, community
  format notes and behaviour notes. Never looks at `Mask.exe`.

Where the game keeps things (found so far):

- **Data files** say *what* exists: models, textures, terrain, object lists
  (`.kq` files are plain-text object descriptions: class, model, position,
  settings).
- **Scripts** (`.cs`) hold puzzle logic, e.g. "this switch opens that door
  and marks the puzzle solved". We run them with our own interpreter.
- **`Mask.exe`** holds *how* each kind of object behaves (monsters, traps,
  doors, Connor's movement, combat, camera). That needs study session A.

### M0 — Read the game's files (done)

- Step 1: VOL archives. 48 archives, 14,444 files, all match. (done)
- Step 2: images and palettes. 6,495 images, 50 palettes, PNG export,
  confirmed by eye. (done)

### M1 — See Daventry

**You will see:** a window showing Daventry's terrain and objects, with a
free-flying camera.

- Graphics library: **Bevy** (decided 2026-10-11; IW4L uses it). Keep game
  logic in Bevy's ECS (the part that stores game objects and runs their
  logic) and rendering separate, so the drawing part can be
  swapped later if Bevy's renderer ever becomes too slow (ai-game-modding-guides,
  guide 3).
- B: 3D models (`.kqs`) and material lists (`.dml`) → textured model in a
  window. Planned in detail in `docs/milestones/M1.md` ("M1 step 1").
- B: terrain (`kq/Terrain`, `.dib` images) → Daventry ground. Planned in
  detail in `docs/milestones/M1.md` ("M1 step 2"). Correction: `.dig`/`.dil` are not terrain;
  they are named after buildings (`pub`, `castle`, `wndmill`, ...) and go
  with the 33 `KQInterior` objects, so they belong to step 3.
- B: place objects from the `.kq` files.
- A, only if the data does not explain it: terrain size/scale, how textures
  and palettes are applied, lighting (`.ppl` shade/haze tables).

**Done.** Step-by-step plans and results:
[docs/milestones/M1.md](milestones/M1.md). In short:

- Step 1: one textured model in a window.
- Step 2: Daventry's ground.
- Step 3 (3a–3f): Daventry's objects, placed by the world scripts
  (`loadKQ` heights, script variables, `getLoc` and `move`, hidden objects).
- Step 4: ground lighting (light and shadow maps).
- Step 5: object and building lighting.
- Step 6: haze (distance fog) and draw distance.
- Step 7: draw distance answers and point lights (on models, walls and
  the ground; F9).

### M2 — Walk Connor around Daventry

**You will see:** Connor walking, running and turning, the camera following,
not falling through the ground or walking through walls.

- B: animations (`.anm`), Connor's model.
- A: Connor's movement (speeds, turning, jumping, slopes), camera behaviour,
  collision rules, controls of the original.
- B: implement from those notes.

Notes: `docs/behaviour/connor-movement.md`, `connor-physics.md`,
`camera.md`.

**Physics rate (decided 2026-10-11).** The game logic runs at a **fixed
15 updates per second**, as the original does (`KQGame::FPSLimit 15`).
Every per-update value is then used exactly as traced: the fall timer
grows by 0.06 s per update, step up/down are 325 per update, the air
counter counts updates. This is the simplest way to match the original's
jumps, falls and steps (including its gravity running at 0.9 × real time;
see `connor-physics.md` "Do not reproduce"). Drawing runs at the screen's
rate: Connor is drawn **between his last two updates** (blended by the time
since the last update), so motion looks smooth. The blend is display only
and never changes the logic. If a higher rate is wanted later, it is a
separate, logged change.

**Where the code goes.** A new crate `crates/kq8-core` (no Bevy) holds the
game rules: Connor's mover first. It asks the world for the ground under a
point through a small interface, so it can be unit-tested without the
game files. The viewer runs it at 15 updates per second.

**Done.** Step-by-step plans and results:
[docs/milestones/M2.md](milestones/M2.md). In short:

- 2a: Connor stands in Daventry, gravity on.
- 2b: walk, run, back and turn.
- 2c: slopes and falls.
- 2d: walls, floors and objects are solid.
- 2e: jumping.
- 2f, 2f-2: the following camera, and the camera avoids walls.
- 2g: start and stop transitions.
- 2h: water (the floor grid and wading).
- 2i: banking while running.

### M3 — Daventry comes alive (done)

**You will see:** doors opening, traps firing, chests, animated objects,
the first puzzles working.

**Scope: Daventry only** (the user, 2026-10-19). Objects and puzzles
that first appear in later worlds are **not** part of M3, even when the
data or a note already covers them: they come with M6 (the whole game),
or M5 when they hurt Connor. Known ones: Gnome's rolling rocks hitting
Connor (`connor-collision.md`, Q55) and Gnome's pushable `boulder`
(`KQBoulder`). Things built for other worlds along the way (the rolling
rocks' movement and moving boxes, the boulder standing still) stay.

- A: the script language (`.cs` commands like `set`, `if test`,
  `sendEvent`), the event system, and each object kind used in Daventry
  (door, trap, chest, emitter, animation lists...).
- B: script interpreter, event system, the object kinds.

Notes: `docs/behaviour/doors.md` (doors, their scripts, the minimum of the
`.cs` language), `docs/behaviour/emitters.md` (emitters, particle
catchers, ground animators).

**Done** (2026-10-19, the camera checked by the user against the
original). Step-by-step plans and results:
[docs/milestones/M3.md](milestones/M3.md). In short:

- 3a: doors and the script runner.
- 3b: emitters, particle catchers, ground animators; 3b-4 emitters that
  follow something.
- 3c: animated objects play.
- 3r: review after the answers to Q45–Q52.
- 3d: traps, and what the walk/run zones do.
- 3e: chests and items.
- 3f: clicking objects that move at load, `deleteObject`.
- 3g: the clicking and script answers (Q54, Q60–Q64).
- 3h: sound effects, looping sounds, footsteps, world music.
- 3i: animated objects run by scripts; 3j pushing; 3k the bricks puzzle.
- 3l–3n: cutscenes: camera and controls, camera flights and cuts, when
  the camera updates.
- 3o: closing M3: the view heading (four states), the tilt and the aim
  height, the mouse, the exact ground test, a script's `move` and traps;
  3o-7 the right button after the user's check.

Left for A, not blocking (`docs/behaviour/QUESTIONS.md`): Q113 a–c (the
view heading's state around cutscene cameras; the user's check matched
our stand-in after the watermill scene).

### M4 — Talk, listen, use the menus

**You will see and hear:** dialogue text, speech with lip sync, the
inventory and menus.

- B: messages (`.msg`), audio (`.aud`), fonts (`.pft`), GUI files.
- A: conversations, inventory rules, menu behaviour.

- **4a — remarks and speech (planned 2026-10-18; done 2026-10-18,
  4a-1 to 4a-6; Q103 asked).** From
  `docs/behaviour/talking.md` (A, 2026-10-18). A **line** is one entry
  of a message file with its own voice file; a **queue** is the list of
  lines one character still has to say; a **remark** is a line Connor
  says about something he clicked. Conversations (choosing what to say)
  are not studied and not in 4a. One commit per step; every step logs to
  `kq8-artifacts/logs/talk.log` (new).
  - **4a-1, reading the files** (**done**; `kq8-data/src/msg.rs`, new; rules 1–5,
    17, the community notes `kq8msg.txt` / `kq8lip.txt`). Message files
    (`<n>.MSG`: lines with noun, verb, case, sequence, talker, text),
    the stage directions taken out of the text (the "no stop" mark `#`),
    the voice and lip-sync file names (base 36), `TALKERS.SH` (talker
    number → object name, the ten "generic" talkers), lip-sync files
    (time in 1/60 s, mouth shape). New check `kq8 msg-verify`
    (`msg-verify.log`): per file the number of lines, of `#` marks and
    of lines without a voice file, to compare with the note's numbers
    (Daventry 254 lines, 100 with `#`; `0.MSG` 140, 21 with `#`, 6
    without a voice; 476 `#` in 2,080 lines).
  - **4a-2, the queues and the script commands** (**done**; `kq8-core/src/talk.rs`,
    new; `active.rs`; rules 6–9, 11, 13–15, "Edge cases", "Do not
    reproduce"). `KQMonster::speak`, `clearSpeak`, `testMessage`,
    `stateChangeNotify`, `clearStateChangeNotify` stop being stubs.
    One queue per character; the duplicate check; `<last>` 0; turning to
    the listener (Connor only in Wait or Move, through the existing
    scripted turn, then the 0.5 s wait; one waiting slot per issuer). A
    line lasts as long as its voice file (counted in game time, 15
    updates per second); without a voice file 0.06 s per character, at
    least 1 s (the note's suggestion, logged). At each line's end:
    `TalkComplete` with the tuple to the issuer's own script at once
    (not Connor's), and through the event queue to every object
    registered with `stateChangeNotify` (a registration of the issuer
    for itself is skipped: that is the message "coming back"). Every
    line gets its own number, never reused (the TalkComplete freeze is
    not reproduced). Lip-sync changes are scheduled and logged here.
    `eval` (used as `if eval KQMonster::testMessage …`, not described
    in any note): STAND-IN, runs the rest of the line as a command and
    keeps its result; question Q103.
  - **4a-3, hearing it** (**done**; viewer `talk_view.rs`, new; `sound_view.rs`;
    rule 10, `sound.md` rules 53, 58). The voice plays in group 3:
    Connor's plain, others placed at the speaker (2,000 / 30,000).
    While a line without `nofade` plays, groups 0, 2 and 5 are turned
    down to 0.2. `clearSpeak` stops the voice at once.
  - **4a-4, captions** (**done**; viewer; rule 10). With `Options::Captions` true
    (from `Options.cs`) the line's text is shown at the bottom of the
    screen; hidden when the queue is empty. STAND-IN: where and how the
    original draws the panel is not studied (open question 4); plain
    white text on a dark band.
  - **4a-5, Connor's own remarks and cutting a line short** (**done**; `active.rs`,
    viewer; rules 16, 19). "Too far" (0 0 0 1 1), "This will not work"
    (0 0 0 4 1), a chest's `Take…`/`Empty…` remark with the turn to the
    chest unless `doNotPointAt`. Pressing forward/back/turn/Jump or
    clicking in the world stops Connor's line when it has no `#` mark
    (not during `handsOff`).
  - **4a-6, the mouth** (**done**; viewer; rule 18). Connor's face texture
    `cf0.bmp` is swapped for `lip<n>` of `[ConnerLips]` at each mouth
    change. Other characters are not drawn yet (cubes), so only logged.
  - **4a-7 to 4a-9, A's answers to Q104 and Q103 (e)** (planned and
    **done** 2026-10-18; checked by the user in the viewer, like the
    original; Q105 asked). One commit per step; each step logs to `connor.log`
    and `doors.log` / `talk.log`.
    - **4a-7, turn keys are events** (**done** 2026-10-18; `connor-movement.md` "Turning"
      rule 2, `anim-scripts.md` "Edge cases"). Today Connor's turn
      direction is read from the held keys every update, and any
      non-zero turn cancels the automatic turn. New: a small core
      module `turn_keys.rs` keeps the turn direction and changes it
      only on key events: a key going **down** sets it (+1 left, −1
      right) and is the only thing that cancels an automatic turn;
      a key coming **up** sets it to 0, or, if the other turn key is
      still held, sends that one again as a fresh down (which cancels
      too). While the automatic turn runs it overwrites the direction
      every update at 3.5 rad/s (a held key adds nothing); when it
      ends the direction is set to 0, so a held key does not take
      over. Forward/back and the run switch stay the player's during
      a turn without a cue (click, `speak`, chest), so he walks or
      runs through it. `handsOff`: presses swallowed as now; when it
      goes off, the held turn key is sent again as a down (rule 22).
      `--turn N,dir` becomes "pressed at N and held"; `--hold`'s turn
      is pressed at the start and let go at its end. Logs: every turn
      key event (down/up, "sent again"), "auto-turn cancelled" only on
      a down, and "cue lost" when a turn with a cue is cancelled; per
      turn update the heading, turn direction and forward.
    - **4a-8, the turn after a click** (**done** 2026-10-18; `clicking.md` rules 25–33,
      `doors.md` rule 16). After every `ConnorAction` call (doors,
      scripted objects, scripted clickables, buildings with a script,
      items with a script) the click asks for a turn to the object's
      position (its placement point), unless it has `doNotPointAt`
      (items: on by default). The request goes into the same list as
      the script's own requests, after them, so a `setState` in the
      script is applied first; the viewer then looks at Connor's
      state (Wait or Move: our only states of rule 28's list) and
      starts the usual automatic turn, or logs why not. One
      automatic turn: a new turn request while a turn without a walk
      is running replaces only its target (a `pointAndCue` keeps its
      cue). Stock remarks never turn him (no change). Another
      character's `speak` turn (Q103 d): only logged, monsters don't
      move yet. Logs: per click the call kind (`do`, item, `TooFar`,
      `Special`, none), Connor's state after the script, and `turn
      to <object>` or the reason there is none.
    - **4a-9, the chest remark turns him in any state** (**done** 2026-10-18; `talking.md`
      rule 19, `chests.md` rule 10): the "not in Wait or Move → at
      once" branch goes; only `doNotPointAt` gives no turn and no
      wait.
    - Q103 (a)–(c): our stand-ins are right; only the provenance
      notes change.
    - Tests: unit tests for the key events and the click turn; viewer
      runs with `--turn` and `--click` on `alcmsign`, `tmbstn1`,
      `tmbstn2`, `wizbook`, `urn` and `smlchst3`.
  - Not in 4a: conversations; item descriptions in the inventory (no
    inventory screen, rule 20); the Daventry monster-death remark (no
    monster dies yet); helmets' and armour's face lists (M5).
  - Tests: `cargo test --workspace`; `kq8 msg-verify`; viewer runs
    clicking the alchemist's sign (`alcmsign`), `smlchst3` and `wizbook`
    with `--click`, read in `talk.log`, `sound.log`, `connor.log`.

- **4b — the interface's files: fonts, screen layouts, captions in the
  original font** (planned 2026-10-18). From the game's data and the
  community notes `kq8pfon.txt`, `kq8pbma.txt`, `kq8gui.txt`,
  `kq8tag.txt` (libkq8fpc, GPL-3.0: facts about layouts only, code and
  wording our own). No behaviour note yet: A is studying the interface
  (`interface.md`, `inventory.md`). A **font** is a set of small
  letter pictures (glyphs) with a table saying which picture each
  character uses. A **layout** (`.gui`) is a tree of boxes on a
  640×480 screen, each with an id, a rectangle, and a picture or a
  font and text. A **tag** is a number that names a font, picture or
  text; `kqGuiTag.TTAG` lists them with their names.
  - **4b-1, fonts** (**done** 2026-10-18; `kq8-data/src/font.rs`, new, and a bitmap-array
    reader for `.pba`). Read every `.pft` in `GAME/8Gui` and
    `GAME/Resource`: the font info (flags, glyph count, height,
    baseline, colours, scale, spacing), the character map, the glyph
    table and the glyph pictures. New check `kq8 font-verify`
    (`font-verify.log`): per font the glyph count, height, characters
    covered, whether every glyph fits its picture, and the file read to
    its exact end. Optional PNG sheet of each font for the user's eye.
  - **4b-2, layouts and tags** (**done** 2026-10-18; `kq8-data/src/gui.rs`, new). Read the
    tag file and the nine `.gui` files in `GAME/Resource`. New check
    `kq8 gui-verify` (`gui-verify.log`): each layout as a tree, with
    ids and tags turned into their names, rectangles, fonts and
    pictures; every file read to its exact end. This shows what the
    caption box (`IDDLG_CAPTION`, in `Gplayscr.gui`) and the health
    panel are made of.
  - **4b-3, captions in the original font** (**done** 2026-10-18; checked by the user: colours right, breaks mostly right; the strip narrowed to the text after the check; `kq8-core/src/caption.rs`,
    new: wrapping and the picture; viewer `talk_view.rs`). From the
    layout (`IDDLG_CAPTION`): the font (`console.pft`, the world's),
    the strip picture (`stontran.pbm`), 16 pixels per line, text 2
    pixels down. From the user's check in the original (2026-10-18):
    the caption sits at the bottom of the screen, just above the status
    bar (at the very bottom when the bar is hidden; we draw no bar yet,
    so at the bottom); the text is centred; the stone strip grows
    upwards one line at a time until every line fits; the alchemist's
    sign breaks after "something". Measured: that first line is 365
    pixels wide in the font, with "useful" 419, so the wrap width is
    between 365 and 418, not the layout's 320. Colours: the world's
    palette for both (gold letters with a black edge, grey stone;
    measured from the palette values), index 0 see-through. STAND-INS
    until A's note (Q106, Q107): wrap width 400, greedy word wrap,
    the strip across the full width of the screen, tiled from its
    top-left; the 640×480 picture stretched to the window.
  - Tests: unit tests on hand-made files; `font-verify`, `gui-verify`
    on the install; viewer run with the alchemist's sign.

- **4c — the on-screen interface and Connor's inventory** (planned
  2026-10-18). From `docs/behaviour/interface.md` and `inventory.md`
  (A, 2026-10-18, checked by the user in the original), `clicking.md`
  rules 12–18 and 34–36. One step and one commit at a time; every step
  logs to `kq8-artifacts/logs/gui.log` (new) and the logs it touches.
  Words: a **panel** is one of the boxes of `Gplayscr.gui` (top bar,
  bottom left, the eight slots, the meters, bottom right, map, caption,
  status icons); **sliding** is a panel moving on or off the screen in
  0.2 s; the **hand** is the item Connor holds as the mouse pointer.
  - **The screen size (stand-in for all steps, question Q108).** The
    shipped `Options.cs` says `set800mode 1`, so the game's screen is
    800 × 600 and the 640 × 480 layout is scaled by 1.25 (rule 47:
    inferred; the user's measured caption width fits it). How the
    panels' pictures are scaled is not studied: we stretch them with
    the layout (nearest pixel) and tile a picture smaller than its box
    (the 6 × 6 meter bar, the 64 × 64 stone); fonts are drawn at their
    own size (rule 47). The 800 × 600 picture is stretched to the
    window, as the captions are now.
  - **Where the code goes.** `kq8-core`: `caption.rs` (wrapping, the
    box's place), new `panels.rs` (which panels are shown, sliding,
    pop-up timers, the keys and the reasons), new `meters.rs` (the
    percentages and bar widths, the five values sent), new
    `gui_draw.rs` (a panel drawn into a picture from its layout block:
    pictures, numbers with their justification, bars cut to a width),
    new `inventory.rs` (Connor's inventory: categories, adding,
    stacking, swapping equipment, the quest strip, the hand, applying
    items). Viewer: new `gui_view.rs` (loads the layout, pictures and
    fonts of the world's `8gui`, draws each panel as one picture,
    moves it, takes the keys and the mouse on the panels).
  - **4c-1, the caption strip** (**done** 2026-10-18; interface.md rules 46–52, Q107). The
    stone covers the **whole caption box** (400 wide at 800 × 600), not
    the text (the user's check). Wrapping as rule 47: widths summed
    letter by letter; a letter that would pass the box's width ends
    the row at the last space before it (the space dropped, spaces that
    fit at a row's end kept); a row with no space breaks at the box's
    edge ("Edge cases", our choice). Height rows × 15 + 4, growing
    upwards; each row centred in the box, 2 pixels down in its own
    15-pixel slot. Place: bottom edge = top of the highest bottom panel
    (no bottom bar until 4c-2: the screen's bottom); centre half-way
    between the map window's right edge and the screen's right edge;
    there is no map yet (M6), so it is always closed (right edge at
    −50/640 of the screen): centre x 368.75 of 800, a little left of
    the middle (rule 51, the user's check). The stand-ins `WRAP_WIDTH`
    and `STRIP_MARGIN` go. Log: rows, their widths, box width, left,
    top, bottom.
  - **4c-2, the always-visible panel** (**done** 2026-10-18; interface.md rules 7–36). The
    bottom bar: bottom left (armour, hand and ranged weapon slots with
    their numbers), the eight slots (empty pictures; their contents
    come in 4c-3), the meters (red health and green experience bars,
    the level number), bottom right (empty rope, rocks and map-icon
    pictures). Panel groups and sliding (rules 8–9: 0.2 s of real
    time, panels off the bottom edge). **Space** (from `movekeys.kq`
    row 12) puts the bottom bar away or brings it back (rule 10).
    `handsOff 1` puts it away if shown (remembered) and shows the
    spinning mask in the status icons; `handsOff 0` brings it back
    only if it was shown (rule 15). Conversations (rule 16): the panel
    side is built and unit-tested, but nothing calls it yet
    (conversations are not studied). Script commands `setLowerGui`,
    `setUpperGui`, `setMapGui`, `getGuiStatus` (rule 15; no Daventry
    script uses them). Meters: health % = health × 100 / (10 × level),
    at least 1 when not 0; experience % = experience × 100 /
    threshold; bar width = width × % / 100, at least 1 pixel (rules
    20–23). After every stats change on Connor all values are sent
    (rule 24); a health or experience % sent while the meters are
    hidden slides them up alone and away 1.5 s later (rule 25). Slot
    pictures from what Connor wears (rules 34–35); his start inventory
    from `Connor.kq` `[ConnerInventory]` (`inventory.md` rule 4: the
    first mask piece, the three placeholders, the mask-button piece).
    Numbers in `14shdw.pft`, right/top (rule 36); a changed number
    plays `fx.pba` once over its slot (rule 33; frame rate a stand-in,
    Q108). The caption box sits on the highest bottom panel (rule 51).
    Not built: the red "alternative" numbers (potions, M5), the
    level-up flame (not traced), the map (M6), the help popup.
  - **4c-3, the inventory bars** (**done** 2026-10-18; interface.md rules 12–13, 38–45;
    inventory.md rules 1–11). Adding an item (rule 8): stacking
    (`Comb` 1) into one entry; equipment pushes out what shares its
    place (placeholders deleted, other items put into the world where
    the new one lay) and is put on (stats added); the pickup sound (as
    now). The top bar: slides down when the pointer reaches the top
    row, up again below y 60 (rule 12; not while the right button is
    held); pops down for 1.5 s for a new quest item or mask piece and
    the slot blinks 5 times, 0.25 s each (rules 13, 44). The quest
    strip: 7 slots in the order items were added, the arrows scroll
    by one (rules 5–6); the gold picture by count (rule 43). The eight
    slots with their counts (rules 38–39); **keys 1–8** and clicks use
    a slot (rules 40, 9): the item is applied (stack −1, its five
    numbers added through the stats event; `Dur` −1 heals for good;
    `Dur` > 0 runs a timer and takes the numbers back at its end;
    rules 13–15) and its `useSnd` plays. Bottom right: rope and rocks
    (rule 45; the rocks picture levels are not traced: stand-in).
    Right click on a slot: Connor's description of the item
    (`talking.md` rule 20; rule 10). The mask button opens no menu
    yet (logged). A click on a shown panel never reaches the world.
    Clicks on the bars are ignored during handsOff (rule 9).
  - **4c-4, the item in hand** (**done** 2026-10-18; inventory.md rules 7, 9, 12; clicking.md
    rules 12–18). A left click on a quest item, the gold, the rope or
    the rocks makes it the hand: the pointer becomes the type's
    `cursor` picture (a picture following the mouse; the play pointer
    `curs04.pba` otherwise) and the item leaves the strip (the others
    close the gap, rule 7). A world click with the hand is the click
    built in 3g (accept lists, `$3` / `$4`): accepted → the hand is
    emptied (not for money while `goldCoinPersists 1`); refused or out
    of reach → it stays. Clicking the item's own slot puts it back.
    `INVITEM_Scroll` and the rope's remarks (rule 9). `--item TYPE`
    now gives Connor the item and puts it in his hand. Escape still
    quits (stand-in): the original opens the main menu and **the game
    stops running while it is open** (rule 14, the user's check); a
    later menu step must pause the updates and the panel timers.
  - **4c-5, A's answers to Q105** (**done** 2026-10-18; clicking.md rules 34–36). (a) the
    turn to an object deleted by its own script: no change, provenance
    only; (b) the click looks at the state the script **asked for**
    (or his state at the click), not the one after his next update;
    (c) `doNotPointAt` is read for buildings too.
  - **After the user's check (2026-10-18)**:
    - **4c-6, a 4:3 screen in the middle of the window** (**done** 2026-10-18). The original
      runs at 4:3 and its panels are laid out for it; stretching them to
      a 16:9 window pulls them sideways. The user chose: the panels and
      the caption sit on a "virtual" 4:3 screen, the largest one that
      fits, centred in the window; the 3D world still fills the whole
      window. `kq8_core::panels::screen_frame(window)` gives that
      rectangle; the viewer places every panel, the caption, the
      pointer's screen position, the click areas and the pointer's size
      from it. Later, maybe: the corner panels in the window's corners
      (the user's third idea).
    - **4c-7, the user's corrections** (**done** 2026-10-18). Space plays `intrup.aud` /
      `intrdown.aud` like the top bar (handsOff does not); the spinning
      mask in the bottom right corner of the screen, smaller. Both from
      the user's check in the original, against `interface.md` rules 9
      and 7 (asked as Q111).
    - **4c-8, the user's second check** (**done** 2026-10-18): Space's
      sounds the other way round; the spinning mask whole (its pictures
      are 57 × 57, its box 48 × 48); black behind the meters' bars.
    - **4c-9, the gap and the mask on the bar** (**done** 2026-10-18):
      the gap beside the meters was ours (their picture drawn 18 rows
      for a 17-row place, squeezed by the engine); every panel is now
      drawn with its edges rounded where they stand on the screen. The
      spinning mask stands on the bottom bar like the caption.
    - **4c-10** (**done** 2026-10-18): the rest of the gap was Bevy
      keeping each picture's proportions inside its box; the pictures
      now stretch to fill their box. The mask doesn't rise with the
      meters alone.
    - **4c-11, corner panels (an improvement, off by default; done
      2026-10-18).** The user's third idea: on a window wider than 4:3,
      the bottom bar's left panel (armour, weapons) goes to the
      window's left edge and its right panel (rope, rocks, map icon) to
      the right edge; the slots, the meters, the top bar and the caption
      stay on the centred 4:3 screen, and the spinning mask follows the
      right panel. `--corners on|off` at the start, **F6** while
      playing. Only the panels' horizontal place changes (clicks follow
      it); everything else is as in 4c-6.
  - Tests: unit tests for each core module; viewer runs with `--click`
    on `alcmsign` and `smlchst3`, Space pressed by a test option
    (`--key KEY,N`, new), the bricks puzzle (`interface.md` check 2),
    the farm coins and the mushroom baskets (`inventory.md` checks
    2–3), read in `gui.log`, `items.log`, `doors.log`, `talk.log`.

- **4d — characters: drawing and animating them, not fighting**
  (planned 2026-10-19). From `docs/behaviour/characters.md` (A,
  2026-10-19, checked by the user in the original) and the notes it
  builds on (`anim-scripts.md`, `objects.md`, `object-lighting.md`,
  `talking.md`, `conversation.md` rule 18). Until now every
  `KQMonster` is an orange cube. Words: a **character** is an object of
  class `KQMonster` or `KQGeometryTalker`; the **monster list** is a
  world's `monsters.kq` (one tab-separated line per character); a
  **type** is a line of `GAME/Kq/Monstats.mtl` naming the character's
  own `.kq` file; a **state** is what the character is doing (Birth,
  Wait, Move, Special, Talk, Die, or none). Fighting, wandering,
  noticing Connor and idling are M5: before M5 every character stays
  "not active" (rule 32). One step and one commit at a time; every step
  logs to `kq8-artifacts/logs/characters.log` (new) and the logs it
  touches.
  - **Where the code goes.** `kq8-data`: new `characters.rs` (the
    monster list, the type list, a character's keys, its `.anm` list).
    `kq8-core`: new `character.rs` (the states on top of the existing
    movement player `named_anim.rs`; a character is an `AnimObject`
    with a `character` part, so the existing script commands reach it).
    Viewer: `load.rs` places characters; `anim_view.rs` draws them
    (it already shows a different model per movement).
  - **4d-1, reading characters** (**done** 2026-10-19; Daventry 22 + 2
    files, 52 lines, 0 problems; frame counts as the note; Q116 asked)
    (rules 1, 3, 4, 6, 25; data). The
    monster list line (20 fields, `@` = the type's value, `none`,
    quotes dropped, the skin swap `type(a.bmp,b.bmp)`, the movement
    field `none` / `loop n …` / `patrol n …` / `random`, z −1 = on the
    ground); the type list (type → `.kq` file); a character's keys with
    their defaults (`flags` 0x10, `shadowMask` 2, gravity on, `noTurn`,
    `wanders` 1, `lips`, `baseLip`, `monsterType`, `idleAnimFile`,
    `originalBmp` / `alternateBmp`); the `KQLips` section; the `.anm`
    movement list (as `Conner.anm`). New check `kq8 character-verify`
    (`character-verify.log`): per world every character file, its
    movements (and whether it has `stop`, `Birth`, gestures, the
    geometry mouth movements), its lips, every monster-list line with
    its type, file and box (`BOUNDS.KQ` by type, else by name). Numbers
    to expect (note "How to check"): Daventry 22 `KQMonster` + 2
    `KQGeometryTalker` files, 52 lines; `wizstop` 31 frames,
    `chk_stop` 30, `UG_STOP` 40, `Ravnstp` 46.
  - **4d-2, characters drawn where they stand** (**done** 2026-10-19:
    57 drawn in Daventry, the 21 zombies hidden; also clickable by
    their rule-9 box, and a drawn animated object now follows a
    script's `move`) (rules 3–5, 7, 9, 10,
    16, 33–35). Characters from their own `.kq` (script `loadKQ`, also
    the copies loaded while playing: the Lady, the ravens, the
    Unicorn) and from the monster list (`loadKQ monsters.kq`): the
    type's file read, renamed, the line's position and heading; z −1 on
    the ground, `keepOnGround` as for objects; the skin swap. Every
    movement of the `.anm` drawn as for animated objects (one model per
    movement). Characters with a `Birth` movement (the zombies) are not
    drawn (rule 16). Their box ball from `BOUNDS.KQ` (type, else name)
    for near / far / off. Still not solid for Connor (as now). The
    orange cubes go. Movements play as for plain animated objects in
    this step (the states come in 4d-3). Logs: per character its name,
    class, file, position and heading after the ground rules, list,
    box and how it was found.
  - **4d-3, the states** (**done** 2026-10-19; Q119, Q121 asked; Q121 was first written as a second Q118)
    (rules 11–19, 22). A character updates only
    while near or far, not off or hidden (the viewer tells core which
    are near or far each update). The first update (rule 12): a waiting
    first movement → **no state** (rule 15), else the current movement,
    then Birth (if the list has `Birth`) or Wait after `birthDelay`
    seconds. Wait asks for `Stop` (random frame and speed 0.9–1.1 with
    `flags` bit 0x10); after any one-shot except `Stop` and gestures,
    Wait asks for `Stop` again (always random). `KQMonster::setState
    <name> <state> [words]` for characters: Wait, Unborn, Special (the
    same list handling as Connor's, then Wait), Die and Move logged
    (M5), others logged and ignored (Do not reproduce). `setHome`
    (never moves), `setCanTurn`, `setUseGravity`, `setMonUseGravity`
    kept for later steps; `changeAnmFile` logged (not traced far,
    open question 4). Logs: first update number and how the first
    movement was chosen, the state, every movement start with its
    reason, the `Stop` start frame and speed.
  - **4d-4, turning** (**done** 2026-10-19; the Talk state's turn every
    4th update waits for conversations) (rules 23–24). `speak` with a listener turns the
    character toward it at 3.5 rad/s on the spot, the movement going
    on; a newer request replaces the target; `noTurn` (and
    `setCanTurn 0`) blocks it. Logs: every request, blocked or not, and
    the heading per update while turning.
  - **4d-5, the face and the hands** (**done** 2026-10-19; Q120 asked;
    new test option `--command "WORDS",N`) (rules 25–28; Q115). The mouth
    texture (`lips`: the face texture `baseLip`, else `lip0`, swapped
    for `lip<n>`, kept across movements, 0 at the start and after each
    line); the Uglybeast's and the Unicorn's mouth movements (codes
    0/16 `rest`, 1–7 `f m r w ih ah e`, started at once; 8–15 ignored);
    gestures for other characters (codes 8–15 `gesturea`–`gestureh`, 16
    `stop`, only when not walking and the current movement can be cut
    short or has ended, and the list has it); after the last line of a
    queue the speaker goes to Wait (Q117). Logs: every mouth change
    (shape, texture replaced, drawn), every gesture and why or why not.
  - **4d-5b, `makeTranslucent`** (**done** 2026-10-19; rule 22,
    `objects.md` "See-through objects" rule 2): the see-through value
    of an animated object or character, at once, no fade; the object
    gets its own copies of its materials. Connor's (Dead City) not
    built.
  - **4d-6, gravity and steps** (rule 8). **4d-6a done** 2026-10-19: a
    "gravity check" line per character in `characters.log` (how far
    above the floor and surface grids it starts). The rest **waits for
    Q122** (a character's collision type and mask, buildings and the
    terrain in its passes, flying characters, falls). Characters with gravity on
    fall onto the ground or a building floor as Connor does, step up
    and down 325; `monUseGravity=0` and `setUseGravity 0` keep them at
    their height. Planned in detail when 4d-1 to 4d-5 are done (how
    much of Connor's mover can be shared).
  - **4d-7, shadows** (rule 36). **4d-7a done** 2026-10-19: who casts a
    shadow (`shadow_mask_setting`, `casts_shadow`; a line per character
    in `characters.log`). Drawing **waits for Q123** (direction, what
    it lies on, how dark, plain objects, `shadowvisible`). Who casts one (world mask 15 from
    `Options.cs`, `shadowMask`, solid only). Look from the user's
    check: a dark copy of the figure on the ground, each part
    darkening on its own. The direction is not traced (open question
    2): stand-in straight down, asked as a question. Planned in detail
    when it starts.
  - **A's answers Q116, Q117, Q121–Q124** (planned 2026-10-19, after 4e).
    One step and one commit each:
    - **4d-8, the names start as `Stop`** (**done** 2026-10-19; `anim-scripts.md` rule 3
      correction, `characters.md` rules 12, 14). Every animated object
      and character starts with current and waiting movement `Stop`;
      `currAnimName` / `nextAnimName` replace them. So characters
      without `currAnimName` start on `stop` (not movement 0), and the
      `flags=8` torches and fish get the random start. Doors and chests
      keep today's load names until Q127 is answered (their own `open`
      could otherwise end in a leftover waiting `Stop`).
    - **4d-9, the start-up** (**done** 2026-10-19; rule 12, Q116, Q121). It runs at the first
      update or the first movement request (`KQAnimPlayEvent`, a state,
      a mouth code or gesture, a conversation), whatever the range;
      only with no state does it queue Birth or Wait, and the Wait comes
      `birthDelay` seconds later in game time, through the queue (so
      with 0 it is handled before the first picture, Q119). Mouth shape
      0. The stand-ins of Q121 and the "empty name, no state" step go.
    - **4d-10, the end of a `speak`** (**done** 2026-10-19; `talking.md` rule 13a, Q117): on
      the line marked last of a `speak` (not when the queue runs dry),
      the queue's owner, if a character, gets `Stop` and Wait before
      its `TalkComplete`; nothing if it is already in Wait; from Special
      only once the list's last movement has started; never Connor.
    - **4d-11, transitions on characters** (**done** 2026-10-19; rule 20, Q124 a, b; rules 2–6
      of `connor-movement.md`): the movement player chooses a
      transition by its from point, waits for it, plays the transition
      movement, then starts its target at its phase. The transition's
      end is an ordinary end (`EndLoop`, `Cue 300`, Wait's `Stop` at a
      random frame). The `endLoop` cue waits for M5 (only on the
      Knight's `attack`).
    - **4d-6b, gravity** (rule 8, Q122; `connor-physics.md` "Other
      characters on the same mover"). Characters use Connor's mover
      (`connor_mover.rs`), with their own collision type and mask (0x42 /
      0x281F unless the file says), their `BOUNDS.KQ` box as the ball
      stack, steps 325 (or `stepUpAmount` / `stepDownAmount`), and
      `keepOnGround` (−1 floor, 1 water surface, 0 none). It runs in the
      character's update only (near or far, not hidden), standing still
      (no walking before M5); a script's `move` sets its position first.
      - **4d-6b-1, the mover's switches** (**done** 2026-10-19; core): no Fall state and no
        "steep ground switches gravity on" without type bit 4; the terrain
        in the up and down passes only with mask bit 0x800; the ground
        check onto the water surface for `keepOnGround=1`. Connor keeps
        all three as now. Unit tests.
      - **4d-6b-2, characters fall** (**done** 2026-10-19; viewer, a new fixed-update step
        right after the characters' update): buildings count when the
        character's mask has 0x8 (every building type in the data has
        it: 0x28, 0x88); `colliderMask=0` (the Wizard, the Knight): no
        terrain, no buildings, only the ground check. Objects, other
        characters and Connor **wait for Q128** (which of
        `connor-collision.md` rule 3's reactions a character's own move
        has). `monUseGravity=0`, `setUseGravity`, `setMonUseGravity`.
        Logs in `characters.log`: per character the first mover update
        (start z, ground under it, what it collides with), every landing
        (on what, z), and a line when it stops moving.
      - **4d-6b-3, the flying mover** (**done** 2026-10-19; `flyingObject=1`: the bats, the
        Knight): no gravity and no steps; each update down by up to 150
        (stopped as in the down pass) and up by up to 300 onto a surface
        above its feet within its height. The note is "not sure of every
        detail": built as written, logged.
    - **4d-7b, shadows** (rules 36, 37, Q123; the user's check: a dark
      copy of the figure, each part darkening on its own).
      - **4d-7b-1, the geometry** (**done** 2026-10-19; core, new `shadow.rs`): the direction
        (the first sun's aim made length 1, else (1, 1, −1)); each model
        triangle facing the sun, cut to the part above the receiving
        plane, projected along the sun onto that plane lifted 20 toward
        its front, cut to the receiving triangle; the terrain receivers
        (the drawn surface grid's triangles under the box moved along the
        sun, only within 1,500 of the ground). Unit tests.
      - **4d-7b-2, characters' shadows on the terrain** (**done** 2026-10-19; viewer): every
        frame, for each character that casts (rule 36) and is drawn, its
        shown model triangles go through 4d-7b-1 into one mesh, drawn
        unlit with multiply blending at 0.5 (each layer halves what is
        under it, two layers a quarter: the user's check), no haze. Logs:
        per character the triangles cast and drawn, once a second.
        Connor casts too (4d-7b-2b, Q130). **Checked by the user
        (2026-10-20)**: the look, wading and the jump's cut match the
        original. **Not reproduced (the user's decision):** the original's
        shadows flicker and show gaps, seemingly at random (cause not
        known); ours are drawn steadily every frame.
      - **4d-7b-3, buildings receive them** (**done** 2026-10-20, Q135 stand-ins; **checked by the user
        (2026-10-20)**: as expected, shadows show inside a building when
        Connor is outside, as in the original; the original cuts some
        shadows off, **not reproduced (the user's decision)**; rule 37
        (2): active buildings within reach, surfaces near the character's
        height, an area at most 1,800 across). Read against the data
        first (`kq8 building-verify`): half of all floor surfaces are wider
        than 1,800 (Daventry's: tiles up to about 2,040), building balls
        876–18,990. What the note leaves open is **Q135** (the reach's
        sizes, the band's numbers, the area's shape, centre and whether it
        cuts, invisible surfaces); built with these **stand-ins**, each
        logged:
        - reach: centre-to-centre distance ≤ building radius + caster's
          radius + 500; the building's ball as our draw distance has it
          (the `.dig` box middle, turned); the caster's ball = the box
          around its shown model triangles (middle, half diagonal);
        - only buildings that are near or far (the draw distance's state;
          off = not active);
        - band: a surface counts when any part of it lies between 2 × the
          caster's height below its feet and 100 above its top;
        - area: a square 1,800 on x and y around the caster's middle moved
          along the sun down to its feet; a surface counts when its x, y
          extent reaches into it, and receives whole (no cut);
        - only drawn surfaces (not kind-0 materials or surfaces skipped
          for having no light map): a shadow on an invisible wall would
          float.
        - **4d-7b-3a, the plan, the data and Q135** (**done**; docs, the
          `building-verify` lines).
        - **4d-7b-3b, the choice of surfaces** (**done**; core `shadow.rs`): a
          building receiver (its ball, its drawn surfaces as world
          triangles with their box), the reach / band / area test giving
          the receiving triangles and counts for the log. Unit tests.
        - **4d-7b-3c, drawn** (**done**; viewer): at load, each drawn building copy
          becomes a receiver (buildings don't move); the draw distance
          shares each object's state; characters, Connor and plain
          objects add the chosen building triangles to their terrain
          ones (a plain object is worked out again when the set of active
          buildings near it changes). Logs: `characters.log` per
          character once a second (buildings in reach, surfaces, pieces);
          `shadows.log` the receivers at load and the plain objects'
          counts.
      - **4d-7b-4, plain objects cast them** (**done** 2026-10-20; **checked by the user**: the same pub barrel casts as in the original; rule 37 "Plain objects":
        `shadowMask` 8, the same drawing).
      - **4d-7b-5, A's answer to Q135** (**done** 2026-10-21, logs only; `characters.md`
        rule 37 (2) as detailed by A). Replaces 4d-7b-3's stand-ins:
        - **4d-7b-5a, the search box** (**done**; core `shadow.rs`): a caster =
          its own space (position, axes turned with its heading) and its
          shown model's stored ball (radius, centre). s = 0.287 ×
          radius. Reach: building ball centre to the ball's centre in
          the world ≤ building radius + s + 500. Band (own space): s
          above to 6 × s below the ball's centre, cut to 1,800 around its
          middle. Area (own space): the rectangle around a 2 × s square
          at the band's top and its copy moved along the sun to height 0,
          each side cut to 1,800 around its middle. No downward sun: no
          search. A surface counts when any part of it is inside the box
          (whole surfaces, no cut, as the user decided). Kind-0
          surfaces stay skipped (A: "Do instead"). Unit tests with A's
          numbers (Connor standing: band 1,079 above to 687 below his
          feet; running: 885 / 915; the area 505 × 2,139 cut to 1,800).
        - **4d-7b-5c, the user's check** (2026-10-21): shadows too light
          (0.5 now of the shown brightness, sRGB) and late on walls (the
          area's 1,800 cut along the sun is not reproduced, the user's
          decision); the sun's angle is the data's (`tsLightAim`), kept.
          Then the head still went under the wall: the area now runs
          along the sun from the top of the model's ball (the user's
          decision, 4d-7b-5d). **Checked by the user (2026-10-21):
          "looks a lot better".**
        - **4d-7b-5b, the model's ball in the viewer** (**done**; `load.rs`: models
          and movements keep the `.kqs` ball; a `ModelBall` component on
          each shown frame in `anim_view.rs`, `connor_view.rs`,
          `door_view.rs`, and on still objects' parts in
          `terrain_view.rs`; `shadow_view.rs` / `anim_view.rs` build the
          caster from the frame's place). A caster without a ball (an
          item) falls back to a box around its points, logged. Logs: the
          caster's s, ball and box per character once a second.
    - **4d-12, characters are solid for Connor** (planned 2026-10-20;
      `connor-collision.md` rules 2–4, 18, 19; `characters.md` rules 1,
      8, 9, 16, 33; `connor-physics.md` "Collision shape", "Exact hit
      handling"). Connor stops at characters or slides along them; what
      a character does when bumped (M5), characters against each other
      or objects in their own moves (Q128) and walking (M5) are not part
      of it.
      - **4d-12-1, the cylinder test** (**done** 2026-10-20; core `collide.rs`): a new
        `CylinderCollider` (name, position, type, mask, radius, height).
        Each of the mover's balls (its centre's path) is swept against
        an upright cylinder standing on the other's position, widened by
        the ball's radius sideways and at both ends; the earliest hit
        counts. Side hit: level surface direction out from the axis; top
        or bottom: straight up or down. Moves under 0.000001 in every
        axis are not tested. A ball that starts inside: no hit when the
        other's type has bit 2 or 4 (creatures, Connor); otherwise a hit
        at the start, surface direction against the movement. The
        contact is pulled back 25 like every object contact. **Stand-in
        for the size** (rule 18 "not pinned down: likely its ball radius
        and its box height"): radius = the other's ball radius (half the
        larger of its box's x and y sizes), height = its box height,
        standing on its position; asked as a new question. Unit tests:
        side hit and its direction, top and bottom, nearest of several
        balls, start inside a creature (no hit) and a non-creature (hit
        at the start), tiny moves skipped.
      - **4d-12-2, characters in Connor's scene** (**done** 2026-10-20; core
        `connor_mover.rs`, `character.rs`, `active.rs`): the mover's
        scene gets a list of character cylinders tested after the
        objects (nearest contact over all, as now). A character hit is
        never head-on (`connor-physics.md` "Exact hit handling": not
        against a `KQMonster`; every character is one, `characters.md`
        rule 1), so it is always the glancing handling: straight in, the
        slide has nothing left and he stays (still in his walk); at an
        angle he slides along. A character is in the list when: not
        deleted, it has a box, not in Birth (rule 16), its collider is
        on (near, not far, not off or hidden: rule 33), and Connor's
        mask covers its type (rules 2, 4: he is told, so it is a wall
        for him; no character type has the push bit 0x100). The
        cylinder follows the character's position every update.
        `characters.log`: a line when a character becomes solid / not
        solid (and why), with its cylinder. Unit tests: walking straight
        into a character stays outside the cylinder (no `Stop`, no
        block), at an angle slides along, starting inside a creature
        walks out, the list's rules.
      - **4d-12-3, the viewer** (**done** 2026-10-20; **checked by the user
        against the original**: the goblin's stopping distance and the
        slide round it, walking away, the Wizard and his conversation; `draw_distance.rs`: which characters
        have their collider bit now; `door_view.rs` `character_gravity`
        builds the list after the characters' own update; `connor_view.rs`
        puts it in Connor's scene). `characters.log`: every Connor hit on
        a character (who, where, surface direction, slid or stayed).
        Runs: the goblin at the start, the Wizard (and a conversation
        with him: Connor must still reach his spot), the Uglybeast, with
        `--hold` into them.
      - **Not built from the note** (asked): landing on top of a
        character pushes Connor 250 sideways away from it
        (`connor-physics.md`, "traced only this far"); until answered,
        landing on top is an ordinary landing.
  - Not in 4d: noticing Connor, wandering, idling, alarm, chasing,
    dying, the flying mover (M5); conversations (4e, from
    `conversation.md`).
  - Tests: unit tests for each core rule (first update, Wait and
    `Stop`, the return to `Stop`, no state, Special lists, turning, the
    mouth codes, gestures); `kq8 character-verify`; viewer runs near
    the Wizard (`--at` in his house), at the Uglybeast's pond with
    `--click Uglybeast`, at the chickens, at the graveyard, read in
    `characters.log`, `anim.log`, `talk.log`.

- **4e — conversations** (planned 2026-10-19). From
  `docs/behaviour/conversation.md` (A, 2026-10-19, checked by the user in
  the original), with `talking.md`, `characters.md` rules 19, 24, 28,
  `clicking.md`, `camera.md`, `interface.md` rule 16. Words: the
  **partner** is the character Connor talks to; its **info object**
  (`<partner>Info`, class `KQConvInfo`) gives his **talking spot**
  (`convLocX/Y/Z`), the **start area** (`box0`), the **stay area**
  (`box1`), **special areas** (`box2`…) and the **conversation cameras**
  (`cam0`…); the **conversation queue** is the partner's second line
  queue (`<partner>Conv`), next to its `speak` queue; a **talk state**
  is the state Connor and the partner are in while they talk. One step
  and one commit at a time; every step logs to
  `kq8-artifacts/logs/talk.log` and a new `conversation.log` (Connor's
  side: case, placing, stay test, the end, cameras).
  - **Where the code goes.** `kq8-data`: new `conv_info.rs` (the info
    object, the "inside" test); `characters.rs` gets the goodbye and
    welcome-back keys. `kq8-core`: `talk.rs` gets the conversation
    queues; new `conversation.rs` (Connor's talk state: the case, the
    approach, the stay test, the end, what the camera and the panels are
    told); `connor.rs` gets a `Talk` mode (the approach movements, or the
    keys); `character.rs` the partner's Talk state; `active.rs` the
    command, the clicks, `TalkExit`, `InvConv`. Viewer: `load.rs` reads
    the info objects; a new system after `trap_step` runs Connor's talk
    state and applies it to Connor, the camera and the panels.
  - **4e-1, reading** (**done** 2026-10-19; 17 info objects, Barren has three) (rules 3, 20; data). `KQConvInfo` sections: spot,
    boxes (4 corners each), cameras (6 numbers); the inside test (angle
    sum 6.1–6.4 rad; a corner counts as outside); `GBMsg…`/`WBMsg…`
    keys. New check `kq8 conv-verify` (`conv-verify.log`): per world
    every info object with its boxes and cameras, the largest camera
    number of the world's message lines against the cameras, the
    `KQConner::conversation` calls and their `<enemy>` word, the
    characters with goodbye/welcome-back keys; and the note's three
    Daventry points. Numbers to expect: 16 info objects (Wizard 3 boxes
    7 cameras, Uglybeast 2 and 7), 169 calls all with `<enemy>` 0, 19
    characters with the keys; (193000, 198000) in `box0` and `box1`, 834
    from the spot; (191000, 197000) in `box0` and `box2`; (198000,
    198000) in none.
  - **4e-2, the conversation queue** (**done** 2026-10-19) (core `talk.rs`, rules 12, 21, 22,
    23; unit tests only). A second queue per partner, issuer the
    partner; lines play as `speak` lines; each line's camera number
    reported when it starts; `TalkComplete` from the partner; the queue
    reports when its last line ends. Goodbye (put in front, cuts the
    line playing, which goes back to the head of the waiting lines; at
    its end the queue pauses and the caller is told for `TalkExit`; no
    `TalkComplete`); welcome back (a paused queue with lines waiting:
    welcome back in front, the new lines after the waiting ones with the
    duplicate check, no `TalkComplete`); a goodbye asked for and not
    played is dropped; `clearSpeak` empties it.
  - **4e-3, the command and the two talk states** (**done** 2026-10-19; the goodbye already plays on walking away) (rules 1, 2, 6–13,
    15–17). `KQConner::conversation` (usage, not `KQMonster`, `<last>`
    0); the partner's `speak` queue emptied, its current movement made
    cuttable, `Stop` asked for, its Talk state (turns toward Connor every
    4th update unless `noTurn`; no return to `Stop`); Connor's `speak`
    queue emptied and his Talk state: the case from his place ("there"
    under 125 from the spot in the stay area, "close" in the stay area,
    "walk" in the start area; none: logged, treated as "there", Do not
    reproduce), weapon away (no weapons yet: logged, skipped), "close"
    puts him on the spot, "walk" turns him toward it and plays
    `stopwalk`, then puts him 440 short of the spot facing it and plays
    `walkstopright`, then turns him to the partner; the partner told to
    start (its lines queued). The stay test every update; leaving it ends
    the conversation (Do not reproduce: `TalkExit` sent once if no
    goodbye will play). The end: Move if moving, else `Stop` and Wait;
    `TalkExit` before the last line's `TalkComplete`; the partner to
    Wait. While talking: `speak` for either is ignored; keys don't cut
    lines short. A missing info object: logged, treated as "there" with
    no cameras (Do not reproduce). STAND-INS (Q125): during the approach
    movements the keys are ignored; Jump and Push are refused for the
    whole talk state.
  - **4e-4, clicks** (**done** 2026-10-19) (rules 5, 19). A click on a partner: special area →
    `ConnorAction Special Special`; start area → in reach whatever the
    distance (`do do` or the held item); else `TooFar TooFar`; the click
    turn as usual. During the talk state a world click does nothing,
    except one on the partner with an item held: `InvConv <item>`, Connor
    leaves (with `TalkExit`), then the click goes on as above.
  - **4e-5, cameras and panels** (**done** 2026-10-19; the panels came with 4e-3; new test option `--right N`) (rules 6, 14, 15; `interface.md` rule
    16). A line with a camera number cuts the camera to `cam<n>` (checked
    against `nCam`: Do not reproduce) and turns Connor to the partner once
    he has reached his spot; the right button held during the stay test
    puts the camera at `cam0` aimed at the partner, swinging and zooming
    around it, and camera numbers are ignored from then on; at the end
    the camera goes to `cam0` looking at the partner, then follows
    Connor. The bottom bar is put away at the start and comes back at the
    end (built in 4c-2, now called). First person is not built: logged.
    STAND-IN (Q126): the point the camera aims at is the partner's
    position plus 1,400 (as for Connor), not its feet.
  - **4e-6, goodbye and welcome back** (**done** 2026-10-19, run in the viewer; the code came with 4e-2 and 4e-3) (rules 20–22). Walking away with
    more than one line left and a goodbye line: the goodbye, then
    `TalkExit`; clicking again: welcome back, the cut line from its start,
    the rest.
  - **4e-7, Connor's gestures** (**done** 2026-10-19) (rule 18). Codes 8–15 play
    `gesturea`…`gestureh`, 16 `stop`, when he stands still (no weapon
    drawn, not in first person: always true for now).
  - **After the user's check (2026-10-19):** 4e-8, the right-button
    camera turns around the point half-way between the partner and
    Connor (Q126 updated). Then A's answers Q120 (4e-9: a movement whose
    model's loop lasts 0 never ends) and Q119 (4e-10: events sent with
    delay 0 are handled in the same update, before drawing), which fix the
    Uglybeast's flicker and snap.
  - Tests: unit tests for each core rule (inside test, case, placing,
    stay test, the queue's goodbye and welcome back, the click areas);
    `kq8 conv-verify`; viewer runs at the Wizard (`--at 193000,198000,-1.7`
    then `--click Wizard`; from (191000, 197000) and (198000, 198000);
    walking out of `box1` with `--hold`) and at the Uglybeast (`--click
    Uglybeast`, case "there"), read in `conversation.log`, `talk.log`,
    `doors.log`, `camera.log`, `gui.log`.

- **4f — the main menu** (planned 2026-11-22; **done** 2026-11-23, steps
  4f-1 to 4f-3 and 4f-F1; **checked by eye and ear by the user 2026-11-23**). From
  `docs/behaviour/main-menu.md` (A, 2026-10-21, checked by the user in
  the original), `sound.md` rules 50 & 54, `world-change.md` rules 10 &
  21, and `interface.md` rules 12, 14, 20a & 26a. Starts at launch
  unless `--skip-menu` / `--no-menu` (or any explicit world/test option
  without `--menu`) launches straight into the world; opens from
  gameplay on Escape or the top bar's mask button (`IDCTL_INVBAR_MASK`,
  except during `handsOff`), and 2.0 s after Connor dies (`Mode::Dead`).
  One step and one commit at a time; every menu event logs to
  `kq8-artifacts/logs/menu.log`.
  - **4f-1, core rules and sound pause** (**done** 2026-11-22; `kq8-core`
    `main_menu.rs`, `sound.rs`). Seven menu items (`New`, `Load`, `Save`,
    `Options`, `Replay Intro`, `Quit`, `Back to Game`), enabled rules
    (`game_running`, save-folder scan via `Pvol::parse` / `savedGameName`,
    corrupt-save question), title lines from `starttxt.txt`, 0.2 s
    real-time input block, list wrapping (Up/Down skipping disabled,
    `click.aud`, Enter on key-down with `intrface.aud`, click without
    hover), four popups (`NewConfirm`, `CorruptSave`, `QuitConfirm`,
    `Difficulty`, >38-char 2-line split, Left/Right non-wrapping highlight
    with `click.aud`, Enter press-pointer-move/release-pick, Escape rules,
    Up/Down blocked under open popup per "Do not reproduce" 5), disk-space
    check omitted ("Do not reproduce" 2), `SoundSystem::set_game_paused`
    pausing/resuming groups 0, 2, 3, and 5 while keeping groups 1 (menu
    SFX) and 4 (`theme.aud`, 1.0/s fade-out) playing.
  - **4f-2, menu drawing, dithering, and theme audio** (**done**
    2026-11-22; `kq8-core` `gui_draw.rs`, `kq8-viewer` `menu_view.rs`,
    `sound_view.rs`). Dithered text (`(x + 2 * y) % 4 == 0`, matching
    `potions.md` rule 29) for disabled menu items; `Mainmenu.gui` in
    `Menus.ppl` drawn in the centred 4:3 screen frame (`main18.pbm`,
    `45.pft` title + `45-line.pbm`, `27.pft` items, animated `Mskcur.pba`
    at 10 fps, `Cursgui.pba` pointer, `gm_win2.pbm` + `consoleg.pft` +
    `g_ybtn.pba`/`g_yhibtn.pba` popups); standalone/world menu sound &
    `theme.aud` playback and 1 s fade-out.
  - **4f-3, launch option, gameplay pause, New game, and death**
    (**done** 2026-11-23; `main.rs`, `world_build.rs`, `gui_view.rs`,
    `terrain_view.rs`, `connor_inventory.rs`). `--skip-menu` / `--no-menu`
    (implied by `--world` / test flags unless `--menu` is given); Escape
    (including Escape on the Portal Yes/No popup per `world-change.md`
    rule 26) and `IDCTL_INVBAR_MASK` pause the game clock, hide gameplay
    panels, record the 160 × 120 thumbnail request in memory ("Do not
    reproduce" 3), and open the menu; `New` clears kept worlds (`cur`),
    skips `conStart.cs` (`$Testing` false), applies chosen combat level
    (1/2/3 → 0.66/1.0/1.5), and starts Daventry with `BeginNow`; `Load` /
    `Save` / `Options` / `Replay Intro` logged cleanly as unbuilt
    sub-screens without restarting `theme.aud`; Connor's `Mode::Dead`
    waits 2.0 s (`handsOff`) then opens the menu with `Save` and `Back to
    Game` off.
  - **4f-F1, popup Enter pointer, loading screen draw, and in-game New
    game crash fix** (**done** 2026-11-23; `main_menu.rs`, `menu_view.rs`,
    `loading_screen.rs`, `world_build.rs`). After the user's first live
    check of `4f`: (1) pressing Enter on a popup presses the highlighted
    button without moving the mouse pointer (checked by the user in the
    original); (2) the background world-reading thread opens its own
    `Log::create("viewer")` handle instead of holding the main thread's
    `shared.log` mutex for ~2 s (which blocked `fit_screen` and froze the
    loading screen on a grey frame), and `LoadingBox` uses explicit
    `ScreenFrame` pixel coordinates (`960 × 720` in `1280 × 720`) so
    `Daventry.pbm` and the red meter draw smoothly (`~316` frames over
    `1.8 s`, `0 % → 100 %`); (3) removed `ScreenFrame` from `per_world!`
    so `take_down` does not strip the persistent window `ScreenFrame`
    resource when starting a New game from an active or post-death world.
    Logged `Q203`–`Q205` in `docs/behaviour/QUESTIONS.md` for Study
    Session A (`save-and-load.md`, `options-menu.md`, and `Replay Intro`
    AVI playback).
  - **4f-F2, fall-death and dying health bar (`0 %`)** (**done**
    2026-11-23; `door_view.rs`, `gui_view.rs`; `interface.md` rule 21,
    `fighting.md` rule 29). When Connor enters `Mode::Dying` or
    `Mode::Dead` from a fatal fall (`jumpdie` / `runJumpDie` /
    `backJumpDie`), `trap_step` sets `connor_dying = true` and increments
    `connor_stats_events`, and `gui_step` passes `dead` (instead of the M4
    4c-2 placeholder `false`) to `gui.meters.send(&stats, dead, red)`, so
    the health bar drops to `0 %` (`0 of 107 px`) on the landing update.
- **4g — main menu submenus** (planned 2026-11-24). From
  `docs/behaviour/submenus.md` (A, 2026-11-23) and `main-menu.md` rules
  11–12. Because `MASK/` is strictly read-only (`AGENTS.md` rule 4),
  `modified Options.cs` and `movekeys.kq` files are saved under
  `kq8-artifacts/user/` and `save<N>.vol` games under
  `kq8-artifacts/user/save/` (reading `kq8-artifacts/user/` before `MASK/`
  and scanning both `kq8-artifacts/user/save/` and `MASK/save/`). One step
  and one commit at a time:
  - **4g-1, screen switching, Options (`Options.gui`), Credits
    (`credits.gui`), and `Options.cs` persistence** (**done** 2026-11-24;
    `kq8-core` `submenus.rs`, `sound.rs`; `kq8-viewer` `menu_view.rs`,
    `sound_view.rs`, `talk_view.rs`, `load.rs`). Live `Music`/`SFX`/
    `Speech` volume sliders (step 5, non-zero `< 10` clamped to `10%`,
    `slider.pba` track + knob), `Subtitles` (`Options::Captions`),
    `Starting Help` (`notStartingHelp`, disabled when `== 2`), `Options.cs`
    10-command export to `kq8-artifacts/user/Options.cs`, and 25-page timed
    Credits (`400.MSG` cases `1..=25` + `kqteam08.pbm` + Connor's score;
    `Q206` logged for Study Session A) returning to Main Menu with
    `theme.aud` fade-out and restart.
  - **4g-2, Graphics (`Graphics.gui`) and Remap Move Keys (`movekey.gui`,
    `movekeys.kq`)** (**done** 2026-11-24; `kq8-core` `submenus.rs`;
    `kq8-viewer` `menu_view.rs`, `shadow_view.rs`, `anim_view.rs`,
    `light_view.rs`, `gui_view.rs`, `connor_view.rs`, `game_camera.rs`).
    Live `Dynamic Lighting` and four `setShadowMask` toggles (`0x01`
    Connor, `0x04` Monster, `0x02` Character, `0x08` Object), Brightness
    slider (`0.3..1.7`, default `50 -> 1.0`), modern renderer/resolution
    status ("Do not reproduce"), and 13-action key remapping with
    reserved-key rejection (`#67`), duplicate-key displacement (`#112`),
    live gameplay key reload, and `movekeys.kq` persistence.
  - **4g-3, Load/Save UI (`Loadgame.gui`, `Savegame.gui`) and `Pvol`
    writer** (**done** 2026-11-24; `kq8-data` `pvol.rs`; `kq8-core`
    `submenus.rs`; `kq8-viewer` `menu_view.rs`). 10-row sorted `save<N>.vol`
    list, scrollbar (`UP`, `DOWN`, `TAB` 190-px span, 10-row track clicks),
    `Left`/`Right` highlight across `Load`/`Save`, `Delete`, `Cancel`,
    1.0 s Load thumbnail debounce, live Save thumbnail, blinking `|` caret
    (300 ms), 30-char / 259.9-px input, Backspace repeat, and
    Delete/Overwrite/Max-50 (`#166`) popups.
  - **4g-4, full `save<N>.vol` save & restore round-trip** (**done** 2026-11-24;
    `kq8-core` `save_game.rs`; `kq8-viewer` `world_build.rs`,
    `menu_view.rs`). Packing `savedGameName`, `worldName`,
    `savedGameVersion`, `WorldVar.cs`, `current.bin`, `GameState.kq`
    (with `difficultyFactor` and `nextNoName`), `worldVolumes`, `maps`,
    and `kq8r_state.txt` (`KQ8R_SAVE_V1` with `Journey`, Connor
    position/heading, and `KeptWorld` states/variables/gone/maps) into
    `kq8-artifacts/user/save/`, and restoring saved games (plus
    original `MASK/save/` `worldName`, `WorldVar.cs`, and `GameState.kq`)
    via the world loading screen without re-running `<world>.cs Begin`.
  - **4g-5, `Replay Intro` and AVI movie playback (`playMovie`)** (**done**, fixed in `4g-F1`):
    (`W32opn_1.dll`/`.avi`, `W32mdl_1.dll`/`.avi`, `W32ndg_1.dll`/`.avi`),
    audio suspend/resume, key/click skip for `Replay Intro`, and 200 ms
    `theme.aud` restart via main-thread Windows MCI borderless overlay.

- **4h — Saved games & binary `PERS` format (**done** 2026-11-26).** From
  `docs/behaviour/savefile.md` (Session A, 2026-11-24; answers `Q207`),
  `submenus.md` rules 3–11, and `world-change.md` rules 6–20. Implements
  one-way compatibility with original `Mask.exe` `save/save<N>.vol`
  files (KQ8R loads original `Mask.exe` saves, while KQ8R's own saves use
  a compact delta `save<N>.vol` format per user decision 2026-11-26) and
  restores full mid-world state (Connor's exact 3D pose, camera
  pose/angle/mode, doors, opened chests, mid-climb rope state, corpses,
  active speech, dropped/loose items, music stack, clock/timed events,
  gone/kept/`came_in` objects across re-saves, and running `world.cs
  <World> Begin` while `WorldVar.cs` guards first-time cutscenes). One
  commit per step:
  - **4h-1, binary `PERS` game-object reader/writer & `kq8 save-verify`**
    (**done** 2026-11-25): new `kq8-data` `save_pers.rs` (2-byte aligned
    `"PERS"`/`"DICT"` framing with no version field, even-padded class
    names/strings, `TMat3F`, and all 28+ persistent classes from
    `savefile.md` rules 7–38, plus `KQState`/`KQStateDie`) and `kq8-cli`
    `save_verify.rs` (verified all `9,686` binary `PERS` chunks across
    `MASK/save/save1.vol`–`save24.vol` to `0` leftover bytes, `30` ASCII
    `.kq` chunks, and `30` kept `.vol` archives with `0` failures, plus
    `map-verify` binary `KQMap` support reading all `54` saved maps with
    `0` failures).
  - **4h-2, mid-world state capture & restoration (`kq8-core`,
    `kq8-viewer`)** (**done** 2026-11-25): `DoorState`/`ChestState` numeric
    mappings, `EventQueue` save/restore (`format_kq_event`/`parse_kq_event`),
    `Journey::raw_world_flags`, `SavedCameraState`, `ConnorSim::apply_exact_pose`
    (preserving upper-floor Z and movement/phase), `WorldState::kept_doors`
    / `kept_chests` / `world_items` / `pending_event_strings` / `set_current_time`,
    `GameCam::snapshot` / `restore` (clearing start stand-in), `Arrival`
    world-item / music-stack / door / chest / `animPos` restoration, and
    running `BeginNow` on restore (guarded by saved `WorldVar.cs`).
  - **4h-3, importing original `Mask.exe` `save<N>.vol` archives**
    (**done** 2026-11-25): `kq8-core` `save_import.rs` decoding binary `PERS`
    current-world objects (`Connor.kq`, `KQCamera.kq`, `<map>.kq`,
    `WorldInventory.kq`, `Music.kq`, `worldState.kq`, `KQDoor`, `KQChest`,
    `KQAnimObject`, `KQAnimOnce`, `KQBoulder`, `KQLavaTile`, `KQPortal`,
    `KQMonster`/`KQTowerSkeleton`/`KQMandragor*`, `KQInterior`,
    `RiverControl`), `newWorld.cs` `setCurrentTime`/object list, and
    embedded ASCII kept-world `PVOL` archives (`worldVolumes`) & maps (`maps`),
    wired into `PerformLoad` in `menu_view.rs`; added `Q208` in
    `docs/behaviour/QUESTIONS.md`.
  - **4h-4, writing standard `save<N>.vol` archives** (**done** 2026-11-25):
    `kq8-core` `save_export.rs` (`export_save_vol` & `apply_kq8r_meta`), fixing
    `PVOL` metadata chunks (no trailing `\0` on `savedGameName`/`worldName`/
    `savedGameVersion`, empty `worldVolumes`/`maps` as 0 bytes), writing all
    current-world binary `PERS` chunks (`GameState`, `KQCamera`, `Connor`,
    `WorldInventory`, `worldState`, `Music`, current-world `KQMap`, doors,
    chests, states, alt interiors, rusted rivers), `newWorld.cs`
    `setCurrentTime`, embedded ASCII kept-world `.vol` archives & other-world
    ASCII `.kq` maps, plus `kq8r_meta.txt` for KQ8R-specific extras; wired
    into `PerformSave`/`PerformLoad` in `menu_view.rs` with legacy
    `kq8r_state.txt` load fallback kept intact.
  - **4h-5, final hand-over docs & test instructions** (**done** 2026-11-25):
    updated `README.md`, `docs/FEATURES.md`, `STATUS.md`, `docs/DESIGN.md`,
    `MODLOG.md`, and `docs/provenance/README.md` (recording `Q207` complete
    and `Q208` open).
  - **4h-F1..4h-F4, live-check fixes & re-save persistence** (**done &
    confirmed live** 2026-11-26): kept opened clickable `KQAnimObject`
    chests (`smlchst1`/`smlchst2`) open (`with_names_at_load` + `animPos`),
    restored mid-climb rope state (`KQStateConnerHookRope` + `kq8r_meta.txt`),
    persisted corpses (`KQObject` `PERS` + `kw_corpse` + `load_corpse_shape`),
    restarted active speech without frame-2 load `dt` cutoff (`sound_step`
    step-before-start + `finish_at` letting mixer drain the tail), silenced
    `STATS.AUD` on initial load (`!first`, `Q209` open), added Daventry's
    first-kill remark (`1000 0 0 62 1`), and preserved `prior_gone` /
    `prior_kept_states` / `came_in` across second and subsequent re-saves.

### M5 — Fight

**You will see:** monsters that move, attack and die; Connor's health and
stats.

- A: monster AI per type, combat rules and numbers, stats, death.
- B: implement.

- **5a — characters moving on their own, up to the first swing**
  (planned 2026-10-20; **done** 2026-10-20, steps 5a-1 to 5a-9, with 5b;
  **checked by the user against the original 2026-10-20**). From `docs/behaviour/character-movement.md` (A,
  2026-10-19, **not yet checked in the original**), with `characters.md`,
  `connor-physics.md`, `connor-collision.md`, `anim-scripts.md`. Words:
  **active** = on the world's short list of characters that "know"
  about Connor (rule 20); **alarmed** = after Connor (rule 23); **home**
  = its home point (rule 13). The fight itself (the swing, being hit,
  dying) is the next study: where the note says "the attack starts", we
  stop (Wait, facing Connor) and log "attack would start (fight study)".
  One step and one commit at a time; everything logs to
  `kq8-artifacts/logs/characters.log` (per character once a second:
  state, active, target, position, heading, distance to Connor, can
  see / what blocked, wander point and its distance, movement playing,
  idle time; and every alarm, give-up, stuck event, reset, touch).
  - **Where the code goes.** `kq8-data/characters.rs`: the missing
    fields. `kq8-core`: new `character_ai.rs` (the rules of the note
    that decide: sight timing, the active list, wandering, idling,
    alarm, chase, going home; no drawing, unit tests), `character.rs`
    (the Move state, the walk's step, steering, the stuck check),
    `connor_mover.rs` (the character's own touch table and slide),
    `active.rs` (the script commands, the world's list). Viewer:
    `door_view.rs` (the character's scene: terrain, buildings, objects,
    other characters, Connor), `load.rs` / `anim_view.rs` (idle lists).
  - **5a-1, reading what the AI needs** (**done** 2026-10-20; the
    numbers below as expected, 0 new problems) (rules 9, 10, 20, 23, 27; data).
    The monster list's `team`, `chaseMode` (`guard`, `none`, `chase a
    b`, `@`) and `attackDist` (first number; `@` = the type's, the
    type list has the same two columns); the character keys
    `wanderAndStop`, `team`, `canAlwaysSeeConner`, `homeRadius`,
    `chaseRadius`, `attackDist` (default 1,250), `doMode`, `startLoc`,
    `Alarm*`; `KQWorld::MaxMonsters` from `world.cs` (Daventry 6). The
    list's values replace the `.kq` keys (rule 23). `kq8
    character-verify` prints them per line. Numbers to expect (data):
    goblin22 alarm 4,000, chase from type goblin2 (3,000 / 6,000);
    sprigwnd2 team `windguys`; bats and chickens alarm 0.
  - **5a-2, walking** (**done** 2026-10-20; goblin22 walks 917, runs
    3,068, slides along Sara's cottage and escapes; Q132 asked) (rules 1–8). A Move state: entering it asks for
    `Stop` at a random frame and speed, then at once for `walk` or `run`
    (rule 3's fallbacks); a walk or run that ends is asked for again.
    **The step comes from the movement**: per update the loop's added-up
    frame steps × the phase moved (spread evenly, as Connor's loops),
    turned by the character's heading, given to its mover (gravity,
    steps 325, slopes as now). A repeating movement's steps then move
    the character, not the drawing (otherwise the model would run ahead
    and jump back at each loop). Steering: the automatic turn (3.5
    rad/s) aimed anew at the point each update, walking on (`noTurn`
    blocks it). The stuck check (rule 7): 1 s after the start, then
    every 0.5 s; moved < 200 (3D) → no steering for 3 s, the first free
    diagonal of four (1,250 out, at its height; blocked by the ground,
    objects, buildings, other characters: mask 0xB) from one further
    round each time, a snap turn; all four blocked: turned round
    (**stand-in**, the note's open question 1); then `run`.
    `KQMonster::setState <name> Move` puts a character in Move (it then
    walks straight: the note's edge case). Test: `--command
    "KQMonster::setState goblin22 Move",30`; speeds as the note's table
    (917 walking).
  - **5a-3, a character's own touches** (**done** 2026-10-20; goblin22
    stops at Connor and runs round him) (rules 6, 33–35, Q128). The
    character's mover sees what its mask covers: buildings, plain
    objects, other characters (their cylinders), Connor (**stand-in**
    shape: the same cylinder rule as Q131's, from his box); every one an
    obstacle in every pass: up stops, down lands (surface up more than
    0.8), across slides (a surface tilted less than 0.7 toward up counts
    as upright, 3 slides then stays); never head-on, no wall blocks, no
    push-off. Traps (0x10) nothing. Nobody is pushed by a character.
    `colliderMask=0`: nothing.
  - **5a-4, sight and the active list** (**done** 2026-10-20; new
    `character_ai.rs`) (rules 20–22). Every 15th
    update (counted per character from its first update) a line from
    the top of its box to 1,250 above Connor, blocked by the drawn
    ground (water surface included), plain objects (type bit 1) and
    buildings (bit 8), not characters or Connor; no distance limit;
    `canAlwaysSeeConner`. In Wait (or Birth, rule 30), seen and not
    active → joins the list if there is room (`MaxMonsters`); a team
    member may take an untimed one's place. Losing active (off, or
    pushed out): forgets its target; if on the way home or Connor more
    than 2 × its alarm radius away (**stand-in**: plain 3D distance, the
    note's open question 2): put on its home point at once (z −1 floor,
    −2 surface), `hide` lists back into Birth; Move → Wait.
  - **5a-5, wandering** (**done** 2026-10-20; chicken1 runs its loop as
    the note predicts) (rules 9–14). Active, `wanders` on, in Wait, not
    alarmed, idle not due → Move along its points (`loop`, `patrol`
    there and back, `random`: own position + 3 random points at 2–3 ×
    alarm radius); reached within 250 (x, y) → next point and turn to
    it; re-aim only when distance² > closest² + 12,500²; the stuck
    escape takes the next point; `wanderAndStop`. `setHome`.
  - **5a-6, idling** (**done** 2026-10-20; goblin22 fidgets and walks
    on) (rules 15–19). The idle list (`idleAnimFile`) loaded
    as a second movement list; only active, in Wait, not alarmed, when
    the idle time has come (0 at first): a random fidget from that list,
    then Wait's `Stop`; the next due 2 + round(random × 10) s after it
    ended. A walking wanderer goes back to Wait for it.
  - **5a-7, alarm, chase, giving up, going home** (**done** 2026-10-20;
    Q133 asked: the leash loops when Connor stays within reach) (rules 23–29). Seen
    within the alarm radius (straight distance) and `goHome` off →
    alarmed after a random 0–1 s, chase timer 5 s, the walk / run coin,
    the alarm spread (active and seeing, or a team member seeing; the
    team made active). Standing: turns to Connor (or the last seen spot
    if more than 500 away), moves after him if out of sight or beyond
    its attack distance and its chase radius > 0. Moving: steers at him;
    within attack distance and seen → Wait facing him (the swing is the
    fight study). Not seen for 45 updates → gives up (team exceptions).
    After the chase timer: beyond 2 × alarm radius (no team) or beyond
    its chase radius from home → gives up (`run`). Giving up: target
    forgotten, on the way home (`hide` → Birth), steers home, within 100
    in x and y → Wait; re-takes the chase as rule 28 says.
    `KQMonster::goHome`, `setAlarmRadius`, `setChaseRadius`,
    `setHomeRadius`.
  - **5a-8, the zombies rising** (**done** 2026-10-20; Q134 asked) (rule 30). In Birth the sight check
    runs; not active, seen and within the alarm radius → active and
    alarmed; `birthDelay` s later Wait, which waits until Connor is
    farther than the two balls added, then plays `birth`, drawn, solid,
    gravity on, turned toward Connor; then the chase. The graveyard trap
    (`zomtrap.cs`) through its script commands.
  - **5a-9, the flying mover corrected** (**done** 2026-10-20; bat2 on
    the lake's surface, 6,630) (rule 32, Q129): the down 150
    all or nothing; the raise from the top of its shape onto the drawn
    ground (the water surface) or a building, at most 300, as an up
    pass. Bats end each update on the water surface.
  - **5b — A's answers Q131–Q134 and the user's checks** (planned
    2026-10-20; **done** 2026-10-20, 5b-1 to 5b-5; `character-movement.md` rules 3, 7, 18, 25, 27, 28, 30,
    33 as corrected, `connor-collision.md` rule 18, `connor-physics.md`
    "landing on a `KQMonster`"; the user's check of the leash and the
    follow). One commit each:
    - **5b-1, the exact cylinder** (**done** 2026-10-20) (Q131 a, b): radius = ball radius;
      bottom = position + the box's lowest z; height = box height with
      more than one ball, else 2 × the radius (goblin 0–1,600); whole
      units; a purely vertical move tests one ball (top up, bottom down).
    - **5b-2, landing on a character's top** (**done** 2026-10-20) (Q131 c): Connor lands, then
      is pushed 250 level, away from its position (over it: toward his
      back), as an across-pass move (3 slides), in any state.
    - **5b-3, the stuck escape** (**done** 2026-10-20) (Q132): on only once `walk` / `run`
      really plays; the world's diagonals NE, NW, SW, SE, ±1,250 in x and
      y, the round starting at NE on each start of moving; level from the
      feet (1 above, as the note recommends); Connor never blocks; all
      blocked → face north.
    - **5b-4, the chase** (**done** 2026-10-20) (Q133, the user's check): a melee character
      within reach stops only while Connor has no forward / back key;
      otherwise it follows him at reach (the attack itself is the fight
      study); `doMode=1`: stop within 0.75 ×, start beyond 1.25 ×; the
      re-take while moving home keeps its movement (no coin) and heads
      home during its reaction delay; only while moving; standing:
      home at a `run` next update, chase radius 0 stays; the standing
      leash also with chase radius 0; home distance 3D; a fidget named
      `attack` / `react` ending sets the chase timer to 5 s.
    - **5b-5, the zombies** (**done** 2026-10-20) (Q134): sinking plays `hide` where it is,
      still drawn, solid and active; when `hide` ends: off the list,
      underground, gravity off, on its home point, no longer on its way
      home; no alarm during `hide` (told during it: underground at home
      at once); rising again only by rule 30 (B's re-take underground
      removed); the chase during `birth` goes into Move at once (its walk
      waits; the stuck check from the walk's start).
  - Tests: unit tests for each rule in core; viewer runs at goblin22
    (Sara's house), the chickens behind the farm, the windmill
    spriggans, the graveyard and the road zombies, the bats, read in
    `characters.log`; the note's "How to check" for the user.
- **5c — the fight** (planned 2026-10-20; **done** 2026-10-20, steps 5c-1
  to 5c-10, checked in the logs only, not yet by eye). From
  `docs/behaviour/fighting.md` (A, 2026-10-20; rules 6 and 31–32 checked
  by the user in the original), with `anim-scripts.md` rule 7 (the
  `interruptable` cue), `items.md` rule 12 (the throw),
  `inventory.md` rules 9 and 13 (readying a weapon, equipment stats).
  Replaces the attack stand-in of 5a / 5b (a character within reach
  only stopped or followed). Words: **attack time** = when its next
  attack is due; **roll** = the random part of the damage; **flinch** =
  the `react` movement; **kind** = `Normal`, `Projectile`, `Fire`,
  `Ice`. One step and one commit at a time. Everything about the fight
  goes to a new `kq8-artifacts/logs/fight.log` (and, as now, to
  `characters.log`): per attack start (who, distance, angle off its
  heading, Connor's back key, attack time before / after, the
  movement); per `Do` (hit or miss and why, *D*, *R*, *P'*, loss, health
  after); per hit taken (flinch or ouch and why not, hit count, chase
  timer, who got the alarm with "run"); per death (kind, die movement,
  drops with names and places, experience sent, corpse shape, the `Die`
  line to the script).
  - **Decisions taken (the user, 2026-10-20):** the swallowed swing
    (rule 11b) is **not** reproduced: while a moving character's
    `Attack` plays, the moving state's stop rule is not applied (it
    stays in Move until the swing ends). Drops are thrown as
    `tossItems`. Connor's input side and the bow's bolt flight are not
    traced: **stand-ins**, logged as such (5c-5, 5c-9).
  - **Where the code goes.** `kq8-data`: the missing columns and keys.
    `kq8-core`: new `fight.rs` (the rules that decide: stats, the attack
    time, the hit test, the rolls, the flinch, dying; no drawing, unit
    tests); `character_ai.rs` (the attack in the standing and moving
    states, replacing the stand-in); `named_anim.rs` (the cue);
    `connor.rs` / `connor_update.rs` (his swing, flinch and death);
    `item.rs` (a thrown item's flight). Viewer: `fight.log`, the click
    that swings, drawing a thrown item and a corpse where they are.
  - **5c-1, reading the fight's numbers** (**done** 2026-10-20; all of
    rule 5's table matches; Q136 asked, not blocking) (rules 1, 2, 4, 5; data).
    Monster list: `xtraHealth`, `xtraDamage`, `xtraProtect`, `xtraExp`,
    `invHold`, `invDrop`, `attackDelay`; type list: `Health`, `Damage`,
    `Protect`, `Experience`, `invHold`, `invDrop`, `attackDelay`; the
    attack distance's extra numbers (`tooClose farEnough`); item list:
    the last column (projectile file); character keys `deadDts`,
    `idedKqs`, `projdKqs`, `ouchSound`, `normalReactPercent`,
    `specialReactAnim`, `specialReactPercent`, `likelyToFlee`,
    `mustFlee` (`Connor.kq`'s `minDamageFactor`, `maxDamageFactor` and
    weapon lists moved to 5c-5, where they are used). A character's five stats
    (rule 2: type + extra, `Damage` fills hand and ranged, held items
    add, a `LongWeapon` makes it ranged). `kq8 character-verify` prints
    them per character. **Test:** the numbers of the note's rule 5 table
    (e.g. `goblin22` 15 / 2 / 2 / 0 / 3, reach 1,500, delay 1;
    `sprgnbow` 130 / −3 / 2 / 15 / 15, ranged).
  - **5c-2, the `interruptable` cue** (**done** 2026-10-20; unit test
    only, it plays from 5c-3 on) (`anim-scripts.md` rule 7; not
    built so far for any player). When a character's phase passes
    `interruptable <n>`, its "can be cut short" becomes n. **Test:** unit
    test; the log shows goblin22's `attack` turning uncuttable at 0.19.
  - **5c-3, characters attack** (**done** 2026-10-20; goblin22 swings at
    once on arrival, then every 2 s at a standing Connor) (rules 6–12 with the Do instead of 11b).
    Attack time 0 at the start (first attack at once), never while an
    attack plays, now + `attackDelay` when it ends (or, cut short, at
    the next state change or hit). Standing: seen, closer than reach
    (ranged 1.25 ×), due, movement can be cut short → `Attack`. Moving:
    seen, closer than reach, due → `Attack` from Move (whatever Connor
    does); not due → 5b-4's stop rule as before; **while `Attack`
    plays the stop rule is skipped** (Do instead). It keeps turning;
    the stuck check is off during the swing; the chase timer 5 s at its
    start and end. The idle list's `attack` stays a fidget (no hit).
    At the `Do` cue only a log line ("hit test: 5c-4"). **Test:**
    goblin22 swings as soon as it is within 1,500 and then every
    ~2 s (1 s swing + 1 s delay) at a standing Connor (How to check 1).
  - **5c-4, the swing lands on Connor** (**done** 2026-10-20; goblin22
    kills a standing Connor in 8 hits; Connor's keys moved here from
    5c-5: `ouchSound`, the damage factors, the weapon lists) (rules 13, 14, 16–19, 29). At
    `Do`: in reach (≤ reach, 1.25 × with his back key held) and in front
    (< 90°) → a hit of its hand damage (`Fire` with a Flame Sword); the
    roll 25–100 %, his protection, at least 1 lost; his health in the
    meter. He flinches (`react`) when *R* > 0.9 *D*, his movement can be
    cut short and his last flinch ended over 2 s ago; else his
    `ouchSound` (at most once a second). Below 0: his dying state
    (`die`, `firedie` / `icedie`), then he lies dead (**stand-in**: game
    over is another study; the tips are logged only). **Test:** How to
    check 2 and 3 in the log (misses "too far" / "behind").
  - **5c-5, Connor hits back** (**done** 2026-10-20; two punches take
    goblin22 15 → 4 → −4; test option `--swing NAME,N[,big]`) (rules 39–41; **stand-in input**, the
    manual's description, open question 1). Clicking the hand-weapon
    slot readies it (`INVITEM_Fists` at the start → `confists.anm` by
    `Connor.kq`'s `ShortAnimList`; **stand-in**: only his `attack`,
    `attackb`, `attack2` come from that list, the rest stays
    `Conner.anm`); clicking it again puts it away (**stand-in**). With
    it ready, a left click in the world (not Ctrl) turns him toward the
    click (the automatic turn) and swings: `Attack` / `AttackB` 50/50,
    Shift `Attack2`; only when his movement can be cut short; nothing
    while a swing plays; the clicked character becomes his target. His
    `Do`: the same test with reach 2,350; damage = his hand damage
    (Shift: × 0.75–4, cut); the roll 75–125 %, its protection, its
    health (the rest of the hit is 5c-6). A viewer option to swing at a
    set update for tests. **Test:** two punches kill `goblin22` in the
    log (rule 19's example; it dies in 5c-7).
  - **5c-6, characters being hit** (**done** 2026-10-20; goblin21 under
    Connor's fists) (rules 20–28). In order: the kind;
    active; chase timer 5 s; the hit count; must flee; the damage; the
    attack time put right; the flinch or the ouch sound (rules 23, 24);
    it learns where Connor is; the alarm with "run" (hit count 2, `run`,
    10 s). Hit while not alarmed: rule 28 (with the Do instead: the
    point 0.52 rad off the line to Connor). **Test:** How to check 4
    and 5 (flinch ~3 in 5, never twice in 2 s; runs after one hit).
  - **5c-7, dying** (**done** 2026-10-20; goblin22 dies on the second
    punch, its corpse stays) (rules 30, 32, 33). Health 0; the die movement by
    kind; off the active list, not solid, gravity off, no state change
    ever again; when it ends: experience to Connor (his levels), a
    corpse (`deadDts` / `projdKqs` / `idedKqs`, none for fire) where it
    stood, turned the same way, same skin, no shadow, not solid; `Die
    <kind>` to its script; removed. `setState <name> Die now`. The
    first-kill tip is logged only. **Test:** How to check 6 (body
    stays, experience only when the death ends).
  - **5c-8, drops thrown** (**done** 2026-10-20; goblin22's mushrooms
    land 1.5 s later, 1,000–1,600 away; Q137 asked, not blocking) (rule 31, `items.md` rule 12). At the start
    of the dying: `invDrop` (list then type), each a new item at its
    feet, thrown: random heading, 75°–85° up, 5,000–6,500 units/s,
    gravity 8,085 units/s² (**stand-in** for the untraced time step:
    plain per-update motion), lands on the floor-grid height with its
    land sound; clickable in the air. **Test:** goblin22's two
    mushrooms fly up and land, positions in `items.log`.
  - **5c-9, the bow spriggans** (**done** 2026-10-20; `sprigwnd1` shoots
    every 1.7 s; keeping distance, rule 37, **not built**: no Daventry
    character can flee) (rules 34–38; **stand-in bolt**, open
    question 2). Ranged = holds a `LongWeapon`; they shoot from 1.25 ×
    reach standing. At `Do` a bolt (`Prscbolt.kq`'s shape) leaves from
    its position + the default offset, aimed where Connor will be
    (his velocity, bolt speed 8,000) at three quarters of his height
    (**not sure**, the note); **stand-in**: it flies straight, no
    gravity, until it hits a character, Connor, the ground or a
    building, or has gone `maxDistance` 18,000; it carries the
    shooter's ranged damage, kind `Projectile`. Keeping distance (rule
    37) as written (no Daventry character uses it). **Test:** How to
    check 7 (`sprigwnd1` shoots about every 1.7 s within 7,500).
  - **5c-10, the combat level** (**done** 2026-10-20) (rule 3). `applyCombatLevel`,
    `setCombatLevel 1|2|3` (0.66 / 1.0 / 1.5): health, hand and ranged
    damage of each character entering the world × the factor, cut; the
    roll on characters 85–125 % below 1.0. Daventry stays at 1.0. The
    menu that sets it is not traced: **stand-in** launch option
    `--combat-level 1|2|3`. **Test:** `--combat-level 3`: goblin22 health
    22 in the log.
  - Not in 5c: Connor's full weapon lists, ranged weapons for Connor,
    Delete (switch weapons), game over, the tips' texts, smashing
    barrels (`tossItems` from scripts; the throw of 5c-8 makes it easy
    later).
  - **After 5c: the user's fight check, fixes 1–7** (2026-10-20, one
    commit each, see MODLOG): the ready stance and sword pointer, no
    readying in a jump / landing / stumble, the weapon away before a
    conversation, attack targets (creatures, barrels), drops drawn where
    they land, the tumble.

#### 5d — Objects loaded while playing (planned 2026-10-20)

Why: a smashed barrel's script (`barelup.cs` and the two others) deletes
the barrel, then `loadKQ barelupx.kq @ $KQObject::loc` (the bursting
barrel, a `KQAnimOnce`), then (two of them) `KQObject::tossItems
$ObjectName 0 Crystal,…`; at the burst's end its script loads
`barelded.kq` (the wreck) the same way. The alchemist's boards work the
same. Today: a name or position on a runtime `loadKQ` is refused; only
one copy per file, prepared hidden at the start, can come in; nothing
built at start-up is kept, so no new copy can be made; `KQAnimOnce`
never reports its end; `tossItems` from a script is not built.

Sources: `objects.md` "Where a world's objects come from" rules 2 and 6
(the name rule: `same`, `@` = no name, a new name; x y z and angles
replace the file's; `Init` at once; the near/far test at once),
`anim-scripts.md` rules 11–12 (`KQAnimOnce`: at its end `Die` to its
script, `getEndLoop`, `setDeleteWhenDone`; `@` gives `NoName<n>` at the
line itself; `$ObjectName`), `items.md` rules 9 and 12 (`NoName`
counter, `tossItems`).

How: **templates**. At load, every file a world script names on a
`loadKQ` line is read once and its model or movements are built (as for
corpse shapes today), whatever its own position; the built meshes and
materials are **kept in resources** after start-up. A runtime `loadKQ`
in core makes a new object from the template (core side: name, place,
script, collision box, stats) and asks the viewer to spawn its entities
from the kept handles. The existing "dormant copy" path stays for the
files that have a place of their own, until a step replaces it (not
in 5d).

Steps (one commit each; each logged in `viewer.log` / the script logs):

1. **5d-1, `KQAnimOnce` ends** (**done** 2026-10-20; unit test; nothing
   in Daventry is one at the start) (core, and the loader's flag): a play-once object's end
   sends `Die` to its script (and `getEndLoop` 300, `setDeleteWhenDone`),
   for objects in `world.anims` too; `once` set by the loader from
   `classType`. **Test:** unit test; viewer: none yet in Daventry at the
   start.
2. **5d-2, the name and place rules in core** (**done** 2026-10-20;
   unit test; the object is made in core at the line itself, so the
   next line (`tossItems $ObjectName`) finds it): `loadKQ <file> <name>
   [x y z [rx ry rz]]` while playing: `same` / `@` / a new name, `@`
   gives `NoName<n>` (the items' counter) at the line, `$ObjectName`
   set, position and angles replace the file's (0 0 0 if no angles),
   the −1 / −2 ground rule; a live name refused as today. Asks the
   viewer for a copy of the template. **Test:** unit tests.
3. **5d-3, templates for still models** (**done** 2026-10-20; the
   wreck copied by `--command`; new module `copies_view.rs`) (viewer): the shapes of the
   `loadKQ` files kept (as `CorpseDraw`); a copy spawned where core
   says, with its draw-distance test and, if `BOUNDS.KQ` has a box and
   its type collides, its collider and click entry. **Test:** viewer:
   `--command "loadKQ barelded.kq @ <x y z 0 0 0>",N`: the wreck in
   `viewer.log` at that place.
4. **5d-4, templates for animated objects** (**done** 2026-10-20;
   barrel.07: burst, then wreck) (viewer): the movements
   kept (anim_view's built frames in a resource); a copy spawned and
   played by core from its first update; its end (5d-1) reaches its
   script. **Test:** viewer: punch `barrel.07`: `barelupx` bursts,
   then `barelded` stays (`viewer.log`, script logs).
5. **5d-5, `KQObject::tossItems <object> <offsetZ> <types>`** (**done**
   2026-10-20; barrel.12's four crystals; the plan's test option became
   `--swing barrel.12,N`, the camera there sits behind the pub) from a
   script (`items.md` rule 12): one item per type thrown from the
   object's place raised by `offsetZ`, with 5c-8's throw and fix 7's
   tumble. **Test:** viewer: punch `barrel.12`: four crystals fly and
   land; they can be picked up.

Not in 5d: replacing the dormant copies, saving `NoName` (M6), a
template's sound objects and emitters (none in the barrels' files).

#### 5e — Thrown items as traced (planned 2026-10-20)

Why: 5c-8's flight and fix 7's tumble were stand-ins. Items fly through
walls and roofs and can land under the pub's floor (the user's check).
Source: `thrown-items.md` (Q137, answered by A 2026-10-20).

How: each thrown item gets its own **mover**, the same one the
characters use (the code that moves a shape and stops it at the floor
grid, buildings and objects). It has the item's `BOUNDS.KQ` box, type
0x220, mask 0x809, steps 0 and gravity off. Each update the thrower works
out where the arc says the item should be and asks the mover to go
there. The flights move with the characters' movers (the viewer's
`character_gravity`), so they can see the buildings and objects.

Steps (one commit each; logged in `items.log`):

1. **5e-1, the arc and what stops it** (**done** 2026-10-20; barrel.12:
   two crystals hit the pub and drop at its wall) (rules 4–8, 11, 12.1–12.2, 13–16,
   the "anything else" case of 12.3). The exact arc from the launch
   point (8,085 units/s², 15 updates/s, the 25-unit first step); the move
   through the mover against the floor grid, the buildings, and the
   objects with type bit 0x1 or 0x100; at the first touch the land sound,
   and the arc ends (every touch ends it in this step, barrels too); then
   ordinary gravity until it is held for one update (or 10 s); the
   thrower's own floor-grid check; the raise onto the floor grid.
   Tumble and resting pose as before. **Test:** viewer, `--swing
   barrel.12`: crystals that hit the pub drop at its wall; every flight
   logs its touches and its end.
2. **5e-2, thrown again** (**done** 2026-10-20; crystals landing on
   barrel.13 fly up again) (rule 12.3): a touch on an object with a script
   or an animated object throws it again (fresh launch, clock 0).
   **Test:** an item hitting a barrel flies up again (`items.log`).
3. **5e-3, the tumble** (**done** 2026-10-20; barrel.12's crystals turn
   0.15–0.44 rad per update) (rules 9–10): one axis (its own x), −0.5 to +0.5
   rad per update, kept for the flight; turn 0, 0, 0 at the end.
   **Test:** by eye against the original (`thrown-items.md` open
   question 2).

#### 5f — Ranged weapons (planned 2026-10-20; done 2026-10-20, steps 5f-1 to 5f-7, checked in the logs only)

Why: Connor can't use the Small Crossbow `sprgnbow` drops, and the bow
spriggans' bolt is a stand-in (5c-9). Source: `ranged-weapons.md` (A,
2026-10-20, checked by the user in the original), with `fighting.md`,
`connor-collision.md` rules 18–19, `inventory.md` rule 9. Replaces the
stand-ins of 5c-9 (the bolt), 5c fixes 4–5 (the attack click's target,
Q139) and 5d fixes 9–11 (readying and putting away, Q138) where the note
differs; where it confirms what is built, provenance says so. Not in
5f: rocks and the Azriel Hammer, how objects such as barrels take damage
(Q139 e: the stand-in of 5c fix 5 stays, a bolt uses it too), the
note's open questions 1–5 (a swap during a swing, the right-button
click point, `collisionDetail`, the pointer names, rocks).

Words: **bolt** = any arrow or crossbow bolt; **weapon mode** = hand,
ranged or none (what is ready); **swap** = the movements played when
the mode changes; **aim point** = where Connor's bolt is aimed.

Everything logs to `fight.log` (the bolts: start offset, start point,
aim point, heading and pitch, damage; every update its position and
distance; its end: what it touched, damage sent, or floor grid / range;
Connor's requests: key or slot, state, taken or dropped, the swap's
movements, the list, the pointer; the shot click: the picks, the aim
point before and after the steepness limit, the angle off his facing,
waiting for the turn, standing or moving, the delay test).

Steps (one commit each):

1. **5f-1, the bolt's flight** (**done** 2026-10-20; `sprigwnd1`'s
   bolts hit Connor after 5 updates, the windmill's wall when he runs;
   Q140 asked, not blocking) (rules 25–31; the spriggans already
   shoot). The projectile file's keys with their defaults (`velocity`
   2,000, `maxDistance` 8,000, `colliderMask` 0x1F, `weaponType`, type
   1). Aim at the target + 0.75 × the top of its collision box, led as
   now. The bolt turned to the aim point once (heading, pitch) and moved
   speed / 15 per update, no gravity. Its shape: its `BOUNDS.KQ` box as a
   ball stack (the movers' rule, `connor-collision.md` rule 18; Q140 a
   asks A to confirm). Its sweep meets the buildings (mask bit 0x8),
   objects and characters whose type shares a bit with its mask, and
   Connor (type 4); never its shooter; a start inside a cylinder is a
   hit. After the move: at or below the floor grid → removed; more than
   `maxDistance` travelled → removed. A hit on a character: type bit
   0x4000 → 0 damage, else its damage, kind `Projectile` / `Fire` / `Ice`
   (`weaponType`); on Connor `fighting.md` rule 29; on an object the
   barrel stand-in. Removed at the touch point; no stick, no sound. The
   start stays the 5c-9 stand-in (3/4 of the shooter's height) until
   5f-2. Drawn turned by heading and pitch, its model's front +y.
   **Test:** `sprigwnd1` shoots about every 1.7 s; `fight.log` shows each
   bolt's heading, pitch, 533 units per update, its end.
2. **5f-2, where the bolt starts** (**done** 2026-10-20; `sprigwnd1`:
   (−55, −1,367, 954) from `spbattck` frame 2, the frame at the cue's
   phase, Q140 c) (rule 24). The loader records, per
   frame of each movement, the place of each named model part. At a
   character's first shot the part `arrow` (the bolt file's
   `meshName`) in the frame playing gives its offset (kept); fallback
   its `shootOffsets` (none in Daventry: 0, 0, 0). Start = position +
   its turn × offset. **Test:** `sprigwnd1`'s offset ≈ (−55, −1,367,
   954) in `fight.log`, the start point in front of it at that height.
3. **5f-3, weapon modes and the swap** (**done** 2026-10-20; Delete,
   Alt, slot clicks and `setDoMode` logged as the note says; a request
   during a swing waits for its end, open question 1, ours; the pointer
   by mode, rule 11, moved here from 5f-4) (rules 1–9, 11, 12; Q138). Core keeps
   the mode (hand / ranged / none) and the last one put away. Requests:
   a slot click (`SwordMode` hand, `BowMode` ranged, `HandMode` none,
   `NoModeChange` nothing), Delete (`Draw`), Alt (`Away`),
   `KQConner::setDoMode 0|1|4`; ignored while `handsOff`; same mode →
   none; ranged needs a real ranged item (the Do instead, else hand).
   Taken only while he stands or moves (our Free mode), otherwise
   dropped. The swap as rule 6: Fists from / to none `draw` / `undraw`;
   Shift held `away2`; otherwise `away` in the current list, the switch,
   `out` from the new list; then standing. The switch asks the playing
   movement again by name (rule 8). Ctrl's plain click with any weapon
   ready (rule 12). **Test:** `--key delete,N`, `--key alt,N`:
   `fight.log` shows each request, taken or dropped, the movements.
4. **5f-4, the crossbow readied** (**done** 2026-10-20; slot, Delete,
   Alt with the Small Crossbow as the note's "How to check" 1–2)
   (rules 10, 11, 21). A `LongWeapon`
   picked up becomes the ranged slot item: its projectile file and
   shoot offset (`Connor.kq`'s `shootOffsets`, any capitals). The
   ranged mode's list from `LongAnimList` (`conscbow.anm`), the bow
   pointer `IDBMA_CURS05`. Picking up a new one while ranged is ready
   refreshes the list at once. **Test:** take the crossbow from
   `sprgnbow`'s drop, ready it by its slot and with Delete; the log shows
   `away` then `out` from `conscbow.anm` and the pointer.
5. **5f-5, the standing shot** (**done** 2026-10-20; goblin22 hit for 5
   from (−231, −832, 1,067); the test option became `--aim NAME,N` and
   the new `--aim-point X,Y,Z,N`) (rules 13–18, 20, 22–25). The click with
   the ranged mode ready: an item on the pointer wins; Ctrl → plain
   click; the talk pick (types 0x40 / 0x20 / 0x08, a character with bit
   0x8000 → plain click); the aim pick (types 0x40 / 0x08, else the
   drawn ground, else the line's end; a character → its x, y); the
   steepness limit (1 rad from the vertical). He turns to it (third
   person); more than 45° off → the shot waits until 3 updates of turn
   are left. `attack` only when his movement can be cut short; the bolt
   at its `do` cue from the `arrow` part of the frame playing (fallback
   the shoot offset), aimed at the aim point, his ranged damage. A test
   option `--shoot NAME|x,y,z,N`. **Test:** shoot `goblin22`: the bolt
   leaves ~832 ahead, 1,065 up, flies to it, damage 5 at level 1.
6. **5f-6, the moving shot** (**done** 2026-10-20; a running Connor's
   shots at updates 63 and 72, the one at 70 refused; run back at 87)
   (rule 20, "Moving"). In Move: no `attack`;
   if 0.5 s have passed since the last shot the bolt leaves at once from
   the frame playing, the item's use sound plays; a run becomes a walk,
   back to running 1 s after the last moving shot. The end of `attack`
   also sets the next moving shot 0.5 s later. **Test:** walk and shoot
   with `--key` and `--shoot`: at most two shots a second.
7. **5f-7, the swing click's target** (**done** 2026-10-20; a ground
   click after punching goblin22 still swings at it; barrel.12 still
   bursts) (rule 32; Q139). The click line
   meets types 0x40 / 0x20 (characters, plain objects, barrels,
   clickables, clickable buildings); nothing or a building → turn to the
   click point and swing, target kept; a character with bit 0x8000 →
   plain click; anything else → its target if within 2,350 (3D), turn
   to its position, more than 45° off → the swing waits until 8 updates
   of turn are left. Replaces 5c fixes 4–5's box test and "behind 90°".
   **Test:** `--swing goblin22` then a ground click: the second swing
   still has goblin22 as target.

#### 5g — Health items and potions (planned 2026-10-21; done 2026-10-21, steps 5g-1 to 5g-8, checked in the logs only)

Why: the eight bottom-bar slots, their counts and keys 1–8 are built
(M4 4c-3), but potions only add their (all-zero) numbers and wait out
their time: no shield, strength, invisibility or clarity, no timer
icons, no red numbers. Source: `potions.md` (A, 2026-10-20; "How to
check" 2–6 done by the user in the original), with `inventory.md`
rules 8–18 and `interface.md` rules 20–33. Not in 5g: the help pop-ups
(rule 41's 0x80, 0x83, 0x84: not studied), the Temple 4 armour and
helmet skins and faces of armour in general (only what a potion
changes), the rope (M6), saved games and world changes (we have
neither yet: the potions are kept in a form that a save can store
later).

Words: **potion** = one of the four timed items (Clarity, Invisible,
Invulnerable = shield, Strength); **health item** = mushroom, crystal,
sacred water, elixir; **dose** = one use from a stack; **timer icon** =
the potion's picture in the status icons (`IDCTL_TIMER`, bottom right);
**reported position** = where the characters are told Connor is.

Game time: our updates (15 a second). They keep running when the
window loses focus (Bevy keeps updating an unfocused window) and stop
only when the game stops; there is no main menu yet, so "only the main
menu stops it" is true by construction (the menu, when it comes, must
stop the updates).

Everything logs to `items.log` (and `gui.log` for the icons and red
numbers, `characters.log` for Invisible, `doors.log` for Reveal):
per use the slot, item, count before/after, refused (why), sound; per
potion start/end the game time, protection and hand before/after;
every tick the seconds left, icon place and percent.

Steps (one commit each):

1. **5g-1, using an item** (**done** 2026-10-21) (rules 1–13). Mostly built in 4c-3; adds:
   refused while Connor is dying or dead (rule 2; until now only
   handsOff); the log line per use gets the slot, count before/after,
   "refused (why)" and the sound; a running potion clicked again (the
   stack's object is already applied) → nothing, logged; the last dose
   leaves the item at count 0 until its time is up, its slot drawn
   empty and not clickable (already so; tested). **Test:** unit tests;
   `cargo play --world Daventry --key 1,30 ...` with `give`.
2. **5g-2, the timer** (**done** 2026-10-21; Strength from update 30 to 330) (rules 33–34). Each running potion counts whole
   seconds: `Dur` at the start, −1 every 1 s of game time, ends when it
   would drop below 1 (exactly `Dur` seconds). Its state (item, seconds
   left, next tick, the remembered raises) is one record Connor keeps,
   so a save can store it later. **Test:** unit test; `items.log` shows
   20, 19, ... 1 then the end 20 s (300 updates) after the start.
3. **5g-3, the timer icons and the red numbers** (**done** 2026-10-21; Strength in `_1`, the shield in `_2`, the mask in the next free place; Q143 asked, not blocking) (rules 35, 37–39). A
   potion's picture goes to the first free place of `IDCTL_TIMER_1`–`_7`
   (`_1` is the right-most in the layout) and is freed at the end. It
   is drawn in two parts split at the height of the percent left
   (seconds left × 100 / `Dur`): the lower part from the picture's
   full frame, the upper part from its empty frame (each `.pba` has
   two: frame 0 a black square with the gold outline, frame 1 the
   picture; matches the user's description); redrawn only when the
   percent changes. While Strength runs the hand number is written in
   `14red.pft` (`IDCTL_INVBAR_SHORT_ALTTXT`) instead of the white one;
   the shield the armour number (`..._ARMOR_ALTTXT`). The spinning mask
   (handsOff) takes a place the same way and animates at 10 frames a
   second (rule 35, last point; was 15, Q108 d). **Test:** `gui.log`:
   place, percent 100 → 95 → ... → gone; the red flag on/off.
4. **5g-4, the shield** (**done** 2026-10-21; protection 2 → 50, gloves meanwhile → 51, end → 3) (rules 17–20, Do not reproduce 1). Protection
   → p + ⌊p/2⌋, at least 50, at most 100; the amount added is
   remembered and taken off at the end (not the old value restored).
   `setConnorFlag InTemple4 1`: each hit uses old + ⌊(raised − old)/2⌋,
   at most 85, the shown number unchanged. The orbit: `orbit1.kq`
   (`invulnfx.kqs`, see-through 165/256, no shadow), centre his `body`
   part − 820 + 500, radius 500, turned 0.2 rad every update, removed
   at the end. **Test:** `fight.log`/`items.log`: protection 0 → 50 →
   0; the orbit's place logged every update.
5. **5g-5, strength** (**done** 2026-10-21; hand 10 → 15 → 10, `coniron.bmp` on 448 materials, faces `cironf`, `cclif`) (rules 21–25). Hand number + ⌊hand/2⌋ (ranged
   unchanged), the half remembered and taken off at the end. Body skin:
   `ConnerSkinList` bit 2048 (`coniron.bmp`; first person
   `armconfx.bmp`, not drawn: no first person yet). Face: Connor's face
   pictures come from `ConnerLipsList` by bits (helmet 1, temple
   armour 2, Clarity 4, Strength 8; a missing combination → the entry
   with most of the wanted bits, Do not reproduce 3). **Test:** hand 10
   → 15 → 10; `connor.log` names the skin and face set.
6. **5g-6, invisible** (**done** 2026-10-21; a chasing goblin gives up 3 s after, goes home; 445 materials with `I_` pictures, 585 meshed) (rules 26–29). The reported position: characters
   are told Connor is 100,000 below where he is while it runs (sight,
   alarm, chase and leash use it). `KQConner::checkInvisible`. His
   textures: an `I_` version if the world has one (first two letters
   replaced), else a copy with 3 of 4 pixels see-through (one kept
   every 4 along a row, shifted 2 on each next row); redone when a skin
   or face changes; restored at the end. The hurt line (rule 27) is not
   built (which characters use it is not traced). **Test:** a goblin
   chasing him gives up within ~3 s (`characters.log`).
   Rule 26's other cases (cutscenes, talk, rope): step 5g-9.
7. **5g-7, clarity** (**done** 2026-10-21; keepwall dithered 30–930, `wizchest1` shown, drawn and opened; `dither`: stand-in, Q144) (rules 30–32). At the start every object whose
   `groupsAlways` has bit 2048 gets its script with `Reveal True`, at
   the end `Reveal False` (Daventry: `keepwall`, `wizchest1`). Face bit
   4 (`cclf`). **Test:** `doors.log`: keepwall `dither 1` / `0`,
   wizchest1 `setHidden 0` / back.
8. **5g-8, experience at pickup** (**done** 2026-10-21; candle +25 five updates after, feather +1,000 at once) (rules 40–41). The candle +25 0.3 s
   after it is added; ring of the dead hero, ashes +25; lady bell +20;
   rope and hook +10 (0.3 s); feather +1,000, green mushroom piece
   +5,000, mold +6,000, hearing horn +10,000, deciphering amulet
   +25,000, ladle +50,000 at once; every time added. The help pop-ups
   are logged only. **Test:** `give Candle`: experience +25 at the
   fifth update after.
9. **5g-9, characters ignore Connor during cutscenes** (planned
   2026-10-21, the user's go-ahead; **done** 2026-10-21: goblin22 gives
   up 3 s into a cutscene, sees him again after it) (rule 26: the same lowering by
   100,000 "during cutscenes (handsOff with the pointer hidden)"). The
   viewer tells the rules each update whether handsOff is on (a script's
   `handsOff 1` or a `walkTo`); while it is, characters are told Connor
   is 100,000 below, as with Invisible. Every change logged in
   `characters.log`. Not in this step: "while Connor talks" (a remark,
   or only his conversation state? asked, Q146) and the rope (not built,
   M6). `checkInvisible` stays Invisible only. **Test:** a goblin chasing
   Connor, then `handsOff 1`: it gives up within ~3 s; `handsOff 0`: it
   can see him again.

### M6 — The whole game (done)

Save/load, moving between worlds, all 12 worlds, cutscene videos, music,
options. A and B as needed per topic.

Already known for later worlds (kept out of M3): Gnome's rolling rocks
knocking Connor back and hurting him (`connor-collision.md`, Q55;
damage needs M5), Gnome's pushable `boulder` (`KQBoulder`, not
studied), the other pushable classes (`pushing.md` open question 1),
damaging water (poison, lava, swamp).

#### 6a — The Rope and Hook (planned 2026-10-21; done 2026-10-21, steps 6a-1 to 6a-6, checked in the logs only)

Why: the rope places' trap scripts only log `setRope` (stubs since M3
3d-3), and clicking the rope gives a remark and holds it anyway (Q110
stand-in). Source: `ropeandhook.md` (A, 2026-10-21; checked by the user
in the original, "all matches"); the user's checks there win over what
the note says the code suggests. Not in 6a: saved games (we have none
yet: the rope's settings and the climb are kept as plain records a save
can store later, noted in STATUS); first person (not built: every
"switch to third person / back" is only logged, the first-person lock
is the one `setThirdPerson` already keeps); rock throws (not built, so
"ignored on the rope" is true by construction, noted); open question 2
(the camera during the throw from below): the note's stand-in, the
camera stays where it is until Connor grabs the rope.

Words: **rope place** = a pair of rope trap boxes (foot and top);
**rope status** = none / at the foot (`Bottom`) / at the top (`Top`);
**hook icon** = `HookUp` / `HookDown` in the status icons; **rope state**
= Connor's special state from `away` to `out`; **hanging** = the part
of it where the keys climb; **aim point** = where the camera looks
during the climb.

Where things go:

- `kq8-core/src/rope.rs` (new): the status and the place's settings
  (one record of Connor's), the six commands, the hook icon wanted, and
  the rope state's own rules as plain functions: the camera spot chosen
  (rules 18, 20), the camera height range (rules 19, 21), one climb
  update of the camera (rule 22), what each animation's end leads to
  (rules 13–26). Unit tests for each.
- Connor's walker gets a **Rope** mode (like Special: keys don't choose
  the movement, no turning); while hanging, forward plays `climb`
  forwards, back backwards, nothing else moves it (rule 22, the user's
  check). Fall, landing, push and wall events don't change the mode.
- Viewer `rope_view.rs` (new): runs the sequence on Connor (gravity,
  step heights, placing, the 5,000 lift, the drop), the camera spots,
  and the separate rope model (`conrope.anm/rope`, drawn at Connor's
  place while it plays, its two sounds).
- Everything logs to a new `kq8-artifacts/logs/rope.log` (and
  `items.log` / `gui.log` / `camera.log` / `connor.log` as usual).

Stand-ins (asked as **Q147**, not blocking): (a) the hook icon takes the
first free status place, like the potions and the spinning mask (Q143);
the layout puts `hookup.pba` in `IDCTL_TIMER_5`, `hookdown.pba` in `_6`;
(b) the rope state's "handsOff with the pointer kept" does what a
script's `handsOff 1` does (bottom bar away, spinning mask, keys and
world clicks ignored) except the pointer stays; (c) taking the rope at
the top moves the camera to the `setRopeCam2` spot as a `move KQCamera`
would while it follows (it stays there until its next update; the
"flag that keeps it there" is not known), so putting the rope back
leaves it where it is (the user's check); (d) the rope animations'
own steps: `climb` never moves him (rule 23); the others move him by
their steps as any one-shot does (only `taway` has one, 405 forward);
(e) each placing by the rope state counts for the traps as a script's
`move` (stay test), then the enter test at the new place, so the foot
trap's `Off` comes before the top's `On`; (f) the camera after `btoss`
(open question 2): from the user's check (close at eye level,
looking up): 2,000 behind him (250 was too close), 1,400 up, tilted 1.27 rad, looking the
way he faces.

Q147 answered by A (2026-10-21) and built, one commit each: (a), (d)
as built; (b) the rope's handsOff is a plain `handsOff 1`; (c) the top
camera skips his first move, the lock goes then; (e) a placing runs
only the stay test; (f) the rope model 2,000 behind him, the throw
camera at the rope's place + (0, 2,250, 350), tilt 1.27, heading + 3.14;
the grab's tie takes the + spot. `--rope-cam` removed.

Fix after the user's look (2026-10-21): every movement the rope state
starts after his own update is drawn from its own start at once (it
was drawn at the old one's end for one update: the snaps).

Steps (one commit each):

1. **6a-1, the commands, the rope status and the hook icons** (**done**
   2026-10-21; `ropetrp1` on at update 31 with the rope, refused
   without it) (rules
   1–7). `KQConner::setRope None|Top|Bottom [x y z [rx ry rz]]` (any
   case; 1, 4 or 7 words; else the usage line), accepted only if Connor
   carries an item of category `Rope` (rule 4; otherwise nothing changes,
   both icons hidden); place and direction stored only when accepted;
   the two `setRopeCam` spots cleared every time. `setRopeCam` (a spot
   counts only with no 0 coordinate), `setRopeCam2`, `setRopeCamAngle`
   (kept, unused: "Do not reproduce"), `setRopeCamTopLimit` /
   `BottomLimit` (0 = none); `setRope None` clears both limits and puts
   a held rope back (rule 6). The hook icon: `HookUp` for Bottom,
   `HookDown` for Top, none for None or while on the rope (rule 7),
   drawn from `INVITEM_HookUp` / `HookDown`'s picture. **Test:** `give
   RopeAndHook`, walk into `ropetrp1`: `rope.log` "status none ->
   bottom", the icon place; walk out: "-> none", gone. Without the rope:
   "refused: no rope carried".
2. **6a-2, the rope button** (**done** 2026-10-21) (rule 8, 9). In the rope state: ignored.
   Rope already held: put back (first-person lock released). None: the
   remark `0.MSG` 0/0/58/37 only, **not held** (replaces the Q110
   stand-in). Bottom: held (`IDBMA_CURS06`). Top: third person forced
   (logged), the first-person key locked, the camera to the
   `setRopeCam2` spot looking at 1,000 above Connor, then held. Put back
   at the top: the camera stays. **Test:** `--key left:IDCTL_INVBAR_ROPE,N`
   at each status; `items.log`, `camera.log`.
3. **6a-3, the click and the sequence to hanging** (**done** 2026-10-21;
   foot: hanging at update 193, top: at 210; the traps at a placing:
   stand-in, Q147 e) (rules 10–21, 31).
   With the rope held, any world click (whatever it meets, the sky too)
   empties the hand and asks for the rope state (no angle test: "Do
   not reproduce"); refused in handsOff, while dead or dying. Entering:
   the camera stops following, he turns to the rope's place (the
   `walkTo` turn), handsOff on (pointer kept), the hand mode
   remembered, `away` from the list in use. Then empty hands; the foot:
   `draw`, gravity off, `btoss`, step heights saved and 0, placed at the
   rope's place and turn, the rope model, `Stop`; the model's end: the
   aim point, the camera spot (nearer of the two, rule 18), the 5,000
   lift, `bon`. The top: `drawdown`, placed, the camera spot (rule 20),
   gravity off, `ttoss`, `ton`. Both end hanging, frozen, with handsOff
   off: at the foot the camera's height range up (rule 19), the climb's
   first frame; at the top the range down, the half turn, the last
   frame (rule 21). **Test:** `--aim-point` (a sky click) at the foot
   and at the top; `rope.log`: each animation's start and end, the spot
   and why, his place at the grab, the range.
4. **6a-4, climbing** (**done** 2026-10-21; test option `--hold
   F,T,R,FROM,N`, repeatable) (rules 22–23). Forward: `climb` forwards, back:
   backwards, any other key or none: frozen. The camera's height and the
   aim point move 750 per second (50 per update) with the movement,
   the height kept in its range; x, y kept, re-aimed every update. The
   climb ends at whichever end it reaches in the direction it plays.
   **Test:** `--hold 1,0,0,N` / `--hold -1,...`; `rope.log` per update:
   key, direction, frame, camera height.
5. **6a-5, getting off** (**done** 2026-10-21) (rules 23–26). Top end: icons may show,
   turning on, handsOff on, `toff`, the camera follows again, `taway`.
   Foot end: moved 1,000 toward his back and 4,900 down, gravity on,
   `boff`, `baway`, the camera follows. Then gravity on, step heights back
   (only if saved and not 0), the weapon: `out` from its list only if he
   held one (the user's check), else none; then standing, handsOff off,
   the first-person key free. **Test:** a full climb up and a full climb
   down; his place at the end, the mode back to Wait, the weapon.
6. **6a-6, while on the rope** (**done** 2026-10-21; a chaser losing
   him not run: the report line and far bats only) (rules 27–30). Hits ignored (no damage,
   sound or flinch: `fight.log`); every state request refused and
   dropped (special, walks, dying); characters told he is 100,000
   below (`potions.md` rule 26's code, a third reason "the rope"); the
   weapon keys and slots do nothing, no remark; the first-person key
   locked; the rope button ignored; an item click while hanging picks
   it up. **Test:** a goblin chasing him gives up; `--command "sendEvent
   ..."` hit / `setState` refused in `rope.log`.

#### 6b — Azriel's Hammer (planned 2026-10-21)

Why: the user threw the hammer in Swamp (where `constart.cs` gives it)
and saw an arrow. Nothing of the hammer was built: `prhammer.kq` is
`classType=KQHammer`, our projectile reader takes only `KQProjectile`
(`characters.log`: "Prhammer.kq not found or not a KQProjectile"), so
Connor kept his start bolt `PRarrow.kq` and its offset and shot an arrow
at `conhamr.anm/attack`'s `do` cue. Source: `azriel-hammer.md` (A,
2026-10-20, checked by the user in the original), with
`ranged-weapons.md` (readying, the click, the bolt's move) and
`fighting.md` rules 16–33 (the victim). Readying, putting away and the
pointer are already built (5f-3, 5f-4) and work for it (rule 1).

Words: **way out** / **way back** = the hammer's two flights; **throw
state** = Connor's state from `attack` to the end of `catch`.

Where things go:

- `kq8-data/characters.rs`: `ProjectileKeys` also reads `KQHammer`
  files, with `modifier`, `minDamage`, `maxDamage` (default 0) and a
  "hammer" flag.
- `kq8-core/fight.rs`: a bolt gets an optional hammer part (way out or
  back, the way-back range, the start point); `bolts_step` turns it back
  instead of removing it, and on the way back sees only Connor; the
  hammer's damage and the `lever1` / `tmblrcyl` case; "came back" is
  reported once for the viewer. Unit tests.
- Viewer `connor_view.rs`: the throw state (a new walker mode like the
  rope's: `attack`, then `wait` repeating, then `catch` when told);
  `door_view.rs`: the click, handsOff on and off, the launch at the `do`
  cue, the catch.
- Everything logs to `fight.log` (the note's "How to check" list).

Steps (one commit each):

1. **6b-1, reading the hammer's file, and the right projectile** (**done**
   2026-10-21; the cause: Connor's fight was set up before the start-up
   scripts' items reached core) (rules 5, 6). `KQHammer` files read with their keys; `characters.log` shows
   Daventry's 24,000 / 15,000 / 30 / 0 / 300. Find and fix why Connor
   kept `PRarrow.kq` although the hammer was carried at the start (the
   `shootOffsets` line `INVITEM_AzrielHammer -41 -605 1226` must be his
   offset too). **Test:** `--world Swamp`: `fight.log` names
   `Prhammer.kq` and offset (−41, −605, 1,226).
2. **6b-2, the flight** (**done** 2026-10-21; Q148 asked, not blocking:
   where it turns back without a touch) (rules 6–9; core, unit tests). Way out: as a
   bolt (speed / 15 per update, its box as a ball stack, mask 0x221F,
   never Connor). Turns back at the first touch, past `maxDistance`, or
   at / below the floor grid: put back at its last position before the
   touch, direction reversed, distance 0, range = way out − speed / 15,
   mask Connor only. A touch on the way out: `lever1` or `tmblrcyl` →
   `lever1.cs` with `lever1 ConnorAction`, no damage; type bit 0x4000 →
   a hit of 0 (no `ProjImmune`); other objects and characters → min(
   `modifier` + ranged damage, `maxDamage`), then at least `minDamage`,
   kind `Projectile`; buildings nothing. Way back ends touching Connor,
   past its range or at the floor grid: removed, "came back".
3. **6b-3, the throw state** (**done** 2026-10-21; stand-ins Q148 c–e: the
   hammer back during `attack`, requests during the throw, the panels)
   (rules 2–4; viewer). A click with the
   hammer ready (after the click rules 13–18 already built): turn toward
   the aim point with no waiting; refused unless standing or moving (not
   kept); handsOff on; `attack`; at its `do` cue the hammer leaves from
   his position + his turn × (−41, −605, 1,226) (rule 5: the fallback,
   from the user's check), aimed at the aim point, no lead; `attack`
   ends → `wait` repeating; "came back" → `catch`; its end → handsOff
   off, standing. Hits on him still count. No moving throw.
4. **6b-4, runs** (**done with 6b-3**: Swamp at an object, Daventry at a
   building, a goblin and the ground; not run: a throw from a real walk, a
   long throw at nothing) in Daventry (`give AzrielHammer`) and Swamp: at a
   creature, at nothing, at the ground near him; the time from throw to
   catch (1.0 s of flight at Daventry's range 15,000 → 1.25 s).

Fix after the user's check (2026-10-21, Q148 c): the hammer back while
`attack` plays cuts it short with `catch` at once (against a wall he
catches it the moment it leaves his hand).

Not in 6b: first person (not built); Dead City (not loaded yet, so the
lever is unit-tested only); the M7 base damage idea. How the hammer model
is turned in flight is not in the note: drawn like a bolt (pointing along
its flight, so it turns round for the way back), asked as a question if
it looks wrong.

#### 6c — A weapon's movement set loaded when it is given (planned 2026-10-21)

Why: the user's check: the Lake Sword given by the console in Dead City has
no stance (no sword-in-hand `stop`, walk, run). A weapon's **set** (its
`.anm` list's own versions of Connor's movements) is loaded at start-up
only for weapons the world mentions (carried, named in a script or an
object file, the fists). Loading every set in every world was tried and
undone: +2.2 s on every load (Dead City 2.4 → 4.6 s, Daventry 3.4 →
5.6 s). The user chose: load a set when its weapon is given. Not from a
behaviour note (the original's loading is not studied); only how the
movements are read is the same as at start-up. In normal play, once
moving between worlds exists, carried weapons are loaded at start-up as
now.

Steps (one commit each; logged in `viewer.log` and `connor.log`):

1. **6c-1, one set's loading as its own piece** (**done** 2026-10-21; no
   behaviour change). `load.rs`: the part of `place_connor` that reads one
   set's movements and their animations becomes a function (`connor_set`)
   both start-up and the viewer while playing can call. **Test:** Daventry's and
   Swamp's `viewer.log` "connor: movement …" lines unchanged.
2. **6c-2, loaded at the give** (**done** 2026-10-21; the Lake Sword in
   Dead City: 39 movements in 157 ms). At start-up a resource keeps what it
   needs: the game folder, the world's name, Connor's palette, and the
   lists of the weapons whose sets were not loaded. Each update the viewer looks at the
   weapons Connor carries; one whose set isn't loaded gets it now: the
   world's archives opened again, the movements read and drawn (frames
   under his body, his materials added to the potion looks and the
   mouth, so Strength / Invisible apply to them too). A weapon already
   ready switches to its set's movements at once. Logged: which set,
   how many movements, how long it took. **Test:** Dead City, `give
   LakeSword`, ready it: `connor.log` draws `conSword.anm/stop`;
   `viewer.log` the load time (~0.1 s expected).

#### 6d — The magic map (planned 2026-10-21; done 2026-10-21, steps 6d-1 to 6d-7, checked in the logs only; the Portal state waits for moving between worlds)

Why: the Wizard's `MagicMap` does nothing yet (`davmap.kq` is skipped
as "not found": map files live in `GAME/Kq`, not in the world's
archives; `addMapIcon`, `earnTeleport`, `onTeleport` … are stubs).
Source: `magic-map.md` (A, 2026-10-21; "How to check" 1–11 run by the
user in the original, all as described), with `interface.md` rules
8–11, 15, 19, 44, 45 and `inventory.md` (the `MagicMap` item). Every
number goes to a new `kq8-artifacts/logs/map.log`.

Words: **map picture** = a world's 460 × 460 picture; **fog** = which
of its pixels are still blank; **view** = where and how big the map
picture is drawn in the map area (a rectangle measured from the area's
centre, in 640 × 480 layout pixels); **kept maps** = the maps of worlds
Connor has left, with their fog and icons.

What does not exist yet and limits this work:

- **Saved games** (none yet): the fog is written and read as the
  original's `rle` run lengths (rule 16) and checked against the user's
  saves, but nothing saves it yet; the map state is a plain record a
  save can store later (as the rope's).
- **Moving between worlds** (none yet: one world per run). Paging other
  worlds' maps (rules 32–34) needs kept maps, and the teleport's world
  change (rule 40 steps 3–5) needs the world change itself. Step 6d-6
  gets kept maps from an original saved game for testing only; step
  6d-7 builds the teleport up to the moment the world would change.
  The Portal state's question and the world change wait for "moving
  between worlds" (to be planned with the user: it changes how the
  viewer loads a world).
- **Help popups** (`doPopup` is a stub): the "Go" button's help (151) is
  logged only, as the potions' help popups are.

Where things go:

- `kq8-data/src/magic_map.rs` (new): a `KQMap` file's keys, a
  `KQPortal` file's keys, the fog's run lengths read and written (464
  places per row, hidden first, −1 at the end).
- `kq8-data/src/pvol.rs` (new): the saved-game archive (`PVOL`, the
  layout the Tribes community notes describe and the files show: a
  name table `vols`, an index `voli` of 17-byte entries, each file in a
  `VBLK` block). Read only, for checks.
- `kq8-core/src/magic_map.rs` (new): the map state and its rules as
  plain functions with unit tests (map pixel, fog radius, the reveal
  disc, the arrow frame, icons, view pan / zoom / follow, paging,
  the "Go" button), held on `WorldState`; the script commands go
  through `active.rs` as the others do.
- Viewer `map_view.rs` (new): loads the map's pictures, palettes and
  icons, feeds Connor's position to the map each update, draws the map
  window and the mini-map through `gui_view.rs` (new pieces in
  `gui_draw.rs`), and the mouse on the map.

Stand-ins (from the task, marked in code and provenance):

- The follow margin (rule 25, open question 2): the arrow's top-left
  corner is kept at least 20 pixels inside the visible map area on all
  four sides (x and y between 20 and 276 of the 296 area), with the
  note's step ((distance past) ÷ 10 + 1 pixels, up to 6 per drawn
  frame).
- 800 × 600 (open question 6, Q108): the view and the margins are in
  640 × 480 layout pixels, scaled with the screen like every panel;
  mouse movement is turned into layout pixels before panning / zooming.
- The mini-map's zoom (open question 3): it keeps its own copy of the
  view, taken from the one stored on Connor when the map is set up.
- The update timing (rule 9): the original reacts to every change of
  Connor's position; we look once per update (15 a second), after his
  movement and the scripts' moves. Within one update only his last
  position counts (two map pixels crossed in one update reveal once).
- Arrival after a world change (rule 40 step 5, open question 4): when
  built, Connor and the camera go to `destConnorLoc/Dir` and
  `destCamLoc/Dir`, then `exitAnim` plays.

Not copied ("Do not reproduce"): the "Go" button is updated whenever the
shown map changes (1); a reveal marks the same columns it copies (2);
`useFog 0` marks the pixels it shows (3); the debug teleport click is
left out (5); the four unused maps are never loaded, their indexes kept
(6); our fog is one yes/no per pixel, written as 464-place rows only
when read or written in the original's form (7).

Steps (one commit each):

1. **6d-1, reading the files** (**done** 2026-10-21; 29 saved maps in 22
   saves read, every fog written back the same) (rules 3, 13, 16; data only). `KQMap`
   keys (all of the note's "Data used"), `KQPortal` keys, the fog's run
   lengths both ways, the `PVOL` archive. `kq8 map-verify`: every
   `GAME/Kq/*map.kq` and `*tele.kq` with its numbers (map index, name
   text, world units per map pixel, fog radius in map pixels, with the
   terrain's `hazeDistance` where `fogRadius` is missing), and every
   saved map in `MASK/save` (read only): revealed pixel count, the
   unused places' count (expected 0), the run list written back equal
   to the one read. Log `kq8-artifacts/logs/map-verify.log`.
   **Test:** `cargo run -- map-verify`; Daventry 409.6 units per pixel,
   fog 24; Snow exit 131; each saved map round-trips.
2. **6d-2, the map state, no drawing** (**done** 2026-10-21) (rules 2,
   4, 9–15, 17, 19–21, 33). The world's `<x>map.kq` (from `GAME/Kq`) becomes the current
   map; its pictures (blank, full, the icons) are read; the map's own
   picture is made (blank, then full where out of the fog, then the
   icons). Active: when `MagicMap` arrives in Connor's inventory (and
   off when it leaves), or by `KQMap::activate` / `deactivate`. Each
   update with the map active: Connor's map pixel; when it changed,
   the fog disc, "visited", icons again; always the arrow frame.
   `KQMap::stopLoc`, `useFog`, `setFogRadius`, `addMapIcon`,
   `removeMapIcon`. Per-map flags on Connor (visited, teleporter
   earned). **Test:** `--world Daventry --command "give MagicMap",5`
   walking (`--hold`): `map.log` per update pixel, pixels revealed,
   arrow frame; `KQMap::stopLoc 1` stops the reveal.
3. **6d-3, the window** (**done** 2026-10-21) (rules 5–8, 18, 29–31). Drawn from the layout:
   borders, the black area with the map picture at the view, the arrow
   (clipped to the area), the name plate (`500.MSG` 38 + index, one or
   two lines), the page arrows, the "Go" button (off). The map key
   (`movekeys.kq` row 8, Tab) and a left click on the mini-map slot
   toggle it when the map is active, also during handsOff and
   conversations; `handsOff 1` hides it (built in 4c-2). **Test:**
   `--key tab,N`; `gui.log` "map shown", `map.log` the view.
4. **6d-4, the mouse on the map** (**done** 2026-10-21; test keys
   `mappan:DX:DY` and `mapzoom:DX` instead of `--drag`) (rules 22–25). Left drag pans (the
   area's centre kept on the picture), right drag sideways zooms (×2
   per 64 pixels, shown width 115 to 3,680), the view follows Connor
   when his pixel changes (stand-in margins above). The view is stored
   on Connor. World clicks and the camera's right drag are not taken
   over the map. **Test:** test options for a drag (`--drag`), `map.log`
   views.
5. **6d-5, the mini-map** (**done** 2026-10-21) (rule 27). The bottom-right slot draws the
   current map at its own view's size, Connor's pixel at its middle,
   with his arrow; `2mapblnk.pbm` while not active. **Test:** `gui.log`.
6. **6d-6, other worlds' maps** (**done** 2026-10-21) (rules 32–34). The page arrows step
   through the 16 map indexes to the next visited one; another world's
   map is shown with its fog (or full picture), its colours matched to
   this world's palette (nearest RGB of 256), this world's icons for
   that picture, its name, no arrow; Connor's pixel changing snaps back.
   Kept maps: test option `--kept-maps SAVE` reads the other worlds'
   maps from an original saved game (read only) and marks them visited.
   **Test:** `--kept-maps MASK/save/save10.vol`, `--key
   left:IDCTL_MAPWIN_RIGHT,N`; `map.log`.
7. **6d-7, teleporting up to the world change** (**done** 2026-10-21;
   the Portal state not built) (rules 35–39).
   `onTeleport` / `offTeleport`, `earnTeleport [file]`,
   `teleportersEarned`; the "Go" button lit when another world's map is
   shown, Connor is on the pad and that world's teleporter is earned;
   lit: the current world's `TeleportScript` runs with `$1` = the shown
   world's `TeleportPortalKQ`; unlit: help 151 (logged). The script's
   `loadKQ` of the portal and `setState Connor Portal`: logged as
   far as they go. The Portal state itself (rule 40) waits for moving
   between worlds. **Test:** Daventry on the keep's pad with
   `--kept-maps`; `map.log`, `doors.log`.

#### 6e — Moving between worlds (planned 2026-10-21; updated 2026-10-22 from `world-change.md`; done 2026-10-22, steps 6e-1 to 6e-8; the loading screen checked by the user, the rest in the logs only)

Why: the magic map's teleporter stops at the world change (6d-7), and
walking exits (Daventry's `portal1.kq` to Castle Daventry,
`davgate4.kq` to Dead City, 21 such portals in 11 worlds) do nothing.
Today the viewer loads **one** world, before its window opens
(`main.rs`: ground, objects, panels, sound, map are read, then about 60
resources are inserted and 4 groups of start-up systems spawn
everything once). Changing worlds means taking one world down and
building another while the program keeps running. The user agreed
(2026-10-21) that this must be built.

Source: `world-change.md` (A, 2026-10-21; "How to check" 1–10 run by
the user in the original 2026-10-22), with `magic-map.md` rule 40 (the
Portal state), `interface.md` rules 1–2, 7, 15, 19, `sound.md` rules
54–57, `objects.md` (`loadKQ`, ground heights −1 / −2), `potions.md`
(timers carried). Rule numbers below are `world-change.md`'s unless
another note is named.

Words: **world change** = leaving one world and arriving in another;
**journey** = what goes with Connor from world to world; **kept world**
= what the game remembers of a world Connor left, for when he comes
back; **portal** = a `KQPortal` object whose `world`, `destConnorLoc/Dir`,
`destCamLoc/Dir`, `enterAnim` / `enterAnmFile`, `exitAnim` /
`exitAnmFile`, `noLoc`, `exitScript` drive the change; **hand-over** =
the moment the old world is taken down and the new one built.

How it works (B's design; unchanged from the first plan except where
marked **new**):

- **In the same program, not a restart.** The window, the sound card,
  the console and the logs stay; one world is taken down and the next
  built. (Rejected: closing the viewer and starting it again with the
  journey in a hand-over file: a black window for seconds, the console
  lost, no loading screen.)
- **Every entity a world spawns gets a `WorldEntity` mark** and every
  per-world resource is listed in one place, so leaving a world removes
  exactly those (checked by counting entities and assets before and
  after: a round trip must leave the same counts).
- **Building a world is one function** run on request (today it is
  `main()` plus the start-up systems): read the files on a background
  thread while the window draws the loading screen, then insert the
  resources and spawn as the start-up systems do now. The launch goes
  the same way, so there is one path. Bevy's app states (`Loading`,
  `Playing`) choose which systems run.
- **The journey is one record** (`kq8-core`), taken from the world when
  it is left and given to the next one (rules 17–19 below). Saved games
  will store the same record.
- **Kept worlds, first stage (new: more than the maps).** Kept in memory
  (Do not reproduce 3: never on disk, never in `MASK/`), per world:
  1. its **map** (rule 16): fog, icons, `earnedTeleport`, into
     `other_maps`, so paging and the "Go" button work for real;
  2. its **script variables** (rule 13): every variable whose name
     starts with the world's name or with `KQWorld` (not
     `KQWorld::SaveGameName`), set again after the world's own
     `WorldVar.cs` on return (rule 14 step 2), so the objects' `Init`
     sees them. Why: Daventry's `world.cs Begin` replays the opening
     scene (`Daventry::girlhut::FirstTime`) and objects such as
     `bricks.cs`, `milltree.cs`, `urn1.cs` set themselves up from these
     variables in their `Init`; without them a return would replay
     first-time scenes and rewards;
  3. its **"gone" list**: the names of objects loaded from the world's
     files that were deleted or taken into Connor's inventory while
     there (rule 12: they are "simply not in it"); on return they are
     not loaded again (no second copy of a taken item, a killed
     creature does not come back; its body does not come back either:
     a known gap);
  4. its **files brought in while playing** (rules 12, 14.5; added
     2026-10-26 after the user found Daventry's small waterfall missing
     on a return): the prepared files a script's `loadKQ <file>` brought
     in (Daventry's `waterfa2.kq`, `watrfsn2.kq` from `bricks.cs`), whose
     object is still there; on return they are loaded again right after
     the start script, as objects in the world from the start, from
     their files (not their state).
  5. its **animated and scripted objects' state** where it changed
     (2026-10-26, "kept worlds keep animated objects' state", K-1 to
     K-3): movement, phase, place, collision type.
  Everything else of a world (positions and health of characters, doors
  and chests opened without a variable, items dropped on the ground, new
  copies a `loadKQ` made with a name or place, terrain changes, the
  world clock) comes back **fresh**: a known gap, logged at each arrival
  with counts.
- **Why not full kept worlds now** (the note now says exactly what one
  holds, rules 11–16): two ways were weighed.
  - *Keep the left world alive* (its entities hidden with Bevy's
    `Disabled` mark, its resources put aside): everything kept for
    free, but **measured 2026-10-22: one loaded Daventry takes 3.4 GB
    (peak working set; 6.1 GB private)**; eight kept worlds before
    Temple 1 would need about 25 GB. Not within reach without separate
    memory work.
  - *Keep a record of every object's state* (the original's way, rule
    12): needs a saved form for each kind of object our rules hold
    (doors, chests, traps, characters, items, corpses, copies loaded
    while playing, animations, terrain changes, music, camera) and a way
    to put it back on freshly built drawings. That is the same work as
    saved games, so it is done once, there: "Later" below.
- **Logs**: opened once per run and keep their lines across worlds;
  each world change writes a `== world change: A -> B ==` line to every
  log (today each log is emptied when it is opened).

What `world-change.md` decides, and how we build it:

- **What starts a world change (rule 1).** Always a script:
  `KQMonster::setState Connor Portal <portal> [<trap>]`, from a trap
  script (walking exits), the portal's own `ConnorCollision` script
  (Swamp → Gnome, Gnome → Swamp), `elevator.cs` / `archon.cs`, or the
  world's `TeleportScript` (6d-7). So walking exits need no rule of
  their own: their traps already run in our build; the Portal state
  must exist. Barren's `portal4.kq` and the Ice world's `portal4.kq` are
  never loaded (Do not reproduce 5).
- **The Portal state (rules 2–5, `magic-map.md` rule 40).** Connor
  stops (`stop`); the popup opens (unless open). No: the portal's script
  `Decline`, the `noLoc` move unless (−1, −1, −1), `stop`, Wait. Yes:
  `Accept`, `handsOff 1` (the map hides), first person off and blocked,
  target cleared, longest time step 2 frame periods; the `enterAnim`
  (from `enterAnmFile` if named, else the current list), or none; then
  the next movement = `exitAnim`, the arrival list = `exitAnmFile`
  (`conner.anm` → `conner2.anm` with the full armour, only when there is
  no `enterAnim`, as traced), Connor taken off the trap's list without
  `Off`, and the hand-over is queued to run after the current event.
- **The journey (rules 17–19).** Connor whole: statistics, health,
  level, experience, damage and protection; the inventory, each item
  with its state (counts, the item in hand, the armour worn, the readied
  weapons, the weapon mode); the `setConnorFlag` flags; the map's
  per-map marks (visited, teleporter earned) and the view stored on him
  (`magic-map.md` rule 22); his Portal state (portal and trap names,
  enter / exit movement and list, exit script, entered / done /
  answered) and his movement list (with the weapon sets loaded); the
  **running potions with their remaining time** and their status icons
  (rule 19, the user's check). Plus `GameState.kq` (rule 18): the
  counter for `NoName<n>` and the combat level. **Not** carried: the
  camera, the map, the music (the new world's own). The rope cannot be
  in use (Connor stands on a trap or a pad): its settings go along, its
  status starts idle (ours; rule 19 does not say where the original
  keeps it).
- **The arrival (rules 6–9, 20, 21), in this order:**
  1. hand-over (rule 6): `KQPortal::ConLoc` = destConnorLoc + Dir (six
     numbers, turn 0 0 0 when none), `KQPortal::CamLoc` = destCamLoc +
     Dir; target world = the portal's `world` (file name → our world:
     `GAME/Kq/<World>.kq`'s section name, e.g. `Castled.kq` → `CastleD`);
  2. take-down (rule 7): the game paused; effects and speech loudness
     remembered and set to 0; the screen black, then the loading screen;
     the left world's kept parts stored (first stage above); the world
     taken down; every sound stopped;
  3. build (rule 8): the destination's files; Temple 1 drops every kept
     world except the maps (rule 8.1); `GameState`, `world.cs Init`,
     `Load` (`newWorld.cs`, the world's own: first stage has no kept
     `newWorld.cs`), with: the **first** `loadKQ connor.kq` placed at
     `ConLoc` (then emptied; z −1 → the ground rule), the camera at
     `CamLoc`; Connor's things from the journey instead of the file and
     **no `conStart.cs`** (rule 21: only when `$Testing`, i.e. a
     developer start; our `--world` launch stays such a start and keeps
     running it); the kept variables set after `WorldVar.cs`; the
     "gone" objects not loaded;
  4. first drawn frame (rule 9): the loudness back, the sound groups
     resumed, then **`world.cs <World> Begin`** (new for us: our build
     does not run `Begin` yet);
  5. Connor in the Portal state (rule 20.2–20.4): plays `exitAnim`;
     when it ends: `stop`, first person allowed, the `exitScript` with
     `$1` = portal name, `$2` = `Exit`, time step back to 1 s, "done",
     `handsOff 0`, Wait; his normal movement list back if the arrival
     switched it (inferred in the note; built so, marked). The map stays
     closed.
- **The loading screen (rules 22–25).** From `GAME/Kq/Loading.kq` /
  `GAME/Resource/Loading.gui`: 640 × 480 in `L<first 7 letters>.ppl`
  (not the world's palette), the world's picture `<world>.pbm`, the
  text line, the black bar and a **red** meter (630 × 8 at (5, 468))
  that fills as the world's scripts reach `setLoadProgress <n>` (no
  number: one step on). Ours loads on a background thread, so the
  window keeps drawing; the meter also moves for our own loading
  stages (ground, objects, models), marked as ours. The copy-from-CD
  phase (overview picture, green meter) is left out (Do not reproduce
  2). Keys and clicks do nothing while loading. The pictures are chosen
  by name, never copied (Do not reproduce 1).
- **The popup (rule 26).** The help popup panel `IDCTL_POPUP`
  ((140, 120)–(510, 320)), text 114 cut into ≤ 38-character lines (≤ 7),
  **Yes (29) left, No (14) right**, 88 wide at 1/3 and 2/3 of the
  width; the other two button places empty, the "turn off help" box
  hidden. The game is paused (updates stop) but the sounds go on. A
  click answers; Left / Right move the highlight, Enter chooses,
  Escape = No (+ the main menu, which does not exist yet: logged),
  Space still toggles the bottom bar, other keys nothing. Stand-in: No
  is highlighted when it opens (not noted in the user's check; Q151).
  The demo mode's "no popup" is left out (Do not reproduce 4); a dev
  console word may answer Yes for tests.
- **Do not reproduce (1–5):** no copying of the loading pictures into
  `GAME/8Gui`; no free-space check or CD copying; no `cur` folder (kept
  worlds and the hand-over in memory); no demo mode or developer start
  scripts in the game; nothing for the unused portals.

Steps (one commit each; each ends with a test and a log check):

0. **6e-0 (A): study** (**done** 2026-10-21, `world-change.md`; the
   user's check 2026-10-22).
1. **6e-1, one way to build a world (no behaviour change)** (**done**
   2026-10-22; `world_build.rs`). The loading
   and spawning that `main()` and the start-up systems do now becomes a
   function run on a request; the launch uses it. Every spawned entity
   gets `WorldEntity`; the per-world resources are listed; logs keep
   their lines (opened once). **Test:** `cargo play --world Daventry`
   and `--world Swamp`: the logs' summary lines the same as before,
   entity and asset counts logged, load time ±10 %.
2. **6e-2, taking a world down** (**done** 2026-10-22; reading gets
   slower with each reload, 3.5 → 4.6 → 5.6 → 5.8 s for Daventry: the
   Windows memory allocator, not our code; with the `mimalloc` allocator
   it stays at 3.1 s but holds about 1 GB more; not changed, for the
   user to decide. **Decided 2026-10-22:** a tour of all worlds measured
   Daventry 3.5 → 14.6 s with the Windows allocator, 3.1–3.7 s with
   `mimalloc` and no more memory; the viewer uses `mimalloc` with purge
   delay 0, set in `memory.rs`). Removes the marked entities, the
   listed resources and the assets only they used. Dev console word
   `reload` (ours): takes the world down and builds the same world again
   at Connor's place. **Test:** `reload` three times: entity, mesh,
   image and material counts and the process's memory in `viewer.log`
   the same after each.
3. **6e-3, the journey** (**done** 2026-10-22; `kq8-core`
   `journey.rs`). The carried record in `kq8-core` with unit
   tests (taken and given back unchanged): rules 17–19 and the
   `GameState` counter and combat level. `reload` keeps it. Dev console
   word `goworld <World> [x y heading]` (ours, like the original's
   debug aliases): to any world, Connor placed there, no `conStart.cs`.
   New `kq8-artifacts/logs/world.log`: the journey's contents at each
   change, the counts before and after. **Test:** Daventry, `give
   MagicMap`, a potion running, walk, `goworld Swamp`: `world.log`
   journey the same on both sides; Swamp's map active; potion time
   left carried.
4. **6e-4, the loading screen and the arrival** (rules 6–9, 20, 22–25);
   built as two commits: **6e-4a** the background reading and the
   loading screen (**done** 2026-10-22, `loading_screen.rs`), **6e-4b**
   the arrival (**done** 2026-10-22, `portal_view.rs`; the elevator,
   pool and snail lists' movements wait for 6e-7).
   Loading on a background thread with the screen drawn meanwhile; the
   sounds of rules 7.1 and 9; Connor and the camera at the portal's
   `ConLoc` / `CamLoc`; the Portal state's arrival half (`exitAnim`,
   `exitScript Exit`, `handsOff 0`). **Test:** `goworld portal
   Davtele.kq` from Swamp: `world.log` Connor's place and heading on
   arrival, `anim.log` `teleportup`, the meter's steps and frame times
   during the load.
5. **6e-5 (new), `world.cs Begin`** (**done** 2026-10-22) on every arrival (rule 9). At launch
   only with a new test option `--begin` (ours; launch has no main menu
   or new game yet, and Daventry's `Begin` plays the opening scene,
   which would move Connor away from `--at`). **Test:** `goworld
   Daventry` twice with the kept variables of step 8 not yet built: the
   opening scene's `move Connor 0 277744 199029` logged each time (the
   gap step 8 closes).
6. **6e-6, the popup and the Portal state**, as three commits: **6e-6a**
   the state, the popup, its keys and pause, No (**done** 2026-10-22,
   `kq8-core` `portal.rs`, viewer `gui_view.rs` `popup_step`); **6e-6b**
   Yes to the world change (**done** 2026-10-22, `portal_view::leave_step`); **6e-6c** the teleport scripts' portal files (**done** 2026-10-22)
   (rules 2–5, 26,
   `magic-map.md` rule 40). The popup panel, its keys and pause; No /
   Yes as above; `enterAnim`; the teleport scripts' `loadKQ <portal> @
   x y z` of a `GAME/Kq` file while playing (today refused: no
   template). **Test:** Daventry's keep pad, page to Barren
   (`earnTeleport barrMap.kq`), Go: popup in `gui.log`, updates
   paused; No: stays; Go, Yes: `teleportdown`, arrives on Barren's pad
   with `teleportup`.
7. **6e-7, walking exits** (**done** 2026-10-22) (rule 1's table). The trap and collision
   scripts already run: check each starter reaches the Portal state,
   with `$1` = the trap; Connor taken off the trap without `Off` on
   Yes (rule 5.3); after No he stays inside it (no new `On` until he
   leaves). **Test:** walk from Daventry into the Castle exit: No, walk
   out and in again, Yes; arrive in Castle Daventry (`out`); back
   through `portal2`.
8. **6e-8, kept worlds, first stage** (**done** 2026-10-22) (rules 8.1, 12 (gone objects),
   13, 16). Leaving a world keeps its map, variables and "gone" list;
   arriving uses them; Temple 1 drops all but the maps; `--kept-maps`
   stays only as a test option. **Test:** Daventry → Castle → Daventry:
   Castle's fog on its page, Daventry's own fog as left, the opening
   scene not replayed, an item taken in Daventry not there again;
   `world.log` counts.

Later, its own milestone with saved games: kept worlds in full (every
object's state, rule 12; the kept `newWorld.cs` order and the frozen
clock, rule 14; `Init` on return, rule 15).

Risks: start-up systems and `Local` values that assume they run once
(20 `Local`s in the viewer; each found in 6e-1 and reset on a new
world); assets leaking across worlds (counted in 6e-2); 3.4 GB per
world means the old world must be gone before the new one is built
(no overlap); the 6–7 s load (the loading screen covers it; making it
faster is separate work).

### M7 — Match the original, then improve

Play the original next to ours, list differences, fix them. After that,
the improvements this project was started for: controls, graphics,
gameplay changes.

Improvements already noted (original behaviour we copy until then):

- Pushed barrels go through walls (`pushing.md` rule 4.1, the user's
  check 2026-10-18): make walls stop them, after M7.
- In Original mode character shadows darken the ground twice where parts of the figure
  overlap (`characters.md` rule 36, the user's check 2026-10-19): draw
  each shadow as one even shape in Enhanced mode (implemented below, 2026-12-30). The initial idea (2026-10-22) was a
  **shadow map** drawn by the graphics card (the characters seen from
  the sun into a hidden depth picture; the ground and buildings check it
  per point), so a spot is darkened once however many parts cover it,
  with no copy of the model in normal memory (goes with "Animation
  memory" step 4). The rules carry over (the sun's direction, strength
  0.5, the ground only within 1,500 of the character, nearby
  buildings); the edges depend on the picture's resolution, so not
  pixel-identical to today's.
- Smooth animation (the user's goal, 2026-10-22): the models are stored
  at about 15 frames a second (Connor's walk: 20 frames over 1.27 s).
  In-between poses can be blended: a part keeps its triangles in every
  frame and only its points move, so each point can glide from one frame
  to the next. Measured: 89-95 % of part steps from one frame to the
  next can be blended; the rest switch mesh (or the part count changes)
  and would still jump. What is drawn only; the rules, cues and hits
  keep the original frames; switchable back to the original look. Needs
  "Animation memory" step 4 below (frames on the graphics card); joins
  between movements (walk to stop) are a separate, harder question.

### Outside the milestones: choosing the graphics API, `--renderer` (planned 2026-10-16, done 2026-10-16)

Not from the original game (its Glide / Direct3D choice is not studied):
our own launch option, asked for by the user. The viewer draws through
Bevy, which draws through **wgpu**, a layer that turns one set of drawing
calls into Vulkan, DirectX 12, Metal or OpenGL. Until now wgpu chose by
itself (Vulkan on the user's PC), and only the `WGPU_BACKEND` environment
variable could change that.

One step:

1. `--renderer auto|vulkan|dx12` (default `auto`). `auto` keeps today's
   behaviour (wgpu chooses; `WGPU_BACKEND` still works). `vulkan` or
   `dx12` tells Bevy's `RenderPlugin` to use only that API (it wins over
   `WGPU_BACKEND`). `vk`, `d3d12` and `directx` are accepted as other
   spellings. OpenGL (`gl`) is refused with a message: Bevy is built
   without its OpenGL part here (feature `gles`), and on Windows it would
   also need the ANGLE library; a test run with `WGPU_BACKEND=gl` crashed
   with "Unable to find a GPU". Adding it would be its own step.
   `viewer.log` records the API asked for at start-up and, once the
   graphics card is set up, the API actually used, the card's name and
   driver (`renderer: asked ... got ...`).
   If the chosen API is not available on the computer, Bevy stops with
   "Unable to find a GPU" (its own message); the log line written
   before that says which API was asked for.
   **Test:** run with each value and `--frames 60`; `viewer.log` must say
   `got Vulkan` / `got Dx12`; a wrong value must be refused.
   **Done** as planned (`crates/kq8-viewer/src/renderer.rs`); all values
   tested from the log, Daventry runs on both APIs; checked by the user
   2026-10-16. Not tested on Linux or another graphics card.

### Outside the milestones: the command console (planned 2026-10-21, done 2026-10-21)

Not from the original game: a developer tool asked for by the user, so
commands like `give SmCrossbow` or `move Connor 0 x y z` can be typed
while playing. It reuses the script commands we already run (the same
ones `--command "WORDS",N` runs); it adds no new game rules.

One step:

1. **Typed in the terminal.** The viewer reads lines from the terminal
   that started it (`cargo play`) on a side thread, so the game never
   waits for typing. Each line runs at the start of the next update (15
   per second), before the doors, as if a script had run it. The
   terminal shows the line, its `$Console::Return` result and the log
   lines the command wrote; a `move` of Connor or the camera is applied
   later in the same update (the trap step), so its "applied" line is
   only in `doors.log`. Everything the game already prints keeps
   printing. Console-only words: `help` (the list) and `where`
   (Connor's position and turn, the numbers `move Connor 0` takes).
   Every console line also goes to `kq8-artifacts/logs/console.log`.
   No in-game text box (it would need keyboard focus rules that fight
   the game's own keys); can come later.
   **Test:** `cargo play --world Daventry`, click in the terminal, type
   `give SmCrossbow`, Enter: the terminal prints the result `0` and the
   item line; the crossbow is in the bottom bar. `where`, then
   `move Connor 3 0 0 2000`: Connor drops from 2,000 higher (flags 3 add
   to his place and turn; 1 alone would set his turn to the number
   given, 0).
   **Done** as planned (`crates/kq8-viewer/src/console.rs`); tested with
   commands piped in (not typed by hand), checked in the logs only.
2. **The typing line** (the user's request after trying step 1: the
   game's output moved the half-typed text up the screen). In a real
   terminal the last line is kept for typing, with a divider above it;
   the game's output scrolls only in the lines above (the terminal's
   "scrolling region"). The console reads single keys (the `crossterm`
   library) and draws the typed text itself: Enter runs it, Backspace,
   Esc clears, Up/Down go through earlier lines, Ctrl+C still stops the
   game. The terminal is given back when the game ends (or crashes).
   With piped input (our tests) it reads plain lines as in step 1.
   **Test:** `cargo play --world Daventry`; the bottom line shows `> `,
   the game's lines appear above the divider while you type.
3. **More console words** (the user's request: a fuller `help`, `list`,
   more useful or fun commands). All ours, none change the game's rules;
   where one acts on the game it goes through a rule already built:
   - `help` grouped by use; `list` (the kinds), `list items|weapons|armor|
     potions|quest [word]` (the item list, `Invinfo.itl`, by category),
     `list creatures|doors|chests|objects [word]` (this world, with the
     distance from Connor), `find <word>` (any named thing).
   - `inv` (what Connor carries), `stats` (his five stats, level, god
     mode, AI, weapon).
   - `heal`, `xp <n>`: a `KQStatsChangeRequestEvent` to Connor
     (`anim-scripts.md` rule 19), as a script would send.
   - `god`, `ai`: the F3 / F4 test switches.
   - `goto <name>`: `move Connor 0` to 1,000 units from it on his side,
     500 higher, turned toward it (he falls onto the ground; he can land
     in a wall or a roof: it is a jump, not a walk).
   - `spawn <item> [count]`: `KQMonster::inventory world` 600 units in
     front of him (`items.md` rule 9).
   - `kill <name>` / `kill near [distance]`: the creature dies as from a
     hit (`fighting.md` rule 30 death, its drop, its body), without the
     hit's alarm to the others. A small core function, `console_kill`.
   **Test:** piped commands, `console.log`, `fight.log`.
   **Done** 2026-10-21 (`console_words.rs`; `fight.rs` `console_kill`
   with a unit test); tested with piped commands and the logs only.

### Outside the milestones: Connor's levels checked, level-up flame and sound (planned 2026-10-21)

The user asked for a check of experience, levels, health, armour and
attack, and for the level-up flame and sound.

**The check (2026-10-21, logs only).** Daventry, stats events sent by
`--command`: thresholds 10, 20, 40, 80, 160, 320, 640 (10 × 2^(level − 1));
strictly more than the threshold; one level per event; each level +10
maximum health with a full heal, hand +5, ranged +2, armour +1; health
capped at 10 × level. All as `anim-scripts.md` rule 19, `interface.md`
rules 21–30 and `fighting.md` rule 4. Equipment given while playing adds
its columns (Small Axe hand +15, leather armour / boots / gloves armour
+2 / +1 / +1, Small Crossbow ranged +5). The data agrees: every world's
`conStart.cs` (used when a world is started directly) sets a level with
`KQConner::setLevel N` and adds exactly 10 × (N − 1) health and about
5 / 2 / 1 × (N − 1) hand / ranged / armour (Dead City level 8:
`70 35 14 7 0`).

**Wrong:** a world started directly (every world but Daventry) gave
Connor nothing of its `conStart.cs` but the items. He started Dead City
at level 1, 10 health, hand 10, armour 0, although he carried the Small
Axe and leather armour.

Steps:

1. **L-1: the start scripts' Connor lines.** While the start-up scripts
   run, `KQConner::setLevel N` and `sendEvent 0 Connor
   KQStatsChangeRequestEvent ...` are kept in script order with the items
   given to Connor. When play starts they are done in that order: each
   item goes into his inventory by the same rule as a `give`
   (`inventory.md` rule 8: equipment put on, its numbers added); the level
   is set; the stats event is sent. Stand-in (Q149 a): `setLevel` only
   sets the level number; health and the rest come from the stats event
   that follows it in every world.
   **Test:** `cargo run --release -p kq8-viewer -- --world DeadCity`;
   `stats` in the console: level 8, health 80 of 80, hand 60 (10 + Small
   Axe 15 + 35), ranged 19 (5 + 14), armour 11 (4 + 7).
   **Done** 2026-10-21 (`kq8-core/connor_start.rs`, `set_level`); checked
   in the logs only (Dead City, Swamp, temple1, Daventry unchanged).
2. **L-2: the level-up flame** (`IDCTL_METERS_LEVELUP`, `flame14.pba`,
   over the level number). Stand-in (Q149 b, `interface.md` open
   question 3): shown and played once from its first frame when Connor
   goes up a level, at 15 frames per second (Q108 d), then hidden again;
   the meters pop up as for any change.
   **Done** 2026-10-21 (`gui_view.rs`: `level_flame`): 17 frames, 1.14 s;
   not at the start of a world (the first sending); checked in the logs
   only.
3. **L-3: the level-up sound.** Stand-in (Q149 c): `GAME/SOUND/LEVEL.AUD`,
   the only sound with a level name; no data file names it. The user
   compares it by ear with the original.
   **Done** 2026-10-21 (`stats::LEVEL_UP_SOUND`, `level_up_sound`, at the
   three places his level can go up: a stats event, an item applied, a
   kill's experience); a plain one-shot in the effects group. **The
   user's check in the original (2026-10-21):** the right sound; the
   flame plays; the experience per level matches.

### Outside the milestones: animation memory (planned 2026-10-22)

Not from the original game: how we keep animations in memory. The
user's first choice (2026-10-22): steps 1 and 3 now, 4 after M7. **Changed
2026-10-23 (the user): step 3 skipped, step 4 now** (it needs step 3's
restructuring anyway; smooth animation stays after M7).

**Measured (2026-10-22).** `world.log` "memory by kind" and `viewer.log`
"parts count" (both logged on every world):

- Daventry right after it's built: animation frames 56,468 meshes,
  955 MB of 1,063 MB of meshes, 95,441 entities (every frame of every
  movement of every placed object is an entity, hidden but one); the
  ground 95 MB, textures 233 MB. Identical copies are already shared
  (each model and animation file is read once).
- The files store each frame's points at 4 bytes each, shared by the
  faces; our meshes store 48 bytes per triangle corner (position,
  texture place, normal, part ball; `main.rs` `model_mesh`), corners not
  shared: roughly 50-70x the file's size per frame.
- Moving parts instead of whole frames would keep 85-91 % of the
  triangles: over half the parts (51-64 %) change their points every
  frame; a quarter switch mesh at some point. No slanted matrices.
  **Not done** (not worth it).

**Steps (one commit each; the user checks each by eye: it must look
exactly as before):**

1. **No normal-memory copy of animation meshes.** The animation frames'
   meshes keep only the graphics card's copy (Bevy
   `RenderAssetUsages::RENDER_WORLD`). Shadows read a shown frame's
   points back from the meshes (`shadow_view::frame_triangles`): instead
   each animation keeps its model in the file's compact form (the parsed
   `.kqs`: 4 bytes per point, faces shared), and the shadow code builds
   the shown frame's triangles from it when it needs them (the same
   `Shape::geometry` the loader uses, one frame, only for characters
   casting a shadow). The same triangles reach the same shadow code, so
   the look is identical (overlaps still darken twice). Anything else
   that reads animation meshes back is found first (`meshes.get`).
   **Test:** Daventry and the tour of all worlds: "memory by kind" and
   the working set before and after (expected: most of the 955 MB less
   in Daventry); the shadow triangles per character the same as before
   (count logged); the time to build a frame for a shadow logged;
   shadows unchanged by eye; `cargo test`.
   **Done** 2026-10-22 (`shadow_view::FrameSources`: each frame mesh's
   model, sequence and material; `load::FrameShape` on each animation;
   anim_view, door_view and connor_view register their frames). Same
   route with the version before and after (Daventry, Castle, 200
   updates in each): Daventry in play 2.64 → 1.51 GB working set, the
   Castle 1.37 → 1.11 GB; reading times unchanged. Shadows: the same
   triangle counts (Connor 384, a goblin 224); a frame's points take
   0.05-0.08 ms, the shadow cost per frame unchanged (1.55 ms). Right
   after a world is built the figure is still high for a moment (the
   meshes go to the graphics card on the next frame).
2. ~~Shared corners~~: **skipped** (the user, 2026-10-22): step 4 would
   replace it.
3. ~~One entity per drawn part, its mesh swapped each frame~~:
   **skipped** (the user, 2026-10-23): its restructuring is step 4's
   first half; its mesh swapping would be thrown away.
4. **Frames on the graphics card in compact form (now, 2026-10-23).**

   **How the data is today.** A model file (`.kqs`) has meshes; each mesh
   has its faces once and its points once per *vertex frame* (4 bytes a
   point: x, y, z as 0-254 and a normal index; each vertex frame has its
   own scale and origin, `Mesh::position`). A frame of an animation is a
   list of *nodes*: mesh, vertex frame, texture frame and a 3 x 3 + move
   matrix (`Shape::geometry`). The loader turns every frame into
   finished triangles; corner normals (`object-lighting.md` rule 8) are
   the sums of the node's face normals at each point after the matrix,
   made length 1; flat-lit materials give all three corners the first
   corner's normal; each triangle carries its node's ball for point
   lights (rule 24).

   **What the graphics card gets instead (per world):**
   - one **points buffer**: every vertex frame's points as in the file
     (4 bytes each);
   - one **normals buffer**: each node-frame's corner normals, one per
     point (8 bytes, 16-bit numbers: exact to 0.00002; the matrix can
     stretch unevenly, so normals can't be made once per mesh and
     turned);
   - one **node-frame table**: per node per frame its full place (the
     vertex frame's scale and origin folded into the node's matrix),
     its ball, and where its points and normals start;
   - per (mesh, texture frame, material) one small **topology mesh**:
     each corner's point number, its normal's point number (its own, or
     the triangle's first corner for flat-lit materials) and its texture
     place; corners shared where all three match.
   - The object shader (`object_light.wesl`) gets an animated variant:
     the vertex step reads the node-frame named by the entity's
     `MeshTag` (a number Bevy hands the shader per entity), fetches the
     point and normal, places them, then lights them exactly as now.
   - Each placed animated object gets one entity per (part, material)
     of its largest frame; showing a frame sets their topology meshes
     and tags; parts a frame lacks are hidden. Their bounds (`Aabb`) are
     set once to cover every frame of the object's movements.
   - Everything that reads "the shown frame" today reads the object's
     current (movement, frame) instead: shadows (built from the model as
     in step 1), the model ball, part places (weapons), lights carried
     by frames, talking faces, see-through, script copies.

   **Sub-steps (one commit each; the old way stays for the kinds not
   moved yet, so the game stays playable):**
   - **4a. The compact data, checked on the processor.** Build the
     buffers for every world; decode them on the processor exactly as
     the shader will, and compare with today's triangles for every
     frame of every animation: positions, normals, texture places,
     balls (largest difference logged; must be at rounding level).
     Log the buffers' sizes against today's 955 MB (Daventry). No
     drawing change. **Test:** all 11 worlds; unit tests on a small
     made-up model. **Done** 2026-10-23 (`kq8_data::anim_pack`;
     `Triangle::face`; `world_build::pack_line` in `viewer.log`; unit
     tests on packing normals and folding the matrix instead of a
     made-up model). All 11 worlds: positions within 0.012 game units,
     normals within 0.00003, texture places and balls exact. Daventry
     71 MB (points 17.5, normals 35.1, node-frames 4.9, topologies 13.9)
     against 955 MB of meshes; other worlds 16-67 MB. Packing takes
     0.3-1.4 s on the reading thread (it builds every frame's triangles
     a second time; to fold into the loader when the old way goes).
   - **4b. The shader and still animated objects** (windmill, wheels,
     flags, chains: anim_view's objects that aren't characters). A
     test key switches those objects between the old and the new
     drawing in place, for the user to compare by eye. **Test:**
     entity counts, the shader's numbers; the user's look with the
     key. **Built** 2026-10-23, waiting for the user's look:
     `anim_gpu.rs` (the buffers, kept across worlds, their contents
     per world; one topology mesh per topology; F5 and `--anim-draw
     old|new`), `object_light.rs` (`ObjectKey`: the animated pipeline,
     shader def `ANIMATED`, bindings 4-6), `object_light.wesl`
     (`model_corner`), anim_view (`NewDraw`: old frames under one root,
     the slots under another; `show_slots`; see-through copies),
     shadow_view (`AnimSlot`: a slot's shadow built from its model; the
     shadow key includes what slots show). Daventry: 71 still animated
     objects, 332 part entities; the buffers 71 MB. Old and new give the
     same shadow reports over 1,200 frames; no graphics errors. Both
     drawings exist until 4g, so no memory saved yet.
   - **4c. Doors and chests** (door_view). **Built** 2026-10-23,
     waiting for the user's look: 4b's drawing moved into
     `anim_gpu::Slots` (shared); door_view's `spawn_body` gives doors,
     chests and scripted objects slots, `show_frame` sets them. Daventry
     34 of 34 (141 part entities), Castle 5 of 5; shadow reports the same
     both ways; no graphics errors. 4b checked by the user (the water
     mill, the windmill's sails: no change with F5).
   - **4d. Characters** (anim_view): talking faces, weapons' part
     places, shadows, see-through, script copies (`spawn_copy`), the
     unused templates. **Built** 2026-10-23, waiting for the user's look
     (4c checked: "exactly as before"): characters, also those prepared
     for a script's loadKQ, get slots; their face materials' animated
     copies join the face list (mouth shapes reach both drawings); a
     see-through copy keeps a face material itself; character shadows
     read the slots while the new drawing is shown (`Slots::drawn_root`;
     hidden slots lose `AnimSlot`). Weapons' part places and carried
     lights come from data, not entities: unchanged. The unused objects'
     templates and `spawn_copy` move to 4e (copies). Daventry: 134 of
     143 animated objects (63 characters), 1,222 part entities.
   - **4e. Items, bodies, effects, potions' orbits.** **Built**
     2026-10-23, waiting for the user's look (4d checked; the ghost
     knight's flicker fixed: each part stands at its own centre, Bevy
     sorts see-through parts by their mesh's centre and a topology mesh
     has none). Items, bodies, bolts, effects, potions' orbits and still
     copies use **still models** (Daventry 147 meshes, 1 MB), not
     animation frames: left as they are. What 4e moved: the unused
     animated objects (copy templates, shown with H) and their copies
     made by scripts (`spawn_copy`; the recipe carries the slots'
     inputs). Daventry: 143 of 143 animated objects; a burst barrel's
     wreck: 12 new-way parts.
   - **4f. Connor** (connor_view): late movement sets, weapon swaps, the
     hammer throw. **Built** 2026-10-23, waiting for the user's look (4e
     too): his animations n are `AnimGpu::connor[n]` (`DrawnMovement::
     anim`); two slot sets, him and the rope model (placed at the rope
     offset); his old frames moved under the old root; the copies of his
     materials join his face (mouth) and the potion looks
     (`share_copies`); a weapon set loaded while playing is packed and the
     buffers sent again (`AnimGpu::add_connor`: the Lake Sword's 43
     animations, 94 ms), the slots grow (`Slots::extend`); his shadow
     reads the slots while the new drawing is shown.
   - **4g. The old way removed**: frame entities, `FrameSources`'s mesh
     path, the test key. **Test:** the tour of all worlds: working set,
     frame time, buffer sizes; `cargo test`. **Done** 2026-10-23 (4e, 4f
     checked by the user; Connor's talking stutter fixed: one material
     per look). The loader no longer builds frames' triangles
     (`Animation::frame_count`; the materials used from the meshes'
     faces); no frame entities or meshes; `Slots` has no old root or
     mode; F5 and `--anim-draw` gone; Connor's and characters' face and
     potion-look lists hold only the drawn materials (Connor: 1 face
     material, was 467). The tour (`bench-4g-*.log`): Daventry in play
     787 MB working set (step 1: 1.51 GB, before: 2.64 GB), every world
     in play 0.77-1.0 GB; Daventry 3,565 entities (was 133,200); read
     3.7 s (packing, with its check, replaces building the frames);
     spawned in 0.4 s (was 0.8); average frame 6.71 ms (7.33 before).
     Left: the pack is kept in normal memory too (`AnimGpu::pack`, about
     70 MB in Daventry, for bounds, slots and weapon sets); "memory
     by kind" counts the slots under "no entity" (their meshes are given
     after the count). The packing's check is a test option since
     2026-10-23 (`--check-pack`): Daventry reads in 3.47 s without it
     (3.70 s with). The packing itself takes 1.2 s of that (each frame's
     shape built once, for its normals): could be made faster.

   **Risks.** Lighting must match: normals at 16 bits, flat corners as
   now, the same light code; checked by the user with the test key at
   each sub-step. Storage buffers in the vertex step: fine on Vulkan
   and DX12 (our only renderers). Bevy batching with per-entity tags:
   expected fine; frame time logged.

   **Later, after M7: smooth animation** on top of this: the tag names a
   pair of node-frames and a blend amount (DESIGN M7 note).

**While step 4 is under way:** no other work on drawing, characters,
objects, animations or saved games (the same files); study sessions (A)
go on.

### Outside the milestones: loading time (2026-10-23)

Not from the original game. The user timed 6.3 s from `cargo play` to
ready; `viewer.log` now has a timeline (`timeline.rs`: marks from the
program's start, and totals of the loader's busy parts with how many
different files were behind them). What was done, one commit each:

1. Each texture read and made into an image once per world (2,855
   loads were 264 textures; images 3,020 -> 580, 233 -> 37 MB); small
   archive entries (up to 64 KB) and palettes read once (the palette
   was unpacked 235 times, once per still model).
2. The animations packed on every core (`Pack::merge`; 1.15 s ->
   0.19 s), grouped by model file so points stay shared.
3. Each model file read and parsed once (974 -> 863; the pack 71.3 ->
   67.9 MB).
4. A local launcher (`play.cmd`, kept out of the repository at the
   user's wish): the built viewer without cargo's checks (0.7 s).

Daventry: reading 3.47 -> 1.28 s; everything drawn (no render pipeline
waiting) 5.18 -> about 2.8 s after the start; plus cargo's 0.7 s unless
`play.cmd` is used. Left: the engine's start (about 0.55 s) and the
first shaders (about 0.4-0.7 s), Bevy's own; animations' other reading
(about 0.75 s, not broken down); weapon sets added while playing packed
on one core.

### Outside the milestones: building session A's 2026-10-22 answers (planned 2026-10-24; done 2026-10-24, steps A-1 to A-12)

Session A answered most of B's open questions on 2026-10-22 (MODLOG
"Study (A)" entries). Each answer below changes or adds something we
built from a stand-in. One step per answer, one commit each, gameplay
blockers first. Each step: the note's rule, a unit test where the rule
is in `kq8-core`, a viewer run checked in the logs.

1. **A-1: `StateChange` messages** (Q156, `characters.md` rules 14–17):
   every state change of a watched character (Connor included) sends
   `StateChange <who> <old> <new>` through the queue, with the state
   numbers of rule 16. Unblocks the Shadow scene with a weapon out and
   the roof scene's swap.
   **Done** 2026-10-24 (looked for once per update; the Shadow scene
   with the fists out checked in the logs).
2. **A-2: Connor's Choice state** (Q155, `characters.md` "Connor's
   Choice state" rules 1–13): `setState Connor Choice <list>`,
   `StartChoice`, forward/back picks the nearest point, `DoChoice`
   once (Do not reproduce).
   **Done** 2026-10-24 (checked in the logs; the roof scene's kill then
   waits for `exist`, Q162).
3. **A-3: `loadObject`** (Q157, `anim-scripts.md` rule 34): a still
   plain object (the spriggan's corpse), not solid, not clickable.
   **Done** 2026-10-24 (shapes made ready at load; checked in the logs).
4. **A-4: `setScript` calls `Init`** (Q154, `anim-scripts.md` rule 33),
   also while playing.
   **Done** 2026-10-24 (also characters and items get `Init` at the
   start; checked in the logs).
5. **A-5: cues with `sendEvent @`, `random`** (Q158, `anim-scripts.md`
   rules 35–37): the ravens caw.
   **Done** 2026-10-24 (the raven caws in the logs; the 0.0 cue's
   timing waits for A-7).
6. **A-6: the experience sound** (Q159, `interface.md` rule 26a) and
   **`setLevel` / the level-up flame on a changed level number**
   (Q149, `interface.md` rules 26, 30, 30a).
   **Done** 2026-10-24 (checked in the logs).
7. **A-7: the rest of Q153** (`objects.md` "Loops"): Connor's frames
   cut down; a repeating wrap sets the phase to exactly 0; repeating
   speed (N − 1)/(N × duration).
   **Partly done** 2026-10-24: Connor's frames. The speed and the wrap
   slowed every walker by 1/N, against `character-movement.md` and
   Connor's measured speed: asked (Q164), reverted.
8. **A-8: the hammer's turn-back** (Q148, `azriel-hammer.md` rules 3,
   7, 9, 9a): put back to the start of the update, range back = the
   full way out.
   **Done** 2026-10-24 (also one waiting request; checked in the logs).
9. **A-9: Connor hidden only in the talk state** (Q146, `potions.md`
   rule 26).
   **Done** 2026-10-24 (checked in the logs).
10. **A-10: interface answers**: the portal popup opens with Yes
    highlighted (Q151), black only in the loading meter's slot (Q152),
    map icons after the colour match and no mini-map blink (Q150),
    status icons clipped and the mask shrunk to its place (Q143). One
    commit each.
    **Done** 2026-10-24 (A-10a-d; the popup, the meter and the map
    checked in the logs; the mask's look not tested).
11. **A-11: looks**: `dither 1` as a screen-door texture (Q144), the
    orbit's path (Q145), the teleport pad solid (Q14 b), the world
    palette for every texture index (Q42). One commit each.
    **Done** 2026-10-24 (A-11a-c; the pad needed nothing; not looked at
    by eye).
12. **A-12: Connor and fights**: the bolt's start from the frame after
    the step (Q140 c), `loop=` start phases for Connor (Q138 e), a swap
    while moving cuts a swing (Q138), the jump from the held keys
    (Q112), turn keys during a conversation's approach (Q125), the
    conversation camera round the talking spot (Q126). One commit each.
    (Q136 needs nothing: B's fixed 2 s is right for Daventry.)
    **Done** 2026-10-24 (A-12a-f; the camera by unit test only).

Questions found on the way go to `docs/behaviour/QUESTIONS.md`, not
guessed.

### Outside the milestones: building session A's 2026-10-24 answers (planned 2026-10-24; done 2026-10-24, steps B-1 to B-8, checked in the logs only)

Session A answered Q160–Q166 and Q108 b on 2026-10-24 (MODLOG "Study A"
entries; summary in `STATUS.md`). Each step below builds one answer,
one commit each (code, MODLOG, provenance, QUESTIONS), gameplay blockers
first. Each step: the note's rule, a unit test where the rule is in
`kq8-core`, a viewer run checked in the logs (`kq8-artifacts/logs/`).

1. **B-1: `getConInventory`** (Q166, `inventory.md` rules 20–26): nine
   `ConInv::` variables, each the `ID #` of the carried item whose
   category is exactly that place, or 0 (placeholders count: fists
   1280, no ranged 1310, no armour 2120); `$Console::Return` 0; nine
   console lines. Then Daventry's bell: three hits with the small axe
   start the Lake Sword scene (`bell.cs`, check 6).
   **Done** 2026-10-24 (the three hits and the scene's start checked in
   the logs).
2. **B-2: `exist <name>`** (Q162, `anim-scripts.md` rule 38): 0 when
   the name is a world object (deleted ones still count until the
   deleting event ends), 1 when not; wrong word count: usage line and 0.
   Then the roof choice's forward key plays the spriggan kill.
   **Done** 2026-10-24 (the roof kill checked in the logs).
3. **B-3: loop speed** (Q164, `objects.md` "Loops that move the whole
   object" rules 6 and 6a; `connor-movement.md` "Forward speed" rules
   3–4; `character-movement.md` rules 1–2), for Connor and characters:
   a repeating cycle takes N × duration/(N − 1), a forward wrap sets
   the phase to exactly 0, entering frame 0 forwards adds the last
   frame's step, none backwards. Connor's walk, run and back speeds
   logged (expected 1,124, 2,558, 1,070 units/s).
   **Done** 2026-10-24 (logged and measured in the viewer; plain animated
   objects, chests and doors still use the old speed and wrap).
4. **B-4: `KQMonster::setState <name> Wait`** (Q160, `characters.md`
   rule 22 "`setState <name> Wait` in detail"): Wait is entered again
   and asks for `Stop`; Move at once; Special after its list. In Wait,
   any other movement ending (not `Stop`, not `gesture…`) asks for
   `Stop` (Connor too). The Shadow scene: Connor stands up after
   `portalx`.
   **Done** 2026-10-24 (the Shadow scene checked in the logs).
5. **B-5: `setHaze`** (Q161, `object-lighting.md` rule 33a): haze n,
   visible 1.5 n, the camera's far limit 1.5 n, at once; four console
   lines; `$Console::Return` 0.
   **Done** 2026-10-24 (the Shadow scene's two calls checked in the logs).
6. **B-6: `dithered=` on every class** (Q165, `objects.md` "Dithered
   objects" rules 8–9): applied when the object is added to the world,
   and again at each movement start for objects that play movements.
   **Done** 2026-10-24 (Daventry and Gnome checked in the logs).
7. **B-7: panel pictures** (Q108 b, `interface.md` rules 20 and 20a):
   modifier 0x8000 = stretched to the box, nearest pixel; otherwise
   drawn once at its own size; the bars' empty part is `4black.pbm`;
   attribute kind 1 = colour 0 see-through. Replaces the tiling
   stand-in.
   **Done** 2026-10-24 (the bars checked in the logs; not looked at by
   eye).
8. **B-8: check Q163** (`characters.md` rule 16a): leaving "no state"
   sends old state 0. Our stand-in should already match; change it only
   if not; the check logged.
   **Done** 2026-10-24 (it did not fully match: a character first seen
   in a real state sent nothing; fixed).

Not part of this plan (open for a study session): Q108 a, c, d; whether
a saved game keeps `setHaze`'s values.

### Outside the milestones: building session A's Q167 and Q169 answers (planned 2026-10-25; done 2026-10-25, steps C-1 to C-3, checked in the logs only)

Session A answered Q167, Q168 and Q169 on 2026-10-24 (MODLOG "Study (A)"
entries). Q168 needs no code (the caption stone is already tiled). The
other two share one new piece: **laying an item on a named part of a
model's frame**: the item's own model's part `body` is put exactly on
that part, place and full turn. With row vectors (`models-and-textures.md`
Q1 a): item turn = (body's matrix)⁻¹ × part's matrix × the character's
turn; item place = the part's world place − body's place × item turn.
The data agrees that this is a plain turn (no size change): the die
model's `SmCrossbow` part and `scbow.kqs`'s `body` both have scale 1,
`skbsdie.kqs`'s `BroadSword` part and `bsword.kqs`'s `body` both 0.885
(`kq8 shape-parts`). Our items keep three angles (`objects.md` Q9:
turned about Y, then X, then Z), so the turn is turned back into angles.

1. **C-1: model parts with their full placement** (plumbing, no
   behaviour change): `Shape::part_transforms` (each named part's matrix
   and place in a frame); the movements' `frame_parts` carry the full
   placement (the bolt keeps using only the place); the item models'
   `body` parts read at load; `kq8_data::objects::angles_of` (a turn back
   into the three angles) and `kq8_core::item::laid_on` (the formula
   above), with unit tests; `kq8 shape-parts <file>` prints a model's
   parts.
   **Done** 2026-10-25 (23 item models have a `body`; `pouch.kqs` none).
2. **C-2: a dying character's weapon is laid, not thrown** (Q169,
   `fighting.md` rules 31, 31a): at the dying start each drop entry
   (quotes and `INVITEM_` off) is compared, ignoring capitals, with the
   part names of the pose shown (the die movement's first frame); one
   that names a part is kept (the last such wins), the rest are thrown
   as before. When the die movement ends, before the experience and the
   corpse, the kept item is made with its `body` on that part of the
   last frame (no such part: the character's place and turn, 750 up);
   then a line test from 1,000 above it to 1,000 above the feet
   (terrain, buildings, objects, other characters; not the dying one):
   blocked, it is thrown from the feet instead. The line test needs the
   collision scene, so it runs in the same update with the thrown items'
   step (ours: the item already exists for those few moments). `Die now`
   (no die movement): the same with the pose shown then (rule 31a says
   "not sure"; logged as a stand-in). `NewInvItem` is set to the item
   made last (rule 31a; the thrown ones too).
   Check: `kill sprgnbow` (console; `sprigwnd1` drops nothing): the
   crossbow lies at the die model's `SmCrossbow` part, no flight, in
   `items.log`.
   **Done** 2026-10-25 (Daventry's crossbow and a Dead City skeleton's
   sword checked in the logs; the die movement's own last frame is used
   even when a waiting `Stop` has started; the blocking types are a
   stand-in, Q170).
3. **C-3: `Inv <item>` in Connor's Special list** (Q167,
   `anim-scripts.md` rule 16): handled when the movement before it
   ended (his pose is its last frame): a real item laid on the part of
   that frame named like the item (ignoring capitals; no part: his place
   and turn, 750 up); no throw, no fall, no line test, `NewInvItem` not
   set; then the next items at once. Check: the roof kill (`sprgnbow.cs`)
   leaves a `SmCrossbow` item where the movement's crossbow was, and it
   can be picked up.
   **Done** 2026-10-25 (the fists branch checked in the logs: `NoName22`
   on `hdthree`'s `SmCrossBow` part in frame 54; not looked at by eye).

### Outside the milestones: rule 6's speed and wrap for every animated object (planned and done 2026-10-25, checked in the logs only)

`objects.md` "Loops" rule 6 (Q164) says one frame player serves every
`.kqs` animation; B-3 gave its speed and wrap to Connor and characters
only. One step: the shared step of doors, chests and scripted animated
objects (`DoorMovement::step_with`) and the plain looping objects'
`LoopPlayer` move a repeating loop of N ≥ 2 frames by
(N − 1)/(N × length) a second, land a forward wrap on exactly 0 and a
backward one on the last frame. Only characters are moved by the steps
(rule 6a's adding up for objects, Gnome's rolling rocks, stays for M6).
One-frame loops keep the old timing (ours: the rule's rate is 0, their
cues would never fire). Play-once movements were already right.
**Done** 2026-10-25.

### Outside the milestones: smooth animation, a switch, off by default (planned 2026-10-25; done 2026-10-25, steps S-1 to S-6)

The user's wish (2026-10-25), brought forward from M7. **Drawing only**:
the game's rules, cues, hits and logs keep the original 15 updates a
second and the original frames. Off by default; `--smooth` at the start
turns it on (changed from `--smooth on|off` at the user's wish,
2026-10-25), the console word `smooth on|off` while playing.

What is already smooth (checked in the code 2026-10-25): the camera and
Connor's place and turn are drawn between their last two updates
(`camera_draw`, `connor_draw`), and Connor's frame is chosen from his
phase pushed on by the part of an update gone by (whole frames only).

How: the models keep about 15 frames a second. A model part that keeps
its mesh from one frame to the next only moves its points, so it can be
drawn part-way between the two (each point and normal mixed). The
earlier measurement (M7 note above): 89-95 % of part steps can; the
rest change mesh and still jump. The drawn part's tag (one 32-bit
number per part) holds its node-frame (low 24 bits; Daventry has about
72,000) and the mix amount (high 8 bits, 0-255); each node-frame knows
the matching part of the next frame (the same place in the frame's
node list, the same mesh; else itself). The amount is the loop position
past the shown frame, worked out every drawn frame as Connor's already
is: the phase pushed on by the movement's rate times the part of an
update gone by. A play-once movement on its last frame, a still or
paused one, and a change of movement are not mixed. Doors and chests
turn by the frames' whole-object steps, so they are glided by mixing
two frames' steps.

1. **S-1: the switch.** `--smooth on|off` (default off) and the console
   word `smooth on|off`, kept in a resource; logged. Nothing else yet.
   **Done** (a flag for the program; `--smooth` became a plain flag).
2. **S-2: the next-frame table.** `Pack::add` gives each node-frame its
   match in the next frame of the same animation (the last frame's in
   frame 0: loops wrap); sent to the graphics card in the node-frame's
   spare number; counted and logged (share that can be mixed). Unit test.
   **Done** (Daventry: 96.0 % of node-frames have a match).
3. **S-3: the drawing mixes.** The shader reads the tag as node-frame +
   amount and, above 0, mixes the point and normal with the next
   node-frame's. `Slots` can set the amount on its shown parts. With
   the amount always 0 nothing changes (checked by the pack check).
   **Done**.
4. **S-4: the amounts.** Each drawn frame, with the switch on: Connor
   (and his rope model), characters and animated objects, doors and
   chests: the loop position, its whole frame shown and the amount set.
   Off: as today.
   **Done** (a fix after the user's look: Connor's backwards one-shots,
   `undraw`, are turned round as `frame_at` does).
5. **S-5: gliding places.** With the switch on: characters' place and
   turn between their last two updates (as Connor's); doors' and
   chests' whole-object steps mixed between two frames; thrown items
   and bolts between their last two updates.
   **Done** (moves over 2,000 units an update are drawn at once).
6. **S-6: measured.** Frame time with the switch on and off; the share
   of parts that still jump; FEATURES, README.
   **Done** (same frame time on and off: 5.56 ms; 4 % of parts jump).

Not in this plan: mixing across a change of movement (walk to stop);
shadows keep the whole frames (they are drawn from the model on the
processor).

### Outside the milestones: smooth joins between movements (planned 2026-10-25; J-1 to J-4 done 2026-10-25, user-checked)

The user's question (2026-10-25): can a change of movement (walk to
run, standing to attack) be drawn smoothly too? Ours, **drawing only**,
under the same `--smooth` switch: the game still changes movement at the
same update, with the same frames, cues and steps; only what is drawn
for a short time after the change is a mix of the old pose and the new.
No behaviour note is needed (nothing the original does changes).

**Where it jumps today.** Within a movement S-1 to S-6 mix frames. At a
change the new movement's first frame replaces the old one's at once.
The original's own in-between movements (`connor-movement.md`
"Starting and stopping") cover Connor's stand ↔ walk and stand ↔ run
only; walk ↔ run, anything ↔ back / turn left / turn right, attacks,
reactions and gestures switch directly. Characters have no in-between
movements at all (`character-movement.md` rule 4): even stand ↔ walk
jumps.

**What can be mixed (measured 2026-10-25, a throwaway program over the
`.anm` lists' model files, not kept).** A part can be mixed with a part
of another movement's frame only if both are the same mesh *layout*
(same number of points, the same triangles over the same point numbers;
the order of triangles and of parts in a frame doesn't matter, the
part's name must match). Each movement is its own `.kqs` file, so this
is per file:

- Connor: 64 of the 70 files in `Conner.anm` share one `body` (196
  points); the weapons match across their set too (the sword in 45 of
  60 `Consword.anm` files). Of all old-movement-last-frame →
  new-movement-first-frame pairs in `Conner.anm`, **86 % have every
  part matched**; the misses are one-off files (burning, the basilisk
  death, the portal twist). Weapon lists 60-77 %.
- Characters, all worlds: **54 %** of pairs fully matched, very uneven:
  100 % for e.g. the Reaper, Weeper, gnome sage, Snow Queen; 80-95 %
  for the armour and weapon gnomes, the Dragon Queen, Azriel, the girl;
  only 10-35 % for zombies, spriggans, the wizard, most skeletons, orcs.
  Their files have meshes of the same size whose points are numbered
  differently (saved separately), so mixing point by point would tear
  them; those keep jumping. Matching their points some other way (for
  example by texture places) is not planned and not checked.
- Pose difference at a join (Connor's `body`, model space): walk → run
  frame 0 is on average 212 units per point (a foot up to 1,260),
  against 43 (up to 140) between two walk frames. So a join is a larger
  move than a frame step; drawn as a straight line over a short time it
  should read as a quick blend, but limbs swinging far can look briefly
  shorter (the usual weakness of mixing points rather than joints). Only
  the user's look can tell; the join length is a single number to tune.

**How.** At a change of movement (the `Slots` of an object are told to
show a frame of another movement), each part of the new frame that has a
partner in the old frame shown (same name and layout) is drawn as
`mix(old pose, new pose, w)`, `w` going 0 → 1 over the join length
(first guess 0.15 s, about 2 updates); the new pose itself keeps its
mixing toward its next frame (S-4). Parts without a partner jump as
today. A change during a join starts a new join from the old movement's
shown frame (a small jump; not worth more).

The drawn part's tag (32 bits) is full (24 bits node-frame, 8 bits
amount). Largest world: about 80,000 node-frames (5.5 MB in the logs),
which fits 18 bits. New split: node-frame 18 bits, amount toward the
next frame 6 bits (64 steps), join record 8 bits (0 = none). A new small
storage buffer holds 255 join records (the old part's node-frame, the
join's start time and length, in the shader's clock), written only when
a join starts; the shader works out `w` from the time, so nothing is
sent every frame.

Steps (one commit each):

1. **J-1: partners.** The pack keeps each mesh's layout number and each
   part's name; a function gives, for a new frame's parts, each one's
   partner in an old frame (or none). Unit tests; the world's share of
   matched parts logged once.
   **Done** (the share is logged for Connor's movements, within each of
   his sets; Daventry: his own set 2,653 of 3,192 changes with every
   part paired, all 38 sets 12,997 of 17,408. Characters' joins are
   logged one by one in J-3).
2. **J-2: the tag and the join buffer.** Tag split 18/6/8 (a world over
   262,143 node-frames: joins off and logged), the 255-record buffer
   bound with the others, the shader mixes when a record is named.
   Nothing names one yet, so the look is unchanged (amount now in 64
   steps instead of 256: checked by eye with S-4's runs).
   **Risk to check first:** the buffer is replaced at each join; if
   that costs a frame-time spike (it makes every model material bind
   again), write into the existing buffer instead.
   **Done.** The risk was already answered by the code: the scene's
   light list is a buffer every model material shares and is replaced
   every frame at no measurable cost. So the join records are written
   every frame too, with how far each join has gone worked out on the
   processor (no shader clock): a record is the old part's node-frame
   and that amount. Frame time with `--smooth` the same as without
   (5.5 ms, 180 a second); Daventry 72,255 of the 262,144 node-frames
   a tag can name (more is logged as an error).
3. **J-3: joins.** `Slots` start a join at a change of movement with the
   switch on, free records when done. Log per join (`anim.log` for
   characters, `connor.log` for Connor): object, old → new movement,
   parts mixed / all parts, length. Console word `smooth join <s>`
   (0 = off) to tune the length by eye.
   **Done** (in `Slots`, so Connor, characters, doors and chests all
   join; one record per old part, the mix eased to start and end
   gently; the join follows the new movement's frames by part name and
   layout). Daventry runs: Connor's stand ↔ start-walk ↔ walk, the stop
   movements, back, turning on the spot, the goblins' walk / stop /
   react / attack and the wizard's gestures all joined with every part.
   **Found:** Connor's **walk ↔ run** finds no partner: `c_run.kqs`'s
   body is walk's body with about a dozen points numbered otherwise
   (194 of 196 points can be told apart by their texture places, 370 of
   384 triangles the same after renumbering). A tolerant renumbering
   table would be a further step (not planned yet; the user's choice).
4. **J-4: measured and written up.** Frame time with and without; share
   of joins mixed in a Daventry run; FEATURES, README, STATUS; the
   user's look (walk ↔ run, turning on the spot, an attack, a
   character starting and stopping to walk).
   **Written up** (frame time 5.5 ms with and without; Connor's own
   list 83 % of changes fully paired). The user's look (2026-10-25):
   good; the length stays tunable with `smooth join <seconds>`.

Not in this plan: joins for characters whose files don't share a layout
(zombies, spriggans, the wizard, skeletons, orcs); shadows (whole
frames, as now).

### Outside the milestones: kept worlds keep animated objects' state (planned 2026-10-26; done 2026-10-26, steps K-1 to K-3, user-checked 2026-10-27)

**The user's report:** after the bricks puzzle, Daventry → Castle →
Daventry: the bricks are back up in their old place and the stream
(`water`) flows again instead of `blocked`. The kept world (6e-8) keeps
no object state (a known gap there).

**What the original keeps** (`world-change.md` rule 12: each object in
its `.kq` text form with its whole current state; rule 15: loaded again
with those values). Checked in the user's `save10.vol`, whose kept
`Daventry.vol` was made after the bricks [data]:
- `water`: `currAnimName=blocked`, `animPos=0.0625` (file: none, so `stop`);
- `Bricks`: `currAnimName=down`, `animPos=1.0`, place (156652, 303400,
  14562) (file: 303600, 14862: `bricks.cs`' `move Bricks 3 0 -200 -300`),
  `colliderType=65537` (file: 65825, `collisionType Bricks -288`).
On loading, `currAnimName` picks the movement and `animPos` jumps into it
when past the `loop=` start (`objects.md` "Animated objects at load"
rules 3, 4). Our loader does not read `animPos` yet.

**Plan.** Kept in memory as the rest of 6e-8.
- **K-1 (core)** (**done**): for animated objects (`anims`, not characters) and
  scripted objects (`objects`), remember each one's movement name,
  placement and (scripted objects) collision type when added; a
  `kept_states()` gives, for those still in the world whose movement
  name, place or collision type changed since, their movement name,
  phase, place, turn angles and collision type. **Ours:** only changed
  objects are kept (the original keeps every one); an unchanged object
  loads as on a first visit, so nothing else can change by this step (a
  looping object's phase starting again is not something one can see).
  Unit test.
- **K-2 (viewer)** (**done**): `KeptWorld` and `Arrival` carry them; the loader puts
  them into the object's section before reading it (`currAnimName`,
  `animPos`, `colliderType`) and its place and turn into the placement
  (no ground rule applied again: the kept place is already the final
  one); `animPos` read for animated and scripted objects (rule 4: a
  value past the movement's start becomes its phase). Test: the bricks
  run, Daventry → Castle → Daventry: logs show `water` on `blocked`,
  `Bricks` on `down` at (156652, 303400, 14562).
- **K-3** (**done**, user-checked 2026-10-27): docs (FEATURES, STATUS, provenance), the user's look.

Not in this plan: doors, chests (their open/closed state and contents),
characters, hidden switches, items on the ground. They stay fresh on
return, as before.

### Outside the milestones: building session A's Q172 and Q173 answers (planned 2026-10-27; done 2026-10-27, steps P-1, P-2, checked in the logs only)

Session A answered both on 2026-10-27. One commit per step.

1. **P-1: a cut during a camera flight** (Q172, `camera.md` "Camera
   flights and cuts" rules 4 and 6). Today `cutToCamLoc` ends a running
   flight. Instead: the cut is done as now (with the switches as they
   are; a flight has "places" off), but the flight is kept: its count
   and step stay, so its remaining updates add the old step from the
   cut's spot (and the roll step to the cut's roll), and its last update
   switches "places" on and pulls the camera onto the range around the
   **cut's** aim point + 1,400 with the height rule. "Places" then stays
   on, even after a `follow none` during the flight. Check: Dead City's
   Shadow fight (`ShadBat.cs`): the cut at `C_P2SM9`'s end is followed
   by the flight's remaining steps; at `C_P2SM10`'s end the cut is
   pulled out to the range's minimum + 1 with the height rule
   (`traps.log`, `camera.log`).
   **Done** 2026-10-27 (logs only: the last cut is pulled from 795 to
   1,501 along the line, 1,416 across; the flight's 8 remaining steps
   follow the cut at update 240).
2. **P-2: the Paddle's push** (Q173, `pushing.md` rules 11a–11h). A
   template copy keeps its file's class (`KQPaddleObject`). On its
   pushing touch, instead of `Push` to its script, the core runs the
   class's steps as the matching script commands, in the rule's order:
   `handsOff 1`, `setThirdPerson`, Connor to Wait; side A or B (the
   plain side-of-line test along the paddle's facing, "Do not
   reproduce"); `move Connor` to the table's offset (west/east split at
   x = 182,000), turned the paddle's turn ± 1.5708, at the paddle's
   height; `addCamLoc <spot> 1`, `cutToCamLoc <Connor's place> 0`,
   `follow Connor` (ours: `follow` sets both switches on; in normal play
   they are on already); the paddle's type to 0x21 and every live
   `Scary2`–`Scary5` to 0; Connor's Special `padpush.anm` with
   `pushccw` / `pushcw` (or `pushoff` / `pushoff2` when
   `$DeadCity::Paddle::Used` = 3); then `padpush.cs` / `padpush2.cs`
   with `$1` = the paddle's name. Check: put the Paddle on `Scary2`,
   walk into it: Connor placed, the push movement, the tiki sequence of
   rule 11h, and at the end `give paddle`, `handsOff 0`.
   **Done** 2026-10-27 (logs and a unit test: both sides, the last
   pedestal and the laser; `padpush.anm`'s four movements are preloaded
   when the world has a `KQPaddleObject`, since no script names them).

### Outside the milestones: script coverage checklist (planned 2026-10-27)

Goal: a list of everything the game's scripts and object files ask of
the program, and whether we have it, so session A can study it in
batches instead of one cutscene at a time (the user's request,
2026-10-27). Ours (a tool); reads only the game's data and our code.

1. **SC-1: `kq8 script-coverage [--game DIR] [--out FILE]`** (kq8-cli,
   now also using kq8-core). For every world's `kq.vol` (and
   `GAME/Kq`): every `.cs` line's command (the first word; after `if` /
   `else if`, the word after `eval`; control words, `set`, `echo`,
   `test`, `$` words and calls of other scripts left out), the states
   asked of Connor (`KQMonster::setState Connor <state>`), the event
   kinds sent (`sendEvent … <kind>`, also in `.kq` movement cues), the
   calls a script expects from the program (`test $2 == <word>`), and
   the `classType` of every `.kq` section; with counts per world and one
   example file each. **Status** of commands and Connor's states: each
   is run once, as a one-line script with a real line from the data, in
   an empty `Active`; the log says `ERROR unknown command` → *missing*,
   `stub (later milestone` → *stub*, otherwise *built* (built can still
   be partial or a stand-in). Classes, event kinds and script calls:
   *named in our code* if the exact word appears quoted in `crates/`,
   else *not named* (a hint only). Commands that look like loading
   hints are marked "loading hint? (to confirm by A)".
   Start-up scripts (`newWorld.cs` and the scripts it names) are read
   by our world loader, which acts on a few commands and counts the
   rest: a command used only there is marked *start-up only*.
   **Done** 2026-10-27 (0.4 s for all 12 worlds and `GAME/Kq`).
2. **SC-2: `docs/SCRIPT-COVERAGE.md`**, the tool's output, plus a short
   hand-written proposal of study batches for session A (by world in
   game order, and by kind).
   **Done** 2026-10-27. The batches (each one session A prompt; A
   first checks which items a note already covers; B builds a batch
   in one go and runs the tool again):
   - **Batch 1, everywhere:** the script language's gaps (`inc`,
     `setcat`; are command names case-blind, e.g.
     `KQMonster::clearstateChangeNotify`; what an unknown word or a
     `;` line does), the loading hints (`lockShape`, `preloadShape`,
     `purgeResource(s)`, `lockInterior`, `preloadResource(s)`,
     `loadAnim`, `activatePersistMgr`, `KQGame::letCatchUp`,
     `stopHelp`: anything visible?), and every world's `world.cs`
     (`newSky`, `resetHazeColor`, `blackOut`, `loadPalette`,
     `KQGame::selectScreen`, `allowShadows`, the `Load` / `Preload`
     calls; classes `KQEnvInfo`, `KQCamMover`, `KQHazer`).
   - **Batch 2, Dead City** (where the user plays now): Q174 (the
     death hall: `Tile`, `tileExit`, `deadHallTeleport`), `Scales`
     and `matchHeights`, `KQMoveEvent` and `KQAttackEvent` on
     objects, `KQObject::changeBmp`, `lightOnFire`, `terAnimSwitch`,
     `KQMonster::add`, `walkSlope`, `setReactPercent`,
     `setSpecialReact`, `KQConner::setRequiredWeaponMode`,
     `KQCamera::setCamRelConner`, `invClick`, `ConnorCollision`,
     `Lookup`; classes `KQCollider`, `KQSpiriTrap`, `RiverControl`,
     `KQDeath`, `KQTowerSkeleton`, `KQWeepBolt`; Connor's
     `ThrowRock`.
   - **Then one batch per world in game order** (Swamp, Gnome,
     Barren, IceWorld and Snowexit, the temples), each the world's
     rows not yet built in the checklist, run again first.
   - **Last:** the end game and screens (`playAvi`, `doCredits`,
     `killGame`, `checkSave`, Connor's `Die` state, the menu screen
     classes), with the menus and saving (postponed).

### Outside the milestones: script coverage batch 2, Dead City (planned 2026-10-30)

Built from session A's 2026-10-28 notes (MODLOG "Study (A): script
coverage batch 2"). The death hall first (the user is blocked on it),
then the smaller commands, then the larger classes. One commit per step;
each step logs its numbers to `kq8-artifacts/logs/`.

1. **D-1: `KQMoveEvent` on objects** (`objects.md` "Loops that move the
   whole object" rule 3). An event `KQMoveEvent <flags> x y z rx ry rz
   [extra]` to an object is run as `move <object> <flags> x y z rx ry
   rz` (the same flag bits: 1 = add the position on world axes, 2 =
   combine the turn); the 8th number is ignored. Check: a death-hall
   stone's height stays level over many bob cycles (`doors.log`).
   **Done** 2026-10-30 (logs and a unit test; a relative move from the
   object's own cue is not applied, a stand-in: Q176).
2. **D-2: `tileExit` and `deadHallTeleport`** (`tile-puzzle.md` rules
   21, 22). `tileExit 0|1` sets the tile state's exit switch (1 also
   puts Connor in Wait); usage line otherwise. `deadHallTeleport <from>
   <to>` moves Connor and the camera by `to` − `from` (positions only)
   and works out near/far again at once; the 0.5 s notice is not done
   (open question 2). Check: `dhalltrp.cs` Cue 1 and `ddoor4.cs` Cue 5
   move Connor by the halls' offset (`connor.log`, `camera.log`).
   **Done** 2026-10-30 (logs: offset (55,043, 39,207, 1,920) for
   Connor and the camera; `tileExit` waits for D-4's state).
3. **D-3: the `Tile` state's rules, core** (`tile-puzzle.md` rules
   3–15, kept as data per "Do not reproduce"): new
   `kq8-core/src/tile_puzzle.rs`: the stone table (looked up by name,
   missing ones skipped and logged), Connor's spot (rule 6), the jump
   target (rule 9), straight / diagonal, the landing outcome (rule 12),
   the order table (rule 13). Unit tests.
   **Done** 2026-10-30 (5 unit tests).
4. **D-4: the `Tile` state in the viewer** (rules 7–15, 18–20):
   entering (`away` / `stop`), the keys (turn on the spot; one jump per
   press of forward or back; walking only south of the area), the turn
   to the target then the jump movement, the landing check, the
   teleports (`teleportdown`, the move, a short camera flight,
   `teleportup`), the start-strip door click, the lines, the refusal of
   other states and of the weapon swap while the exit switch is off.
   **Done** 2026-10-30 (logs: a full D-E-A-T-H solve, a wrong stone and
   the way out run by script; north jumps can't climb the 500 between
   rows, Q177). Also: script-loaded animated copies now get a solid box.
5. **D-5: the lit stone** (rule 10, `object-lighting.md` rule 10): the
   target stone drawn at full brightness.
   **Done** 2026-10-30 (logs only: per-part material copies with smooth
   lighting switched to none).
6. **D-6: `KQObject::changeBmp`** (`characters.md` rule 4a): the object's
   own copy of its textures, swapped by original name; `normal` back.
   Check: the Reveal potion in the hall swaps the five letters.
   How (2026-10-30): core keeps each object's one remembered pair (rule
   4a: only the last pair), as `dither` keeps its mode; the viewer's
   animated objects (the stones are animated copies) keep their
   materials' original texture names, put their own pictures back when
   the pair changes, then show `new` wherever the original name is
   `old`. The `new` pictures are read at load from the world's
   `changeBmp` lines. Still objects, doors and characters: logged, not
   drawn yet (no world needs them for the death hall).
   **Done** 2026-10-30 (logs and unit tests). Also: a reveal object
   prepared for a script's `loadKQ` (`tileshow`) now gets Clarity's
   calls once it is in the world.
7. **D-7: the small commands**: `KQMonster::setReactPercent`,
   `setSpecialReact` (`fighting.md` rule 23), `KQConner::setRequiredWeaponMode`
   (`ranged-weapons.md` rule 9), `invClick` (`inventory.md` rule 10),
   `KQObject::lightOnFire` (`object-lighting.md` rule 37: kept, logged),
   `KQCamera::setCamRelConner` / `setCamRelObj` (`camera.md`),
   `KQMonster::walkSlope` (`character-movement.md`), `KQMonster::add`
   (`characters.md` 4: logged as read).
   **Done** 2026-10-30 except `KQMonster::add` (it adds monsters while
   playing: its own step later). Also Connor's own flinch percent 0.5.
   Logs and a unit test.
8. **D-8: `matchHeights` and `terAnimSwitch`** (`terrain.md`,
   `emitters.md`): the blood drains after the scales. Two commits
   (planned 2026-10-31):
   - **D-8a: `terAnimSwitch <animator> [flag]`** (`emitters.md`
     "`terAnimSwitch`"). Core: a ground animator keeps its second cycle
     (`materialIndexII…`) and swaps the two when both are non-empty; a
     next step past the new cycle's end goes to 0; with a flag, step 0
     and repeat = the flag (the original's misread flag is not copied);
     it never starts or stops the animator. The script command becomes a
     request; the viewer swaps the named animator and preloads the
     second cycle's textures for its squares. Check: Dead City
     `ground_anim.log`, `Blood1`–`5` show material 161 from their next
     change after `scale.cs` Cue 1.
   - **D-8b: `matchHeights minX minY maxX maxY frames`** (`terrain.md`
     "`matchHeights`"). Core: a drain over the grid corners of the
     rectangle (column = x ÷ square size, whole numbers, max not
     included), spread evenly over `frames` updates, ending exactly on
     the floor grid; at most 32 at once. The viewer steps the drains on
     the 15-per-second update, writes the live terrain (`GroundLookup`,
     so water depth and the camera see it) and lowers the drawn ground
     and animated squares there in place. Check: `ground_drain.log`, the
     surface height at a point in each rectangle before and one update
     after the call equals the floor.
     Not built: pausing the animated height cycle (`heightBMP2`–`4`, not
     drawn by us and not used in Dead City); remembering drains for
     saved games (no saving yet). Steps of more than one update round
     to whole pixel values (only `frames` 1 is used in the data).
   **Done** 2026-10-31, D-8a and D-8b (logs and unit tests; run with the
   script lines as `--command`, since the scales object is D-10).
9. **D-9: the `Lookup` call and spirit traps** (`traps.md` 15a,
   "Spirit traps"). Two commits (planned 2026-10-31):
   - **D-9a: `Lookup`.** A trap's `lookupCall=1` is read. When a trap
     enters the world (at the start after its `Init`, or by `loadKQ`),
     it posts itself an internal "lookup" event at delay 0 through the
     event queue (a trap being loaded gets it once it is handed over,
     like any held event); on arrival a trap with `lookupCall=1` and a
     script runs `<trap> Lookup`. Check: Dead City `doors.log`,
     `trptrp12`–`15` run `Lookup`, then their Cue 1 0.1 s later.
   - **D-9b: spirit traps** (`KQSpiriTrap`): loaded as traps with their
     `damage`; Cue 1 = a spirit is there, Cue 0 = gone, Cue 2 ignored;
     Connor entering first while a spirit is there, or Cue 1 while he
     is inside: health − damage × maximum, not below 1 % of maximum,
     and a 1-point flinch hit. The user's choice on the "possible
     original bug" (the data never sends Cue 0): Cue 2 counts as left.
   **Done** 2026-10-31, D-9a and D-9b (logs and unit tests; the drain's
   whole numbers are a stand-in until Q188).
10. **D-10: `ConnorCollision`** (`connor-collision.md`), then **the
    `Scales` state** (`tile-puzzle.md` rules 23–27). Planned 2026-10-31:
    - **D-10a: `ConnorCollision` from Connor's own moves** (rules 7–10).
      `conCollisionAction` is read; Connor's scene notes every object
      contact as it is tested, in every pass; after his move each such
      object with a script, `conCollisionAction` ≠ 0 and its mask
      covering 4 runs `ConnorCollision <n>`, n from the surface
      direction (1 up … 6 down), at most once per direction until 0.2 s
      without a touch in that direction. Ours: run right after his move
      (the note: mid-move), as the scripted `Push`. Not built: an object
      moving into Connor (Gnome's rolling rocks, M6). Check: Daventry
      waterfall (one line, no repeat while pressing on), Dead City
      `heart` (`$3 == 1`: landing on top).
    - **D-10b: the scales.** Blocked: `scale`, `scalelt`, `scalert`
      are not loaded (their `shapeName` files are not in the data;
      Q189) and Connor's movement during `onscale2` is open
      (`tile-puzzle.md` open question 3).
**Fixes after the user's check of D-8 to D-11a (2026-10-31):**

- **J-1 (not fixed, written up): `move` on the Sylph does nothing.**
  `trptrp12.cs` Cue 1 (update 3) runs `move Sylph 0 0 0 0` (she should
  leave the well while a plate is down; `worldvar.cs` starts all four
  down). She is a `KQMonster` with a still model (`sylfstop.kqs`): not in
  the core's animated list (`anim_index` finds nothing, so the core hands
  the move to the viewer), and the viewer finds no object box for her
  (her collider switch-off saved 0 boxes). Tried: (1) the viewer's
  still-object path, (2) taking the place from the switched-off boxes:
  both find nothing. Next: find which list draws a still-model
  `KQMonster` and move her there (her drawing, click box and cylinder).
  **Cause found (2026-10-31):** the loader reads an object's movements
  only when it has no `shapeName`; the Sylph's file names
  `shapeName=sylfstop.kqs` beside `animFile=sylph.anm`, so she was
  loaded as a still model and never became a character. `characters.md`
  rule 6 (traced): "There is no separate shape key for characters".
  **Fix:** a character whose `animFile` list loads ignores `shapeName`
  (the Sylph; Barren's `witchdoc` is the only other one). Then `move`
  reaches her as any character. Check: `traps.log` `move Sylph 0 …`
  applied at update 2; `viewer.log` "animated … [Sylph]".
  **Done** 2026-10-31 (logs; Barren's `Witchdr` fixed too).
- **Not a bug:** D-8's test command paired the wrong rectangle and
  animator; the full scene's commands drain every blood square.
- **Asked (Q191):** the River of Death's liquid damage (only the trap
  boxes kill now).

**K: `KQMonster::add` while playing (2026-10-31; first try undone,
waiting for the user).** All 16 uses are in Dead City's scripts
(`ratkarma`, `skarma`, `snkarma`, `weeper`, `weeperup`) and all are
**respawns**: "if `rat1` no longer exists, `KQMonster::add rat1 …`".
The same names (`rat1`–`rat8`, `spiritW`, …) are already placed by the
world's monster list at the start, and a script can run again after each
kill.
- **Dead end (tried, undone):** preparing one hidden copy per name at the
  start (as a `loadKQ` object) and taking the name off the known list.
  It hid the real `rat1` of the monster list (`exist rat1` said no at the
  start) and allows only one respawn.
- **What it needs:** a character template per monster type (model,
  movement list, character keys), built at the start for the types the
  scripts add; each add makes a **new** character from it with the line's
  values (`characters.md` rule 4: renamed, position and heading of the
  line, `@` = the type's value), as a monster-list line does; the viewer
  draws it and gives it its cylinder and click box. Our copies loaded
  while playing (M5 5d-3) only cover still and plain animated objects,
  so this is a new kind of copy: characters made while playing.
- **Plan (2026-10-31, the user's go-ahead after T-4a):** one prototype
  per `KQMonster::add` line, copied on every add:
  - **K-1 (loader):** each line of the world's scripts (its words joined
    with tabs, rule 3) is built hidden like a list line, but under its
    own **prototype name** `<name>@add` (never a live name, so the list's
    `rat1` stays as it is), with the line's values.
  - **K-2 (core):** `KQMonster::add <name> …`: a live `<name>` refuses it
    (the original's fatal error: logged); otherwise the prototype's
    character is **copied** under `<name>` (live, its click box, a
    speaker, `Init`), every time the line runs. The viewer is asked to
    draw it.
  - **K-3 (viewer):** the copy is drawn from the prototype's recipe (as
    5d-4's animated copies) and counts for the draw distance, so its AI
    runs; its cylinder comes from core's character list as for any
    character.
  - Check: kill `rat1` (console `kill rat1`), run `ratkarma.cs`'s line:
    a new `rat1` at (1000, 1000) on the ground, drawn, walking.
  **Done** 2026-10-31 (logs; as built the prototype lives in the viewer:
  the core asks for a copy, the viewer hands it over and draws it).

**T: the tower skeleton (`KQTowerSkeleton`, `fighting.md` section 7a;
planned 2026-10-31, the user's choice before K).** Dead City's
`skeltowr.kq` (at (185,481, 124,053, 9,814), on the tower). One commit
per step:
- **T-1: it is a character.** `KQTowerSkeleton` joins the character
  classes (it was a marker: "no model"), so it is drawn, clickable and
  fights by the ordinary rules for now. Its keys are read (`realAlarm`,
  `stunPause`, `reactPause`, `moveTime`, `timeToRun`); on entering the
  world its alarm radius is 0 and `timeToRun` = now + 5 s (kept only);
  Cue 201 sets the alarm radius to `realAlarm`. Check: `characters.log`
  "[Skeltowr] … KQTowerSkeleton", alarm radius 0, then 5,000 after a
  `sendEvent 0 Skeltowr KQCueEvent 201 0`.
- **T-1b: `PreBirth`** (`characters.md` rule 16, found running T-2):
  the skeleton's list has `birth` and `prebirth`; with `PreBirth` a
  creature in Birth loops `prebirth` visibly (not hidden underground)
  and rises the same way. Ours had only the hidden case, so it stayed in
  Birth for good. Check: `characters.log` "'prebirth' loops until it
  rises", then "rises (rule 30)".
- **T-2: standing and moving** (7a "Standing", "Moving"): the ground
  probes (1,000 ahead before moving or while moving; 400 behind during
  `reactback`), `moveTime`, no leash, no attack while Connor is on a
  rope, stop at reach, run after Connor when hit.
- **T-2b: play-once movements move characters** (the user's check of
  T-2, 2026-10-31: its `reactback` steps it back on screen, then it is
  back where it stood, so it can never be pushed off the tower).
  `character-movement.md` rule 1: a character moves only by the steps of
  the movement it is playing, as Connor; `objects.md` rule 6a: each
  update adds the steps of every frame it enters. Ours did that for
  repeating movements only, and drew a play-once movement's steps on top
  of a place that never moved. Now a character's play-once movement adds
  the steps of the frames entered (backwards: taken off) to its mover,
  and its drawing no longer adds them. Affects every character's
  play-once movement with steps (attacks, deaths). Check: `characters.log`
  the skeleton's place before and after `reactback` (`skcmrcbk.kqs`).
- **T-3: the fall** (7a "Dying"): `teeter`, the camera from below,
  `die`, `die2`, `fallend`, the drop of its chain mail (`chainmal.cs`),
  Cue 50 twice, then the ordinary finish.
  T-3 as built (2026-10-31): the fall starts where T-2's probe finds no
  ground behind it (instead of the stand-in death); the ground height
  2,000 behind it is measured then (the AI step has the terrain). Each
  stage's end starts the next (`teeter` → `die` → `die2` → `fallend`);
  its camera, Connor and line commands run as script commands. **Our
  readings** (logged): "behind" = its own +Y, "its side" = its own +X;
  the first shot looks at the point 0.9 of the way from the camera to
  it; the second Cue 50 brings the camera back with `follow Connor`.
- **T-4a (built 2026-10-31, the user's choice: the lines now, the rest
  after Q195):** a `StateChange` from Connor to the skeleton (it has no
  script) is handled by the program: the first time his state becomes
  the rope (4096): controls off, it says 16/0/18; when its line ends,
  controls on and `KQMusic::push mtower.aud` (ours: the push; the trap's
  `Off` pops it). A weapon swap (32) that ends with a ranged weapon
  ready: 16/0/102 (ours: "readies" read as the swap's end). Not built:
  the greeting's camera on it (Q195 c).
- **T-4: what it hears and says**: the greeting the first time Connor
  climbs a rope (controls off, camera on it, line 16/0/18, then the
  music `mtower.aud`), the line when he readies a ranged weapon
  (16/0/102), Cue 50's first line (16/12/22) and second (camera behind
  Connor, the fight starts).

11. **D-11 and later**: `ThrowRock` (`ranged-weapons.md` 8),
    `KQWeepBolt` (9), `RiverControl` (`objects.md`), `KQDeath`'s mouth
    movements (`talking.md` 18a), `KQAttackEvent` on objects
    (`sound.md` 41). `KQTowerSkeleton` waits for Q175.

**Fixes after the user's check of D-1 to D-5 (2026-10-30)**, one commit
each, before D-6:

- **F-1: doors moved by a start-up script.** `newWorld.cs` loads the
  second hall's doors (`ltddoor3/4`, `rtddoor3/4`, and the far hall's
  `ltddoor5/6`, `rtddoor5/6`) at the hall's place and then `move`s them
  by fixed offsets. The move changed only the name's remembered place,
  not the door, so every pair stood in the hall's middle. A door now
  records its index so a `move` reaches its placement (`objects.md`
  Q20 d, as for other models). Check: `viewer.log` "doors: [ltddoor4]
  at (240510, 117979, …) dirZ 3.14".
- **F-2: Death's trap armed at the landing on H** (`tile-puzzle.md`
  rule 13): the exit switch and `DeadCity::Azriel::TrapOn` are set when
  he lands on H, before `teleportdown`; only `Wait` waits for
  `teleportup`. They were set after `teleportup`, so `azrieltp`'s `On`
  (when he is put inside it) found the variable still false. Check:
  `traps.log` "azrieltp On", and `azrieltp.cs` runs.
- **F-3: gravity off during a tile jump** (`connor-physics.md` "Jumping"
  rules 3 and 5: the tile jumps end like a jump, gravity back on and
  the steps back to 325). Gravity off and steps 0 while the jump
  movement plays, back on when it ends; no Jump state (a tile jump
  ends in `stop`, not a fall). A reading, not said outright in
  `tile-puzzle.md`: added to Q177. Check: `connor.log` z rises during
  `tilejump1`, and a north jump lands on the stone.
- **Not built, asked:** the camera flight after a teleport looks too
  fast to the user (0.5 s stand-in, `tile-puzzle.md` open question 4):
  Q178.

F-1 to F-3 **done** 2026-10-30. Found while checking F-2 (Death's room,
`azrieltp.cs`), planned next:

- **F-4: Death as a character** (`talking.md` rule 18a: "otherwise an
  ordinary character"): `classType=KQDeath` loaded like `KQMonster`
  (he is skipped now: "no model (uses an .anm file)"), so he is drawn
  and `KQMonster::speak Death …` works; his mouth shapes 0–7 play the
  movements `rest`, `f`, `m`, `r`, `w`, `ih`, `ah`, `e`. (Was D-11.)
  **Done** 2026-10-30 (logs and a unit test: the whole scene runs to
  Connor's teleport out; the end of a line and codes above 7: Q179).
- **F-5: `flyToCamLoc x y z seconds endRoll`** (`camera.md` rule 4): the
  fifth number accepted (`azrieltp.cs` Cue 2 is refused now).
  **Done** 2026-10-30: the five-number form was already read; the
  refusal came from `-.6` failing our number check (`test`'s rule).
  The camera commands now take any whole number word (ours, Q180).
- **F-6: named copies loaded while playing** (`azrieltp.cs`: six
  torches and flames, `loadKQ trch04ns.kq torchrd.1a x y z`): "no
  template", not made. Look at why these files are not kept as
  templates.
  **Done** 2026-10-30: `permwrld.cs` loads the same files at the start
  (the lighthouse torches), so they never reached the unused pass that
  keeps templates. Now a file the start-up scripts load with no place
  of its own, and that a script run while playing also loads, gets its
  first placement as the template (6 files in Dead City, none in
  Daventry); an animated one takes the player and recipe its live object
  was built with.
- Then D-6 (`changeBmp`: the Reveal potion on the letters).

**Fixes after the user's check of F-4 to D-6 (2026-10-30)**, one commit
each:

- **G-1: the Tile state puts the weapon away for good** (`tile-puzzle.md`
  rules 7, 18, 20). The state played `away` on Connor only; the game's
  own ready weapon (which the bottom bar shows) stayed the axe, so the
  next update readied it again at once. The state now empties it
  (`WorldState::put_weapon_away`). Every weapon request in the state is
  refused, bottom-bar slot clicks too (only Delete and Alt were); keys
  and slots get his line 0/0/37/23, a script's none. On entering with a
  weapon out he says that line too: **the user's check in the
  original**, not in the notes (Q181). Check: `fight.log` "put away by
  the state", `connor.log` "the set switches now (None, none)",
  `talk.log` 0 0 37 23 at the entry and at each refused request.
- **G-2: the camera's roll is drawn** (`camera.md` rules 3–4). The roll
  was worked out and logged but never drawn. Now the drawn camera turns
  about its line of sight, blended between updates like its place.
  Which way: the user's check (−0.6 turns the picture anticlockwise);
  asked in Q182 with the size (the user saw about 45°, −0.6 is 34°).
- **G-3: copies move their collider** (`objects.md` "Loops that move the
  whole object" rule 1: the steps move the object "through its mover,
  so its collision box goes with it"). A copy loaded while playing had
  its collider switched off for this (from 5d-4, before copies had
  colliders), so the stones bobbed but their boxes did not, and Connor
  stood still. The box is placed from core's place for the object.
  (Stones whose shape has no `BOUNDS.KQ` entry, `notile2.kqs`,
  `tilem.kqs`, …, have no box, as in the original: `connor-physics.md`.)
  Check: Connor's z on a stone goes up and down 115 every 2 s.
- **G-4: an object loaded while playing starts its movement afresh**
  (`objects.md` "Where a world's objects come from" rule 6). An unused
  object's own player kept playing from the world's start, so the key's
  play-once spin (`keycycle.kq` `stop`) had ended long before Death's
  `loadKQ keycycle.kq`, and no end came to start `gone`. The player as
  built at load is kept and handed over. Check: `doors.log` "keycycle:
  movement 'gone' ended", "INVITEM_KeyToDeathMaze 0 -> 1", "deleteObject
  keycycle".
- **G-5: the roll turns the other way.** The user's check of G-2: the
  picture turned the opposite way to the original's. The drawn camera
  now turns by minus the roll. Still asked in Q182 (sign and size).

**Fixes after the user's check of 2026-10-30 (not the death hall)**, one
commit each:

- **H-1: Connor wears the armour he picked up.** His stats changed but
  his model kept his starting clothes. `Connor.kq`'s `ConnerSkinList`
  has one body picture per combination of worn items (item N = bit 2^N:
  gloves 1, boots 2, leather armour 4, …); the potion code already
  reads it for Strength and the faces. Now his body skin is the entry
  for the armour applied to him; a missing combination takes the entry
  with most of the bits (as the face list, "Do not reproduce" 3: ours
  for this list); Strength's entry wins. Every picture of the list this
  world has is loaded at the start (36 in Daventry). Check:
  `items.log` "skin list bits … body skin drawn as …". Asked in Q184.
- **H-2: no jump forward when running out of deep water.** `waterrun`
  hands over to `run` at phase 1.000000 (the only transition in the
  game that ends at 1). Our step code read phase 1 of a repeating loop
  as frame 0 but then counted every frame to the end, so the first
  update of `run` stepped a whole run loop (2,558 units). A repeating
  loop entered at phase 1 now starts at 0, the same point of the loop.
  Check: `connor.log` around "waterrunrun ended": no step above ~200.
- **H-3: monsters put back home again and again.** Ours follows
  `character-movement.md` rule 21 (put back home when it goes off,
  27,000 from Connor in Daventry, and he is more than twice its alarm
  radius away). The user sees a monster run off, reappear at home, run
  off again forever; the original doesn't. Not built: asked in Q185
  with the user's guess (it stops where it is and wakes when he comes
  back).

**Applying session A's answers Q176–Q181 (2026-10-31)**, one commit
each. Q182 and Q183 confirm what we do (no change); Q175 (the tower
skeleton's own states) is a new feature, left for its own step.

- **I-1 (Q177): tile jumps keep step up / down 325.** `tile-puzzle.md`
  rule 11: when the jump movement starts, gravity and keep-on-ground go
  off; step up / down stay 325; both come back on when it ends, before
  the landing check. Ours set the steps to 0 (F-3), so a north jump
  fell 25 short. Check: the north jump `tile46` → `tile56` ends on the
  stone's top (z about 5,621).
- **I-2 (Q176): the stones' bob counts the wrap step.** `objects.md`
  rule 6a, `tile-puzzle.md` rule 16: a cycle's steps include the last
  frame's step again when it wraps to frame 0, so a cycle leaves +2.368
  (letters) / −2.368 (blank) and the end-of-cycle cue cancels it to
  +0.011 / +0.006. Find where our loader's sum leaves it out. Check: a
  stone's z at the same point of its bob, cycle after cycle.
  **Not built, the user's choice (2026-10-31):** the drift (about 18
  units an hour) is irrelevant and most likely unintended; copying it
  would mean every animated object adding its steps up across cycles.
  Ours draws a loop's pose from its phase, so the stones stay level and
  their own relative `KQMoveEvent` cue is not applied (`active.rs`).
- **I-3 (Q178): the teleport camera flight.** Rule 13: a `flyToCamLoc`
  with no time (distance ÷ 5,000 per second), started when
  `teleportdown` ends (as now), replacing our 0.5 s stand-in. Check:
  `camera.log` flight N = whole part of (distance ÷ 5,000 × 15) + 1.
- **I-4 (Q178): the camera's hold switch.** Rule 7a: on from entering
  until a `teleportdown` ends, off during the flight, on again when the
  flight ends; while on, the following camera keeps its height and isn't
  aimed up or down at Connor. Replaces our "follow again" after each
  teleport.
- **I-5 (Q181): every weapon request in the Tile state says the line.**
  Rule 18: scripts' `setDoMode` and `setRequiredWeaponMode` too (ours:
  silent); Alt with empty hands does nothing, silently; the line on
  entering only with a weapon drawn (as G-1). Rule 8: the Jump key
  (Insert) starts a forward jump as the forward key does, ignored while
  a jump, landing or teleport is under way.
- **I-6 (Q179): Death's mouth.** `talking.md` rule 18a: 0 and 16 start
  `rest`, 1–7 their shapes, an equal code starts it again, nothing at
  the end of a line, codes 8–15 and above 16 do nothing (logged).
- **I-7 (Q180): how the camera commands read numbers.** `camera.md`
  rule 4b: C `atof` (`-.6`, `5.`, a word with no number = 0); exact
  word counts for the roll (cut 4, fly 5); `addCamLoc`'s list word as a
  whole number.

**U: building session A's answers Q184–Q196 (planned 2026-11-01).** The
fixes first (things built wrong), then what the answers unblock. One
commit per step; each logs its numbers to `kq8-artifacts/logs/`.

- **U-1 (Q196): the tower skeleton's fall order.** `fighting.md` 7a
  "Dying" steps 3–5 as corrected: `teeter`, `die`, **`fallend`, `die2`**.
  After `die`: G = the ground point 2,000 behind it; camera G + (3,000
  side, 0, 2,000 up), looking at G; moved 600 behind, at the camera
  spot's height + 3,000; `fallend`. After `fallend`: moved 1,400 behind
  and down to the ground there; drops its items; `die2`. After `die2`:
  hidden (not drawn, not solid); Cue 50 3 s later.
  **Done** 2026-11-01 (logs; the viewer now tracks every character's
  shown / hidden, not only those loaded underground).
- **U-2 (Q195): Cue 201 and the greeting's camera.** The end of any
  camera flight sends Cue 201 to Connor, who passes it to his
  state-change list (not in a `Tile` state). The greeting: third person,
  controls off, `Stop`, camera place remembered, cut to the skeleton +
  (0, −500, 1,200) in its axes looking at it; at the line's end a
  `flyToCamLoc` back with no time, music 0.2 s later. Cue 201 after the
  greeting: camera follows Connor, controls on, alarm radius
  `realAlarm`, 2000/16/0/98 if Connor is invisible. The second Cue 50:
  camera cut to Connor + (0, −5,000, 1,000) in his axes, then follow.
  **Done** 2026-11-01 (logs and unit tests). As built: the viewer runs
  the flights, so it tells the core where the camera is each update and
  how many flights ended; the Cue 201 comes in the next update (ours).
  The greeting's cut and the second Cue 50's are `move KQCamera` lines
  with a fixed view, the flight back an `addCamLoc` + `flyToCamLoc`
  aimed at the skeleton. With the camera's place unknown (unit tests) the
  controls come back at the line's end (ours). Not built: the music's
  second notice at the second Cue 50 (inferred in the note). Asked:
  Q197 (in front of Connor or behind).
- **U-3 (Q185): far characters and animated objects are frozen.**
  `object-lighting.md` rule 37, `character-movement.md` rule 21: only
  near ones are updated (animation, state, sight, mover); far ones are
  drawn in their last pose and not solid; off = the reset home as now.
  Files with `groupsActive3DFar` 1089 (0x441) keep ticking when far.
  **Done** 2026-11-01 (logs). As built: the draw-distance pass marks
  animated objects and characters (`DistanceTest::animated`); with the
  tick bit 0x1 added to their near set, those without it this frame are
  "frozen" and the core is handed their names (`WorldState::frozen`):
  no animation, state, AI or mover step for them, in the core and in the
  viewer's own players. Objects with no distance test are never frozen.
  Doors and chests are left as they were (rule 37 names only animated
  objects and characters). Off animated objects freeze too (rule 37:
  off = `groupsAlways` only).
- **U-4 (Q188): the spirit drain in whole numbers.** `traps.md`: loss =
  whole part of (level × damage × 10); floor = whole part of (level ×
  0.1 slightly short) = 0 for levels 1–10; then the ordinary hit (1,
  must react); not "by a character"; the hit part ignored while dying.
  **Done** 2026-11-01 (unit tests). The health change now happens in
  any state (was: nothing while dying or on the rope); the first-hit tip
  needs a character or a projectile for every hit.
- **U-5 (Q190): `KQAttackEvent` on a character** is the ordinary hit
  (`fighting.md` 29a); a kind above 3 dies as Normal (32a "Do not
  reproduce").
  **Done** 2026-11-01 (logs and a unit test). The event's last word
  ("react") is not used on characters (all data uses 0).
- **U-6 (Q192): ground flags follow the square's current material**
  (`water.md`): the water test, footsteps and (U-7) damage read the
  material the square has now, so a drained bed is dry rock.
  **Done** 2026-11-01 (logs). As built: the terrain keeps the flags per
  material; each ground-animator change writes the new flags of its
  squares into the live terrain (`GroundLookup`), which the water test,
  the footsteps and (U-7) the damage read.
- **U-7 (Q191): liquid damage** (`water.md` "Liquid damage").
  **Done** 2026-11-01 for Connor (logs and a unit test). As built: his
  water test after each move records the square's flags, the surface and
  his feet; after his update the core works out the damage (the timer
  from the world's variables: `world.cs` `Init`'s three timers are read
  from its text at load, as `MaxMonsters`), hits him the ordinary way
  without his ouch, and plays `poison<n>.aud` at most every 2.5 s (which
  of the three: a roll, ours). **Not built:** characters and other
  moving objects in liquids (rule 6 "any object"), immunities
  (`addImmunity`, Swamp), objects set on fire (rule 4), the `ontop`
  sinking (rule 6, Barren's lava; the hit is built).
- **U-8 (Q189): the scales.** Animated objects never load `shapeName`
  (`objects.md` 3–5: don't skip them; box from the current movement's
  model, then the object's name); then D-10b, the `Scales` state
  (`tile-puzzle.md` 23–27, 26a).
  - **U-8a done** 2026-11-01 (logs): a `KQAnimObject` with a movement
    list is drawn from its current movement's model and its `shapeName`
    is not used (only that class: the classes built on it are not named
    in the data; ours). The three scales load with the boxes `scale`,
    `scalelt`, `scalert`. Side effect, as the rule says: objects whose
    `shapeName` equals their movement's model were drawn still and now
    play their movements (Daventry's 17 trees `tree16`–`tree20`,
    `girltree`, and `Foam`; Dead City's 11 tower flames, `skstatbs`,
    `skstattp`, `well2`, `sylphwtr`). If a movement lookup fails, the
    `shapeName` is drawn as before (ours).
  - **U-8b:** the `Scales` state. **Done** 2026-11-01 (logs and a unit
    test), viewer `connor_scales.rs`, built like the Tile state: the
    keys turn on the spot; a forward **press** on the floor picks the
    nearest of −1.57 / 2.207 / 0.933 (away: put on the start spot,
    the state left, a walk to (209,500, 49,065); a dish: put on the
    start spot, gravity and keep-on-ground off, `onscale1`, both on,
    `onscale2`, turned 180° and raised 200); on a dish a press turns him
    to −0.933 / −2.207 by his y and plays `offscale1` / `offscale2` the
    same way. Other states and weapon swaps are refused as in Tile.
    `conscale.anm`'s four movements are loaded when a script names the
    state. **Not built** (Q198): the camera's spots; ours: per press,
    the state left before the walk, the turn off a dish at once, its
    state number = Tile's, the tie at heading 1.57 → 2.207.
- **U-9 (Q186): `ThrowRock`** (`ranged-weapons.md` 8, `traps.md` 8a).
  Three commits:
  - **U-9a: `KQMonster::dropItem`** (8f; was a stub): one item from the
    carrier's stack, a new still one (count 1) at the point (z −1 / −2
    the ground), "is not carrying" otherwise. **Done** 2026-11-01 (logs,
    a unit test; ours: an emptied stack leaves the inventory).
  - **U-9b: the rock's flight** (8c, 8d): a bolt with the two-ellipse
    arc, the floor grid / side / top touches, its moves shown to the
    traps (type 1; never leaves), `Die` → `rockHit.cs`.
    **Done** 2026-11-01 (a unit test; no launch in the viewer until
    U-9c). As built: a `Bolt` with a `RockFlight`; the start point is the
    data's fixed hand point of frame 27 (223 ahead, 1,849 up), not read
    from the model per frame; a point (no ball); a touch on a side
    drops it, on a top hits the thing (buildings: no damage) and ends
    it; the floor grid ends it; each move goes to the traps as a type-1
    visitor; at its end `rockHit.cs`'s `dropItem` line is run at the
    landing point (ours: its `getLoc` can't find a bolt). The drop's
    pull is the note's "roughly 8,000" (not sure).
  - **U-9c: the click and the `ThrowRock` state** (8a, 8b). **Done**
    2026-11-01 (logs). As built: a world click with a `Rock` item in
    hand takes the point the click line meets (else the drawn ground,
    else its end); a picked object that accepts the rock within its
    `maxDistance` (to the nearest point of its box) is aimed at and gets
    `ConnorAction` (its script's `setState Connor ThrowRock` uses that
    aim), else he throws at the point. The state (viewer
    `connor_rock.rs`): an automatic turn to the aim, a drawn weapon put
    away (the core empties the ready weapon, as the Tile state), `throw`;
    its `do` cue launches the rock (U-9b); at its end the old mode is
    asked back with the scripts' `setDoMode`. Ours: the turn comes
    before the throw (the note: it "runs on during the state"); a
    script's `ThrowRock` with no rock click aims 2,000 ahead. Dead City's
    plates (`colliderType=0`) are never picked by the click line, so a
    click on one throws at the ground point under the pointer (lands on
    the plate).
- **U-10 (Q193): river controls** (`objects.md` "River controls") — **Done**
  (logs and unit tests, **not played by hand**):
  - Dead City's `newWorld.cs` lines 312–315 load all four
    `RiverControl` files (`rivercon.kq`, `rivercn2.kq`, `rivercn3.kq`,
    `rivercn4.kq`), so all four become live river-dipping boxes (our
    loader follows `newWorld.cs`, whereas `objects.md` rule 6e notes
    only `rivercn2`–`4`). Each is placed at its file's exact position
    (no `keepOnGround`, `Marker` only, no `DistanceTest`), with its
    `BBMin`/`BBMax` box, `stretchDist` (default `1,300`), and
    `acceptsInventory` (`INVITEM_BrokenShield,INVITEM_IronLock`), and
    restores any prior `rusted_one` state across world changes
    (`KeptWorld` / `Arrival`). `load.rs` also preloads `dipLock` and
    `dipShield` from `river.anm` whenever `river.anm` exists (since
    `place_connor` runs before `rivercon*.kq`), and includes
    `INVITEM_RustedBrokenShield` and `INVITEM_RustedLock` in item
    models.
  - Clicking runs no script (`kq8-core` `active.rs` + `weapons.rs`
    `box_hits`): empty-handed queues `2000/(13,14,0,1)`; an unaccepted
    item is ignored (`ClickResult::Refused`, kept in hand); an
    accepted item at distance `>= stretchDist` (`1,300`, to nearest box
    point) queues `0/(0,0,14,1)` (`NOT_CLOSE_ENOUGH`: `"I am not close
    enough."`, kept in hand); an accepted item within reach empties the
    hand (`ClickResult::RiverDip`) and queues `2000/(8,7,16,1)`.
  - On `TalkComplete` of `2000/(8,7,16,1)`: Connor turns (`ConnorAuto`
    `Point`) to `(cx, cy ± 1,300)` (`-1,300` if the box's `locY <= cy`),
    controls lock (`HandsOff 1`), and `Request::Move { who: "KQCamera",
    flags: 0 }` cuts directly to Connor's position + `(200, 3,700,
    1,400)` with view `(-0.2, 0, 3.0)` (keeping `following = true` so
    usual following resumes from there). At +0.5 s `Request::ConnorSpecial`
    plays `AnimList=river.anm,away,AnimListOn,dipShield|dipLock,AnimListOff,out`
    (`ConnorSim::start_special` is fixed so bare names check Connor's
    active weapon set first before falling back to `Conner.anm`). At
    +3.5 s Connor says `2000/(8,7,16,2)`, swaps `BrokenShield` ->
    `RustedBrokenShield` or `IronLock` -> `RustedLock`, and receives
    `+2,000` experience once per box (`rusted_one`). When `out` ends,
    `HandsOff 0` restores controls. Verified by unit test and Dead City
    viewer logs (`rivercn2` empty, wrong item, too far `3000.0`, full
    `BrokenShield` dip with `CORRODE.AUD` and `level 8 -> 9`, and
    `IronLock` + drawn axe using `conaxe.anm/away`); checked in game by
    the user 2026-11-20.
- **U-11 (Q194): the weeper's bolt** (`ranged-weapons.md` 9) — **Done**:
  - Data (`kq8-data` `characters.rs`): parse `nShootOffsets` /
    `shootOffsets0..n` (`<itemType> <x> <y> <z>`) into `CharacterKeys`
    and copy into `FightSettings` (weep monsters have
    `INVITEM_All 0 0 1500` and no `flsh` part in `weepfire.kqs`); add
    `WeepBoltKeys` (`duration`, `suckFile`, `suckEnd`, `suckSound`,
    `fireAnim`, `hurtAnim`, `doneAnim`, `shootOffset`, `hitOffset`) and
    accept `classType=KQWeepBolt` in `ProjectileKeys`.
  - Viewer loading (`load.rs`): keep `PRweeper.kq`'s `shapeName`
    (`weepbolt.kqs`) for `BOUNDS.KQ` collider lookup while spawning the
    flying `Bolt` with `shape: None` (not drawn); insert `suckFile`
    (`lifesuck.kq`) and `suckEnd` (`lifesuk2.kq`) into `load_targets` so
    their zero-place `.kq`s become `Template`s and `AnimSim::recipes`;
    add `"magicReact"` to `CONNOR_MOVEMENTS` (and preload custom
    `hurtAnim` in `special_movements`).
  - Core & viewer (`connor.rs`, `character.rs`, `sound.rs`, `portal.rs`,
    `active.rs`, `fight.rs`, `connor_view.rs`, `door_view.rs`,
    `sound_view.rs`):
    - `WorldState::shoot` falls back to `f.settings.shoot_offsets`
      (matching `ranged_weapon` or `INVITEM_All`) when `meshName` is
      absent.
    - When a flying `KQWeepBolt` hits a character other than its shooter:
      if the target is already in `Special`, the bolt vanishes;
      otherwise `start_weep_drain` spawns `max(1, floor(len / 250) - 2)`
      chain copies (`suckFile`, last piece `suckEnd`) from
      `shooter + (0, 0, shootOffset)` to `target + (0, 0, hitOffset)` at
      `250, 500, ...` units facing along the line (without overwriting
      `$ObjectName`), starts looping `suckSound` (`LIFESUCK.AUD`) via
      `WorldState::loop_sounds` -> `SoundSim`, puts the shooter in
      `Special` (`suck`, held), and puts the target in `Special`
      (`magicReact`) with `special_hold = true` so a one-shot animation
      holds until released (cleared on `Wait`/`Unborn`/`Move`/another
      `Special`/death).
    - Every update (`weep_drains_step`), if `elapsed < duration` and
      both remain alive, `dt` accumulates in a counter; whenever
      `counter > 0.25 s`, it resets to `0` and subtracts `1` health
      (plain change: no roll, no protection, no flinch, no ouch;
      respects `god_mode`; health `< 0` kills via `ConnorDies` /
      `character_dies` without returning the corpse to `Wait`). At end
      (`duration` elapsed, or shooter/target dead or gone): stops
      `suckSound`, deletes the chain pieces, puts a living shooter in
      `Wait` then `Special([doneAnim])` (`suckstop`) with
      `attack_at = now + attack_delay`, and puts a living target in
      `Wait` (`Request::ConnorWait` / `Character::set_state("Wait")`).
  - Verified by `cargo test --workspace` (756 passed) and a scripted
    Dead City viewer run (`--at 170920,152829,0 --frames 1500`:
    `weeper14` fires `Prweeper.kq` using `INVITEM_All (0, 0, 1500)`,
    no bolt mesh spawned, hits at update 33, spawns 6 chain pieces
    `weep_suck_1..6`, loops `LIFESUCK.AUD`, holds Connor in `magicReact`
    and `weeper14` in `suck`, drains plain health `80 -> 69` (`-11`)
    across updates 36..76, stops sound and deletes chain at update 77,
    returns Connor to `Wait` -> `stop` at update 78, plays `suckstop` on
    `weeper14` until update 89, and fires again `3 s` later at update
    122); **checked in game by the user 2026-11-20**.
- Q184 and Q187 confirm what is built (no change), except where U-x
  finds otherwise.

### Viewer helper: bounding boxes for hidden objects (`H` key, 2026-11-20) — **Done**

- **Why:** Pressing `H` previously showed only a 1 m cube at each unmodeled object's origin (`loc`), so triggers (`KQTrap`, `KQSpiriTrap`), river boxes (`RiverControl`), and other invisible boxed objects did not show where their active volume extends.
- **Data (`crates/kq8-viewer/src/load.rs`):** `Marker` now carries `angles: [f32; 3]`, `rotated: bool` (`false` for `KQTrap`/`KQSpiriTrap`, which are never turned per `traps.md` rule 1; `true` for `RiverControl` and other unmodeled `.kq` objects), `bounds: Option<([f32; 3], [f32; 3])>`, `script: Option<String>`, and `kind: MarkerKind`. After world + `GAME/patch` + `GAME/Kq` scripts load, `classify_markers` inspects each `KQTrap` / `KQSpiriTrap`'s script text (`classify_trap_script`, ignoring `#` comments) in priority order:
  1. **Damage / death (`DamageTrap` — red):** `KQSpiriTrap`, or script calling `KQAttackEvent`, `KillConnor`, `KQConner::reduceHealth`, `KQConner::setRelDamage`, or `lightOnFire` / `KQObject::lightOnFire`.
  2. **Rope (`RopeTrap` — orange):** script calling `KQConner::setRope`.
  3. **Portal / teleport (`PortalTrap` — purple):** script putting Connor in `Portal` or `special portal...`.
  4. **Walk / run / camera range (`WalkRunTrap` — soft gray):** `walk_la.cs`, `run_la.cs`, or script calling `KQConner::setRun`.
  5. **Music (`MusicTrap` — blue):** script calling `KQMusic::push` / `KQMusic::pop`.
  6. **Generic trigger (`GenericTrap` — cyan):** all other `KQTrap`s.
  - Non-trap boxes: `RiverControl` uses `ClickBox` (yellow-gold); other boxed unmodeled `.kq` objects use `OtherBox` (green).
- **Rendering (`crates/kq8-viewer/src/terrain_view.rs`):**
  - **Boxed hidden objects** (at least one axis extent `> 1e-3`): drawn using shared unit wireframe (`PrimitiveTopology::LineList`, 12 edges) and, when all 3 extents `> 1e-3`, double-sided translucent fill (`AlphaMode::Blend`, `cull_mode: None`, `fog_enabled: false`) color-coded by `MarkerKind` (`WalkRunTrap` uses softer alpha `0.06` so building zones don't obscure gameplay traps).
  - **Single-point hidden objects** (no `BBMin*`/`BBMax*`, or all 3 extents `<= 1e-3`, such as sound/music/light/emitter/hazer markers and unmodeled `.anm` objects): keep the 1 m cube resting on the point (green, or orange for `.anm`).
  - All marker entities keep `Visibility::Hidden` and `ShownWithH` so `H` toggles them together and world changes despawn them cleanly (`WorldEntity`).
- **Verified:** `cargo test --workspace` (760 passed, including `load::marker_tests::trap_classification_matches_script_purpose_and_priority` and the 3 `terrain_view` tests) and 30-frame viewer runs in Dead City (`113` boxed: `27` damage, `16` rope, `14` portal, `1` walk/run, `12` music, `39` generic, `4` click box + `21` point cubes), Daventry (`54` boxed: `4` damage, `8` rope, `2` portal, `18` walk/run, `4` music, `18` generic + `38` point cubes), and Swamp (`31` boxed: `3` damage, `6` rope, `1` portal, `4` walk/run, `6` music, `11` generic + `64` point cubes); **not checked by eye** (markers start `Visibility::Hidden` until `H` is pressed in play).

---

### Dead City polish (`Q197`, `Q198`) and Batch 1 — Shared / Everywhere (2026-11-20)

Work from `docs/SCRIPT-COVERAGE.md` Batch 1 ("Shared / Everywhere") plus the last two Batch 2 (Dead City) questions, implemented one step (and one commit) at a time from Session A's notes (`docs/behaviour/{script-commands,tile-puzzle,fighting,camera,object-lighting,interface,characters}.md`):

1. **Step B1-1 (`Q197` & `Q198`) — Done:** Added `TILE2` (`16,384`), `TILE3` (`65,536`), `SCALES` (`131,072`), and `FALL` (`262,144`) state numbers; added Dead City Scales' six instant camera cuts, `WAY_OUT` `(209,500, 49,034)`, `handsOff 1` on walk-away, and clearing `remembered` after `onscale2`/`offscale2` (`connor_scales.rs`); queued `KQMusic::pop mtower.aud` (`0.2 s` delay) on the tower skeleton's second `Cue 50` (`active.rs`) and snapped frame 0 after same-tick cut + `KQCamera::follow Connor` (`game_camera.rs`). Verified by `cargo test --workspace` (762 passed) and scripted `DeadCity` viewer runs; **not checked by eye**.
2. **Step B1-2 — Done:** Split unquoted `;` statement separators in start-up script loading (`world_script.rs`), runtime scripts (`script.rs`), and `script-coverage` (fixing `Snowexit/worldinv.cs`'s 11 mushrooms); added `inc`, `setcat` (512-byte cap), and `alias` (max 20 word-0 expansions, `newWorld.cs` aliases forwarded via `load.rs`/`door_view.rs`); added `getConnorFlag`, safe `mouseAction`, `KQGame::selectScreen`, and 14 loading/cache/world-start hint commands in `active.rs`. Verified by `cargo test --workspace` (765 passed) and `Snowexit`/`Daventry` viewer runs; **not played by hand**.
3. **Step B1-3 — Done:** Implemented `allowShadows 0|1` from `world.cs` on world load (`load.rs`, preserving explicit world settings across `Journey` changes) and via live `allowShadows` script command (`active.rs`, `door_view.rs`), hiding plain-object (`shadow_view.rs`) plus Connor and character (`anim_view.rs`) shadow meshes whenever disabled. Verified by `cargo test --workspace` (766 passed) and `CastleD`/`DeadCity` viewer runs; **not checked by eye**.
4. **Step B1-4 — Done:** Implemented `loadAnim` (`active.rs`) in both `.kqs`/`.dts` (`7–13` words) and `.anm` (`4–10` words) forms, spawning `KQAnimOnce` objects with `@` -> `$ObjectName`, synchronous `z == -1/-2` ground snapping, and `prepare_load_anims` template preloading in `load.rs`; removed `loadAnim` from `LOADING_HINTS` (`script_coverage.rs`). Verified by `cargo test --workspace` (767 passed) and `Swamp` viewer run (`swmpgas.kqs`); **not checked by eye**.
5. **Step B1-5 — Done:** Implemented `KQCamera::shake` in core (`camera.rs`: `CameraShake` envelope/waves, `first_person_angles`, `aim_view` support across all `HeadingState` variants; `active.rs`: `Request::CamShake` and `"KQCamera::shake"`) and viewer (`door_view.rs`, `game_camera.rs`: fixed and follow camera modes). Verified by `cargo test --workspace` (769 passed) and `Daventry` viewer run (`--command "KQCamera::shake 2 .02 2 .02 2",10`, 30 `shake` ticks + clean `shake_end` restore); **not checked by eye**.
6. **Step B1-6 — Done:** Implemented `KQHazer` proximity haze zones in core (`hazer.rs`, `active.rs`) and viewer (`load.rs`, `door_view.rs`): 3D `<= radius` entry with `colliderMask & 4`, `[-radius, +radius]` cube stay/exit, 2D XY ramp across `innerRadius.min(radius)..radius` driving `setHaze` (`h` and `1.5 * h`), and `origHazeEdge` restore on cube exit or deletion. Verified by `cargo test --workspace` (773 passed) and `DeadCity` `litehaze` viewer run (`9000 -> 18000 -> 13500 -> 9000`); **not checked by eye**.
7. **Step B1-7 — Done:** Implemented Help popups in core (`help.rs`, `active.rs`, `script.rs`, `connor_inventory.rs`, `fight.rs`, `journey.rs`), data/CLI (`world_script.rs`, `script_coverage.rs`), and viewer (`talk_view.rs`, `load.rs`, `door_view.rs`, `world_build.rs`, `gui_view.rs`): `doPopup <n>` 1.5 s delay / 1.0 s deferrals / 3.0 s cooldown, `notStartingHelp` (`Options.cs` + script command + `< 170` checkbox), `stopHelp` (`0x7f`) muting the 7 built-in beginner tips, `movekeys.kq` `KeyName0..12` `#<n>` -> `500.MSG` placeholder expansion, `38×7` wrapping, `intrface.aud` on open, gameplay pause (`world_build::running`), and the 24-entry F1 Help Book (`<<`, `Close`, `>>`, `0 <-> 23`). Verified by `cargo test --workspace` (777 passed) plus `Daventry` (`doPopup 133` + `F1` help book) and `DeadCity` (`conStart.cs` `stopHelp`) viewer logs; checked visually by user 2026-11-20 with follow-up fixes queued (`B1-F1`).
8. **Step B1-8 — Done:** Regenerated `docs/SCRIPT-COVERAGE.md` (`37 -> 20` distinct missing commands, `0` stubs remaining; `CastleD` now `0`, `Daventry` `2`, `DeadCity` `1`) and updated hand-over docs (`STATUS.md`, `docs/FEATURES.md`, `README.md`, `docs/DESIGN.md`, `MODLOG.md`).

### Batch 1 follow-up fixes (from 2026-11-20 user visual check) — Done

User visual and ear check results (2026-11-20/21): `KQCamera::shake` (`B1-5`) and `allowShadows` (`B1-3`) work as expected; `Snowexit` `;` mushrooms (`B1-2`) spawn (seen out of bounds with the free camera; kept as-is per user). Help popups (`B1-F1`/`B1-F1b`, `button1.aud` confirmed live in game; `Q199` part b still open) and Dead City `litehaze` (`B1-F2`, `H`-key wireframe+rings, live changing haze, and buttons) were **checked by the user in game on 2026-11-21**:

1. **Step B1-F1 — Done (`panels.rs`, `gui_view.rs`, `B1-F1c` in `sound.rs`; `B1-F1`..`B1-F1c` checked by eye and ear live 2026-11-21/22):**
   - **F1 Help Book button order & Portal-style highlight/animation:** reordered the buttons from `[<<, Close, >>]` to **`[Close, <<, >>]`** (`0 = Close`, `1 = <<`, `2 = >>`, matching `IDCTL_POPUP_BTN1..3` left-to-right), added `highlight: usize` (starting at `0 = Close`, preserved across page turns) to `PopupKind::HelpBook`, and matched the `Portal` prompt (`world-change.md` rule 26 / `Q151`): Left/Right arrows move the gold `buyhibtn.pba` highlight across the buttons (clamped `0..=2`), Enter holds/releases the highlighted button (`frame 1`, label shifted `+1, +1`) to activate it (`Close` closes, `<<` prev page, `>>` next page), and mouse clicks press/release the clicked button with `frame 1` of its own picture without moving the gold highlight; background bar/map clicks are ignored while a modal popup is open.
   - **Stone click & sound group 1 (`GAME/SOUND/button1.aud` / `intrface.aud`, `Q199` a & b):** `queue_popup_click` plays `button1.aud` when left-clicking anywhere inside the open popup panel (`HelpNormal`, `HelpBook`, or `Portal` — buttons, checkbox, or background), when pressing Enter, and when moving the highlight with Left/Right arrows; `queue_help_sound` plays `button1.aud` when opening normal/starting-help popups and `intrface.aud` when opening the F1 Help Book (`B1-F1c`). All popup sounds use `Start::menu_one_shot` in `GROUP_MENU` (sound group `1`: governed by `setSfxVol`, unaffected by speech ducking or game pause). User ear checks (2026-11-21 & 2026-11-22) confirmed `button1.aud` / `intrface.aud` and group `1` behavior as described.
   - **Instant show/hide (`Panel::Popup`):** `Panels::set` snaps `Panel::Popup`'s `away` immediately to `0.0` / `1.0` (instead of running the `200 ms` slide timer), so text, buttons, checkbox, and window background appear and disappear together on the same frame.
   - Verified by `cargo test --workspace` (778 passed, including `panels::tests::popup_shows_and_hides_immediately`) and Daventry headless logs (`viewer.log`, `gui.log`, `sound.log`); **checked by the user in game (2026-11-21: visuals/animations verified) and by ear (`button1.aud` confirmed)**.

2. **Step B1-F2 — Done (`active.rs`, `object_light.rs`, `ground_haze.rs`, `building_light.rs`, shaders, `main.rs`, `world_build.rs`, `door_view.rs`, `load.rs`, `terrain_view.rs`; checked by eye 2026-11-21):**
   - **O(1) shared GPU haze buffer (`HazeBuffer`):** moved `haze_start`, `haze_end`, `ground_start`, `visible_distance`, `haze_colour`, and `haze_on` out of per-material uniforms into one persistent 32-byte `ShaderBuffer` (`HazeParams { distances: vec4<f32>, colour_on: vec4<f32> }`) bound at `@binding(8)` in `object_light.wesl`, `@binding(5)` in `ground_haze.wesl`, and `@binding(7)` in `building_light.wesl`. `toggle_haze`, `apply_set_haze`, and `world_build` world changes now update one shared GPU buffer instead of rewriting `4,347`+ materials; removed `ground_haze::follow_haze` and `F8` per-material tracking in `building_light::follow_mode`.
   - **Quiet continuous ramp logging:** added `quiet: bool` to `Request::SetHaze` (`true` for `HazerEvent::Updated`, `false` for `Entered`/`Exited`/`deleteObject` restore/script `setHaze`). Continuous ramp updates log only to `viewer.log` detail and `traps.log` while zone entry/exit and script `setHaze` stay in terminal summaries.
   - **`H`-key `KQHazer` marker (wireframe-only with rings):** added `MarkerKind::HazeZone` and `hazer_radii: Option<(f32, f32)>`. Instead of a solid translucent `300 m` fill cube, `KQHazer` zones draw only wireframes: the `[-radius, +radius]` cube + 3 orthogonal `radius` sphere great circles in bright teal-mint, plus the `innerRadius.min(radius)` horizontal circle and 4 vertical cylinder guide lines spanning cube height in yellow-lime. All other trap/click markers keep their existing wireframe + translucent fill.
   - Verified by `cargo test --workspace` (780 passed, including `haze_buffer_packs_distances_colour_and_flag` and `wireframe_hazer_rings_and_guides_match_line_list_contract`), headless Dead City `litehaze` run (`18000 -> 15750 -> 13500 -> 9000` with zero stdout ramp spam, `1 haze zone`), `Daventry -> DeadCity` `goworld` run (`RESULT: PASS`), and **checked by the user in Dead City on 2026-11-21** (wireframe+rings debug marker, trap bounding boxes, live changing haze, and smooth performance confirmed).

---

### Batch 3 — Swamp (planned 2026-11-21)

Implementing Session A's Batch 3 notes for Swamp (`docs/behaviour/{inventory,script-commands,camera,water,tile-puzzle,ranged-weapons,fighting}.md` and `docs/SCRIPT-COVERAGE.md`), one step and one commit at a time:

1. **Step B3-1: Swamp script commands (`KQConner::pay`, `KQConner::setRelDamage`, `KQMonster::preSpecial`, `setFirstPerson`, `KQConner::addImmunity` + `.kq` `immunities` / `Journey`) — Done (2026-11-21, unit/log-verified only):**
   - `KQConner::pay <itemType> <quantity>`: exact 3 words, `Invinfo.itl` lookup falling back to `INVITEM_<itemType>`, deduct/remove without dropping, `unapply` + empty hand / ready weapon when count hits 0, returns `"1"` when paid else `"0"`.
   - `KQConner::setRelDamage <fraction>`: sets `$CurRelDamage = trunc(-level * 10 * frac)` and `$CurRelHealth = -CurRelDamage`, returns `"0"`.
   - `KQMonster::preSpecial <monsterName>`: marks current movement interruptable (`can_be_cut_short`) and resets cached wanted movement to `"Stop"` on Connor or named character.
   - `setFirstPerson`: global `SetFirstPerson::WasThirdPerson` mirror of `setThirdPerson` (toggle state tracked/logged cleanly while first-person view awaits its own step).
   - `KQConner::addImmunity <mask>` + `.kq` `immunities` key (default `0`) + `Journey::immunities` carry-over across worlds, masking non-immune bits in `Active::connor_liquid` (`256` = swamp immunity).
   - Note: `Swamp/boiloil.cs:4`'s `beep` is a confirmed harmless typo in an unused script (`script-commands.md` rule 5) and is intentionally NOT added.
2. **Step B3-2: `KQSwampTile` class — Done (2026-11-22; live check 2026-11-22: open bugs `2c` and `2d`):**
   - Parse `heightNum` (`0` default; `1..=3` traps, `12..=13` stumps) and `damFactor` (`0.48` default); load all 42 `tile<col><row>` tiles as clickable (`INVITEM_Rock`) objects; preload `swmpgas.kqs` and Reveal textures (`I_gastrp.bmp`, `I_wtowr7.bmp`, `I_trprng.bmp`, `I_trunk.bmp`).
   - Support multi-pair `bmp_swaps` on both animated and static objects (`static_bmp_swap_step`) so Clarity's `Reveal` highlights only the 12 safe tiles (`fiensafe.cs`).
   - 0-damage projectile hit on unsafe tile while `Swamp::Tile::PowerOn` and `Swamp::Tile::SwitchOn` are truthy spawns auto-deleted `swmpgas.kqs` at `+750`/`+1,000`/`+1,250`.
   - Connor collision updates `last_touch` on every touch and, when `> 2.0 s` elapsed on an armed unsafe tile, puffs gas, subtracts `trunc(-level * 10 * damFactor)` health bypassing protection, and sends a 1-damage `Fire` hit.
   - Live check (2026-11-22): rock throws trigger flames, **open bug `2c`** (every tile triggers flames on rock/jump with no safe tile recognized, and Clarity does not highlight the safe tiles), and **open bug `2d`** (flames do not hurt Connor).
3. **Step B3-3: Connor's `Tile2` state + built-in rock throw — Done (2026-11-22; live check 2026-11-22: `Tile2` & `Rtswdoor` cutscene work almost flawlessly; open bug `2e` and note `2b`):**
   - State `16,384` (`Tile2`): 10 × 7 grid putting `tile00..tile56` (`tile<col><row>`) in columns 2–7 and outer row-3 door spots (`46,000`/`48,000` west, `62,000`/`64,000` east), four forbidden edge-move rules blocking empty corners, lit stone highlighting (`unlit_step`), plain `jump` off West/East (`100`/`200`), `fiendoor` `Cue 1` on cells `30/31` and `Rtswdoor` `ConnorAction "do"` on cells `38/39`, allowing `Die` while locked (`tileExit 0`), and built-in rock throw (`handsOff 1` -> `away` -> `throw` with `Prrock.kq` -> `handsOff 0`, staying in `Tile2`).
   - Live check (2026-11-22): `Rtswdoor` (`hmhand`), puzzle cutscene start, and `Tile2` puzzle work almost flawlessly; **open bug `2e`** (the 6 side flaming-arrow towers, 3 per side, none in the center row, are not working); **note `2b`** (clicking `Rtswdoor` plays Connor's hand-slot animation/speech in third person while first-person camera awaits its own step — user to check original later).
4. **Step B3-4: Mandragore (`KQMandragorTree` & `KQMandragorRoot`) — Done (checked by eye in Swamp 2026-11-22):**
   - `Class::MandragorTree` / `Class::MandragorRoot`, default `colliderType = 0x4042` (`ProjImmune`), 0-damage hits sending tree (or parent tree) to `Special laugh`, tree immediate alarm + team alert + solid `mt_dead.kqs` corpse on all hit kinds + `20,000` XP.
   - Roots start visible above ground, snap to `treePos + treeRot * (±600, -1,000, 0)`, repel Connor (`< tooClose 700` -> pushed `repelDist 800` + `Special reactback`), sink on `Die` (`r_sink.kqs`, `rootDownCount += 1`, tree `noTurn` ON) and regrow after `rebirthDelay` (`5 s` L / `4 s` R, `r_appr.kqs`, `noTurn` OFF when `rootDownCount == 0`), or die permanently (`0` XP) when parent tree dies.
   - Live check (2026-11-22): user confirmed projectile laugh, shoulder roots, killing roots, knockback (`reactback`) animation, killing the Mandragore tree, and dead trunk transformation all work as expected.
5. **Step B3-5: Regenerate `docs/SCRIPT-COVERAGE.md` and update hand-over docs — Done (2026-11-22).**
   - Missing commands dropped from `20` to `15`; Swamp has `1 (1)` missing (`beep` in `Swamp/BOILOIL.CS` only), `Tile2` state is `built`, and `KQSwampTile` / `KQMandragorTree` / `KQMandragorRoot` are `named`.
6. **Step B3-F1: Startup `KQObject::setScript` for placed objects (`2c`), god-mode log polish (`2d`), and `Q200` (`2e`) — Done (2026-11-22; safe tiles, rock throws, and flame damage confirmed by eye 2026-11-22):**
   - Extended `set_character_script` in `crates/kq8-viewer/src/load.rs` to update `collision` scripts (mapped from `placed`), `doors`, and `traps` in addition to `monsters` and `animated`, fixing `newWorld.cs` lines 209–220 (`KQObject::setScript tileXX fiensafe.cs`).
   - Updated `Active::connor_touch` in `crates/kq8-core/src/active.rs` so the log explicitly says `damage skipped (god mode on)` (explaining `2d`, where `F3` god mode had been turned on during the user playtest) instead of claiming a health drop occurred.
   - Logged `Q200` in `docs/behaviour/QUESTIONS.md` (answered by Session A 2026-11-22 in `ranged-weapons.md` section 9, rules 34–37).
7. **Step B3-F2: Strip path prefix in `StaticTexture` for Clarity tile highlights — Done (2026-11-22; Clarity tile highlights confirmed by eye 2026-11-22):**
   - Stripped the `vol:<world>/8bit/` prefix in `crates/kq8-viewer/src/terrain_view.rs` (`texture_basename`) so `StaticTexture.original_tex` holds `"GASTRAP.BMP"` instead of `"vol:Swamp/8bit/GASTRAP.BMP"` and matches `reveal_pairs(...)` case-insensitively (`static changeBmp: 24 part(s) swapped, 0 restored` across the 12 safe Swamp tiles).
8. **Step B3-F3: `KQCueEvent 500` object projectile launchers (`Q200`) — Done (2026-11-22; firing, explosions, and damage to Connor confirmed by eye 2026-11-22; wall-impact sound fixed in `B3-F4`):**
   - Parsed `mustReact` into `ProjectileKeys` (`crates/kq8-data/src/characters.rs`), added `ObjectLauncher` loading in `crates/kq8-viewer/src/load.rs` for non-unused non-`Class::of` world objects carrying `projectileFile`, and implemented `WorldState::launch_object_projectile` + `Active::drain_bolt_die_calls` (`crates/kq8-core/src/fight.rs`, `active.rs`, `door_view.rs`): `KQCueEvent 500` spawns the projectile from rotated `shootOffset` toward unrotated `start + relAimPoint` with damage `n2` (when `1..=99_999`, else `20`), preserves Connor `mustReact` reaction gating, falls through to the launcher's script `Cue 500`, and runs the projectile's `Die Normal` script with `KQObject::getLoc` temporarily returning the dead bolt's coordinates before cleanup (`PRfire2.kq` -> `swmpfrbl.cs` -> `endfrbl.kqs`).
9. **Step B3-F4: Projectile impact & `KQObject` `ouchSound` rules (`Q201`) — Done (2026-11-22; confirmed live by ear 2026-11-22):**
   - Parsed `ouchSound=` on `ProjectileKeys` (`crates/kq8-data/src/characters.rs`) and collected placed `.kq` `ouchSound=` overrides into `Objects`/`WorldState::object_ouch_sounds` (`crates/kq8-viewer/src/load.rs`, `door_view.rs`).
   - Added `WorldState::play_object_ouch` and unified `bolt_hits_non_character` (`crates/kq8-core/src/fight.rs`): `KQInterior` buildings, `KQDoor`s, and `KQObject`/`KQAnimObject`s play their `ouchSound` (default `sword.aud`) as a group-`0` placed one-shot (`5,000 / 25,000`, `1.0 s` cooldown) at their placement origin on `weaponType` `0`–`3` projectile or Connor hand hits, skipping scripted `ProjImmune`/`0`-damage hits and `weaponType == 4`; thrown rocks (`RockFlight.ouch_sound`, `prrock.kq` = `rock.aud`) play their own `ouchSound` at landing and skip target `ouchSound`. Verified in unit tests (`800` passed), headless Swamp logs (`132` overrides; `fiengate1` starts `GAME/SOUND/SWORD.AUD` at `(65536, 98304, 16320)`), and live play (`2026-11-22`).

---

### Batch 4 — Gnome (planned 2026-11-22)

Implementing Session A's Batch 4 notes for Gnome (`docs/behaviour/{script-commands,object-lighting,pushing}.md` and `docs/SCRIPT-COVERAGE.md`), one step and one commit at a time:

1. **Step B4-1: `conClickItem` and `cls` (`script-commands.md` rules 12c–12d) — Done (2026-11-22, unit/log-verified only):**
   - `cls`: safe debug-console no-op returning `"0"`.
   - `conClickItem <objectName>`: exact 2 words (usage -> `"0"`), looks up live object (`can't find object name` -> `"0"`), dispatches empty-hand `ConnorAction` (`do`, `do`) synchronously bypassing reach, turn, `handsOff`, and the event queue (picking up world `KQInventoryItem`s and running any script via `calls_out`), and returns `"1"` on success; `Active::command_event` drains `calls_out` for `--command`.
   - Also restored the 8-line `fn hit_goblin()` test helper header in `crates/kq8-core/src/active.rs` that was accidentally omitted in commit `501bf83`.
2. **Step B4-2: `useAlternateLightmap` (`object-lighting.md` rule 12, `script-commands.md` rule 12e) — Done (2026-11-22, unit/log-verified only):**
   - Core: `Request::UseAlternateLightmap { name, alt, at }`, `WorldState::alt_lightmaps` (and `KeptWorld`/`Arrival` carry-over), handling `useAlternateLightmap <interiorName> <0|1>` (exact 3 words -> `"0"`, updates `alt_lightmaps` + queues request for `KQInterior`, warns `Could not find object` for unknown names, ignores non-interiors).
   - Viewer: parse `althwLightmapName` / `usingAltLighting` on `KQInterior` in `load.rs`, validate matching atlas dimensions/surface placements for alternate `.dil` (`gnome13l.dil`, `gnome14l.dil`, `tmpl401r.dil`) via `building_light_maps_named`, store normal + alternate `WallData`/`LightAtlas` on `WallLights`, and swap immediately via `WallLights::set_alternate` in `door_view::trap_step` (updating `Assets<Image>` even when dynamic lighting is off) and on arrival in kept worlds.
   - Verified by `cargo test --workspace` (`803` passed, including `use_alternate_lightmap_switches_interior_ignores_non_interior_and_returns_0` and `wall_lights::tests::set_alternate_swaps_atlas_and_writes_image`) and `400`-frame headless Gnome logs (`gnome13l.dil` & `gnome14l.dil` loaded, `fusebox.cs` `0`, `--command` `1` -> `0`, `missing` error, `anvil` ignored); **not yet checked live by eye in Gnome**.
3. **Step B4-3: Gnome's boulder (`KQBoulder`, `pushing.md` rules 12a–12d) — Done (2026-11-22, unit/log-verified only):**
   - Core: `BoulderState { prev_pos, forced_active, frozen }` on `AnimObject`; `Active::start()` marks `forced_active`, unfreezes and advances `pushston.kqs` 1 update (`phase 0.1333`, `frame 2`), queues `MakeActive(true)`, and posts `KQCueEvent 50` at `+0.5 s`; `Active::deliver()` clears `forced_active` on `Cue 50` (`MakeActive(false)`) and freezes animation while letting other cues fall through; `Active::boulder_pushed` advances `pushston.kqs` by 1 update when Connor is in `Mode::Push` and `Δ ≥ 1e-6`, re-freezes immediately, and queues `KQMoveEvent` `+0.1 s` later with flags `1`, rel pos `(0, 0, 0)`, abs rot `(0, 0, yaw + π)`; `WorldState::move_command` keeps `prev_pos` synced and `Active::update` respects `BoulderState::frozen`.
   - Viewer: `AnimatedAssets::boulder` & `Playing::boulder`; `load.rs` routes `KQBoulder` into `objects.animated` instead of skipping it; `anim_view::anim_step` keeps `boulder`'s collider synced to `player.base` despite empty translation steps; `door_view::door_step` preserves `BoulderState::frozen` across `FrozenNow` updates; `connor_view::push_apply` calls `doors.active.boulder_pushed`.
   - Verified by `cargo test --workspace` (`805` passed, including `kq_boulder_startup_freezes_on_cue_50_and_delegates_other_cues` and `kq_boulder_pushed_rolls_when_connor_pushes_and_rotates_on_move_event`) and `900`-frame headless Gnome push run (`phase` freezes at `0.1333` on update `8`, advances strictly `+0.1333` per push update from `90758` to `93335.4`, fires `KQMoveEvent` `+0.1 s` later, and syncs collider in `anim.log`); **not yet checked live by eye in Gnome**.
4. **Step B4-4: Regenerate `docs/SCRIPT-COVERAGE.md` and close Batch 4 (Gnome) — Done (2026-11-22):**
   - Ran `cargo run --release -- script-coverage --out docs/SCRIPT-COVERAGE.md`: distinct missing commands dropped from `15` to `12` (`0` stubs remaining). Gnome now has `0 (0)` missing commands and `0 (0)` stubs, and `KQBoulder` is `named` (Barren commands also dropped to `0 (0)` missing, with `Tile3` remaining).
   - Updated closing docs (`STATUS.md`, `docs/FEATURES.md`, `README.md`, `docs/DESIGN.md`, `MODLOG.md`). Live interactive play checks of Batch 4 (`B4-1`..`B4-3`) in Gnome are still pending.

---

### Quick fixes: `Q202` and `Q206` (planned 2026-11-26)

1. **`Q202` — Pressure plates & trap visitor lifecycle** (`traps.md` rules 8a–8b, `ranged-weapons.md` 8d) — **Done (2026-11-26; confirmed live 2026-11-28)**:
   - Added `Trap::remove_visitor` (`Off` / `Cue 302`, sticky re-shrink).
   - Notified traps on object/item deletion (`WorldState::trap_visitor_deleted`), world-item placement (`WorldState::item_placed_in_traps`, immediate overlap test), and inventory pickup/swap (`connor_inventory::receive`).
   - Removed flying rock projectiles from traps at `Die` (`Active::rocks_after_flight`) after `rockHit.cs` drops `INVITEM_Rock` (so `Cue 301` -> `Cue 302` keeps the plate down, and picking the rock back up sends `Off`).
2. **`Q206` — Credits layout/score formula and slider drawing** (`submenus.md` rules 14, 23–25) — **Done (2026-11-26; confirmed live 2026-11-28)**:
   - Added `credits_total_score(level, xp)` and dynamic `CreditsPage::line_rects` vertical centering (`min(36, (480 - 50) / lines)`, slot height `30`).
   - Stretched `slider.pba` frame 0 across the full slider rect and drew frame 1 at native size (`push_slider`).

---

### Batch 5 — Barren (planned 2026-11-28) — **Done (2026-11-28, unit/log-verified only)**

Implementing Session A's Batch 5 notes for Barren (`docs/behaviour/tile-puzzle.md` rules 42–47), one step in order:

1. **Core (`kq8-core`) — Done:**
   - `named_anim.rs`: added `speed_override: Option<f32>` so `NamedAnimPlayer::speed()` and `has_ended()` respect overridden/negated playback speeds, plus `start_at_phase_with_speed` and `negate_speed` (for `KQLavaTile` reversing).
   - `tile3.rs` (new): 5 × 7 grid (`tile00`–`tile46`), `south_bridge` / `north_bridge` / exit spots, blocked cells before/after solving, `jump_target`, prime-number table (`3 → 5 → 7 → 11 → 13 → 17 → 19`), and `PrimeTracker` landing state machine.
   - `lava_tile.rs` + `active.rs` + `journey.rs` + `save_import.rs`/`save_export.rs`/`save_game.rs`: added `LavaTileState` on `AnimObject` (`Cue 2400`–`2403`, `0.1 s` / `7.0 s` internal play cycle, reversing, `(0, 0, ±50)` base Z shift, `changeBmp`), `Request::ConnorTile3`, `KQMonster::setState Connor Tile3`, `lava_tile_end_loop`, `deliver_lava_tile`, and `solved_tile3` persistence.
2. **Viewer (`kq8-viewer`) — Done:**
   - `load.rs` & `anim_view.rs`: recognized `classType=KQLavaTile`, preloaded `lvtile01/03/05/07/11/13/17/19.bmp` for `changeBmp`, synced `KQLavaTile` base collider positions in `anim_step`, and kept `hidden=1` tiles off until `Cue 2403` unhides them.
   - `connor_tile3.rs` (new, wired into `connor_view.rs`, `connor_tile.rs`, `door_view.rs`): `Tile3` state (`Tile3Run`, `mlava.aud` push/pop at `0.2 s`, `tilejump1`/`2`/`tilebackjump`/`2`, lit target tile, `tiletps2.cs`/`tiletpn2.cs StartExit`, prime sounds `T3`–`T19.aud`, `Cue 2400`/`2401`/`2403` dispatch, `+50,000` XP, `Barren::Tile::Complete`, `ba_Order.bmp` map icon, and `Die` allowed while locked).
   - Note: `Barren/Altarboy.cs` line 16 (`test $2 == INVITEM_StoneOrder`) is a confirmed script typo for `$4` (rule 47) and is intentionally left untouched.
   - Verified: `cargo test --workspace` (`860` passed), `cargo build --release -p kq8-viewer -p kq8-cli`, `script-coverage --out docs/SCRIPT-COVERAGE.md` (Barren `77/77` = `100.0%` commands, `Tile3` built, `KQLavaTile` named), and `600`-frame headless Barren run (`tiletps.cs` -> `Tile3` + `mlava.aud` + `Cue 2403`, `RESULT: PASS`). Live visual check in `cargo play` pending.

---

### Batch 6 — IceWorld & Snowexit (Done 2026-11-28)

Implemented Session A's Batch 6 notes for IceWorld & Snowexit (`docs/behaviour/fighting.md` section 7c, `emitters.md` `"KQPuzzleCommand"` & rules 10–11a, `script-commands.md` rules 12f–12h, `submenus.md` rule 27):

1. **Data (`kq8-data/src/{characters,effects}.rs`) — Done:**
   - Added `Class::DragonHead` (`"KQDragonHead"`), `Class::DragonBody` (`"KQDragonBody"`), `deadPause` (`f32`, default `3.0`), `biteRad` (`f32`, default `3000.0`), `fireFile` (`Option<String>`), and `followMesh` (`follow_mesh_part`).
2. **Core (`kq8-core`) — Done:**
   - `ground_anim.rs`: implemented `KQPuzzleCommand` (`0` start timer, `1` stop timer, `2` advance `frame_count += 1` & apply immediately) and bounds guards, verified on `pond.kq`'s `194 -> 198 -> 199 -> 200 -> 201..206` sequence.
   - `emitter.rs` & `active.rs`: implemented runtime emitter dying (`dying` / `is_finished()`), `playAvi <filename>` (`movie_requests`, `allow_skip = false`), `KQObject::setGroupsActive3D` / `setGroupsActive3DFar <object> <flags>`, and `KQPuzzleCommand` event routing to `Request::GroundAnimPuzzle` (`EVENT_TYPES` `7/7` named). (`icelord.cs` `Preload` is a self-called script subroutine, rule 12h.)
   - `dragon.rs` (new, wired into `character.rs`, `character_ai.rs`, `fight.rs`, `active.rs`): implemented `KQDragonHead` & `KQDragonBody` (home snap on `Wait`/loop end, 50/50 bite `3000` Normal vs fire breath `6000` Fire + `fireFile` emitter + `5.0 s` cooldown, Flame Sword `ID 1110` melee cauterize `synge` + `6000/35/14/106/1` vs `lopt` + `dl_cut`/`dr_cut.kqs` `Cue 300`, `3.0 s` regrowth `rebirth` + `6000/35/12/105/1`, both cauterized -> `ic_cave.bmp (48, 42)` + `dragbody` Die `+50,000` XP + `loadKQ dragdbox.kq` + deletes `draglhed`/`dragrhed`/`dragwall`).
3. **Viewer (`kq8-viewer`) — Done:**
   - `draw_distance.rs`, `ground_anim_view.rs`, `effects_view.rs`, `anim_view.rs`, `door_view.rs`, `terrain_view.rs`, `main.rs`, `load.rs`: wired `ActiveRules::{groups_near, groups_far}`, `GroundAsks::puzzles`, `EmitterAsks` runtime `draglfir.kq`/`dragrfir.kq` `KQEmitter` spawning & `dying` cleanup, `Class::{DragonHead, DragonBody}` (`chains.bmp` `0x1000` cutout transparency), preloaded `dragdbox.kq` and `dl_cut.kqs`/`dr_cut.kqs`, and `playAvi` playback.
   - Verified: `cargo test --workspace` (`865` passed), `cargo build --release -p kq8-viewer -p kq8-cli`, `script-coverage --out docs/SCRIPT-COVERAGE.md` (`125/136` distinct commands; `IceWorld` `75/75` = `100.0%`, `Snowexit` `31/31` = `100.0%`, `Event kinds` `7/7` = `100.0%`), and `300`-frame headless IceWorld (`[pond]` animator + `dragbody`/`draglhed`/`dragrhed` loaded) & Snowexit (`RESULT: PASS`) runs. Live visual check in `cargo play` pending.

---

### Batch 7 — Temples & remaining stragglers (Done 2026-11-28)

Implemented Session A's final Batch 7 notes across `temple1`, `temple3`, `temple4`, and stragglers (`docs/behaviour/script-commands.md` rules 12i–12n, `pushing.md` rules 13a–13e, `fighting.md` section 7d):

1. **Data (`kq8-data/src/characters.rs`) — Done:**
   - Added `Class::Lucreto` (`"KQLucreto"`), plus `changeDist` (`f32`, default `2000.0`) and `moveTime` (`f64`, default `0.0`) on `CharacterKeys` (`lucreto_keys` unit test against `[LucEnd]`).
2. **Core (`kq8-core`) — Done:**
   - `camera.rs`: added `follow_height`, `default_height`, `alt_height` (initialized to `MIN_HEIGHT` = `1400.0`), `height_rule_with_height`, and `set_height2` / `set_height` (`KQCamera::setHeight2` & `setHeight 0|1`).
   - `journey.rs`, `active.rs`, `main_menu.rs`, `save_{export,game,import}.rs`: added `saved_this_session` (`checkSave` returns `1` once saved in session, carried across `Journey`), plus `KQObject::setFootStepSound`, `KQCamera::setHeight2`, `KQCamera::setHeight`, `KQConner::reduceHealth`, `killGame` (`MainMenuState::kill_game`), `doCredits`, `KQMonster::setState Connor Die [Now]`, and lowercase-`s` alias `KQMonster::clearstateChangeNotify` (`beep` left intentionally unregistered per rule 12n).
   - `connor_mover.rs` & `push_tile.rs` (new): exposed `PushTouch::normal` and implemented `KQPushTile` (`order01`–`order09`, `tilepos`, `initiator`, 5 × 5 grid chain check, Connor `860` / `+25` z snap + `tempush.anm`, `+780` slide step, solved check `11..33` -> `Cue 1` to `door03a` + `colliderType = 1` lock).
   - `lucreto.rs` (new, wired into `character.rs`, `fight.rs`, `character_ai.rs`): implemented `KQLucreto` (`7000 0 0 51 1` 0-damage taunt, `now < moveTime` idle wait, and `LucEnd` <-> `LucEndFar` swap across `changeDist` `2000.0`).
3. **Viewer (`kq8-viewer`) — Done:**
   - `load.rs` & `anim_view.rs`: routed `KQPushTile` (`order01`–`order09`, preloaded `tempush.anm`) and `Class::Lucreto` (`initially_hidden`), and kept `KQPushTile` colliders synced (`sync_base_collider`).
   - `connor_view.rs`, `game_camera.rs`, `menu_view.rs`, `movie_view.rs`, `door_view.rs`: wired `(name, normal)` `push_calls`, `die_now()`, `GameCam::set_height[2]`, `saved_this_session` on save, `killGame`, `doCredits` (`pending_credits` after `playAvi` or immediate Credits screen), `CollisionType` collider sync, and `SetFootStepSound`.
   - Verified: `cargo test --workspace` (`869` passed), `cargo build --release -p kq8-viewer -p kq8-cli`, `script-coverage --out docs/SCRIPT-COVERAGE.md` (`133/136` distinct commands, only unregistered `beep` missing; `100.0%` uses; `10/10` Connor states; `7/7` event kinds; `KQPushTile` & `KQLucreto` named), and `300`-frame headless `Daventry`, `temple1`, `temple3`, and `temple4` runs (`RESULT: PASS`). Live visual check in `cargo play` pending.

---

### Cross-platform AVI Movie Playback (Option B)

Goal: make all cutscene movies (`w32opn_1`, `W32mdl_1`, `W32ndg_1`) play cleanly across Windows, Linux, and macOS for **both** the original CD release (`.dll` Indeo 5 `IV50` + PCM audio) and the GOG release (`.avi` Cinepak `cvid` + MS ADPCM, and `w32opn_1.avi` H.264 + PCM) with zero Windows MCI code, packaged self-contained alongside an `ffmpeg` sidecar binary in release archives:

1. **Step 1 — General RIFF/AVI demuxer & pure-Rust movie audio (`kq8-data/src/avi.rs`, `cinepak.rs`, `sound_view.rs`, `movie_view.rs`) — Done (2026-11-29):**
   - Split AVI RIFF parsing into `avi.rs` (`AviFile`, supporting `00dc`/`00db`/`00iv` video chunks and `wb` audio chunks), decoding PCM (`0x0001`, 8/16-bit) and MS ADPCM (`0x0002`, 4-bit mono/stereo) into `kq8_data::aud::Sound`.
   - Play movie audio through our cross-platform `kq8-audio` mixer (`SoundSim::start_movie_audio` / `stop_movie_audio`) instead of Windows MCI.
2. **Step 2 — Cross-platform `ffmpeg` sidecar video + remove Windows MCI (`movie_view.rs`, `main.rs`) — Done (2026-11-29):**
   - Spawn `ffmpeg` (`ffmpeg.exe` on Windows, `ffmpeg` on Unix) next to the executable, in `MASK/`, or on `PATH` (`find_ffmpeg`) to decode non-Cinepak streams (`IV50` Indeo 5 and `H264`) to raw RGBA frames over a pipe into the same `Persistent` Bevy 4:3 UI overlay, while `kq8-audio` plays the decoded audio track.
   - Deleted all `winmm` / MCI / `MciThreadAnchor` Win32 code, and updated `resolve_movie_path` (`resolve_movie_path_with`) to support both CD-only `.dll` and GOG `.avi` installs cleanly.
3. **Step 3 — Standalone portable runtime & GitHub Actions release packaging (`paths.rs`, `no-console`, `.github/workflows/release.yml`) — Done (2026-11-29):**
   - Renamed the viewer binary to `kq8r` (`kq8r.exe` on Windows, packaged as `kq8r.x86_64` on Linux so it can sit alongside the `kq8r/` folder without a filename/folder collision; package name stays `kq8-viewer` so `cargo play` continues to work) and added `crates/kq8-viewer/src/paths.rs` to auto-detect the game directory (`--game` / `KQ8_GAME_DIR`, then the executable's folder, then the current working directory, then `./MASK`).
   - In standalone mode, saves, settings (`Options.cs`, `movekeys.kq`), logs, and the bundled `ffmpeg` binary live in a portable `kq8r/` folder next to `kq8r` (falling back to OS per-user data directories if the install folder is read-only), while repo dev runs keep using `kq8-artifacts/{user,logs}/`.
   - Added an optional `no-console` Cargo feature on Windows (`windows_subsystem = "windows"`, skipping console stdin/terminal setup and reporting startup errors with a dialog) used for release builds, plus `.github/workflows/release.yml` to build and package self-contained Windows and Linux `.zip` releases (with `BtbN/FFmpeg-Builds` LGPL `ffmpeg` binaries).

---

### Clean-install asset reading (no unpacked world folders — Done 2026-11-29)

Goal: make `cargo play` and CLI verify tools work out of the box on a fresh, unlaunched GOG 1.03 or original CD install in `MASK/` without relying on unpacked top-level `MASK/<World>/` folders or patched `save4x6.pbm`:

1. **`crates/kq8-data/src/aud.rs` (`aud::find`, `DATA_WORLD_FOLDERS`) — Done:** resolve world sounds under `<World>/patch` and `data/<World>/{English,KQ,Sound}` and resolve folder-qualified names like `daventry\sound\c_drwndi.aud` under `data/` before falling back to `GAME/`, instead of requiring unpacked `<World>/sound/`.
2. **`crates/kq8-viewer/src/load.rs` (`World::load_from`, `load_screen_palette`) — Done:** unpack world screen palettes (`objectPalette`, etc.) from `data/<World>/resource.vol` and `8gui.vol` before falling back to `GAME/Resource` and `GAME/8Gui`.
3. **`crates/kq8-viewer/src/gui_view.rs` (`load_gui`, `Gui::load_asset_bytes`) — Done:** read HUD bitmaps, animations, and fonts directly from `data/<World>/8gui.vol`, falling back to `GAME/8Gui` and `GAME/Resource`.
4. **`crates/kq8-viewer/src/talk_view.rs` & `world_build.rs` (`load_talk`, `load_caption`) — Done:** read speech `.MSG`/SOL/lip-sync files from `data/<World>/English` (parent world) and read caption `console.pft` / `stontran.pbm` from `data/<World>/8gui.vol` before `GAME/`.
5. **`crates/kq8-core/src/submenus.rs` & `crates/kq8-viewer/src/menu_view.rs` (`SL_BG_FALLBACK`, `load_saveload_bg`) — Done:** prefer `save4x6.pbm` (patched) and fall back to `saveload.pbm` (stock GOG/CD `640×480`) for the Save/Load background.
6. **`crates/kq8-cli/src/{conv_verify,msg_verify,aud_verify}.rs` — Done:** align CLI verification lookups with `data/<World>/English` and `data/<World>/Sound`.

Verified on a fresh unlaunched GOG 1.03 `MASK/` install: `885` workspace unit tests pass, clean release build (`0` warnings), headless `Daventry`/`--menu`/`CastleD` load all HUD pictures (`0` missing, true red `4red.pbm`), stone/gold captions, `data/Daventry/English/` speech, `data/Daventry/Sound/` audio, and `GAME/8Gui/saveload.pbm` (`640×480`, `26` menu pictures); `kq8 msg-verify` (`RESULT: PASS`) and `kq8 conv-verify` pass; confirmed working live in `cargo play` by the user (2026-11-29).

---

### Clean-install full-codebase audit & CLI/test cleanup (2026-11-29 — Done)

Goal: finish cleaning up all remaining references to unpacked `<World>/` folders across every crate (`kq8-data`, `kq8-core`, `kq8-viewer`, `kq8-cli`) and codify the fresh-install rule in project docs:

1. **Docs (`AGENTS.md`, `docs/DESIGN.md`, `docs/SESSIONS.md`, `README.md`) — Done:** added hard rule `#7` and doc reminders so all future work supports a fresh, unlaunched install without unpacked `<World>/` folders or third-party patches.
2. **`kq8-data` (`aud.rs`, `avi.rs`) — Done:** removed unused `WORLD_FOLDERS` constant in `aud.rs`; updated `avi::tests::probes_and_decodes_audio_across_all_mask_avi_and_dll_files_if_present` to detect `.dll` movie files too and assert `checked > 0`.
3. **Test strings (`kq8-core/src/{active,talk}.rs`, `kq8-viewer/src/movie_view.rs`) — Done:** updated `"daventry/English"` / `"deadcity/English"` labels to `"data/.../English"` and allowed `W32opn_1.dll` in `movie_view`'s FFmpeg stop test.
4. **CLI tools (`kq8-cli/src/{font_verify,aud_verify,vol_verify,save_verify}.rs`) — Done:** read `.pft` fonts from `GAME/` + `data/<World>/*.vol` (`font-verify`, `75/75`), count single-copy `GAME/` + `data/` + `<world>/patch` audio (`aud-verify`, `1007` `.aud` + `1492` speech SOL = `2498` SOL), verify all `48` `.vol` archives directly without unpacked reference directories (`vol-verify`, `14444` entries), and allow `save-verify` to scan `kq8-artifacts/user/save` + optional `MASK/save` and succeed cleanly on a fresh install.
5. **Verification — Done:** `cargo test --workspace` (`885` passed), clean release build (`0` warnings), all `16` `kq8` CLI verify commands (`exit=0`), and `60`-frame headless `Daventry` / `--menu` viewer smoke checks (`RESULT: PASS`) all passed on the fresh `MASK/` install. (Note: wiring `<world>/patch/` script overrides for `barren`/`deadcity`/`iceworld`/`temple4` remains a separate follow-up.)

---

### Official 1.03 `<world>/patch/` script & data overrides (2026-12-21 — Done)

Goal: apply the official 1.03 `<world>/patch/` replacement scripts and `.kq` object files (`barren/patch`, `deadcity/patch`, `iceworld/patch`, `temple4/patch`) ahead of `data/<World>/*.vol` archives, matching the stock install layout (`GAME/patch/BOUNDS.KQ` and `GAME/patch/*.cs` are already checked ahead of `GAME/Kq`):

1. **`crates/kq8-viewer/src/load.rs` (`World`) — Done:**
   - Store `patch_dir: Option<PathBuf>` from `game.find(&format!("{canonical}/patch"))` in `World::open`.
   - Check `<World>/patch/` (case-insensitive) ahead of `self.vols` in `World::load`, labeling overrides `patch:<World>/<FILE>`.
   - In `World::entries_ending`, emit matching `<World>/patch/` files first and skip any `.vol` entry with the same lower-cased filename so patched `.cs`/`.kq` files replace the 1.00 copies without duplicates.
   - Log the list of active `<World>/patch/` overrides per world when loading scripts/objects.
2. **`crates/kq8-cli/src/script_coverage.rs` — Done:**
   - Overlay `<world>/patch/` on top of `data/<world>/kq.vol` (and check `GAME/patch` before `GAME/Kq` with case-insensitive deduplication) so coverage reports reflect the actual 1.03 scripts.
3. **`docs/behaviour/QUESTIONS.md` (`Q213`) — Done:**
   - Opened `Q213` for the two commands introduced by `barren/patch/Elevator.cs` and `iceworld/patch/WORLD.CS`: `KQConner::inTrap <trapName>` and `KQConner::removeFromTrap <trapName>`.
4. **Verification — Done:** `cargo test --workspace` (`889` passed, incl. `world_prefers_patch_dir_overrides_and_deduplicates_entries_ending`), release build of `kq8-viewer` & `kq8-cli` (`0` warnings), regenerated `docs/SCRIPT-COVERAGE.md` (`KQConner::inTrap` and `KQConner::removeFromTrap` now listed as missing), and 30-frame headless `--sound off` runs on `Barren` (`13` overrides), `DeadCity` (`5` overrides), `IceWorld` (`3` overrides), and `temple4` (`1` override), all `exit=0` and `RESULT: PASS`. Live interactive play of the patched worlds is not tested yet.

---

### Answered questions `Q208`–`Q213` (Done 2026-12-23, unit/log-verified only)

Goal: implement and fix all six behaviour clarifications answered by Study Session (A) on 2026-12-21 (`docs/behaviour/savefile.md`, `interface.md`, `fighting.md`, `characters.md`, `camera.md`, `script-commands.md`, `traps.md`):

1. **`Q208` — Save flags & enums (`savefile.md` rules 25, 35, 37) — Done:**
   - `crates/kq8-core/src/door.rs`: fixed `DoorState::from_pers` / `to_pers` to `1` Opened, `2` Closed, `4` Opening, `5` Closing (`0`/`3` unused -> fallback `Closed`).
   - `crates/kq8-core/src/journey.rs`, `save_import.rs`, `save_export.rs`, `active.rs`, `magic_map.rs`: implemented exact 32-bit `KQConner::worldFlags` decode/encode helpers (bits `0..=30`, preserving bit `31` on re-export), synced `SageGnomeEarnedTeleport` with `map_marks.sage_gnome`, and set `required_weapon_mode: -1` on `KqConner` export.
2. **`Q209` — World-load/restore SFX & speech mute (`interface.md` rules 26a, 44, "Do not reproduce") — Done:**
   - `crates/kq8-core/src/sound.rs`, `crates/kq8-viewer/src/{sound_view,world_build,gui_view}.rs`: save and mute SFX (groups `0..=2`) and speech (group `3`) to `0.0` before loading/restoring a world and restore them when `world.cs <World> Begin` runs after the first rendered frame (or after frame 1 when launched directly without `BeginNow`); keep `!first` on `STATS.AUD` and keep save-reload slot blink disabled per "Do not reproduce".
3. **`Q210` — `KQDragonHead` defaults (`fighting.md` 7c, `characters.md` rule 8) — Done:**
   - `crates/kq8-data/src/characters.rs` & `crates/kq8-viewer/src/anim_view.rs`: default `Class::DragonHead` to `monUseGravity = 0` (`gravity = false`) and `colliderType = 0x4042` at creation; removed the temporary `Q210` workaround in `anim_view.rs`.
4. **`Q211` — Exact case-sensitive 3-step `BOUNDS.KQ` lookup & shapeless mover sweep (`characters.md` rules 8–9) — Done:**
   - `crates/kq8-viewer/src/{draw_distance,anim_view,load}.rs` & `crates/kq8-cli/src/character_verify.rs`: look up character boxes in exact case-sensitive order (`monsterType`, object name, starting movement model filename).
   - `crates/kq8-core/src/{connor_mover,character}.rs` & `crates/kq8-viewer/src/anim_view.rs`: construct a shapeless `Mover` (`has_shape = false`) when `BOUNDS.KQ` misses; when `!has_shape`, the mover's sweep immediately returns "no hit" (skipping both building/object collisions and terrain in the passes while keeping `keepOnGround` step 5), so `Snowexit` `archon1` falls into the void while `[Archon]` stands normally.
5. **`Q212` — `camHeight2` default `2,800` & `setHeight` follow update (`camera.md`, `script-commands.md` rule 12j) — Done:**
   - `crates/kq8-core/src/camera.rs` & `crates/kq8-viewer/src/game_camera.rs`: added `DEFAULT_ALT_HEIGHT = 2800.0` and `aim_height` (`1400.0`), ran an actual follow-camera update on `KQCamera::setHeight` (third-person follow height only; aim height & zoom untouched; first-person guard), and persisted `conHeadHeight`/`camHeight1`/`camHeight2`/`follow_height` in `SavedCameraState` / `PERS`.
6. **`Q213` — `KQTrap` pending `trappedObject` & 1.03 patch trap commands (`script-commands.md` rule 12o, `traps.md` rule 8c) — Done:**
   - `crates/kq8-core/src/trap.rs` & `active.rs`: tracked `pending_trapped` separately from live `inside`, silently rehydrated matching touching visitors (case-insensitive) while blocking normal `On`/`Cue 301` until pending is empty, and implemented `KQConner::inTrap <trapName>` and `KQConner::removeFromTrap <trapName>` with exact case-sensitive trap lookup.
   - `crates/kq8-core/src/{save_game,save_import,save_export}.rs` & `crates/kq8-viewer/src/{world_build,menu_view}.rs`: persisted/restored `KQTrap::trappedObject` across saves and kept worlds; regenerated `docs/SCRIPT-COVERAGE.md` (`135/138` distinct commands, only unregistered `beep` missing).

---

### First-person mode (`F2` / `setFirstPerson`, planned & done 2026-12-23, unit/log-verified only)

Goal: implement first-person camera, arm models/skins, shadow suppression, controls, combat/aiming differences, F2 gating / forced-3P scopes, and save persistence from `docs/behaviour/first-person.md`, `docs/behaviour/camera.md`, and `docs/behaviour/characters.md` (rule 36):

1. **Step FP-1 (core camera math & state, `crates/kq8-core/src/camera.rs`) — Done:** eye offset `(0, +50, +1,200)` in Connor's space, entry tilt `−0.175`, reset default `−0.2`, tilt clamp `[−0.54, +1.57]`, yaw offset `+π`, slope tilt with 3-update airborne grace (clamping effective pitch `player_tilt − s` rather than the original's `player_tilt + s` quirk), mouse vertical tilt (`−1.0 × ΔmouseY`, ignoring horizontal), Page Up/Down even in fixed mode, Home/move reset, enter/exit 3P save/restore, and `set_height` keeping eye height untouched.
2. **Step FP-2 (core state, script toggles, forced-3P & saves, `crates/kq8-core`) — Done:** `WorldState::first_person`, `Request::SetFirstPersonMode`, `can_change_fp`, `restore_fp_state`, full `setThirdPerson` / `setFirstPerson` transitions, `force_third_person_push` / `pop` (incl. `RiverDip` and `KQPaddleObject` via `setThirdPerson`), `push_tile.rs` using `self.first_person`, `ConnorFight` FP animation lists + `anim_list_for`, and `SavedCameraState` / `KqConner` `first_person` + `can_change_fp_mode` persistence.
3. **Step FP-3 (FP animation & skin loading, `crates/kq8-viewer/src/{load,potion_view}.rs`) — Done:** parse `FpAnimList`, `ShortFpAnimList`, `LongFpAnimList`, and `ConnerFpSkinList` (`armcon*.bmp`, `armconfx.bmp`), lazy-load FP `.anm` sets on demand via `LateSets` + `connor_anm_set`, and apply armour/Strength/Invisible looks to `armcon0.bmp` materials.
4. **Step FP-4 (viewer camera, F2 toggle, arm switching, shadows, leaning & combat, `crates/kq8-viewer`) — Done:** `CameraFirstPerson` (`F2`), `--key f2,N`, `camera_step`/`camera_draw` FP path + logging, disable leaning/banking in FP, `ConnorSim::set_first_person` (re-request current movement at phase 0, fallback to index 0), guard `door_step` weapon-set sync during pending FP/3P toggles, suppress Connor's shadow and mouth swaps in FP, FP combat/aiming rules (no auto-turn on picked melee/ranged/hammer/rock; `attack` not `attackb`; `away` not `away2`), and forced-3P scopes (`Push`, `ThrowRock`, `Tile` teleport, `Rope`/`Climb`, `Talk`, `TowerSkeleton`, fatal fall/`Die`).
5. **Step FP-5 (verification & docs) — Done:** `cargo test --workspace` (`915` passed, `0` warnings), release build (`0` warnings), headless Daventry (`--key f2,10 --hold 1,0,0,40 --jump 20 --key f2,45`) & Swamp (`setFirstPerson` pair) runs verified in `camera.log`, `connor.log`, and `doors.log`; live eye check pending.

---

### Temple 4 ending-fight & input fixes (Done 2026-12-23, unit/log-verified only)

Fixes for issues found during the user's live `temple4` finale playtest:

1. **Step T4-1 (`handsOff = 1` clicks/cursor & Esc menu click bleed) — Done:**
   - `door_view::door_click_input`: ignore real mouse clicks while `ConnorSim::hands_off` is true.
   - `gui_view::pointer_draw`: hide window cursor (`CursorOptions::visible`) while `gui.hands_off && !menu.state.open`, restoring it otherwise.
   - `menu_view::menu_step`: clear `ButtonInput<MouseButton>` `just_pressed`/`just_released` left/right when closing the menu so clicking "Back to Game" (or resuming/starting/loading) does not click HUD slots or the world underneath on the same frame.
2. **Step T4-2 (`LucEnd` sword hits triggering 0-damage laugh taunt) — Done:**
   - `kq8-core/src/fight.rs`: trigger `lucreto_zero_hit_taunt` only on `d <= 0` hits (remove the `protect >= 100` clause), so positive-damage sword hits enter the normal hit handler (0 HP loss from `protect = 100`, while triggering `reactback`).
3. **Step T4-3 (`KQCamera::follow <object>` for non-Connor objects like `altar`) — Done:**
   - `kq8-core/src/active.rs` & `kq8-viewer/{door_view,game_camera}.rs`: support `KQCamera::follow <object> [aim_only]` switching `aims = true` (and `places = !aim_only`) so `flyToCamLoc` after `KQCamera::follow altar` turns to face the altar during flight.
4. **Step T4-4 (`lightng` hiding & dynamic lights, `firelite.kq` runtime dynamic lights) — Done:**
   - `kq8-viewer/src/{anim_view,draw_distance}.rs`: give dormant non-character animated objects (`lightng.kq`) a `DistanceTest` on `bring_in` and `CarriedLights` so `setHidden` hides them and `scene_lights` emits/stops their lights; update `CarriedLights::placement` when an animated object moves; store `lights`, `turn_off_dyn_lighting`, and `distance_test` in `Recipe` so `spawn_copy` (`firelite.0a..3b`) emits dynamic point lights.
5. **Step T4-5 (runtime `loadKQ` / `deleteObject` for `KQEmitter`, `lucfire.kq`) — Done:**
   - `kq8-viewer/src/{load,door_view,effects_view}.rs` & `kq8-core/src/active.rs`: preload script-referenced unused `KQEmitter` files (even with no `locX/locY/locZ`, like `lucfire.kq`), register them in `WorldState`, spawn on `loadKQ`, and stop/despawn via explicit `EmitterAsk::Stop` on `deleteObject` (allowing repeated spawn/delete cycles).
6. **Step T4-6 (`INVITEM_TempleArmor` animation set switch) — Done:**
   - `kq8-core/src/{connor_inventory,fight}.rs` & `kq8-viewer/src/{connor_view,door_view}.rs`: when Connor wears `INVITEM_TempleArmor`, switch third-person `TempleSword` -> `contpsd2.anm` and `IceCrossBow` -> `conicbw2.anm` (showing his 3D visor in gameplay) and lazy-load them on demand in `late_set_step`.
7. **Step T4-7 (`KQMonster::changeAnmFile` + `Q214`) — Done:**
   - Logged `Q214` in `docs/behaviour/QUESTIONS.md` asking Study Session (A) for exact `changeAnmFile` timing.
   - Preloaded `.anm` files named by `KQMonster::changeAnmFile` in world scripts (`enter.anm`, `lucendfr.anm`, `piece1/2/3/5.anm`), emitted `Request::ChangeAnmFile`, and swapped the character's core movements and viewer `Playing` slots/face materials immediately (stand-in pending `Q214`).
8. **Step T4-8 (Verification & docs) — Done:** `916` workspace unit tests pass (`0` warnings); release build succeeds (`0` warnings); headless `temple4` runs A/A2/A3/B/C all `RESULT: PASS`. Live interactive playtest check pending.

---

### Refactor: split `active.rs` into `crates/kq8-core/src/world/` (Done 2026-12-23)

Pure move-only refactor with zero game logic changes: split the 15,555-line `crates/kq8-core/src/active.rs` into focused submodules under `crates/kq8-core/src/world/` and performed a clean rename of the module path from `active` to `world` (no `pub use world as active;` alias). Struct names `WorldState` and `Active` stay unchanged. Updated `135` `crate::active` / `kq8_core::active` references across `29` files (`0` remaining).

- `mod.rs` (`1,425` lines): module doc, constants, submodule declarations, `pub(crate) use talk::tuple_of;`, `pub use types::*;`, `WorldState`, `Monster`, `Active`, `Active::new`, `Active::start`, setup/lookup/log helpers, `angles_of`, `c_atof`.
- `types.rs` (`681` lines): data types and small helpers (`Request`, `GuiOrder`, `ActiveDoor`, `ActiveChest`, `ActiveObject`, `AnimObject`, `BoulderState`, `Kept*State`, `ActiveBuilding`, `ClickWalls`, `Template`, `Clickable`, `Item`, `ClickResult`, `RiverControl`, `Pick`, etc.).
- `save_state.rs` (`404` lines): saving and restoring world state (`gone_names`, `kept_*`, `restore_*`, `came_in_*`, pending events, trap visitors).
- `spawn.rs` (`665` lines): runtime spawning and deletion (`load_kq`, `load_anim`, `monster_add`, `load_portal`, `load_object`, `load_copy`, `spawn_*`, `delete_*`, `is_gone`/`is_deleted`/`is_hidden`).
- `commands.rs` (`2,580` lines): `ScriptHost` implementation, script runners, and `.cs` command handlers.
- `talk.rs` (`454` lines): speech, notifications, remarks, and `talk_step`/`talk_complete`.
- `click.rs` (`690` lines): ray picking and clicking objects/buildings/chests/items/partners/river controls.
- `update.rs` (`1,565` lines): fixed 15 Hz `update`, event dispatch, traps, hazers, character gravity/colliders, liquid/fire damage, script callbacks.
- `puzzles.rs` (`578` lines): world-specific interactions (tower skeleton, river paddle, boulder push, rock throw, swamp tiles, Connor auto cues).
- `tests.rs` (`3,874` lines) & `talk_tests.rs` (`2,706` lines): unit tests moved verbatim.

Verified: `cargo test --workspace` (`922` passed, `0` warnings) and `cargo build --release -p kq8-viewer -p kq8-cli` (`0` warnings).

---

### Dead City puzzle & save/load bugfixes (Done 2026-12-24, unit/log-verified only)

Fixes for three bugs reported during live play in Dead City, each implemented and verified one step at a time:

1. **Step DC-1 (Hall of Respite `feather.kq` unclickable after drop) — Done:**
   - **Cause:** `TemplateKind::Anim` in `kq8-core/src/world/types.rs` / `spawn.rs` and `kq8-viewer/src/door_view.rs` discarded `TemplateAssets`'s `BOUNDS.KQ` box, `colliderType`, `acceptsInventory`, and `doNotPointAt`, so runtime `loadKQ feather.kq feather ...` created only an `AnimObject` with no `Clickable`. Consequently `move feather 3 ...` did not move a click box, `feather.cs`'s `KQObject::collisionType $1 32` on `EndLoop fall` logged `"object kind not tracked yet"` and did nothing, and clicking the feather hit only the ground.
   - **Fix:** Added `TemplateClick` to `TemplateKind::Anim`, registered a `Clickable` alongside the `AnimObject` in `spawn_prepared_copy` when `bounds` is present (`objects.md` rule 4, `clicking.md`), and updated any matching `Clickable`'s placement whenever `move` moves an `AnimObject` in `world/commands.rs` (not only `KQBoulder`).
   - **Verified:** Unit test `animated_template_feather_moves_click_box_and_becomes_clickable_after_endloop` + headless Dead City run (`skstat.cs` Cue 3/4 -> `feather` spawned with box `[-280, 430, 0]..[270, 610, 50]` -> `EndLoop fall` -> `collisionType feather +32: 0x1 -> 0x21 (clickable false -> true)`).

2. **Step DC-2 (Scales of Justice `scalelt` / `scalert` dishes out of sync with `scale`) — Done:**
   - **Cause:** `loops_move_base` was only enabled for characters and `KQLavaTile` (`world.anims`), whereas `scalelt` and `scalert` are scripted `ActiveObject`s (`world.objects`) whose movements (`sclfldsh.kqs`, `scrcldsh.kqs`, etc.) use play-once whole-object root motion (`objects.md` "Loops that move the whole object" rule 1 & "Animated objects" rule 5). With `loops_move_base = false`, `leftonly` only offset the drawing without moving `base.position`, so switching to `rightbalance` started from `base.position` (level) and overshot past level to the opposite tilt.
   - **Fix:** Added `NamedAnimPlayer::has_play_once_only_root_motion()` (play-once non-zero `frame_steps` translation and no repeating translation loops, keeping `I-2` death-hall stones and rolling rocks drift-free), enabled `loops_move_base` in both `door_view.rs` (`ActiveObject`) and `anim_view.rs` (`AnimObject` + `sync_base_collider`), and applied `a.travel` to `base.position` in `world/update.rs`'s `self.world.objects` loop.
   - **Verified:** Unit test `scale_dish_play_once_root_motion_accumulates_to_level_on_balance` + headless Dead City run at `(217450, 49140)` (`leftonly`: `scalelt` `z = 4960.60`, `scalert` `z = 5662.95`; `rightbalance`: `scalelt` `z = 5310.0015`, `scalert` `z = 5310.0`).

3. **Step DC-3 (Dead City pressure plates `trip2`–`trip5` and portals `portrap2`–`portrap5` broken after save & reload) — Done:**
   - **Cause (A):** `KQObject::collision portrap2 +4` mutates `KQTrap::settings.mask`, which was never persisted in `KeptWorldSnapshot` / `save_game.rs` / `save_export.rs` / `save_import.rs` (`savefile.md` rule 30), so reloaded portal traps reverted to `colliderMask = 0` and ignored Connor while the moved visual swirls `portaa2`–`portaa5` stayed visible.
   - **Cause (B):** `apply_pending_trap_visitors` put saved rock `NoName<n>` visitors into `Trap::pending_trapped` (`traps.md` rule 8c), but stationary restored `WorldInventory` items never moved after reload and never ran a placement overlap test (`traps.md` rule 8b), so they stayed stuck in `pending_trapped` instead of rehydrating into `Trap::inside`. Picking up a rock therefore never fired `Off` on `triptrp2`–`triptrp5`.
   - **Fix:** (A) Tracked `initial_mask` on `Trap`, saved/restored changed `trap_masks: Vec<(String, u32)>` (`kw_trap_mask`) across `KeptWorld`, `KeptWorldSnapshot`, `save_game.rs`, `save_export.rs`, `save_import.rs` (importing `KqTrap::collider_mask` from original `PERS` saves too), `world_build.rs`, and `menu_view.rs`. (B) In `WorldState::apply_pending_trap_visitors`, immediately ran silent overlap rehydration (`t.check(&v)`) for restored in-world items against traps whose `pending_trapped` contains that item's name, moving them into `t.inside` without firing `On`/`Cue 301`.
   - **Verified:** Unit tests `pressure_plate_rock_and_portal_trap_mask_survive_save_reload_and_pickup_releases_plate` plus `save_game` / `save_export` round-trip tests (`928` workspace unit tests pass, `0` warnings).

4. **Step DC-4 (Scale feather `sclfthr.kq` invisible when placed on scale) — Done:**
   - **Cause:** `sclfthr.kq` is unused at start-up and loaded by `scale.cs`/`scalelt.cs`/`scalert.cs` via `loadKQ sclfthr.kq @ $KQObject::loc`, which requires a template in `WorldState::templates` (`words.len() > 2`). `load.rs` only added an unused `load_targets` file to `template_files` when `no_place == true` (no `locX/locY/locZ`), skipping `sclfthr.kq` because it has default coordinates (`220449, 46796, 3455`).
   - **Fix:** In `kq8-viewer/src/load.rs`, registered any `unused` file in `self.load_targets` in `self.template_files` regardless of `no_place` (plain 1-arg `loadKQ foo.kq` still prefers `self.dormant` in `world/spawn.rs`).
   - **Verified:** Headless Dead City run (`loadKQ sclfthr.kq @ 220450 49140 5310 0 0 -1.57` -> `copy NoName30 of sclfthr.kq drawn at (220450, 49140, 5310), 1 part(s)`).

5. **Step DC-5 (Dead City ground flames `coaltrap.01..13` don't hurt Connor) — Done:**
   - **Cause:** `newworld.cs` places `coaltrap.01..13` with `z = -2` (surface height), but `load.rs::place_trap` only snapped `z == -1.0` (floor grid) and left `z = -2.0` underground.
   - **Fix:** In `kq8-viewer/src/load.rs::place_trap`, snapped `z == -2.0` to `terrain.ground_at(Level::Surface, x, y)` (`objects.md` "Height" rule 1).
   - **Verified:** Headless Dead City run walking onto `coaltrap.01` at `(118527, 80633)` -> `locZ -2 -> surface height 864`, fires `On Connor` -> `KQObject::lightOnFire Connor 1` -> `liquid damage ... flags 0x244 ... damage 1, kind Fire`.

6. **Step DC-6 (Freeing the girl — `girltrap` never fires `Cue 302 girlbx.02`) — Done:**
   - **Cause:** `girltrap.cs` waits for `Cue 302 girlbx.02` (leaving while another visitor remains inside). `girlbump.01` and `girlbump.02` (`colliderType = 0x1`) overlap `girltrap` (`mask = 0x1`) alongside `girlbx.02`, and per `traps.md` rule 8b (`Q202 b`) any collider entering the collision world immediately tests overlap against matching active traps. Because rule 8b was only wired for dropped `WorldInventory` items and not for static `BoxCollider`s in `draw_distance::apply_collider_switches`, `girlbump.01`/`girlbump.02` never entered `girltrap.inside`, so pushing `girlbx.02` out fired `Off` instead of `Cue 302`. Also `place_of` did not track pushed non-clickable box positions for `checkDistance girltrap girlbx.02 3200`.
   - **Fix:** In `kq8-viewer/src/draw_distance.rs::apply_collider_switches`, tested restored `BoxCollider`s (`on == true`) and initially-active colliders once on the first pass against traps via `Active::object_moved` (`traps.md` rule 8b); tracked pushed non-clickable box placements in `WorldState::pushed_places` for `place_of` / `checkDistance`.
   - **Verified:** Unit test `girltrap_fires_cue_302_and_frees_girl_when_bumper_overlaps_and_box_pushed_out` + headless Dead City run at `(66000, 66500)` (`girltrap` `inside now: [girlbump.01, girlbump.02, girlbx.02]`).

7. **Step DC-7 (`HSwitch1` first click does not move or play sound) — Done:**
   - **Cause:** `HSwitch1.kq` (`classType=KQDoor`) starts open with `currAnimName=opened` and `state=1` (`DoorState::Opened`, `savefile.md` rule 25, `Q208`), so `HSwitch1.cs` sends `KQDoorEvent 2` (close) on the first click. `load.rs` only set `initial_door_state` from saved games (`kept_doors`) and ignored `state=` in the `.kq` file, so `HSwitch1` initialized as `DoorState::Closed` and ignored `KQDoorEvent 2` on the first click.
   - **Fix:** In `kq8-viewer/src/load.rs`, read `s.number("state")` via `DoorState::from_pers` as a fallback when `kept_doors` has no saved override.
   - **Verified:** Headless Dead City run clicking `HSwitch1` (`update 10: KQDoorEvent 2 to HSwitch1: state opened -> closing`, `update 13: playsound switch.aud`, `update 16: state closed`).

8. **Step DC-8 (Scale feather `sclfthr.kq` hangs in mid-air instead of riding the dish) — Done:**
   - **Cause:** `sclfthr.kq` sets `useGravity=1`, `keepOnGround=1`, `stepUpAmount=300`, `stepDownAmount=300`, `colliderMask=5`, `collisionShape=1` so the engine's `Mover` drops it onto the dish and rides it up/down as the dish collider moves. Because `sclfthr.kq` was spawned as a static `TemplateKind::Still` with no `Mover`, it stayed frozen at its initial `move` height.
   - **Fix:** Carried optional `StillGravity` (`collision_mask`, `keep_on_ground`, `step_up`, `step_down`) on `TemplateKind::Still` when `useGravity != 0`, created a `Mover::character(...)` in `WorldState::still_movers` on spawn (updated on `move`, removed on `deleteObject`), and stepped `still_movers` every 1/15 s update in `door_view::character_gravity` (updating `Clickable` placement, Bevy `Transform`, and `ObjectColliders`).
   - **Verified:** Unit test `still_gravity_copy_sclfthr_lands_on_and_rides_moving_scale_dish` + headless Dead City run (`NoName30` spawns at `z = 3760`, lands on `scalert` at `z = 3273.5`, and rides down with `scalert` to `z = 3030.8`).

---

### Automated cutscene audit

The plan for finding stuck or softlocking cutscenes across all 12 worlds (static checker `kq8 cutscene-audit`, followed by a `--turbo` headless watchdog and batch runner in `kq8r`) lives in its own document: [docs/CUTSCENE-AUDIT.md](CUTSCENE-AUDIT.md).

---

### Save slot thumbnail capture & 8-bit world-palette decode (2026-12-26)

Already studied in `docs/behaviour/main-menu.md` (rules 7, 22, "Do not reproduce" #3), `docs/behaviour/submenus.md` (rules 7, 10.3), `docs/behaviour/savefile.md` (rule 2.8), and `docs/behaviour/interface.md` (rule 1h). No new study session is needed.

1. **Core encoder & world-palette mapping (`crates/kq8-core/src/submenus.rs`):**
   - `THUMBNAIL_PAL_24BIT` (`999`), `quantize_rgb_to_palette` (smallest Manhattan distance `|ΔR| + |ΔG| + |ΔB|`), `encode_thumbnail_rgba` (nearest-pixel downsample to `160 × 120`, 19,200 indices), and `world_palette_filename` (maps world name to `GAME/Resource/*.ppl` for 8-bit DirectDraw saves).
   - Unit tests for quantization, downsampling/round-trip, 8-bit world-palette decoding, and world-name mapping.
2. **Live framebuffer capture & 8-bit decode (`crates/kq8-viewer`):**
   - `world_build.rs`: pause `playing` and `running` while a 1-frame thumbnail capture is in flight.
   - `menu_view.rs`: split `open_from_gameplay` into `request_open_from_gameplay` (pauses audio, clears stale thumbnail, hides visible gameplay UI nodes, spawns `Screenshot::primary_window()` with `On<ScreenshotCaptured>` observer) and `finish_open_from_gameplay` (restores UI visibility, preserves captured thumbnail, opens Main Menu). Handle both `RGBA` and `BGRA` swapchain formats in `extract_image_rgba`. Track `sl_preview_rev` in `MenuDrawKey` so switching directly between two non-empty previews always redraws. Decode non-`999` original saves using the archive's `worldName` palette.
   - `gui_view.rs`: route top-bar mask button and Portal Yes/No Escape menu opens through `request_open_from_gameplay`.

---

## M7 — Improvements over the original

Optional modern improvements built on top of the finished 1998 game, keeping
classic 1998 behaviour 100% preserved behind `--original`.

### Optional path tracing experiment (branch only, 2026-12-27)

**Dynamic hybrid plan (2026-12-27).** Keep Bevy drawing visible triangles.
Compute lighting each frame on the display GPU. Ship only the executable
and read the player's original assets. Keep the old terrain experiment
separate for comparison. Original mode always bypasses both.

1. **Done for terrain and buildings.** Expose linear unlit colour, world position in metres and geometric face
   direction at each Daventry ground and building pixel. Verify with
   opt-in diagnostic views, scripted cycling, material counts and bypass logs.
   Keep distance cuts and alpha. No bake or extra files.
2. **Ray query milestone (implemented).** Add a separate opt-in Daventry check. Use
   the display adapter and its queue, with a normal renderer fallback
   when hardware queries are unavailable. Reuse the static terrain and
   opaque building triangles in Bevy metres. Keep the search structure
   for this world only. Check hit distances against known triangles and
   log both ground and building results before changing visible lighting.
   No terrain bake, save data or distributed assets.
3. **Direct sun (implemented for static surfaces).** Opt in with `--pt-sun`. Each frame draw the static
   triangle list from the active camera into a temporary 960 by 720
   lighting image. Trace toward Daventry's sun from front-lit surfaces.
   Keep ambient light in shadow. Check depth before applying this image
   to ground and buildings, preserving fog, opacity and brightness.
   Compare with the original maps using **]**. Log lit and blocked
   samples, frame times and reload. Keep other worlds, unsupported
   devices and Original mode on their existing lighting.
4. **One bounce (implemented for static surfaces).** Add `--pt-bounce` for real-time reflected sunlight.
   Sample directions per surface with more weight near its normal.
   At each hit check the path to the sun and tint reflected light with
   the triangle texture average. Keep direct sunlight identical
   for comparison. Cycle bounce, direct and original maps with **]**.
   Measure light above ambient on blocked pixels and time the lighting
   pass on both APIs. Rebuild after reload and keep the off modes intact.
   Spatial and temporal noise filtering follow separately.
   **Traced skylight (implemented).** The player could barely distinguish the two traced
   views at spawn. Replace uniform ambient in bounce mode with light
   from unobstructed upward paths. Use Daventry's ambient as the horizon
   colour and twice that strength overhead. Sample eight directions and
   include skylight reflected once off sunless surfaces. Keep the direct
   comparison and existing **]** sequence. Count darker as well as
   brighter blocked samples, check final screen values and GPU times
   on both backends, and verify reload and bypass. Scripted mode switches
   also compare per-pixel brightness sums in memory to measure local
   contrast without saving images.
5. **Cottage lantern (implemented).** Start with Daventry's `lamp01.13` in
   `--pt-bounce`. Read the live surface light list after animation and
   visibility updates. Use the model's own flicker, position and fade
   length with an experimental red-orange tint. Check for obstructions
   only between a receiver and the lamp, including at one diffuse bounce.
   Disable the contribution when dynamic lights are off or the source
   disappears. Keep the existing comparison modes. Measure the same
   camera with and without this source, test reload and both APIs.
6. **Bounce comparison (implemented).** In Daventry bounce mode, use **[** to
   step through 0, 1, 2, 3, 4 and 8 reflections and Shift+[ to reverse.
   Keep eight initial paths, the sky, direct sun and lantern fixed.
   Extend each path one surface at a time, multiplying by that surface's
   reflectance. Stop at sky or the selected limit. Default to one.
   Show the active count, frame rate and a new GPU timing sample after
   changes. Compare pub floor, wall and ceiling orientations in the log.
   Keep the setting local to the launch. Retain **]** and Original bypass.
7. **Bounce material comparison (implemented).** Keep the original texture estimate
   by default. Use Shift+] to cycle original, corrected and neutral at the
   same depth. Corrected lifts dark texture averages while keeping their
   tint. Neutral returns 50% in every channel. Apply this only when
   reflecting light, leaving visible textures, direct light and sky alone.
   Pass the choice to the GPU each frame. Restart timing and report the
   effective reflectance on switches. Compare the same pub view at two
   bounces and use zero as a control. No asset or save changes.
8. **Dynamic point lights (implemented for static surfaces).** Replace the single cottage source with the
   live surface light list (object-lighting.md rules 3, 16, 26, 26b, 37).
   Share the model renderer's 128-light budget. Preserve animation, owner
   removal and the dynamic lighting switch. Check distance and angle
   before a finite shadow ray at the visible surface and each bounce.
   Give short lights a longer, smoothly fading tail for room lighting.
   Allow range and power comparisons, isolation by owner for diagnosis
   and a live Ctrl+] switch for traced lights only. Measure the pub
   chandelier and entrance lantern separately, then together. No new
   assets or changes to saved state, classic rendering or model lighting.
   **Pub chandelier adjustment (implemented).** Keep the three light nodes and
   hue, give each flame independent smooth random brightness changes
   and extend their outer fade separately from the bright core. Restrict
   this to the Daventry owner named `chandlir`. Check source variation,
   distant illumination and the cottage control in the logs.
   **Offline feasibility study (test only).** Use the pub geometry and stock
   surface maps to test whether bright regions predict plausible
   point lights near the dartboards. Fit on a subset of surfaces and
   score on separate surfaces. Check sensitivity to the subset and a
   known-source control. Keep the study out of the renderer and saves.
9. **Shadow detail (implemented).** In Daventry bounce mode compare no fill,
   a uniform minimum and a minimum reduced near occluding geometry.
   Reuse the first hit of each of the eight existing paths to estimate
   how much open space surrounds the surface. Add only enough neutral
   light to lift deep shadows smoothly, leaving bright areas, textures,
   light sources and subsequent bounces alone. Keep original maps out
   of the calculation. Control mode and level live and measure the same
   pub samples before and after. Exposure and tone mapping can wait.
10. Follow moving geometry and scripted lights. Preserve puzzle lighting
   until replacements work. Test reload and transitions.
11. Extend material responses and reflections, then profile other worlds.
   Defer art tuning and presets.


The [path tracing plan](PATH-TRACING.md) tests whether light bouncing
between surfaces improves play enough to justify the work. No renderer
change has shipped. Keep future game integration inside `kq8-viewer`,
off by default. Resolve `GameMode` before graphics setup. Original must bypass
the entire experiment, including device requirements and settings.

1. Measure the existing renderer and prove opt-in, bypass and fallback.
2. Trace a fixed Daventry scene and measure a real indirect light bounce.
   Compare it with the current image and a cheaper hybrid in motion.
3. Only if worthwhile, follow moving geometry and scripted lighting, then
   test save/load, world changes and cost across the 12 worlds. Decide
   whether to keep it before adding menu controls or merging into main.

**Standalone hardware and lighting test (done 2026-12-27)**

1. Use a separate `kq8-pt-lab` diagnostic outside the default build.
   This lets us test the locked graphics library without enabling any
   experimental device features in the game, even in Enhanced. No game
   assets, game settings, saves or window required.
2. Enumerate Vulkan and DX12 adapters, record available ray queries and
   limits, and attempt a real device and shader on supported hardware.
   Report unsupported paths separately from failed tests.
3. Make a small original scene from triangles. Compare direct light,
   one diffuse bounce and a control with the coloured wall removed.
   Log numerical checks, timings and save comparison images locally.
   Test the viewer baseline and mode matrix when introducing viewer hooks.

Both APIs passed the shadow and bounce checks on the RTX 4060 Ti.
The lab requests experimental ray queries only in its own process and
shares the viewer's locked wgpu version. The default viewer build has no
dependency on the lab. [Results and reproduction steps](PATH-TRACING.md#hardware-test).
**Playable Daventry experiment (implemented, log-checked 2026-12-27)**

1. Gate an optional GPU helper behind both the viewer feature and the
   launch request. Original bypasses the helper before any device work.
2. At world read, trace sunlight, skylight and one diffuse bounce at
   ground samples against the actual terrain and placed opaque buildings.
   Use the game's sun direction and approximate reflectance from texture
   colours. Keep the result as a temporary replacement ground light map.
3. Compare in play with a key, keeping point lights, fog, the UI and
   simulation intact. Recompute on reload. Other worlds and unsupported
   devices keep the existing map. Log the geometry, timings and difference
   and verify the original, comparison and reload paths.


#### Fullscreen lighting reconstruction (implemented 2026-12-28)

1. Measure the current trace pass and the depth test against actual displayed
   terrain and walls at the pub and outdoors. Use numerical results from the
   GPU and record physical viewport sizes and aspect ratios.
2. Keep tracing at 960 by 720. Store each sample's face direction and reciprocal
   depth at full precision. Use the GPU's projected depth, which follows
   reciprocal distance for the perspective camera. Predict it at each trace
   sample from its screen-space depth slope. Accept only matching planes and
   faces. Filter compatible samples from the same direct-shadow side and search
   locally at edges before using the existing map fallback.
3. Count old rejections, accepted samples, edge recovery and remaining map
   fallback on demand. Compare Vulkan and DX12 at the default and larger
   viewport sizes. Check that viewport changes use the current camera and
   leave the lighting settings and Original mode intact.

The [GPU captures and timings](PATH-TRACING.md#instrumented-checks-on-the-rtx-4060-ti)
verify same-plane rejection and recovery. The player will check appearance.


### M7 Step 1 — Separate Original Menu (`--original`) & New Enhanced Options Menu

- **Two launch modes (`GameMode`):**
  - **Enhanced (default):** Launches the same KQ8-styled Main Menu, while **Options** opens the new KQ8R pages (**Options**, **Enhanced Graphics**, and **Enhancements**) using the original fonts, images, palette, and sounds on the `640×480` layout. Default first-launch window is **Windowed** at 4:3 (`960×720`), with **Smooth Animations** off and **Widescreen HUD** off.
  - **Original (`--original`):** Launches in a 4:3 windowed `960×720` window capped at **15 FPS**, runs the untouched 1998 Options and Graphics menus (`DirectDraw`/`Direct3D`/`3Dfx`, `640×480`/`800×600`), uses its own isolated config folder (`<user_dir>/original/` for `Options.cs` and `movekeys.kq`, starting from stock `MASK/` defaults while sharing `<user_dir>/save/`), never reads `kq8r.cfg`, and locks all M7 enhancements off (`--smooth`, `--corners`, and `F6` disabled).
- **Two config files (never touching `MASK/`):**
  - `Options.cs` stays in the exact original 10-line format for shared classic settings (volumes, subtitles, starting help, dynamic lighting, shadows, brightness).
  - `kq8r.cfg` in `kq8r/` or `kq8-artifacts/user/` stores Enhanced display, filtering, camera, animation, HUD and extra key preferences. Original mode ignores it.
- **Sub-pages under Enhanced Options:**
  - **Enhanced Graphics** keeps the existing display modes, frame cap, lighting, shadows and brightness. Aspect Ratio filters the Resolution list. Borderless uses the desktop size. Fullscreen lists only monitor modes. The 3D camera supports Off, SMAA or FXAA. Anisotropic filtering applies to surface textures only.
  - **Enhancements** retains Smooth Animations, Smooth Join, Widescreen HUD and the third- and first-person camera choices.
- **Steps:**
  - **M7-1a — Done:** `crates/kq8-core/src/kq8r_settings.rs` and `--original` CLI flag / startup config loading in `main.rs`.
  - **M7-1b — Done:** `crates/kq8-core/src/kq8r_menu.rs` reusable row/page state machine (`EnhancedOptionsState`, `EnhancedGraphicsState`, `EnhancementsState`) and `MenuScreen::Enhancements = 9`.
  - **M7-1c — Done:** `crates/kq8-viewer/src/menu_enhanced.rs` renderer and live window-mode helper, wired into `menu_view.rs`.
  - **M7-1d — Done:** Targeted tests, headless verification (Enhanced, Original, save/reload), and doc updates.

### M7 Step 2 — Enhanced 3rd-Person Camera

Optional modern 3D orbit third-person camera attached to **Options → Enhancements → 3rd-Person Camera** (`kq8r.cfg`: `enhanced_3p_camera`). Classic 1998 camera behaviour remains 100% unchanged when disabled or in `--original` mode.

- **Controls:**
  - Hold **right mouse button + drag** to freely orbit around Connor's aim point (`aim_height = 1,400`): horizontal drag orbits yaw around Connor, vertical drag pitches up and down (clamped to `[−1.25, +0.95]` rad to prevent gimbal lock).
  - **Mouse wheel** zooms smoothly in and out within the camera's allowed range (`[min(range.0, 900), range.1]`).
  - **Page Up / Page Down** tilts vertically; **Home** (Center Camera) resets pitch to `−0.25` rad and centers the camera behind Connor.
  - **Trailing orbit** gradually turns behind Connor while he moves horizontally. Holding the orbit button, tilting, or zooming gives the player control of that update. Standing still leaves the chosen angle in place.
- **Anti-snag wall & ground avoidance:**
  - Padded **5-ray spring-arm cone** from Connor's aim point to `desired_pos ± right/up * 120` with a `140`-unit pull-in margin and `250`-unit minimum distance from the aim point.
  - **Asymmetric damping**: pulls in immediately when an obstacle blocks the rays (never clips inside walls), and eases smoothly back out (`0.25` per 15 Hz tick) once clear, without corrupting the player's desired orbit distance or yaw/pitch.
  - **Ground clearance**: keeps the camera at least `180` units above the terrain under it and always re-aims cleanly at Connor's aim point.
- **Integration & persistence:**
  - Wired to **Options → Enhancements → 3rd-Person Camera** (`kq8r.cfg`: `enhanced_3p_camera`), locked off in `--original`.
  - Syncs smoothly from the current camera pose when toggled on, after cutscenes/flights/cuts, after exiting first-person mode, and after save reload (`GameCam::restore`), and carries across world transitions via `WorldChange::options`.
- **Steps:**
  - **M7-2a — Done:** Core enhanced 3P orbit math, padded 5-ray spring-arm avoidance, ground clearance, and unit tests in `crates/kq8-core/src/camera.rs`.
  - **M7-2b — Done:** Enable **3rd-Person Camera** toggle (row 3) in `crates/kq8-core/src/kq8r_menu.rs`.
  - **M7-2c — Done:** Wire scroll input, `set_enhanced_3p`, save/world-change sync, and live menu toggle in `crates/kq8-viewer/src/{game_camera,world_build,main,menu_view}.rs`.
  - **M7-2d — Done:** Targeted unit tests, headless Enhanced/Original/save-reload checks, framing tuned (`ENHANCED_VIEW_TILT_OFFSET = -0.2`, default pitch `-0.05`, pitch range `[-1.15, +1.15]`), and confirmed live by user (2026-12-27).
  - **Trailing orbit — Implemented:** Based on the user's request for the feel of the classic distance rule in [camera.md](behaviour/camera.md#distance-normal-mode-the-default). Each eligible update closes 8% of the angle toward the spot behind Connor, up to 0.045 rad per update at 15 Hz. Auto-turn pauses during scripted control and starts from the restored angle after a cut or load.

### M7 Step 3 — Enhanced 1st-Person Camera (FPS Mode)

Optional modern FPS first-person camera attached to **Options → Enhancements → 1st-Person Camera** (`kq8r.cfg`: `enhanced_1p_camera`, locked off in `--original`). Classic first-person mode (`first-person.md`) remains 100% unchanged when disabled.

- **Controls (when enabled and in first-person mode via `F2`):**
  - **Zero-latency mouse look**: free mouse movement runs every render frame (`Update`, 60–144+ Hz) directly on `fps_yaw`/`fps_pitch` and Connor's heading (`ConnorSim::set_fps_heading`), clamping pitch to `[−1.25, +1.35]` rad without auto-resetting on walk. Hills and ramps change eye height as Connor moves. The look angle follows the player's input.
  - **Cursor lock and right-click toggle** keeps the active gameplay pointer's click point at the center while the system cursor is hidden. Right-click releases the grab and moves the system cursor to that spot. Right-click over the world to resume mouse look. Right-click on an inventory item keeps the cursor free and plays Connor's remark. Escape menu, F10 debug menu, Magic Map, modal popups, `handsOff`/cutscenes, F5 free camera, and 3rd-person mode still release the grab automatically. While locked, mouse clicks go through the center of the world view and the panels ignore the hidden pointer.
  - **Responsive WASD + side-strafing**: `W`/`S` (or remapped forward/back) and `A`/`D` (or remapped left/right) move immediately at Connor's authentic walk (`75.0`/tick), run (`170.5`/tick), and back (`71.3`/tick) speeds (including diagonals) through `Mover`'s collision and wall-sliding physics, stopping immediately on key release.
- **Steps:**
  - **M7-3a — Done:** Add `tick_with_strafe` in `connor_update.rs` and `enhanced_1p` mouse-look pitch in `camera.rs`.
  - **M7-3b — Done:** Enable **1st-Person Camera** toggle (row 4) in `kq8r_menu.rs`.
  - **M7-3c — Done:** Wire zero-latency FPS mouse look, responsive WASD strafing, centered crosshair, right-click cursor unlock/re-lock toggle, center-screen clicking, and config persistence in `kq8-viewer`.
  - **M7-3d — Done:** Targeted tests, release build, doc updates, and confirmed live by user (2026-12-27).
  - **Cursor polish — Implemented:** The aim marker and the free pointer share an image. Right-click releases the native grab before moving the pointer, and `gui.log` records the center coordinates and the result. Live play **not tested**.
  - **Camera sensitivity** lives on the scrolling Controls page. It adjusts enhanced mouse and stick look from 25% to 200% in five-point steps. The existing `first_person_sensitivity` key keeps old configurations readable.
  - **First-person input fixes — Implemented:** The camera reads the same panel positions as the interface before deciding whether to re-lock. The inventory ignores the hidden pointer during mouse look, and the mini-map slot uses the carried map's remark.
  - **First-person pushing — Implemented:** Enhanced first person stays active during ordinary `Push` and uses `Connerfp.anm` and `fp_push.kqs` from the install. The animation keeps its cadence and its movement is scaled to the third-person push speed. The classic push camera follows [first-person.md](behaviour/first-person.md) section 5.2, and Temple 3 uses its own push animations from [pushing.md](behaviour/pushing.md) rule 13c.
  - **Third-person return after load — Implemented:** A loaded first-person save uses a fallback behind Connor on the return to third person. The starting zoom is 2,500 units, limited by the camera's range. The first drawn frame uses the follow update with obstacle checking even while Connor stands still. Ordinary switches still use the remembered third-person pose described in [first-person.md](behaviour/first-person.md) section 1.5.
  - **F5 free-camera movement — Implemented:** Stop Connor's current player-controlled steps as the free camera takes over, and clear movement, turn, strafe, and jump input while it is active. Scripts and physics keep running. Movement controls return with the game camera.



### Moving shadow experiment (Daventry pub door, 2026-12-28)

1. Read the displayed Pubdoor animation and placement after drawing updates.
   Use the same packed corners, frame blending and movement joins as the model.
   Omit a missing or hidden door. Recreate the pose from the viewer on load.
2. Keep the terrain and building search tree. Add the door as a second
   triangle group only when tracing, rebuilding the small group when its
   pose changes. It blocks rays but contributes no reflected colour yet.
3. Compare lighting with and without that group at the same instant.
   Log pose changes and affected samples for closed, opening and open
   views, then check a reload. Keep other objects and Original unchanged.

### Connor casting traced shadows (Daventry, 2026-12-28)

1. Use the displayed third-person animation, including blended frames and
   turns. Follow the existing first-person, visibility, translucency and
   world shadow rules. Disable Connor's old projected shadow only while
   traced lighting is active so the two shadows never overlap.
2. Give Connor his own group beside the pub door. Reuse the GPU storage
   when the triangle count stays the same and skip unchanged poses.
   Keep model lighting and game state unchanged.
3. Compare the same frame with Connor included and excluded, leaving the
   door in both. Measure pose preparation, GPU submission and tracing
   separately. Check motion, view switches, Original and a save reload.

### Traced lighting on Connor (Daventry, 2026-12-28)

1. Take world positions and surface directions from the same blended
   animation that casts the shadow. Identify each vertex by its packed
   normal index, including first-corner normals on flat materials.
2. Trace sunlight, sky, nearby lamps and diffuse bounces at those points
   using the existing ray scene. Write a small lookup texture on the GPU.
   Keep shadows independent of whether the model receives light.
3. Use the lookup only for lit Connor materials. Keep original lighting
   for missing entries, first-person arms and the original comparison.
   Preserve textures, opacity, fog, brightness and F7. Clear stale results
   on camera switches and rebuild the lookup from the live pose on load.
4. Measure coverage and colour outside and inside the pub. Compare lights
   on and off, both graphics APIs, camera modes, Original and a reload.

### Animated character shadows in Daventry (2026-12-28)

1. Reuse the live character roster and displayed animation slots. Include
   nearby, shown, solid characters allowed by the world and their shadow
   settings. Exclude deleted, unborn, hidden and translucent characters.
   Switch off the old character projection only in traced views.
2. Put those poses in one moving group alongside the door and Connor.
   Reuse the existing GPU allocation while its size is stable. Keep model
   lighting unchanged. The group is rebuilt from the current world on load.
3. Log membership, triangle counts, pose preparation time and the lighting
   difference with only this group excluded. Test a goblin, multiple
   characters, removal, comparison mode, both APIs and save/reload.

### Lighting nearby animated characters (Daventry, 2026-12-28)

1. Give each character its own row in the model lighting texture. Keep
   row zero for Connor. Characters can share the same animation and
   normal indices while standing in different light. Keep the row when
   the displayed animation set changes and allocate fresh rows on load.
2. Use each visible solid character's current blended pose for both
   lighting and shadows. Turning off a shadow category must not turn
   off light received by the model. Keep ordinary lighting for missing
   samples, unlit materials, translucent models and the original view.
3. Trace only active rows and clear unused ones. Measure per-row colour
   and final material lookups. Test a goblin, shared monster animations,
   a lamp change, visibility, original comparison and a save reload.

### Traced lighting for Daventry world models (implemented, 2026-12-28)

1. Give visible static model parts (including stone people and pickups)
   their own packed ranges of lighting samples. Use the current world
   transform and mesh normals so shared meshes can stand in different
   light. Skip hidden parts, deliberate full brightness and effects.
2. Extend the pose lookup to animated scenery, doors, chests and
   scripted props. Keep shadow casting independent. Clear the lighting
   when switching to Original and rebuild from the live world on load.
3. Count visible lookups and missed samples, check a stone person and
   the pub, and verify comparison mode and reload. No new saved state.

### Object shadows in Daventry (implemented, 2026-12-28)

1. Keep opaque static props and moving scenery, doors and chests in
   separate shadow groups. Reuse the pub door's existing group. Keep
   the ground and building pass unchanged so props never replace its
   visible surfaces. Skip cutouts until rays can check their textures.
2. Use live placement and inherited visibility, even outside the camera.
   Cache static triangles until membership or placement changes. Use
   the drawn pose for scripted objects. Rebuild from live data on reload.
3. Measure each group's effect independently. Exercise ray blocking
   and removal on Vulkan without creating a game window.

### Shadow overlap and soft edges (implemented, Daventry, 2026-12-28)

1. Disable cached plain-object projections in traced views, including
   the reconstruction check. Invalidate hidden meshes so returning
   to Original rebuilds them. Leave the original settings untouched.
2. Sample a small disk for direct sun and lamps. Check the centre and
   rim before spending extra rays at partial shadows. Keep the pattern
   stable and the secondary bounce budget unchanged.
3. Use the windowless display shader test to compare contact and distant
   shadow widths and verify complete blockage, movement and removal.

### Pub lighting profile (implemented, 2026-12-28)

1. Opt in to a single GPU timing study at trace frame 62. Capture the
   live camera, geometry, poses, lamp strengths and bounce settings in
   memory only. Keep normal rendering and saved game data unchanged.
2. Time the model pass separately from terrain and buildings. Replay
   the same surfaces with one lighting cost changed at a time. Rotate
   the order to reduce warm-up and clock bias. Restore the complete
   lighting before presenting the frame.
3. Log median timings and variation. Compare overlapping costs as
   separate experiments, never as additive parts of a frame. Choose
   the next optimization from measurements before changing quality.

### Direct lamp shadow cost (implemented, 2026-12-29)

1. Keep sunlight, secondary rays, lamp reach and flame size unchanged.
   Direct lamp visibility can stop at the first opaque hit. For ground
   and buildings keep the centre and four rim probes and refine mixed
   areas with a smaller symmetric inner ring. Models keep full sampling.
2. Compare old and new lighting on exactly the same scene in the
   opt-in GPU profiler. Record timings, linear colour differences and
   shadow widths. Keep the old pattern available as a measurement control.
3. Check the synthetic scene without a window and profile one live pub
   frame. No changes to game state or save files.

### Pub chandelier investigation (completed, 2026-12-29)

1. Read the stock chandelier in memory. Check each light against each
   shadow-casting material across all animation frames, including rays
   toward the floor and the sides. Treat the flame cards as unlit.
2. In an opt-in pub measurement replay the same view with only the
   named chandelier's shadow triangles varied. Measure its three lights
   by subtracting a matching draw without them for each geometry choice.
   Keep other scene geometry and lighting identical and restore the
   complete shadow scene before presenting. No change to normal play.

### Indirect lighting study (completed, 2026-12-29)

1. Add an opt-in GPU study for one frozen view. Compare eight, four,
   two and one diffuse paths per surface sample, keeping the bounce
   depth, direct light, geometry and lamp strengths fixed. Rotate the
   timing order. Compare errors with an independently seeded 128-path
   reference to avoid mistaking noise in the baseline for detail.
2. Save only the bounced light and shadow fill in an extra GPU target
   during the study. Try small and wider spatial filters with normal,
   depth and shadow checks. Keep direct sunlight and lamps local to
   each pixel. Time the extra GPU pass and measure error at boundaries.
3. Run a windowless check and a single muted pub profile. Restore normal
   lighting before presentation. No change to default rendering or saves.

### Live indirect filter (implemented, 2026-12-29)

1. In traced bounce mode use four directions for ground and buildings.
   Keep eight on models. Retain the eight-ray unfiltered comparison with
   Ctrl+Backslash, and show the active choice in the lighting label.
2. Run the measured 5 by 5 filter after the surface pass. Preserve
   per-pixel direct lighting and signed depth. Reject neighbours across
   face, depth and sun-shadow changes. Use only the current frame.
   Keep direct sun, Original mode and profiling controls independent.
3. Include filtering in the lighting timer. Check direct shadow edges
   and indirect smoothing without a window, then compare the two live
   modes in one short pub run. No changes to gameplay or save data.

### Daventry water material (experimental, off by default) (2026-12-29)

1. Use the stock terrain flags per square to identify plain water at
   world load. Exclude swamp and hazardous liquids. Leave unknowns matte.
2. In bounce mode trace a reflection from visible water toward the sky
   or scene. Blend by viewing angle, retaining the original animated
   texture as a tint. Keep reflections separate from filtered bounce.
3. Log coverage and provide a diffuse comparison. Check with windowless
   GPU tests. No new assets, gameplay changes or saved state.

### Connor metal material (implemented) (2026-12-29)

1. Start with named weapon textures and Connor's active metal body
   armour in Daventry. Use the existing skin list on equipment changes.
   Exclude the face, invisible skins and unrecognised materials.
2. For third-person bounce lighting, reuse sun and lamp visibility at
   Connor's animated corners. Send a separate view-dependent highlight
   alongside the diffuse colour. Limit it to plausible metal colours
   before haze. Leave gameplay, saved data and Original mode alone.
3. Add a live matte comparison and check the response without a window.
4. After the subtle first trial, measure colour selection on stock gear.
   Strengthen highlights over a wider range of angles while preserving
   shadow visibility, the matte comparison and dark texture outlines.

### Daventry plate material trial (implemented, 2026-12-29)

1. Compare the original plate-only and unarmoured textures in memory.
   Identify steel regions and painted lighting before choosing a mask.
2. Test a per-pixel metal and roughness response on that outfit. Retain
   its stock details and existing shadow tests. Keep a comparison with
   the previous sheen and leave other outfits and gameplay unchanged.
3. Check the mask and light response numerically without a game window.

### Preserve painted scale overlaps (2026-12-29)

1. Measure the painted dark-to-light transitions on the stock torso.
2. Keep painted shading as the base. Treat dark overlaps as sheltered
   from reflections and give exposed scales a shallow directional tilt
   instead of deriving a dome from each painted highlight.
3. Check coverage and slopes on the stock map without a viewer window.

### Live plate tuning (implemented, 2026-12-29)

1. Use the player-selected percentages for new plate settings files.
   Shine is 200, roughness 50, relief 100 and paint 10. Keep existing files.
2. Read four bounded percentages from optional plate.cfg alongside the
   enhanced user settings. Check for edits twice per second in bounce
   mode. Preserve the last valid values during incomplete edits.
3. Apply tuning to existing and newly equipped plate materials only.
   Test settings reload without opening the game. No save fields change.

### Modern controls integration plan (2026-12-29)

1. Bring over ksavila's camera and controller work from KQ8-REA in small,
   credited steps. Keep our existing menus, save format and M7 camera.
2. Offer Original, Enhanced and Modern in the Enhanced camera selector.
   Read old camera preferences and keep first-person settings independent.
3. Connect controller movement, looking, actions, menus and inventory to
   the compatible cameras. Keep the original launch isolated from all new input.
4. Check both launch modes with targeted tests and logs, including reload.

### Modern controls input and targeting (2026-12-29)

1. Reuse the existing cursor lock and click handling. Use one center ray
   for target feedback and actions, keeping conversation and combat distinct.
2. Read ksavila's controller mappings only in Enhanced launches. Route input
   through existing movement, camera, menu, inventory and world actions.
   Release input on focus loss, disconnect, menu transitions and cutscenes.
3. Show contextual hints, check simulated pad and camera behavior, and check
   the existing save/load paths. Controller state is transient.

The viewer installs `gamepad_input.rs` and `modern_aim.rs` only on an
Enhanced launch. The Original camera choice inside that launch still
allows a controller. The separate `--original` launch never installs
either input or targeting system.

`gamepad_input.rs` reads the controller and asks `gamepad.rs` what each
button does in the current screen. Movement and menu buttons use the
player's key bindings for one frame. Real keys stay down until the player
releases them. The inventory selector uses the existing item actions,
including the checks for held items. It displays a list one item at a time.
The map uses the usual saved map view. The selected inventory index,
controller prompts and button history are temporary. `pad_help.rs` and
`modern_help.rs` supply the relevant control tips.

`door_view.rs` traces a line through the center of the view for both
the target preview and the actual click. It checks the preview once per
world update and checks again on each click. Only a click queues an action.
The Modern camera starts the line near Connor so scenery behind his
shoulder does not catch it. `modern_aim.rs` draws the dot, range ring
and input hints. A scripted `--key pad:x,37` simulates X at frame 37.

### Modern controls follow-up (2026-12-29)

1. Draw the Modern camera every frame, blending back after changes of view.
   Keep saved poses and interaction in sync with the displayed view.
2. Use ksavila's contextual controller hints, inventory outline and healing
   selection on the existing HUD.
3. Offer Keyboard and Gamepad tabs on the Enhanced Controls page while
   retaining the three camera choices. Verify both launch modes and reload.
4. Finally, suppress the crosshair preview for every Swamp puzzle tile.
   Leave actual clicks and puzzle scripts alone.

### Enhanced menu integration (2026-12-29)

1. Adapt the forks' slider percentages to the existing menu renderer.
2. Add monitor-aware size selection to Graphics. Keep the existing display
   modes and the current default size until a player makes a selection.
3. Move sensitivity into the scrolling Keyboard and Gamepad Controls page.
   Preserve the remaining Enhancements rows and the existing settings file.
4. Check keyboard, mouse and pad navigation, saved preferences and the
   original launch with targeted tests and logs. The original menus and
   display path stay independent of these additions.

5. Include the fork's Off/SMAA/FXAA choice and Off/4x/8x/16x anisotropic
   filtering on 3D surfaces. Apply only in Enhanced, including new worlds.
6. Use 25-200% sensitivity for enhanced mouse and stick look. Store the
   extra Modern keyboard bindings in kq8r.cfg and keep pad bindings fixed.

### Path-tracing branch sync (2026-12-29)

Keep the lighting experiments and bring in the controls and graphics menus
from main. Register both sets of systems independently, keep their Enhanced
mode checks and test both launch modes with path tracing compiled in.

### Modern camera follow-up from ksavila PR #2 (2026-12-29)

1. Keep the three menu choices and add a one-run camera override. Apply the
   original launch lock last and preserve the saved setting on menu writes.
2. Make Modern yield to scripted views and special movement. Limit turning
   per simulation tick and preserve the angle when resuming a nearby view.
3. Match crosshair previews to weapon and interaction rules. Keep the
   existing controller actions, river distances and Swamp puzzle protection.
4. Let the inventory key release the cursor, support right-drag look and
   keep interface scrolling separate from zoom. Smooth shake only for drawing.
5. Verify both launch modes, configuration, transitions and save/load.
   Source: https://github.com/Eric-lz/KQ8R/pull/2 (fe9da1f7).

### 2026-12-29 — Port the KQ8-REA fixes

1. Compare each patch with the current movement, collision and script rules.
   Port the gate, pillar, pedestal walk, tower and portal corrections separately.
2. Correct dormant actors and attack timing. Check what survives a save and load.
3. Correct item clicks, animated DX12 drawing and building distance checks.
   Protect Enhanced fullscreen selection against refused display modes.
4. Check whether the fork's delayed fall request exists here before changing it.
5. Use focused tests and logs in both modes. Keep original game rules shared
   and leave Enhanced-only display choices disabled in Original.

### Follow-up to the KQ8-REA playtest

1. Keep the building origin test and include the room geometry when its
   origin is remote. Check Gnome's starting floor with haze enabled.
2. Keep the Modern aiming overlay alive through world teardown and reload.
3. Read the saved Swamp kettle flag before the first movement update and
   restore both clean water materials and the matching ground damage flags.
4. Exclude the Ice World elevator's script-only destination marker from
   physical blocking. Check walking and the elevator prompt independently.
5. Verify both launch modes with isolated runtime logs and targeted tests.

## Enhanced directional shadows (2026-12-30)

Plan before implementation

1. Keep the old projected triangles for Original mode. In Enhanced mode use
   the same visible model frames, sun direction, masks and script switches.
2. Draw those triangles once into a shared 2048-square depth image on the
   graphics card. Follow Connor in whole image pixels over a 30,000-unit
   span. Keep the map separate from the gameplay camera and activity tests.
3. Compare ground and building points with that image before haze. Blend
   neighbouring comparisons for softer edges and fade near the boundary.
   Keep baked light maps. No new saved state or game files.
4. Test projection, overlap and range, then check both launch modes in
   logs, including live shadow switches. Measure preparation time and
   check shader errors. Keep visual checks for the player.

Implementation

`crates/kq8-viewer/src/shadow_map.rs` checks the launch mode at startup.
Original registers the projected shadow systems and supplies zero projection
rows to the shared ground and building shaders. Improved Shadows collects the
existing model triangles on the CPU, then sends them to the graphics card
in one draw. The nearest depth along each sun ray wins. The two surfaces
use the same four neighbouring depth comparisons and fade across the outer
fifth of the map. Ordinary lighting and haze still apply.

The map spans 30,000 units **across** the sun's view, with Connor in the
middle. It replaces the old vertical terrain and nearby building cutoffs.
It does not keep an actor visible beyond the game's draw distance. Only
eligible models write depth, so a floor between a caster and a lower
surface cannot block the shadow. With smoothing off the model points
come from the animation frame cache.

### Improved Shadows switch (2026-12-30)

1. Add an On by default setting under Options > Enhancements and save it
   in kq8r.cfg. Leave the separate Graphics shadow categories alone.
2. On resuming play, run just the chosen renderer. Clear the sun projection
   when switching off and hide cached projected meshes when switching on.
   Original mode always registers only the projected renderer.
3. Check mouse and keyboard navigation, persistence, switching both ways,
   and Original mode with an Enhanced settings file present.

The Enhanced viewer reads `improved_shadows` from the menu when play
resumes. Switching off clears the projection rows and the triangle list.
Switching on removes cached classic meshes from the camera's view without
changing which ones are hidden by gameplay. Switching back restores their
normal camera layer. The quality selector below replaces the On/Off switch.
The viewer log records each switch. `shadow-map.log` contains sun map
counts and `shadows.log` keeps the classic object counts.

### Smooth shadow poses (2026-12-30)

1. Keep the same movement transition weights sent to the model shader
   and the index of each part's triangles. Read the model's actual frame
   and blend amount after animation updates.
2. With Improved Shadows and Smooth Animations both enabled, place each
   corner between frames and then blend from the previous movement, in
   the same order as the visible model. Use the existing single depth pass.
   Leave classic projection and gameplay timing alone.
3. The player requested visual testing on their side. Only check compilation here.

The sun pass uses the packed animation points already in memory. Each
model part's mesh tag supplies the same frame and blend fraction the
graphics card uses. The animation system shares the transition weights
it just uploaded so the shadow never needs a separate timer.

### Shadow quality (2026-12-30)

1. Replace the Improved Shadows toggle with Off, Medium and High. Map
   old enabled values to Medium and disabled values to Off. Default to Medium.
2. Use one depth image sized to the selected quality, with the same
   coverage, animation poses and distance fade. Update the pixel grid
   and receiver bindings together. Keep Original on classic projections.
3. Check settings migration, cycling, projection stability, live changes
   and both launch modes using focused tests and logs.

Medium uses 2048 × 2048 depth samples and High uses 4096 × 4096, stored
as a 6-layer `Depth16Unorm` `2d_array` (`shadow_map.rs`: 48 MiB at Medium,
192 MiB at High; ~0.92 game-unit depth resolution across the 60,000-unit
depth range). Layers `0..3` hold nearest caster depths and layers `3..6`
hold three depth-peeled building occluder bands (`BuildingShadows` cached
and re-rendered only when snapped projection rows or building geometry
change; `BLDG_PEEL_GAP = 480 / 60,000` collapses thin roofs/walls/slabs,
`CASTER_PEEL_GAP = 30 / 60,000` keeps indoor casters close to ceilings
active). Both `building_light.wesl` and `ground_haze.wesl` pick each tap's
band independently so casters above a solid roof or upper floor cannot
shadow lower floors while indoor casters still shadow the floor beneath
them. `building_light` also binds `Mesh::ATTRIBUTE_NORMAL` to skip
back-facing/ceiling surfaces and apply slope-scaled bias and grazing fade.
Both qualities cover 30,000 units across. On resume the viewer replaces
the image for current ground and building materials and remembers the
new image for future materials and world loads. Off uses a `1×1×6`
placeholder like Original, releasing the previous map once unused.

## Enhanced haze and scenery distance (2026-12-30)

**Steps 1–4 implemented.** Enhanced calculates
fog at each pixel. The shared 80-byte buffer (5 × `vec4<f32>`) holds
separate fade rates for ordinary models and scenery, the scenery limit,
the sky colour, and the per-world atmosphere tuning (`curve_power` and
`height_fog`). Zero rates and `[1.0, 0.0, 0.0, 0.0]` atmosphere select
the classic calculations. The buffer keeps its launch mode when the world
or brightness changes. Particles use emitter fog.

**Options → Enhancements** provides three controls right below Improved
Shadows (persisted in `kq8r.cfg`, ignored in `--original`):
- **Atmospheric Fog**: `Original` or `Enhanced` (default `Enhanced`).
- **Draw Distance**: `100%`, `130%`, `150%`, `175%`, or `200%` (default
  `130%`; enabled only when Atmospheric Fog is Enhanced; scales outdoor
  scenery limit and fade end while keeping camera far planes updated).
- **Height Fog**: `Off` or `On` (default `On`; enabled only when
  Atmospheric Fog is Enhanced).

Buildings, doors, and large static scenery (`radius >= 1,000`) are tagged
at load time whenever the launch mode is Enhanced so toggling Atmospheric
Fog live works without reloading the world. In `--original`, all three
controls stay disabled for the entire session.

In Enhanced mode, the three shaders apply a smooth fog curve
(`smoothstep(0.0, 1.0, pow(t, curve_power))`) and camera-relative
height fog calibrated to the normal ~1,800-unit camera height above flat
ground. Low ground mist starts at 35% of `haze_start` (reaching full
mist spread near 105% of `haze_start`, `dy` from `-1800` to `-100`)
while clearing mid-distance rooftops (`dy` from `-400` to `+1400`) and
keeping exact endpoints (`0` near the camera and `1` at full fog at
every height). Outdoor worlds also extend non-scenery object fog end to
`0.96×` of visibility (`25,920` in Daventry instead of `22,950`) so
smaller props stay aligned with surrounding terrain and buildings while
still finishing before their `1.0×` cutoff. Per-world `AtmosphereProfile`
settings keep outdoor worlds at the 1.3× scenery limit (full fog at
1.25×) with tuned curves and mist (Daventry and CastleD `1.25 / 0.48`,
Swamp `0.85 / 0.68`, DeadCity `1.0 / 0.42`, Barren `1.10 / 0.38`,
IceWorld/Snowexit `1.20 / 0.42`). Enclosed worlds (`Gnome`,
`temple1`–`temple4`) keep their original `1.0×` visibility limit and
fog end with height fog disabled.

Scenery includes terrain, buildings, doors, static models, and plain
animated scenery (excluding characters and gameplay movers like boulders,
lava tiles, and push tiles) with a visual bounding-ball radius of at
least 1,000 game units (in Enhanced launches only). The camera can see
these out to 130% of the world's current visibility distance (or the
selected Draw Distance scale). Fog starts at the world's usual distance
and reaches full strength at 125% of visibility.
The final 15% of the fade blends the fog colour into the sky. Scripted
changes to visibility scale both distances together.

For extra scenery, the viewer uses the building or model bounds instead
of a potentially narrow collision box. Doors use their existing bounds.
An explicit drawing layer keeps distant scenery visible to the camera
while excluding it from the extra shadow and wall-light work. Game
activity, collision, sound and character updates keep their own ranges.

Keep each world's colours and mood. A distant roof should
emerge as a silhouette, with its details becoming clearer as Connor
approaches. In Original a wall takes one fog value from its nearest corner.
Most surfaces disappear at 99% fog, so adjacent walls can vanish at
different times. Objects use their origin and terrain uses its vertices.

### Implementation order

Keep each step independently reversible. Verify both launch modes after
each step. With `--original`, use the existing fog and visibility rules
for the entire session, including after settings changes, hotkeys,
launch overrides, world travel and loading a save.

1. **Make the fade continuous at the current range.** In
   `building_light.wesl`, `ground_haze.wesl` and `object_light.wesl`,
   calculate fog from the camera to the actual point being drawn for
   each pixel. Share the distance and colour settings via `HazeBuffer`.
   Blend the lit colour into the haze while preserving material opacity,
   texture cutouts and hidden objects. Remove the wall-by-wall fog
   cutoff in Enhanced. Check long walls, roof seams and point-lit surfaces.
2. **Extend scenery visibility separately from game activity.** In
   `draw_distance.rs`, give terrain, buildings, trees, bridges and large
   rocks a camera-based drawing range. Account for the full size of each
   model and check the camera's far clipping distance. Keep the original
   activity distances for collision, interaction, enemies and sound.
   Leave small items, particles and shadow ranges alone initially. Check
   for missing doors and other parts of distant buildings. Fully obscure
   scenery before removing it, including when the camera moves away
   from Connor. Match the distant background where sky and haze differ.
3. **Tune the atmosphere.** Use a smooth curve that builds slowly and
   reaches full fog before the drawing limit. Try subtle extra mist near
   the ground so high rooftops remain visible longer. Keep the final
   fade complete at every height. Use simple arithmetic in the existing
   shaders, without volumetric fog or extra rendering passes. Preserve
   scripted `setHaze` changes, gradual fog zones and their restoration.
   Start with Daventry's blue-gray palette. Keep Swamp denser, Dead City
   dark, Barren dusty and Ice World pale. Check enclosed areas in Gnome
   and the temples before extending their range.
4. **Add Enhanced Graphics controls.** Offer Atmospheric Fog (Original
   or Enhanced), Draw Distance (100%, 130%, 150%, 175% or 200%) and
   Height Fog (Off or On). Proposed defaults are Enhanced, 130% and On,
   subject to measurements. Height Fog applies only to Enhanced fog.
   Check each combination for a visible cutoff and verify persistence
   across restarts, world changes and save/load.

### Daventry tuning targets

All distances are in game units. These are starting values for testing.

| Measure | Original | Enhanced (step 2) |
| --- | ---: | ---: |
| Building fog starts | 18,000 | 18,000 |
| Building fog reaches full strength | 22,950 | 33,750 |
| Scenery drawing limit | 27,000 | 35,100 |

The current linear fade reaches 50% at 25,875. When tuning the curve
in step 3, keep nearby details clear and finish the fade before the
scenery limit in each world.

### Verification and performance

- Record a repeatable approach to a Daventry building and retreat.
  Log camera position, fog at fixed points across adjacent surfaces,
  visible object and triangle counts, and when scenery stops drawing.
  Check that no visible detail remains at the cutoff. Compare Original
  against the unchanged baseline, including its surface disappearance.
- Repeat with a scripted fog transition and a save/reload inside a fog
  zone. Check that gameplay activation and collision distances stay fixed.
- Compare release builds on the same route, hardware, resolution and
  shadow settings. After warm-up, log median and 95th-percentile frame
  times (the latter tracks slower frames). Compare each range against
  today's Enhanced baseline. Aim for under 5% extra rendering time.
  If needed, reduce the default range or limit which scenery draws
  farther. Record results and any remaining player checks in MODLOG.

## Texture mipmaps, `--original` smooth lock & menu polish (2026-12-30)

- **Mipmaps & cutout protection (`object_light.rs`, `anisotropic.rs`):**
  3D surface textures generate a full RGBA8 sRGB mipmap chain (linear-light
  RGB box filter, safe NPOT folding). The default sampler stays clamped to
  mip level 0 (`lod_max_clamp: 0.0`, `mipmap_filter: Nearest`) so
  `--original` samples level 0 only; Enhanced `anisotropic::sync` lifts
  `lod_max_clamp = 32.0` for `4x`/`8x`/`16x` and resets to level 0 on
  `Off`, while skipping cutout (`settings.cutout != 0`) and `Nearest`
  images. Because Bevy 0.20's `MaterialBindGroupAllocators` do not rebuild
  material bind groups on `AssetEvent::<Image>::Modified` alone (and
  `MaterialPlugin` has no ordering dependency on
  `prepare_assets::<GpuImage>`), `anisotropic::sync` defers
  `touch_materials_for_images` (`&mut *mat`) by one frame so every
  `ObjectMaterial`, `GroundMaterial`, and `BuildingMaterial` rebinds the
  updated `wgpu::Sampler`. `apply_black_cutout` truncates cutout images to
  mip level 0.
- **Anti-aliasing (`anti_alias.rs`):**
  Bevy `"3d"` includes `bevy_anti_alias`, `smaa_luts`, `ktx2`, and
  `zstd_rust`; both `SmaaPlugin` and `FxaaPlugin` execute on `Camera3d`
  (non-HDR sRGB `ViewTarget`, `Tonemapping::None`, `Msaa::Off`). SMAA
  (`SmaaPreset::High`) compares linear light against `SMAA_THRESHOLD = 0.1`,
  so low/mid-contrast edges in dark or hazy areas trigger less than FXAA.
- **`--original` smooth lock (`smooth_view.rs`, `console_words.rs`, `main.rs`):**
  `smooth_view::lock_off_for_original()` locks smoothing and joins off for
  the entire `--original` session so console commands (`smooth`,
  `smooth on`, `smooth join`) cannot override `--original`.
- **Menu & classic HUD polish (`kq8r_menu.rs`, `controls_page.rs`, `menu_view.rs`, `gui_view.rs`, `talk_view.rs`):**
  Enhanced Graphics skips disabled `Aspect Ratio`/`Resolution` rows in
  `Borderless` and adds missing menu sounds across Enhanced Graphics and
  Enhanced Controls (leaving hidden `Ctrl` row 10 unchanged). Classic
  `--original` Graphics `640×480`/`800×600` updates `Gui` and
  `CaptionStyle` live.

### Ray Tracing submenu under Options → Graphics (2026-12-30, path-tracing branch)

1. **Settings (`kq8r_settings.rs`):** Add `RayTracingMode` (`Off`, `DirectSun`, `Bounce`), `RayTracingMaterial` (`Original`, `Corrected`, `Neutral`), `RayTracingFill` (`Off`, `Flat`, `Ao`), and `RayTracingFillLevel` (`0.005`, `0.01`, `0.02`, `0.04`), plus all 11 RT fields on `Kq8rSettings` persisted in `kq8r.cfg` and locked off under `--original`.
2. **Menu state (`submenus.rs`, `kq8r_menu.rs`):** Add `MenuScreen::RayTracing`, a **Ray Tracing** link row on `EnhancedGraphicsState` (row 9, shifting Back to row 10; classic `--original` Graphics untouched), and `RayTracingState` with all 11 options (`Ray Tracing`, `Bounces`, `Bounce Material`, `Indirect Filter`, `Local Lights`, `Shadow Fill`, `Shadow Fill Level`, `Water Reflections`, `Metal Highlights`, `Plate Armour Scales`, `Stats Overlay`) plus `Back` returning to `MenuScreen::Graphics`. Dependent rows grey out and are skipped when their parent mode is off.
3. **Viewer wiring & live sync (`menu_view.rs`, `main.rs`, `path_tracing.rs`):** Render and handle input for `MenuScreen::RayTracing`; prepare display ray tracing in Enhanced path-tracing builds (zero tracing cost while `Off`, CLI `--pt-*` flags still override initial session state); live-sync menu changes to `BounceControl`, `DisplayScene`, and ground/building materials; verify with targeted unit tests and muted Vulkan smoke checks in both Enhanced (including save/reload) and `--original` modes.

### All-gear PBR maps for Connor's armour and weapons (2026-12-30, path-tracing branch)

Extend the existing per-pixel PBR shading (`plate_map` + `plate_shading` in `object_light.wesl`, currently `con18.bmp` PlateMail only) to cover every piece of Connor's armour and every weapon texture:

1. **Compositional armour & weapon PBR generator (`crates/kq8-viewer/src/path_tracing/gear_pbr.rs`):**
   - **Armour (`con*.bmp` 256×256 + `coniron.bmp`):** Inspect the `ConnerSkinList` bitmask for the active skin (`LeatherGloves`, `LeatherBoots`, `LeatherArmor`, `ChainMailShirt`, `ChainMailGloves`, `PlateMail`, `BronzePlate`, `ChainMailSuit`, `FullArmor`, `Helmet`, `TempleArmor`, `Strength`). Compose region- and colour-classified normal slope (`RG`), PBR coverage (`B`), and roughness (`A`) onto one `Rgba8Unorm` map per worn skin. Preserve the exact existing scale-relief algorithm for `PlateMail` (`con18.bmp`). Keep faces, hair, bare skin, dark seams, and cloth surcoats matte.
   - **Weapons (12 textures):** Generate normal slope, coverage, and roughness maps for `ldysword.bmp`, `axdagger.bmp`, `gldsword.bmp`, `shield.bmp`, `weapons2.bmp`, `monstr01.bmp`, `items22.bmp`, `frstprsn.bmp`, `weapons3.bmp`, `weapons4.bmp`, `weapons5.bmp`, and `crossbow.bmp` (skipping emissive flame textures `fireswrd.bmp` and `f_arrow.bmp`). Separate steel, gold/brass, icy steel, and blued steel from matte wooden handles, bone, and dark outlines.
2. **Multi-material PBR shader (`object_light.wesl`):**
   - Use `textureDimensions(plate_map, 0)` for `detail` mip-fade so 64×64, 128×128, and 256×256 maps scale cleanly.
   - Derive conductor F0 from albedo tint for saturated metals (gold, bronze, brass, icy steel) while keeping neutral steel at `0.57` (identical to existing PlateMail).
   - Treat high-roughness pixels (`map.a >= 0.78`) as dielectric leather (`F0 = 0.06`, retaining 92% painted base colour with subtle grazing sheen and sculpted relief).
3. **Viewer & path-tracing integration (`potion_view.rs`, `connor_view.rs`, `anim_gpu.rs`, `path_tracing.rs`):**
   - Lazily generate and cache `Rgba8Unorm` PBR maps in `ConnorLooks` (and on startup/late-loaded weapon materials in `connor_view.rs`), updating `plate_map`, `metal`, and `plate_tuning` across equipment changes, Strength/Invisibility potions, live `plate.cfg` edits, and save/reload.
   - Pack `plate_sun` (`tag = 1.5`) whenever any visible Connor part carries a `plate_map` and `control.plate` is enabled. Preserve `Ctrl+Shift+[`, `Ctrl+Shift+]`, Ray Tracing menu toggles, and full `--original` isolation.
4. **Verification:** Targeted unit tests (including stock Daventry verification of all armour skins and weapon textures), release builds with and without `--features path-tracing`, and muted Vulkan smoke checks in Enhanced (multiple armour/weapon loadouts + save/reload) and `--original` modes.
5. **2× runtime texture & PBR map upscaling (Enhanced only):** Add an edge-directed Catmull-Rom 2× upscaler with ring-free adaptive luminance sharpening (`upscale_2x` in `gear_pbr.rs`) and make `armor_pbr_pixels` resolution-independent. In Enhanced mode only (`light.haze_buffer.is_enhanced_launch()`), lazily upscale Connor's body/armour skins (`256×256` → `512×512`) and weapon/shield textures (`64×64` → `128×128`, `128×128` → `256×256`) and generate their PBR maps at the same 2× resolution. `--original` skips all upscaling and keeps stock 1× textures.

### Menu-driven Ray Tracing without launch flags (2026-12-31, path-tracing branch)

Make every path-tracing setting work directly from **Options → Graphics → Ray Tracing** when launching normally (`cargo play` or `kq8r.exe` with no build or CLI flags):

1. **Enable `path-tracing` by default on the `path-tracing` branch (`crates/kq8-viewer/Cargo.toml`):**
   - Set `default = ["path-tracing"]` so `cargo play` and default `kq8-viewer` builds compile `path_tracing.rs` automatically (`--no-default-features` still builds without `kq8-pt-lab`, and devices without ray queries fall back gracefully).
2. **Expose remaining local-light launch options in `Kq8rSettings` and `RayTracingState` (`kq8r_settings.rs`, `kq8r_menu.rs`):**
   - Add `RayTracingLightReach` (`1x`, `2x`, `4x`, `8x` default, `12x`, `16x` — matching `--pt-light-range`) and `RayTracingLightPower` (`0.5x`, `1x` default, `1.5x`, `2x`, `4x` — matching `--pt-light-power`), persisted in `kq8r.cfg` as `rt_light_reach` and `rt_light_power` and gated on `Bounce && Local Lights` on the Ray Tracing menu (`RT_ROW_COUNT = 14`, 27 px row pitch).
3. **Full menu & hotkey sync + persistence (`main.rs`, `path_tracing.rs`, `menu_view.rs`):**
   - Load all 13 RT options from `kq8r.cfg` at startup; apply CLI `--pt-*` flags only when explicitly passed on the command line so `--pt-bounce` alone never overwrites saved menu choices.
   - Sync all 13 options live in `path_tracing::sync_menu_settings`, sync in-game PT hotkeys (`toggle`) back into `MenuView.kq8r_settings` so the menu always reflects live state, and write `kq8r.cfg` when leaving the Ray Tracing submenu as well as on `SaveAndReturnToMain`. Keep `--original` locked off.
4. **Verification:** Targeted `kq8-core` and `kq8-viewer` unit tests, default and `--no-default-features` builds, muted Daventry runs launched with zero `--pt-*` flags (verifying saved `kq8r.cfg` startup, live menu changes, save/load, and `--original` isolation).

### Lighting large door panels (2026-12-31, path-tracing branch, done)

1. Find large rectangular faces on visible doors using their current pose, opaque triangles and four distinct lighting corners. Leave irregular faces, shared corners and rows without space on the existing path.
2. In Enhanced tracing, trace a 17 by 17 grid on each eligible face. Keep it in the door's existing lighting row. Interpolate between nearby samples for every visible pixel, keeping the real frame shadows, door animation and shadow geometry intact.
3. Each corner keeps its lookup key and points to a position on the grid. Grid entries sort after the original corners and before unused space. The display shader blends four neighbouring samples in screen colour. Both sides of Girldoor fit in 602 of 2048 entries. No new save data is needed.
4. Verified the grid and its limits, Girldoor closed, opened, closed again and reloaded, and original-mode isolation on Vulkan.

### Enclosed light fixtures (2026-12-31, path-tracing branch, done)

1. The stock survey casts 256 rays around each model point light in every frame, including shared shapes from `GAME/Common`.
2. Enhanced bounce lighting gathers active points once before packing static and animated props. For each matching owner, test 128 directions from each point against its opaque faces. Stop at the first escape. When one point is completely blocked, omit that prop from the shared shadow geometry for this frame. It still receives light. This also removes its shadow from sunlight and other lights, and a very small opening can fall between samples.
3. Verified open and closed fixtures, spawn and Pub diagnostics, save/reload and original-mode isolation. See MODLOG for measurements.

### Volumetric fog experiment (2026-12-31, path-tracing only)

Plan in [VOLUMETRIC-FOG.md](VOLUMETRIC-FOG.md). Step 1 adds an opt-in Daventry camera grid before surface rendering. Compute accumulated ambient light and visibility per depth slice on the GPU. Sample it in the three material shaders before the existing haze blend. Keep distance endpoints, scripts, saves and gameplay unchanged. Only active Enhanced tracing may run this pass. Check numeric visibility, fallback and --original isolation before terrain or light work.

**Step 1 implemented.** The live Daventry lighting pass builds a 240 x 135 x 96 volume when requested. Each cell holds accumulated blue-gray light and remaining visibility out to 18,000 game units. A shared haze flag selects this in place of early ground mist for opaque surfaces while tracing, haze and Enhanced height fog are on. The volume is rebuilt each frame and never enters a save.

### Volumetric fog step 2 (path-tracing, Daventry)

Build a temporary map at world load from stock terrain, water flags and the projected triangles of opaque buildings. Store surface height, water weight, relative shelter in hollows and overhead cover. The cover is an approximation that may include porches. Sample the map at each position along the view ray. Suppress density below the surface and under roofs. Keep a thin ambient layer above low wind-driven wisps. Drive motion from simulation time, without new save fields. Compare GPU readings over flat land, water, slopes, under roofs and over time. Check both cameras, scripted haze restoration, tracing off and forced Original bypass on Vulkan.

**Implemented.** Each map sample contains surface height, water weight, the relative height of nearby land and the highest overhead cover. The shader blends nearby samples and varies low mist with three sizes of moving 3D noise. Higher air stays thin. The saved world clock drives wind at 15 updates per second. See [the plan and test commands](VOLUMETRIC-FOG.md).

### Daventry ground mist tuning (2027-01-01)

Increase low mist density roughly 3-4 times, with stronger contrast between drifting patches, occasional chest-high wisps, slightly quicker wind and a brighter blue-gray tint. Keep upper air independent, soften accumulation through long stretches of mist and preserve clear roofs. Test rays from a 2,700-unit chase camera toward feet and head, plus first person, indoor and Original checks.

**Implemented.** The shader accounts for low mist and thin air separately. The densest wisps now reach chest height. Only the low component gets a brighter tint, stronger contrast and a gradual limit on how much light it blocks along a ray. The existing distance haze still hides the horizon.

### Daventry tree lighting (2027-01-01)

Identify the models near the reported camera and Connor from stock data. Measure which parts receive traced sunlight and check their surface directions and shadow blockers. Correct the shared lighting path implicated by the measurements, then verify with a targeted regression and Enhanced and Original logs.

**Implemented.** The camera was looking toward pine.26 at (268425, 216871). Large static pines have broad faces between the ground and the underside of the next tier. Both edges can sit in shadow. For Enhanced traced lighting, divide each smooth pine face into four twice when loading the display mesh. This gives the renderer samples at quarter intervals while keeping the outline, texture coordinates and original shadow triangles. No state is saved.

### Volumetric fog step 3 (implemented) (2027-01-01, Daventry)

For each mist sample with nonzero density, trace toward the existing sun through the same geometry used for surface shadows. Bind the scene once and run the volume after moving casters have been updated. Add a restrained, cool scattering term only where sunlight reaches the air. Keep step 2 density, wind, shelter, sky and transmission unchanged. Compare sunlit and blocked paths through identical mist on the GPU, including a view facing the sun. Check both traced modes, a first-person interior, save/reload and forced Original bypass. Defer density fine tuning until the remaining lighting work.

The GPU checks one ray per nonempty sample and stops at the first opaque hit. The volume and surfaces share one scene. Updating the surface lighting first keeps their moving shadows in sync. Light scatters more strongly toward the sun. Tests compare identical samples under a half-width canopy, in open air and with sunlight off.

### Volumetric fog step 4 (implemented) (2027-01-01, Daventry)

Reuse the active Bounce light list so the fog follows the same positions, animation, colour, range, power and switches as surface lighting. Skip lights outside the fog volume. For each nonempty sample in range, test the segment to the emitter against the current shadow geometry. Add a limited coloured glow without changing visibility, sunlight, wind or indoor exclusion. No new light sources or save fields. Test a blocked and unblocked light, movement, colour and removal, then compare village lamps, trees, graveyard and Pub doorway on Vulkan. Verify local lights off, forced Original and save/reload.

The fog pass takes the surface pass's point light rows after each animation update. It drops any light whose reach cannot intersect the 18,000-unit volume. The shader matches the linear or extended surface falloff. It traces one shadow ray per in-range light and occupied sample, then softens bright overlaps while retaining their combined colour. A zero count immediately clears the contribution. The renderer leaves the density calculation and roof mask alone.

### Volumetric fog step 5 (implemented) (2027-01-01, Daventry)

Enhanced settings control the grid size, density, ground mist and lighting. The shortcut `--pt-fog` selects High if the saved quality is Off. Original bypasses the entire setup. Daventry keeps the building triangles until first use, then replaces them with the static cover map. A quality change replaces the grid on terrain, buildings and models. Disabling the effect releases the grid.

The renderer reuses a complete grid only when the camera, simulation time, fog inputs and shadow scene revision are unchanged. Each new grid starts empty of history, including after a world reload. Moving views recompute every sample to avoid trails. The optional profiler disables reuse and reads 32 pairs of GPU timestamps together after 30 warmup passes. See [measurements and checks](VOLUMETRIC-FOG.md).

### Volumetric fog step 6 (implemented, Daventry)

Interactive Mist starts off under Graphics > Volumetric Fog. A per-world list holds up to 18 short paths from Connor's actual grounded movement. Walking thins the low mist and adds a soft fringe. Faster movement clears more. The world clock fades paths over 1.2 seconds, freezing during pauses. The shader checks the path bounds before measuring distances to individual steps. It takes the strongest overlapping contribution so repeated steps stay bounded. The uploaded paths participate in the existing grid reuse check.

A new world or reload starts with no trail. Large jumps in position or time and disabling the effect also clear it. Only the preference persists in the settings file. Gameplay, saves, enemies, distance haze and Original stay unchanged.

### Interactive Mist visibility follow-up (implemented)

The original camera fade hid nearly all the sideways displacement when looking down to the ground. The updated wake clears a wider centre. Each step spreads two low banks outwards with age. The banks taper along the direction of travel to avoid drawing a ring ahead of Connor. They use a shorter camera fade and follow the drifting noise. Terrain and roof checks, the undisturbed fog and Original stay unchanged. A GPU test now compares rays from the chase camera down to the ground behind Connor.

### Volumetric fog step 7a (implemented, Enhanced live tracing, Swamp)

1. Select a live profile by the actual loaded world. Allow Daventry and Swamp only. Keep the older terrain bake and surface-only diagnostics scoped to Daventry. Reuse the first world sun, ambient colour, existing building and moving shadow geometry, light list and terrain sampling. Missing hardware or sunlight must leave ordinary lighting available.
2. Feed per-world air and ground colours, strengths, water and hollow weights and drift into the shared fog pass. Keep Daventry values. Stock Swamp has olive haze (40,48,24), a single sun, 0.30 ambient, haze starting at 18,000 and 829 liquid squares including 153 swamp squares. Try slower, denser olive mist concentrated near water without extending its vertical reach. Keep distance haze, user controls and save data independent.
3. Measure colour and transmission, verify water and overhead cover, live switches, world teardown and reload, forced Original and GPU cost. Check the swamp cure against the water mask. The stock survey and profile values are in [the fog guide](VOLUMETRIC-FOG.md). Both water materials use the same wet mask before and after the cure. Transition and reload checks passed in both modes. Player approved Swamp.

### Volumetric fog step 7b (implemented, CastleD)

1. Measure the single stock castle building, its materials and the paths from playable rooms to the stock sun. Locate real openings or light sources before choosing a shaft treatment. Check the scripted light fixtures.
2. Give CastleD a separate live profile. Use restrained cool indoor scattering, preserving dark distance haze. Keep shadows on solid masonry and avoid outdoor mist banks on indoor floors. Reuse the existing scene and light controls. Leave both approved profiles unchanged.
3. Test GPU visibility and occlusion, room positions, settings, world changes, save/load and forced Original. Stop for visual review.

The measured castle shell blocked every sampled path to the sun under the ceilings. The profile places five soft sources at 4,000 game units inside the high halls. The shader projects each sample to their height along the sun direction and traces only within a source footprint, stopping at that height. Thin air can fill covered rooms. Ground mist still fades beneath roofs. Traced CastleD walls retain 75% of their authored light map because no point lights are active at startup. The per-world light resource resets the weight on travel. See [the CastleD review guide](VOLUMETRIC-FOG.md). Both launch modes passed the transfer and save checks. The player noted the lack of visible openings and chose to keep the effect for now.

### Volumetric fog step 7c (implemented, IceWorld)

1. Use the stock IceWorld haze (72,128,160), sky (72,136,160), ambient 0.40 and sun intensity 0.20 as references. The existing snow emitter follows Connor and ten building volumes catch snow. Keep that weather, the palette and distance haze unchanged.
2. Enable only IceWorld in the shared live profile list. Use blue-white mist at 38% of Daventry ground density and 42% of its air density with at most 15% extra ground mist in hollows. Keep roof suppression. All 272 water squares carry extra hazard flags. Give them no reflective water tag or extra mist. Snowexit retains its own rendering despite the shared distance haze preset.
3. Compare visibility, drift and shelter on the GPU. Check live controls, snow, camera changes, performance, travel through Snowexit, save/load and forced Original. The player approved the final blue tint.

The profile uses the existing fog pass and timeline without new shader branches or save fields. GPU tests and both launch modes passed, including a return from Daventry via a saved IceWorld game after visiting Snowexit. See the [IceWorld review commands](VOLUMETRIC-FOG.md).

### IceWorld ground mist review

The player can see mist over water but misses it while walking across snow. The first GPU check looked horizontally through 18,000 units of air. Check the shorter, downward path from chase camera to boots and a head-height control over six wind times. Keep water as the original IceWorld reference. Use stock water flags separately from reflection eligibility and blend the extra ground density across banks. Limit the change to nearby low wisps on dry IceWorld terrain, preserving drift, roof clearance, distance haze and other profiles. Check both launch modes.

Implemented for IceWorld only. The terrain map blends the stock WATER flag across banks even where hazards prevent reflections. The shader increases ground density by up to 3.5 times over exposed dry ground. The extra term fades between 5,500 and 8,500 game units from the camera. Upper air and the independent distance haze retain their original settings. Mean simulated chase-view opacity at the boots rose from 2.02% to 5.78% while the head stayed at 0.20%.

### Daventry soft shadow investigation

Check the fixed sun and lamp samples against a dense reference on stock Daventry ground near spawn and the cemetery lanterns. Separate blocked sunlight from blocked lamp light and identify which geometry contributes. Use temporary numerical instrumentation, leave rendering unchanged and check the Original bypass.

Investigation complete. The direct sun samples a fixed disk of slope 0.025 with 17 rays. Ground lamps use nine rays with a radius of 0.65 metres. Both can stop after five matching results. A 512-ray comparison found that the hill bands follow the sun sample count. The cemetery path is already in full sun shadow. Static structures block both lamps near the midpoint and the small sample count exaggerates jumps at the edges. Future smoothing should measure each light separately and preserve genuine occlusion. No renderer change.

### Enhanced soft shadow smoothing plan

1. Keep the 5-ray early exit and the 17 sun and 9 lamp ray limits. Rotate the disk per screen pixel with a repeatable pattern, including a small displacement of the centre ray so it cannot draw a hard stripe. Leave model vertices, reflected rays, profiler baselines and water alone.
2. Reuse the live light textures and 5 by 5 neighbourhood for both bounce settings. Smooth direct light at partial shadows before textures are applied. Reject different depths, surface directions and water. Preserve signed depth and keep the separate indirect filter optional.
3. Measure straight shadow edges against a uniformly lit disk and check GPU timings at spawn and the cemetery. Verify Original bypasses tracing. This affects rendering alone and adds no saved state.

Implemented and measured on Vulkan. A negative dry-surface tag in the existing indirect texture marks partial shadows. Both bounce settings average direct light separately from the optional indirect blur and preserve signed depth. The straight-edge test measured 99 sun levels in 120 pixels. Original bypassed tracing.

### Short history for indirect light

1. Measure the existing fixed screen pattern against the independent 128-path study. Indirect light and nearby obstruction share directions. Direct shadows use their own disk and fog uses drifting world coordinates.
2. Cycle four indirect ray patterns on dry static surfaces only. Keep up to three independent prior samples at rest, never a previously blended result. During camera motion look up the surface in the last view, permit at most one old sample at low weight and discard large moves. Reject mismatched depth, direction, direct lighting or large bounce changes. Clear on mode, world, viewport and camera cuts. Keep water, characters, direct shadows and diagnostics independent.
3. Check noise, stationary stability, motion, abrupt lighting changes, runtime cost and Original bypass with targeted Vulkan tests and logs. No game or save data changes.

Implemented in the live surface pass. A four-slot buffer keeps independent indirect estimates, depth, face direction and direct brightness. At rest only matching samples contribute. The first replay showed some false rejections from different ray patterns. Comparing each pattern with its previous occurrence lets a repeating pattern settle without extending the colour history. Motion limits the previous view to 20% and rejects shifts over eight tracing pixels. See [short history](PATH-TRACING.md#short-history-for-indirect-light) for the tests.

### Dark rooms with animated lights

Measure the Daventry cottage interior with lights off, frozen and varying. Compare the same scene at matched brightness to isolate grain from intentional flame animation. Prefer smoothing indirect samples in the current frame and preserving the existing motion, depth and history limits. Check both sampling modes, light changes, cost and Original bypass.

Implemented a round 37-pixel neighbourhood for indirect light on dim, dry surfaces while local lights are active. The existing depth and surface checks still apply. Direct brightness controls the blend, so a noisy indirect sample cannot choose its own filter strength. The 7 by 7 square was smoother but cost more. The round version keeps the same motion limits and uses no extra rays. See [the cottage test](PATH-TRACING.md#dim-surfaces-with-dynamic-lights).

### Overlapping dynamic lights (2027-01-01)

1. Measure the five-light Daventry cottage, pub and outdoor spawn. Test drawing depth first so surfaces behind the nearest wall do not trace expensive lamp and bounce rays. Include the extra draw in GPU timing and check for changes at overlapping surfaces.
2. Test stopping at the first opaque blocker for visibility queries. Keep nearest hits for distance, material and reflection queries. Preserve all lights, shadow samples, filters and bounce settings.
3. Compare timings and lighting measurements, retain only useful changes, check both path counts and Original bypass. Rendering only, no saved state.

**All three steps complete.** The live lighting draw now uses the nearest depth from a first draw. Reversing triangle order preserves the first surface when depths tie. Sun and secondary lamp visibility rays can stop at any blocker. The existing geometry remains available for shadows and reflections. See [overlapping lamp timings](PATH-TRACING.md#timing-overlapping-lamps) and MODLOG for the separate measurements.

### Ray traversal with overlapping lamps (2027-01-01)

1. Compare the current build with a version that asks the GPU to optimize the large prop groups for the millions of rays crossing them instead of the occasional rebuild. Keep all triangles, masks and updates. Measure the extra build cost in whole frames, including movement.
2. Check the remaining visibility work at the end of a bounce. Test an early stop only where neither distance nor material is used. Keep short-range contact shadows and all light samples.
3. Compare logged results in the cottage, pub and outdoors. Keep measured improvements only. Verify moving shadows, both sample counts and the Original bypass. No persistent state changes.

**Traversal results.** Neither change gave a reliable whole-frame improvement. Faster prop lookups did not translate into faster frames in two stationary tests. The sky shortcut slowed the pub test. Removed both. See MODLOG for the controls.

### Pause after lighting switches (2027-01-01)

1. Separate the small GPU timing report used by the on-screen label from the expensive frame 62 lighting comparisons. Keep the displayed draw and 32 timing samples. Skip extra renders and image transfers in interactive play. Keep full diagnostic reports in bounded runs and existing replay studies.
2. Measure elapsed time in the frame 62 draw for both paths, including after a light switch. Check the displayed output, timing label data, existing diagnostic counters, Vulkan and DX12, and Original bypass. No change to the saved world or lighting quality.

3. The first timing-only check still waited roughly 20 ms in the five-light pub. Request the timestamps without waiting in interactive play. Collect them on a later draw and discard any pending result if the sampling cycle restarts.

**Complete.** The live pass does one displayed draw. An asynchronous request returns the median on a subsequent frame. Tests with a frame limit keep all diagnostic draws by default. The two paths produced identical pixels in the synthetic shadow test. See [frame 62 lighting diagnostics](PATH-TRACING.md#frame-62-lighting-diagnostics).

### Soft shadows from overlapping lamps (2027-01-01)

1. Replay the same live surface draw at a fixed camera and flame brightness, with the depth pass and spatial filter enabled. Time hard shadows, the current disk and alternative distributions on the same frame. Do not time the offline profiler as a substitute for the live renderer.
2. Compare pixel error against a dense uniformly sampled lamp disk and check contact shadows, including the pub, cottage and outdoors. Keep models, sunlight, indirect paths and light selection fixed. Use measurements to decide whether a change is worthwhile.
3. Check any retained change with the targeted Vulkan lab, ordinary gameplay timing, DX12 and Original bypass. Log results, tradeoffs and rejected ideas. This is rendering only.

**Study complete, 2027-01-02.** [Soft lamp results](PATH-TRACING.md#cost-of-overlapping-soft-lamp-shadows) show that fewer rays reduce cost and increase error. Reordering the same rays failed to give a reliable gain. The live renderer keeps the existing pattern and the earlier timing change. The comparison shaders were removed after testing.
