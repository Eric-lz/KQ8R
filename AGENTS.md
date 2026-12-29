# AGENTS.md

## Project
This project aims to rewrite the game **King's Quest: Mask of Eternity** in the Rust programming language,
to make it playable in modern computers and operating systems, and to potentially improve certain aspects
of the game, like controls, graphics, gameplay elements and more.

## Hard rules, never break these

1. **Never write game assets, decompiled code, or extracted game files into this
   repository.** They stay on this machine, untracked. If you need to read game
   data, read it from the install path at runtime or extract it to a gitignored
   folder.
2. **`.gitignore` is a whitelist.** It ignores everything and includes only
   source files. Do not switch it to a normal ignore list.
3. **Do not run `git commit` unless I asked.** Stage nothing beyond what the
   current task requires.
4. **Do not touch anything outside this project folder** unless I explicitly name
   the path. This includes my game installs: read them, never write to them.
5. **Single-player and offline only.** If this touches online play, anti-cheat, or
   DRM, stop and tell me. Offline play with anti-cheat switched off through the
   game's own option is fine. Bypassing anti-cheat is never fine.
6. **Never put credentials in the repo or in any file you can read:** no API keys,
   no tokens, no passwords.
7. **Support a fresh, unlaunched game install.** Never require unpacked
   top-level world folders (`MASK/<World>/{kq,resource,8bit,8gui,English,sound}/`)
   or third-party patches (such as `save4x6.pbm` or converted `.avi` movies).
   Read all world assets from the stock fresh-install layout:
   `MASK/data/<World>/*.vol` archives, `MASK/data/<World>/{English,KQ,Sound}/`,
   `MASK/GAME/`, root files (`Options.cs`, `movekeys.kq`, `*.sae`, `W32*.dll`),
   and official 1.03 `<world>/patch/` folders. Optional compatibility with
   patched files (`.avi`, `save4x6.pbm`) or existing `MASK/save/` files is fine
   only as an optional preference/fallback, never required.
8. **`--original` must automatically disable every enhancement.** In every
   session, put all new or improved enhancements in Enhanced mode (the default
   launch). This includes any improvement that changes core game mechanics,
   controls, or visuals, whether part of M7 or added later. With `--original`,
   preserve the original game's behavior and appearance. Keep enhancements
   off for the entire session, even if settings, other launch flags, hotkeys,
   or a loaded save would enable them. Verify each change in both launch modes
   with targeted tests or logs and report the results.

## How to work

- **Plan before code.** For anything more than a small fix, write the plan to
  `docs/DESIGN.md` first, then implement one step at a time.
- **One thing at a time.** Do not bundle unrelated changes. I want to be able to
  revert a single step.
- **Log, don't look.** You cannot see the game. Instrument instead: write
  positions, counts, timings, and state transitions to a log file so you can
  verify from the numbers. Do not try to visually inspect the game.
- **Survive saving and loading.** Any new feature or bug fix that changes
  runtime world, object, door, chest, trap, character, or Connor state must
  keep working after saving and reloading. Check whether the changed state is
  persisted in `save_state.rs` / `save_game.rs` / `save_export.rs` (and
  restored on load in `load.rs` / `door_view.rs`), and verify it with a
  save-and-reload unit test or a headless run using the `save test` /
  `load test` console commands (`--console "save test",N --console "load test",M`).
- **Run targeted tests, not the full suite.** Only run the unit tests for the
  crates or modules you actually modified (for example,
  `cargo test -p kq8-core <module_or_test_filter>`), instead of running
  `cargo test --workspace` across all tests, unless I explicitly ask for
  a full-suite run or the change is a workspace-wide refactor.
- **Tell me how to test it.** After every change, say the exact command to run and
  what I should see. "Done" without a test procedure is not done.
- **Ask before large refactors.** If you think the architecture is wrong, say so
  and explain, then wait for me.
- **Explain in plain language.** I am not the programmer here. If you use a term,
  explain it the first time.

## Honesty

- If something is not tested, write **"not tested"**. Never imply you verified
  something you didn't.
- If you are not sure, say you are not sure. A confident wrong answer costs me
  hours.
- If you hit something you cannot solve after two real attempts, stop and write
  up `STATUS.md` (see `STATUS-handoff.md`) instead of trying variations at random.
- Record failures alongside successes. A dead end I can see is worth more than a
  dead end I have to watch you repeat.

## Keep these files updated

- `MODLOG.md`: add an entry after every change. Template in
  `MODLOG-template.md`.
- `docs/DESIGN.md`: how the project works, in plain language. Update when the
  architecture changes, not on every commit.
- `README.md`: the "what works / what doesn't work" list, any new keybindings,
  "Current State" (very brief), any new files/directories. Test before you claim
  something works. New entries should be kept very brief, one sentence max.
  Keep the features list generic, don't add overly specific things.

## Environment

- OS: Windows 11
- Game A: King's Quest: Mask of Eternity, version 1.03 from GOG.com, installed at ./MASK/
- Language and version: Rust stable with MSVC
- Agent: Antigravity (previously Claude Code)
