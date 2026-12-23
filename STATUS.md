# STATUS

Hand-over in case the chat is lost. Brought up to date 2026-12-23 after Implementation Session (B) implemented and verified all six answered questions (**`Q208`–`Q213`**) (`908` workspace unit tests + release builds + `SCRIPT-COVERAGE.md` `135/138` + `character-verify` + headless `Snowexit`/`temple3`/`IceWorld`/`Barren` pass; `0` open questions remaining).

Read with `AGENTS.md`, `docs/DESIGN.md`, `docs/SESSIONS.md`, `MODLOG.md`
(newest entries at the top). The short public summary is `README.md`; the
detailed "what works" list is `docs/FEATURES.md`.

## Where we are (2026-12-23)

- **2026-12-23 (B): Implemented and verified `Q208`–`Q213` (`908` unit tests + release builds + `SCRIPT-COVERAGE.md` `135/138` + `character-verify` + headless `Snowexit`/`temple3`/`IceWorld`/`Barren` pass; `Q209`, `Q211`, `Q212`, `Q213` confirmed live 2026-12-23):**
  - **`Q208` (`door.rs`, `journey.rs`, `active.rs`, `save_import.rs`, `save_export.rs`):** Fixed `DoorState::from_pers`/`to_pers` (`1` Opened, `2` Closed, `4` Opening, `5` Closing), implemented full 32-bit `KQConner::worldFlags` decode/encode (bits `0..=30`, preserving bit `31` on re-export), synced `SageGnomeEarnedTeleport` with `map_marks.sage_gnome`, and set `required_weapon_mode = -1` on `KqConner` export.
  - **`Q209` (`sound.rs`, `sound_view.rs`, `world_build.rs`, `gui_view.rs`):** Added `SoundSystem::mute_for_world_load`/`restore_after_world_load` muting SFX (`0..=2`) and speech (`3`) on world load/restore and restoring on `begin_step` after frame 1 (keeping `!first` guard on `STATS.AUD` and keeping save-reload slot blink disabled per "Do not reproduce"). Confirmed live (2026-12-23).
  - **`Q210` (`characters.rs`, `anim_view.rs`):** `Class::DragonHead` now defaults `monUseGravity = 0` and `colliderType = 0x4042` at creation; removed temporary `anim_view.rs` workaround.
  - **`Q211` (`connor_mover.rs`, `character.rs`, `draw_distance.rs`, `anim_view.rs`, `load.rs`, `character_verify.rs`):** Added 3rd exact case-sensitive `BOUNDS.KQ` lookup (starting movement model filename) and `Mover::character_no_shape` (`has_shape = false` skips sweep & terrain in passes while keeping `keepOnGround` step 5). Confirmed live in `Snowexit` (`archon1` absent at start, only appears in cutscenes, 2026-12-23).
  - **`Q212` (`camera.rs`, `game_camera.rs`, `save_game.rs`, `save_import.rs`, `save_export.rs`):** Fixed `DEFAULT_ALT_HEIGHT = 2800.0`, added `aim_height` (`1400.0`), made `GameCam::set_height` run one follow-camera update (third-person follow height only; aim height & zoom untouched), and persisted `conHeadHeight`/`camHeight1`/`camHeight2`/`follow_height`. Confirmed live in `temple3` (camera raises smoothly entering puzzle room and lowers on leaving, 2026-12-23).
  - **`Q213` (`trap.rs`, `active.rs`, `save_game.rs`, `save_import.rs`, `save_export.rs`, `world_build.rs`, `menu_view.rs`):** Added `Trap::pending_trapped` silent rehydration on touch, implemented `KQConner::inTrap`/`removeFromTrap` (exact case-sensitive trap lookup), wired `KQTrap::trappedObject` save/restore, and regenerated `docs/SCRIPT-COVERAGE.md` (`135/138` distinct commands, only unregistered `beep` missing; `Barren` `81/81`, `IceWorld` `79/79`). Barren/IceWorld elevator confirmed live (2026-12-23).
  - **Not tested:** live playthrough check of `Q208` Magic Map visited/teleport flags and `Q210` IceWorld dragon fight.
  - **Next:** Commit when ready or continue M6 playthrough polish.

- **2026-12-21 (A): Study Session (A) answered `Q208`–`Q213` (`0` open questions remaining in `docs/behaviour/QUESTIONS.md`; traced in `Mask.exe` and checked against `MASK/` data; not checked by hand in the running original during this session; `Q209` live behaviour previously confirmed by user 2026-11-26; no Rust code written):**
  - **`Q208` (`docs/behaviour/savefile.md` rules 25, 35, 37):** documented `KQDoor::state` (`1` Opened, `2` Closed, `4` Opening, `5` Closing; `0`/`3` unused), `doMode` (`0` sword, `1` bow, `4` empty-handed; `2`/`3` unused; `requiredWeaponMode` adds `-1`), and the complete 32-bit `KQConner::worldFlags` table (bits `0`–`30`, bit `31` unused).
  - **`Q209` (`docs/behaviour/interface.md` rules 26a, 44, "Do not reproduce"):** world load/restore mutes SFX and speech volumes to `0` before loading and restores them only on world-begin after the first rendered frame (so `STATS.AUD` runs silently on load/restore); the 5-change inventory slot blink on save reload / world change is an incidental side effect of the full HUD refresh reusing the live-pickup add path (no need to reproduce).
  - **`Q210` (`docs/behaviour/fighting.md` 7c, `docs/behaviour/characters.md` rule 8):** `KQDragonHead` explicitly clears `monUseGravity = 0` on creation (confirming B's suspension fix), whereas `KQDragonBody` keeps `1` and sets `monUseGravity=0` in `dragbody.kq`.
  - **`Q211` (`docs/behaviour/characters.md` rules 8–9):** `BOUNDS.KQ` lookup (`monsterType`, then object name, then starting model filename) is exact and case-sensitive, and a mover with no collision shape skips both building/object collisions and terrain in its sweep — so `Snowexit/monsters.kq` `archon1` (lowercase `archon`, `keeponground=0`, default gravity on, `arc1stop.kqs`) falls straight through floor and terrain into the void within ~1 s while cutscene `[Archon]` matches `Archon` and stands normally.
  - **`Q212` (`docs/behaviour/camera.md` "Height above the ground" rule 1, `docs/behaviour/script-commands.md` rule 12j):** built-in defaults are `conHeadHeight = 1,400`, `camHeight1 = 1,400`, and `camHeight2 = 2,800`; `KQCamera::setHeight` switches only third-person follow height (not aim height or zoom; in first person it updates only the saved third-person height).
  - **`Q213` (`docs/behaviour/script-commands.md` rule 12o, `docs/behaviour/traps.md` rule 8c):** documented `KQTrap`'s live vs saved/pending `trappedObject` rehydration list, `KQConner::inTrap <trapName>` (case-sensitive trap lookup, live visitor list only, returns `1`/`0`), and `KQConner::removeFromTrap <trapName>` (case-sensitive trap lookup, always returns `0`, removes Connor ignoring case from the saved/pending `trappedObject` list only, without touching the live list or firing `Off`/`Cue 302`).
  - **Next:** Ready for Implementation Session (B) to implement `Q208`, `Q211`, `Q212`, and `Q213` (and confirm patched worlds live).

- **2026-12-21 (B): Official 1.03 `<world>/patch/` script & data overrides wired (`889` unit tests + release builds + `SCRIPT-COVERAGE.md` + headless `Barren`/`DeadCity`/`IceWorld`/`temple4` pass; `Q213` opened):**
  - `World` (`crates/kq8-viewer/src/load.rs`) now checks `<World>/patch/` (case-insensitive, labeled `patch:<World>/<FILE>`) ahead of `data/<World>/*.vol` in `load()` and `entries_ending()` (deduplicating patched files), and logs active overrides per world.
  - `crates/kq8-cli/src/script_coverage.rs` overlays `<world>/patch/` on `data/<world>/kq.vol` and checks `GAME/patch` before `GAME/Kq`; regenerated `docs/SCRIPT-COVERAGE.md` now lists `KQConner::inTrap` and `KQConner::removeFromTrap` as missing (`133/138` distinct commands).
  - Opened **`Q213`** in `docs/behaviour/QUESTIONS.md` for `KQConner::inTrap` and `KQConner::removeFromTrap` (`barren/patch/Elevator.cs`, `iceworld/patch/WORLD.CS`).
  - **Not tested:** live interactive play of the patched worlds (`Barren`, `DeadCity`, `IceWorld`, `temple4`).

- **2026-12-21 (B): Standalone `no-console` `kq8r.exe` confirmed live on fresh install; missing-game startup error fixed (`888` unit tests + release `--features no-console` build pass):**
  - User confirmed compiling with `--features no-console`, copying `kq8r.exe` into a fresh clean install of the original game, and double-clicking it works cleanly.
  - Fixed the confusing `"MASK does not look like a KQ8 install"` message shown when launching outside a game folder: added `format_missing_game_error` in `crates/kq8-viewer/src/main.rs` and checked `GameDir::open` *before* `Log::create("viewer")` so no stray `kq8-artifacts/logs/` directory is created inside an empty/unrelated folder. Confirmed live by the user (2026-12-21).
  - **Not tested:** GitHub Actions `.github/workflows/release.yml` run; Linux build/runtime.

- **2026-11-29 (B): Windows `.exe` & runtime window icon embedded from `docs/img/logo.png` (`887` unit tests + release builds + `ExtractAssociatedIcon` check + headless `--menu --frames 15` pass):**
  - Removed black background & eye-socket fill with anti-aliased de-fringed edges from `docs/img/logo.png` into multi-size `crates/kq8-viewer/assets/kq8r.ico` (`16`–`256` px); embedded via `crates/kq8-viewer/build.rs` into `kq8r.exe` (MSVC Windows) and applied at runtime to the window/taskbar via `PostMessageW(WM_SETICON)` in `main.rs`; whitelisted in `.gitignore`.
  - **Not tested:** live eye check of the Explorer, taskbar, and titlebar icons.

- **2026-11-29 (B): Standalone portable packaging (`kq8r` / `kq8r/` / `no-console`) & GitHub Actions release workflow ready (`887` unit tests + release builds + headless `--menu` / `Daventry` pass):**
  - Confirmed `Replay Intro` skip fix works live.
  - Renamed binary to `kq8r` (`kq8-viewer` crate kept so `cargo play` works), fixed embedded `.wesl` shader paths for `CARGO_CRATE_NAME`, added `paths.rs` (`Mask.exe` + `data/` auto-detection and portable `kq8r/` data/ffmpeg dir with OS user-data fallback), and added Windows `no-console` GUI feature + `MessageBoxW` startup error dialog.
  - Added `.github/workflows/release.yml` (whitelisted in `.gitignore`) for automated Windows (`kq8r.exe` + `kq8r/`) and Linux (`kq8r.x86_64` + `kq8r/`) `.zip` releases with `BtbN/FFmpeg-Builds` LGPL `ffmpeg`.
  - **Not tested:** live standalone `no-console` launch outside repo dev mode, GitHub Actions CI run, and Linux build/runtime.
  - **Next:** Test `no-console` `kq8r.exe` in a standalone game folder if desired, or commit and trigger `.github/workflows/release.yml`.

- **2026-11-29 (B): Clean-install full-codebase audit, CLI tools & rules complete (`885` unit tests + release build + all `16` `kq8` CLI verify commands + headless `Daventry`/`--menu` pass on fresh `MASK/`):**
  - Added fresh-install rule #7 to `AGENTS.md` (and updated `docs/DESIGN.md`, `docs/SESSIONS.md`, `README.md`) so all asset loading must work on an unlaunched GOG 1.03 or CD install without unpacked `<World>/` folders or third-party patches.
  - Cleaned up `kq8-data` (`aud.rs` unused `WORLD_FOLDERS` removed; `avi.rs` test checks `.dll` movies too), `kq8-core`/`kq8-viewer` test strings (`active.rs`, `talk.rs`, `movie_view.rs`), and fixed `kq8-cli` (`font_verify.rs`, `aud_verify.rs`, `vol_verify.rs`, `save_verify.rs`) so all 16 `kq8` CLI verification commands pass on a fresh `MASK/` install.
  - **Next:** Follow-up if official 1.03 `<world>/patch/` script overrides are needed without unpacked folders, Step 3 release packaging workflow, or Study Session A for `Q208`–`Q212`.

- **2026-11-29 (B): Clean-install asset reading fixed & confirmed live (`885` unit tests + release build + headless `Daventry`/`--menu`/`CastleD` + `msg-verify`/`conv-verify` pass; confirmed live in `cargo play`):**
  - Removed remaining assumptions that `MASK/` has unpacked `<World>/` folders or `kqmoefix`-patched `save4x6.pbm`: `gui_view.rs`, `load.rs` (`load_screen_palette`), and `talk_view.rs` (`load_caption`) now unpack HUD art, palettes, fonts, and caption strips from `data/<World>/{8gui,resource}.vol`; `talk_view.rs` (`load_talk`), `aud.rs` (`aud::find`), and `kq8-cli` (`conv_verify`, `msg_verify`, `aud_verify`) read from `data/<World>/{English,KQ,Sound}` (plus `<World>/patch`); and `menu_view.rs` (`load_saveload_bg`) falls back from `save4x6.pbm` to stock `GAME/8Gui/saveload.pbm` (`640×480`).
  - **Next:** Follow-up if official 1.03 `<world>/patch/` script overrides are needed without unpacked folders, Step 3 release packaging workflow, or Study Session A for `Q208`–`Q212`.

- **2026-11-29 (B): FFmpeg skip deadlock fixed + `W32mdl_1.avi` -> `temple1` confirmed live (`883` unit tests + headless `Replay Intro` skip pass):**
  - Fixed `FfmpegVideoStream::stop()` (`movie_view.rs`) so `rx` is dropped before `child.kill()` / `reader.join()` (preventing `tx.send(buf)` from deadlocking Bevy's main thread when the 4-frame buffer is full on skip), and stopped `SoundSim` movie audio before `stream.stop()`.
  - User confirmed `Snowexit` `W32mdl_1.avi` -> `temple1` video + audio works live in-game.
  - **Next:** User live check of skipping `Replay Intro` (`cargo play -- --menu`), Step 3 (`.github/workflows/release.yml` when ready), or Study Session A for `Q208`–`Q212`.

- **2026-11-29 (B): Cross-platform movie playback Step 2 complete (`882` unit tests + release build + headless `Snowexit` / `Replay Intro` pass):**
  - Replaced all Win32 MCI / popup / `MciThreadAnchor` code in `movie_view.rs` & `main.rs` with cross-platform `find_ffmpeg` + `FfmpegVideoStream` (raw RGBA pipe into the Bevy 4:3 overlay) for Indeo 5 (`IV50` `.dll`) and H.264 (`w32opn_1.avi`), keeping Cinepak (`cvid`) video and all PCM/MS-ADPCM audio (`SoundSim` / `kq8-audio`) 100% pure Rust, and updated `resolve_movie_path[_with]` to support both original CD (`.dll` only) and GOG (`.avi` + `.dll`) installs cleanly.
  - **Next:** User live check (`W32mdl_1.avi` audio via `kq8-audio`, plus `Replay Intro` / CD `.dll` playback once `ffmpeg` is placed beside `kq8-viewer` / in `MASK/` / on `PATH`), Step 3 (`.github/workflows/release.yml` when ready), or Study Session A for `Q208`–`Q212`.

- **2026-11-29 (B): Cross-platform movie playback Step 1 + `41bbc0d` confirmed live (`881` unit tests pass):**
  - User confirmed all four `41bbc0d` fixes live in-game (Barren mid-puzzle save/load, IceWorld dragon chains transparency, Snowexit second `CrystalPyramid` placement, and Snowexit `portal4` -> `W32mdl_1.avi` -> `temple1`).
  - Documented the Option B cross-platform + CD/GOG movie plan in `docs/DESIGN.md`; added `crates/kq8-data/src/avi.rs` (general RIFF/AVI demuxer supporting `00dc`/`00db`/`00iv` + pure-Rust PCM & MS ADPCM decoding) and `SoundSim::start_movie_audio` / `stop_movie_audio`, moving Cinepak movie audio off Windows MCI onto `kq8-audio`.
  - **Next:** Step 2 — replace remaining Win32 MCI code with cross-platform `ffmpeg` sidecar video decoding for `IV50` (CD `.dll`) and `H264` (`w32opn_1.avi`), plus CD/GOG file selection.

- **2026-11-29 (B): Post-Batch-5–7 visual check fixes #2 (`879` unit tests + headless `IceWorld`/`Snowexit` pass; live re-check pending):**
  - **Barren mid-puzzle `KQLavaTile` save/load (`active.rs`, `save_import.rs`):** Saved `a.player.speed()` instead of `speed_override.unwrap_or(1.0)` and kept `0.0`-default stationary poses (`stop`/`stopup`/`stop1`/`stopup1`) at speed `0.0` (`playing = false`) on restore so stopped/metal tiles do not climb `+750` Z per loop after reload.
  - **IceWorld `chains.bmp` cutout (`object_light.rs`, `anim_view.rs`, `terrain_view.rs`):** Extracted `apply_black_cutout()` and applied it to `Class::DragonHead` (`draglhed`/`dragrhed` live chains) and static corpse `db_dead.KQS` (`Chain03`/`Chain04`) in addition to `Class::DragonBody`.
  - **Snowexit `pyramid.kq` second placement (`active.rs`):** Added `loaded_dormant` so `deleteObject` returns prepared `dormant` entries for subsequent `loadKQ` calls (`shpyrmid.cs` second crystal placement) and deduplicated `came_in`.
  - **Cinepak (`cvid`) AVI video playback, pause & world-change wait (`cinepak.rs`, `movie_view.rs`, `world_build.rs`, `menu_view.rs`):** Added a pure-Rust RIFF/AVI + Cinepak decoder (`W32mdl_1.avi` 255 frames, `W32ndg_1.avi` 774 frames) rendered on a `Persistent` 4:3 Bevy UI overlay (`GlobalZIndex(200)`) with MCI audio; paused `world_build::{running,playing}` during active or queued movies; and deferred `world_change_step` until the movie ends so `Snowexit -> temple1` plays `W32mdl_1.avi` cleanly on top before loading `temple1`.
  - **Next:** User live re-check of Barren mid-puzzle save/load, IceWorld dragon chains (idle/attack/corpse), and Snowexit `pyramid` + `portal4` -> `W32mdl_1.avi` -> `temple1`, plus Study Session A for `Q208`–`Q212`.

- **2026-11-29 (B): Post-Batch-5–7 follow-up fixes (`875` unit tests + headless `Barren`/`IceWorld`/`Snowexit` pass; live re-check pending):**
  - **Barren `tiletps` re-entry & `Tile3`/`KQLavaTile` save/load (`world_script.rs`, `active.rs`, `save_game.rs`, `save_export.rs`, `save_import.rs`, `connor_tile3.rs`, `menu_view.rs`, `world_build.rs`):** Accepted float-style `0.` flags in `parse_move` and routed `KQMoveEvent` for `Connor`/`KQCamera` so `tiletps.cs` teleports Connor cleanly onto the solved bridge (`(92640, 149940, 600)` in `Tile3`); added `SavedLavaTile` and `SavedTile3` persistence across saves and world changes so mid-puzzle and solved-bridge states survive save/load.
  - **IceWorld `chains.bmp` cutout & `KQDragonHead` save/load (`anim_view.rs`, `active.rs`, `save_game.rs`, `save_export.rs`, `menu_view.rs`, `world_build.rs`):** Zeroed alpha on black `(0, 0, 0)` pixels in `dragbody`'s `chains.bmp` (`Nearest` sampler, `cutout = 1`, `lighting = 0`); kept severed/cauterized `KQDragonHead`s out of `gone_names()` and saved/restored `SavedDragonHead` (`cauterized` counter, `regrow_at` regrowth timer, spoken flags).
  - **Live confirmations & Snowexit:** User confirmed Barren initial tile completion, Temple 3 `order01`–`order09` solve/door unlock, and Daventry house-doorway `checkSave` popup; verified headlessly that `give piece3` + `give piece4` advances `Snowexit` `Archon` (`6000 18 0 37 1`) into `portal4`.
  - **Next:** User live re-check of Barren (`tiletps` + save/load), IceWorld (`chains.bmp` + save/load), and Snowexit (`Piece3`/`Piece4`), plus Study Session A for `Q208`–`Q212`.

- **2026-11-28 (B): Post-Batch-5–7 live visual check fixes & `Q210`–`Q212` (`871` unit tests + headless `Barren`/`IceWorld`/`Snowexit`/`temple3` pass; live re-check pending):**
  - **Four fixes implemented:** Barren `KQLavaTile` keeps animated root `travel` (`loops_move_base`) so tiles vibrate at full rise height (`z = +50`) before sinking; IceWorld `KQDragonHead` disables gravity (`Q210` open) so both heads stay suspended and attack; Snowexit wires Connor `"sendevent"` animation cues (`conpyr.anm` -> `shpyrmid` `Cue 1`) so `Archon` rises and finishes the cutscene without soft-locking; Temple 3 falls back to `originalBmp`/`alternateBmp` for non-character animated tiles (`order02`–`order09`).
  - **Confirmed & investigated:** User confirmed Temple 1 sloshing footsteps (`sloshtrp.cs`) live in-game; confirmed `Daventry/savegmh.cs` is unused and `checkSave` is triggered by `GAME/kq/walk_la.cs` on Daventry's 6 house doorways; opened `Q210` (dragon head suspension), `Q211` (why `Snowexit` `archon1` is hidden at spawn), and `Q212` (Temple 3 default `camHeight2`).
  - **Next:** User live re-check of Barren, IceWorld, Snowexit, Temple 3, and Daventry house doorways, plus Study Session A for `Q210`–`Q212` (and `Q208`–`Q209`).

- **2026-11-28 (B): Script Coverage Batch 7 — Temples & remaining stragglers implemented — ALL 7 script-coverage batches complete (`869` unit tests + `SCRIPT-COVERAGE.md` + headless `Daventry`/`temple1`/`temple3`/`temple4` pass; live play checks for Batches 5–7 pending):**
  - **Commands & `Die Now` (`script-commands.md` 12i–12n):** Implemented `KQObject::setFootStepSound`, `KQCamera::setHeight2` / `setHeight`, `KQConner::reduceHealth`, `killGame`, `doCredits` (queuing Credits after active `playAvi`), `checkSave` (`saved_this_session` across `Journey`), `KQMonster::setState Connor Die [Now]`, and `KQMonster::clearstateChangeNotify` (`beep` left unregistered per rule 12n).
  - **Temple 3 `KQPushTile` (`pushing.md` 13a–13e) & Temple 4 `KQLucreto` (`fighting.md` 7d):** Added `push_tile.rs` (`order01`–`order09`, 5 × 5 grid chain push, Connor snap + `tempush.anm`, `+780` slide, `11..33` solve -> `door03a` `Cue 1` + lock `1`) and `lucreto.rs` (`Class::Lucreto`, `7000 0 0 51 1` 0-damage taunt, `moveTime` idle guard, `LucEnd` <-> `LucEndFar` swap across `changeDist` `2000`). Regenerated `docs/SCRIPT-COVERAGE.md` (`133/136` distinct commands, only `beep` missing; `10/10` Connor states `100.0%`; `7/7` event kinds `100.0%`; `KQLavaTile`, `KQDragonHead`, `KQDragonBody`, `KQPushTile`, and `KQLucreto` named).
  - **Next:** User live interactive visual check across Barren (Batch 5), IceWorld & Snowexit (Batch 6), and Daventry & Temples 1/3/4 (Batch 7).

- **2026-11-28 (B): Script Coverage Batch 6 — IceWorld & Snowexit (`KQDragonHead`/`Body`, `KQPuzzleCommand`, `setGroupsActive3D`, `playAvi`) implemented (`865` unit tests + headless IceWorld/Snowexit runs pass; live play check pending):**
  - **Ice Dragon (`fighting.md` 7c):** Added `Class::{DragonHead, DragonBody}`, `deadPause`/`biteRad`/`fireFile`/`followMesh`, `kq8_core::dragon`, `Emitter::dying` runtime emitters (`EmitterAsks` + `effects_view.rs`), home snap, 50/50 bite vs fire breath + `5.0 s` cooldown, `lopt` + `dl_cut`/`dr_cut.kqs` `Cue 300` + `3.0 s` `rebirth` regrowth vs Flame Sword melee `synge` cauterization, `chains.bmp` cutout transparency, and dual-cauterized death (`ic_cave.bmp`, `dragbody` Die `+50,000` XP, `dragdbox.kq`, deletes `draglhed`/`dragrhed`/`dragwall`).
  - **Pond puzzle & scripts (`emitters.md`, `script-commands.md` 12f–12h):** Implemented `GroundAnim::puzzle_command` (`KQPuzzleCommand` `0`/`1`/`2`), `playAvi`, `KQObject::setGroupsActive3D[Far]` (`ActiveRules::{groups_near, groups_far}`), and `EVENT_TYPES` `KQPuzzleCommand`. Regenerated `docs/SCRIPT-COVERAGE.md` (`125/136` distinct commands; `IceWorld` `75/75` `100.0%`, `Snowexit` `31/31` `100.0%`, `Event kinds` `7/7` `100.0%`).
  - **Next:** Implement Batch 7 (Temples & remaining stragglers), then user live visual check across Batches 5–7.

- **2026-11-28 (B): Script Coverage Batch 5 — Barren (`KQLavaTile` & `Tile3`) implemented (`860` unit tests + headless Barren `tiletps` run pass; live play check pending):**
  - **`KQLavaTile` (`tile-puzzle.md` rule 42):** Added `NamedAnimPlayer` reverse playback (`speed_override`, `start_at_phase_with_speed`, `negate_speed`) and `LavaTileState` (`Cue 2400`–`2403`, `0.1 s` / `7.0 s` `KQLavaPlay` timer, `*1` permanent-up animations, `lvtile01`–`19.bmp` texture swaps, `(0, 0, ±50)` Z adjustments, and collider syncing even on still frames).
  - **`Tile3` (`tile-puzzle.md` rules 43–46):** Built `kq8_core::tile3` + viewer `connor_tile3.rs` (`65,536`, 5 × 7 grid, `mlava.aud` push/pop, weapon sheath, south/north bridges, blocked cells before/after solving, prime sequence `3 → 5 → 7 → 11 → 13 → 17 → 19` with `T3`–`T19.aud`, column-3 lock + `+50,000` XP + `Barren::Tile::Complete` + `ba_Order.bmp`, `tiletps2.cs`/`tiletpn2.cs StartExit`, `Die` exit while locked, and `solved_tile3` save persistence). Regenerated `docs/SCRIPT-COVERAGE.md` (`Barren` `77/77` = `100.0%` commands, `Tile3` `built`, `KQLavaTile` `named`).
  - **Next:** Implement Batch 6 (IceWorld & Snowexit) and Batch 7 (Temples & remaining stragglers), then user live visual check.
- **2026-11-26 / 2026-11-28 (B): `Q202`, `Q206`, `4g-F3`, & `4f/4g-F4` — Pressure plates, Credits/sliders, button hold/release, & menu pointer scale (all confirmed live by eye 2026-11-28):**
  - **`Q202` (`traps.md` 8a–8b, `ranged-weapons.md` 8d):** Added `Trap::remove_visitor`, `WorldState::{trap_visitor_deleted,item_placed_in_traps}`, `Active::flush_calls`, immediate overlap checks on `make_world_item` / `drop_item_command` / equipment swap-out, trap leave notifications on `delete_one` / inventory pickup (both stack-merge and non-merge), and `Prrock.kq` removal in `Active::rocks_after_flight` after `rockHit.cs` drops `INVITEM_Rock`. Verified (`855` tests, headless Dead City `triptrp2`, and live play 2026-11-28).
  - **`Q206` (`submenus.md` 14, 23–25):** Added `credits_total_score(level, xp)`, dynamic `CreditsPage::line_rects` centering (`min(36, (480 - 50) / n)`, slot height `30`), and `MenuView::push_slider` stretched frame-0 track + native frame-1 knob (`kx = rect[0] + (span * val) / 100`). Verified (`855` tests, headless Options/Credits run, and live play 2026-11-28).
  - **`4g-F3` & `4f/4g-F4`:** Press-on-down / trigger-on-release on Main Menu & Save/Load buttons/popups, and Main Menu `Cursgui.pba` scale matched to gameplay `screen_h`. Both verified live in-game (2026-11-28).
- **2026-11-25 (B): M4 step 4h — Saved games & binary `PERS` support (`4h-1`..`4h-5`, `Q207`) implemented:**
  - **`4h-1` (binary `PERS` & `kq8 save-verify`):** `crates/kq8-data/src/save_pers.rs` + `kq8-cli` `save_verify.rs` / `map_verify.rs` — `9,686` binary `PERS` chunks across `28` classes, `30` ASCII `.kq` chunks, and `30` kept `.vol` archives in `MASK/save/` parsed with `0` failures (`54` saved maps read with `0` failures).
  - **`4h-2` (mid-world save/restore):** `DoorState`/`ChestState::from_pers`/`to_pers`, `EventQueue` save/restore, `SavedCameraState`, `apply_exact_pose`, loose world-item/music-stack/`current_time` restoration, and `BeginNow` on restore guarded by `WorldVar.cs`.
  - **`4h-3` (`save_import.rs`):** imports original `Mask.exe` `save1.vol`–`save24.vol` directly from `MASK/save/` or user folder (verified headlessly on `save18.vol` Swamp and `save1.vol` Daventry); opened **`Q208`** in `docs/behaviour/QUESTIONS.md` (`worldFlags`, `KQDoor::state` `0`/`3`, `KQConner::doMode`).
  - **`4h-4` (`save_export.rs`):** writes standard `PVOL` `save<N>.vol` archives (`savedGameName`/`worldName`/`savedGameVersion` without trailing `\0`, `WorldVar.cs`, `newWorld.cs` `setCurrentTime`, binary `PERS` current world, embedded ASCII kept `.vol` worlds & `.kq` maps, `current.bin`, and `kq8r_meta.txt` with `apply_kq8r_meta`, plus legacy `kq8r_state.txt` load fallback).
  - **`4h-F1` (opened chests & mid-climb rope fixes):** fixed `NamedAnimPlayer::with_anim_pos` (`playing = false` at finished `animPos = 1.0`), routed kept clickable `KQAnimObject`s (`smlchst1`/`smlchst2`) back to `place_door` with `with_names_at_load` instead of `anim_view` (`with_stop_names`), and added full `Rope` + `Climb` (`KQConner` rope fields + `KQStateConnerHookRope` + `kq8r_meta.txt`) save and restore (`use_gravity = false`, `step_up/down = 0`, `rope_hang_at`, `connor_on_rope` / `connor_roping`, `rope_lock`).
  - **`4h-F2` (corpses, mid-speech restart, silent load XP sound, Daventry first-kill remark, `Q209`):** persists and restores world `corpses` (`KQObject` binary `PERS` + `kw_corpse` + `load_corpse_shape`), snapshots/restarts active non-conversation `Talk` queues (`KqTalk` + `talk_line`), silences `STATS.AUD` on initial load (`!first` in `gui_view.rs`), queues Daventry's first non-chicken kill remark `1000 0 0 62 1` (`"Whence came these foul creatures? This is madness!"`, `talking.md` rule 19), and logs `Q209` in `docs/behaviour/QUESTIONS.md`.
  - **`4h-F3` (mid-speech cutoff after load & `active.rs` test fix):** `sound_step` (`sound_view.rs`) steps `SoundSystem` by `dt` before starting this frame's new sounds (so slow world-spawn frames no longer charge `~0.48 s` pre-start time against restored speech) and `SoundSystem::finish_at` (`sound.rs`) retires finished one-shots without emitting `Order::Stop` (so `kq8_audio::Mixer` plays every remaining sample to completion); also restored 6 accidentally-deleted test-setup lines in `active.rs::an_active_wanderer_follows_its_points`.
  - **`4h-F4` (preserve gone objects, kept states & `came_in` across re-saves):** `WorldState::{prior_gone,prior_kept_states,seed_came_in}` (`active.rs`) seeded from `Objects::{restored_gone,restored_kept_names,restored_came_in}` (`load.rs` -> `door_view.rs`) keep dead monsters, deleted objects, kept object states, and runtime `loadKQ` files across second and subsequent save/reload cycles instead of dropping them after the first reload.
  - **Verified:** `cargo test --workspace` (`853` passed, `0` failed), `cargo build --release -p kq8-viewer -p kq8-cli`, `kq8 save-verify --file kq8-artifacts/user/save/save27.vol` (`27` binary `PERS` across `9` classes, `11` ASCII `.kq`, `0` failures), headless Daventry 3-pass kill -> save -> reload -> re-save -> reload (`Condoor` `opened`, `smlchst3` `open`, `smlchst1` `open` at `animPos=1.0000`, `sprigwnd2_corpse` & `goblin22` `g2dead.kqs` drawn without `goblin22` respawning on second reload, active speech `1000 0 0 62 1` & `1000 6 14 0 1` `A0RS060E.001` restarted without frame-2 `dt` inflation and run full `6.526 s`, `STATS.AUD` silent on initial load, `NoName22` crystal, exact Connor & camera pose, `world.cs Daventry Begin` with `FirstTime == 0` and no cutscene replay), and live interactive `cargo play` confirmation (`4h-F1`–`4h-F4`, 2026-11-26).
  - **Save compatibility decision:** one-way compatibility only (original `Mask.exe` saves load in KQ8R; KQ8R saves stay in KQ8R's compact delta `save<N>.vol` format — full `Mask.exe`-bootable world export omitted by user decision 2026-11-26).
  - **Next:** Study Session A on `Q208`/`Q209` or Session B implementing Script Coverage Batches 5–7 / `Q202` / `Q206`.

- **2026-11-25 (A): Script Coverage Batch 7 (Temples & stragglers) studied — ALL 7 study batches complete** (traced in `Mask.exe` via Ghidra and checked against `MASK/` data; **not checked by hand in the running original**; no Rust code written):
  - **Commands & Connor `Die` (`script-commands.md` rules 12i–12n):** `KQObject::setFootStepSound` (`temple1/sloshtrp.cs`); `KQCamera::setHeight2` & `setHeight` (`temple3/traphz1.cs`, `temple4/archon.cs`); `KQConner::reduceHealth <frac> <minFrac>` (`trunc(level * 10 * frac)` clamped to `minFrac`, `temple4/altar.cs`); `killGame`, `doCredits` (screen `8`), `checkSave` (session saved flag, `Daventry/savegmh.cs`); `KQMonster::setState Connor Die Now` (skips death animation and finishes death immediately, `temple4/vortrap.cs`); `clearstateChangeNotify` (case-insensitive alias) and `beep` (unregistered command).
  - **Temple 3 sliding puzzle (`pushing.md` rules 13a–13e):** `KQPushTile` (`order01`–`order09`, `tilepos` `row * 10 + col` on a 5 × 5 grid with 1-cell border, `780`-unit steps, snaps Connor `860` back with `tempush.anm` `tempush`/`tempushf` or `trypush`/`trypushf`, slides contiguous tiles ahead, sends `Cue 1` to `door03a` and sets `colliderType = 1` when `order01`–`order09` reach `11..33`).
  - **Lucreto (`fighting.md` section 7d):** `KQLucreto` (`LucEnd` ↔ `LucEndFar`, `reactPause` 2.0 s, `moveTime`, `changeDist` 2,000, swaps hidden/active melee & ranged forms across `changeDist`, speaks `7000/0/0/51` on 0-damage hits).
  - **Next:** All 7 script-coverage study batches and all `QUESTIONS.md` items are complete; Batches 5, 6, and 7 (plus `Q202`, `Q206`, `Q207`) are ready for Implementation Session (B).

- **2026-11-25 (A): Script Coverage Batch 6 (IceWorld & Snowexit) studied** (traced in `Mask.exe` via Ghidra and checked against `MASK/` data; **not checked by hand in the running original**; no Rust code written):
  - **Commands & events (`script-commands.md` rules 12f–12h, `emitters.md`, `submenus.md` rule 27):** `KQObject::setGroupsActive3D`/`setGroupsActive3DFar` update near/far active-group masks live (`snowmane.cs`); `playAvi <filename>` calls the movie player with `allowSkip = false`; `Preload` in `icelord.cs` is a self-called script subroutine (`icelord.cs Icelord Preload`), not an engine call; `KQPuzzleCommand` `0`/`1`/`2` on `KQTerrainAnimator` starts, stops, or single-steps `frameCount` (`pond.cs`).
  - **Ice Dragon (`fighting.md` section 7c):** `KQDragonHead` (600 HP, 200 dmg, `biteRad` 3,000 Normal / `attackDist` 6,000 Fire + `fireFile` emitter, 5 s cooldown) regrows after `deadPause` (3 s) unless killed in melee with `INVITEM_FlameSword` (ID `1110`, `synge` vs `lopt` + `KQAnimOnce` `die`); cauterizing both heads adds `ic_cave.bmp` `(48, 42)`, kills `dragbody` (50,000 XP, `db_die.KQS` → `db_dead.KQS`, cutout alpha on `chains.bmp`), loads `dragdbox.kq`, and deletes `draglhed`/`dragrhed`/`dragwall`.
  - **Next:** Batches 5 & 6 (Barren, IceWorld & Snowexit), `Q202`, `Q206`, and `Q207` are all ready for Implementation Session (B); **Batch 7 (Temples `temple1`–`temple4` & stragglers)** is the last script-coverage batch for Study Session (A) when requested.

- **2026-11-25 (A): Script Coverage Batch 5 (Barren) & `Q206` studied** (traced in `Mask.exe` via Ghidra and checked against `MASK/` data; **not checked by hand in the running original**; no Rust code written):
  - **Batch 5 (Barren, `docs/behaviour/tile-puzzle.md` rules 42–47):** documented `KQLavaTile` (`Cue 2400`–`2403`, `0.1 s` / `7.0 s` normal rise/sink cycle, `*1` permanent-up animations) and Connor's `Tile3` state (`65,536`, 5 × 7 grid, `mlava.aud`, south/north bridge jumps, blocked cells, prime sequence `3 → 5 → 7 → 11 → 13 → 17 → 19` on `tile12`/`41`/`36`/`05`/`20`/`45`/`24` with `T3`–`T19.aud` and `lvtile03`–`19.bmp`, column-3 bridge lock + 50,000 XP + `Barren::Tile::Complete` + `ba_Order.bmp`). Confirmed `Altarboy.cs` line 16 (`test $2 == INVITEM_StoneOrder`) is an original-script typo for `$4`.
  - **`Q206` (`docs/behaviour/submenus.md`, `QUESTIONS.md`):** confirmed Credits loads `400.MSG` for 25 pages (`1..25`) with `line_step = min(36, (screen_h - 50) / lines)` and no `+145` px shift (`kqteam08.pbm` moved to `y = 10` on page `25`), `KQSliderControl` stretches `slider.pba` frame 0 and draws frame 1 at `x = rect.x + ((rect.w - knob_w) * val) / 100`, Load/Save/Credits hardcode `saveload.ppl` on show, and Graphics shadow bits are `0x01` Connor, `0x02` Monster, `0x04` Character, `0x08` Object (DirectDraw clears `0x02 | 0x08`).
  - **Next:** Batch 5 (Barren), `Q202` (pressure plates), `Q206` (minor Credits/slider polish), and `Q207` (binary `PERS` saves) are all ready for Implementation Session (B); **Batch 6 (IceWorld & Snowexit)** is next for Study Session (A) when requested.

- **2026-11-24 (A): Pressure plates & trap visitor lifecycle (`Q202`) studied** (traced in `Mask.exe` via Ghidra; user already verified the behaviour in the running original 2026-11-22; no Rust code written):
  - Corrected `docs/behaviour/traps.md` rule `8a` (added `8b`), `docs/behaviour/ranged-weapons.md` section `8d`, and answered `Q202` in `docs/behaviour/QUESTIONS.md`.
  - Key findings: `KQTrap` registers both move-notify and **delete-notify** on every visitor (deleted visitors *do* leave via `onDeleteNotify` → `onLeave` → `Off`/`Cue 302`). Placing `INVITEM_Rock` (`colliderType=0x220`) via `dropItem` / `WorldInventory` activates its collision and runs an immediate collision-world overlap scan, entering the plate trap (`Cue 301` before `Prrock.kq` is deleted and leaves with `Cue 302`). Picking up the rock either deletes it on stack merge (delete-notify → `Off`) or moves it to `(0, 0, 0)` with an immediate `notifyMoved` and disables collision (move-notify → `Off`).

- **2026-11-24 (A): Save file & binary `PERS` format (`Q207`) studied** (traced in `Mask.exe` via Ghidra and verified byte-for-byte against all `9,686` binary `PERS` chunks in `MASK/save/save1.vol`–`save24.vol` with `0` failures; **not checked by hand in the running original**; no Rust code written):
  - Documented the complete `PVOL` + binary `PERS` / ASCII `.kq` save format in `docs/behaviour/savefile.md` and answered `Q207` in `docs/behaviour/QUESTIONS.md` (also corrected `worldState.kq` in `docs/behaviour/submenus.md` rule 10.2).
  - Key findings: every persistent class uses one unified serializer for both binary `PERS` (2-byte aligned blocks, even-padded class names and strings, raw LE primitives) and ASCII `.kq` INI; `save<N>.vol` stores the current world in binary `PERS` while embedded kept worlds (`cur/<World>.vol` and `cur/<map>.kq`) are ASCII `.kq` INI, and `Mask.exe`'s loader transparently accepts either format for any `.kq` file. `worldState.kq` holds the pending timed `KQEvent` queue, `KQCamera.kq` holds full camera pose/follow/1st-person state, `WorldInventory.kq` holds loose/dropped world items, and `world.cs <World> Begin` still runs after `RestoreWorld` with `WorldVar.cs` variables suppressing first-time cutscenes.

- **2026-11-24 (B): M4 step 4g-F2 — Re-check fixes (`839` unit tests + headless Tests 1/2/3 pass; confirmed live by eye and ear 2026-11-24) + `Q207`:**
  - **`Replay Intro` window tracking:** Installed `SetWinEventHook` (`EVENT_OBJECT_LOCATIONCHANGE`, `EVENT_SYSTEM_MINIMIZESTART..=MINIMIZEEND`) with `GetClientRect` + `ClientToScreen` + `IsIconic` so the owned borderless MCI overlay moves, resizes, and minimizes live with the game window.
  - **Dynamic Lighting persistence:** `kq8_data::lightmap::use_dynamic_lighting` now accepts `"true"`/`"false"` as well as `1`/`0`, and `UserOptions::format` writes `useDynamicLighting 1|0` matching `MASK/Options.cs` so Dynamic Lights stays On across New Game / Load Save.
  - **Save/Load alignment & highlight dither:** Switched `SL_BG_PICTURE` to `save4x6.pbm` (`640×480` matching `Loadgame.gui`/`Savegame.gui`) and composited `render_saveload` at native `ScreenFrame` pixels so `sl_hilite` renders a clean 1:1 checkerboard behind the save list.
  - **Save compatibility gap logged (`Q207`):** Asked Study Session A for the binary `PERS` format (`Connor.kq`, `<object>.kq`, `worldState.kq`, `<map>.kq`, `newWorld.cs`, `cur/<World>.vol`) for two-way original save compatibility and mid-world camera/door/chest/coin restoration.
- **2026-11-24 (B): M4 step 4g-F1 — Live-check fixes for submenus & AVI playback (`839` unit tests + headless Tests A/B/C pass; confirmed live except `1d`/`3`/`4` fixes in `4g-F2`):**
  - **`Replay Intro` / `playMovie`:** Added `MciThreadAnchor` (`!Send`) so all Windows MCI calls share Bevy's main Win32 message-pump thread, queued `ReplayIntro` into `movie_step` (stops `theme.aud` restarting early and eliminates worker-thread MCI deadlocks/unclosable windows), and attached the video as an owned borderless, click-transparent popup overlay aligned to the 4:3 `ScreenFrame` (`status position >= length` also stops cleanly).
  - **Subtitles & Shadow bits:** `Active::captions_enabled` now matches `Options::Captions` case-insensitively (`"true"`/`"TRUE"`/`"1"`), `UserOptions::format` writes lowercase `"true"`/`"false"`, and `GRA_SHADOW_BITS` swaps Monster (`0x02`) vs Character (`0x04`) to match `MASK/` data and the original game.
  - **`Saveload.ppl` palette:** `LoadGame`, `SaveGame`, `Credits` (`4black.pbm`, `kqteam08.pbm`), `slcurgui.pba`, and `current.bin` now render with `GAME/Resource/Saveload.ppl` instead of `Menus.ppl` (plus `sl_notmb.pbm` shown instead of solid black when live capture is blank).
- **2026-11-24 (B): M4 step 4g — Main menu submenus and AVI playback (`4g-1`..`4g-5`, checked live 2026-11-24 -> fixed in `4g-F1`):**
  - **`4g-1` (`Options` & `Credits`):** `Options.gui` (9 rows, 2 `Mskicng.pba` cursors, `0..100` live volume sliders updating groups `0x30`/`0x07`/`0x08`, `Subtitles`, `Starting Help`, `kq8-artifacts/user/Options.cs`) and `credits.gui` (26 timed pages from `400.MSG` `1..=25` + `kqteam08.pbm` + Connor score, `27sl.pft`/`20sl.pft`); logged `Q206` in `docs/behaviour/QUESTIONS.md`.
  - **`4g-2` (`Graphics` & `Remap Move Keys`):** `Graphics.gui` (`640x480`/`800x600`, live `Dynamic Lights`, 4 `setShadowMask` bits `0x01`/`0x04`/`0x02`/`0x08`, `Brightness` `0.3..1.7` written to `Options.cs` — shader `setBrightness` curve still pending) and `movekey.gui` (`13` actions saved to `kq8-artifacts/user/movekeys.kq` with reserved-key `#67` rejection, duplicate `#112` displacement, and live reload into `Gui`/`Controls`/`GameCam`).
  - **`4g-3` & `4g-4` (`Load Game` & `Save Game`):** `Pvol::build` writer, `Loadgame.gui` & `Savegame.gui` (`kq8-artifacts/user/save/` + read-only `MASK/save/`, 10-row list, 190-px scrollbar, 1.0 s Load thumbnail debounce, live Save thumbnail + blinking `"|"` caret, Delete/Overwrite/Max-50 popups), and full `KQ8R_SAVE_V1` world/Journey/kept-world save & restore round-trip (`WorldVar.cs`, `GameState.kq`, `Connor.kq`, `<map>.kq`, skipping `BeginNow` on restore; original `MASK/save/` binary `PERS` `Connor.kq`/object chunks deferred).
  - **`4g-5` (`Replay Intro` & `playMovie`):** `WorldState::movie_requests`, `MoviePlayer` (`winmm::mciSendStringW` pinned to Bevy's main thread via `MciThreadAnchor`, preferring `.avi` over legacy Indeo `.dll` on Windows 11), `SoundSim::output_off`, world/sound pause during playback, key/click skip on `Replay Intro`, and 200 ms `theme.aud` restart.

- **2026-11-23 (A): Main menu submenus and AVI movie playback (`Q203`–`Q205`) studied** (traced in `Mask.exe` via Ghidra and checked against `MASK/` data; **not checked by hand in the running original**; no Rust code written):
  - **`Q203` (Load Game, Save Game, `save<N>.vol`, `Enter` pointer rule):** Documented in `docs/behaviour/submenus.md` (sections 2–3) and `docs/behaviour/main-menu.md` rule 16. Confirmed why `Enter` never visibly moves the software cursor `Cursgui.pba` in the original game. Both screens scan `save/*.vol` for `savedGameName` and sort by `N` (`save<N>.vol`) descending; 10 rows (`LIST0..LIST9`) with `sl_hilite.pba`; 190-px thumb span (`y = 205..395` in 640×480, 10-row page clicks); `Left`/`Right` arrows swap the golden highlight `sl_hibtn.pba` across the 3 stacked right-hand buttons (`Load`/`Save`, `Delete`, `Cancel`, no wrap, `button1.aud`). Load debounces `current.bin` thumbnail decoding by 1000 ms; Save shows live `current.bin`, blinks `"|"` every 300 ms, accepts printable ASCII up to 30 chars and weighted width ≤ 259.9 px (Backspace repeat 500 ms / 200 ms), packs `save/save<N>.vol` (`savedGameName`, current world entries, `current.bin`, `Connor.kq`, `<map>.kq`, `GameState.kq` including `difficultyFactor`, `cur/*.vol` + `worldVolumes`, `cur/*.kq` + `maps`) while advancing `savered.pbm`, and returns to the Main Menu (`screen 0`).
  - **`Q204` (Options, Graphics, Remap Move Keys, Credits):** Documented in `docs/behaviour/submenus.md` (sections 4–7). `Options.gui` has 9 rows with two spinning mask cursors (`Mskicng.pba`), `0..100` volume sliders (step 5, non-zero `< 10` clamped to `10%`, updating groups `0x30`/`0x07`/`0x08` live), `Subtitles` (`Options::Captions`), `Starting Help` (`prohibitHelpPopup`), and writes all 10 commands to `Options.cs` on exit to Main Menu. `Graphics.gui` wraps active renderer and resolution in `"> %s <"`, toggles `Dynamic Lights` and 4 shadow mask bits (`0x01` Connor, `0x04` Monster, `0x02` Character, `0x08` Object), and maps the `0..100` brightness slider to `0.3 + (val / 100.0) * 1.4`. `movekey.gui` binds the 13 actions in `movekeys.kq`, rejecting reserved keys (`#67` `"Invalid Key"`) and displacing duplicate keys by jumping the `#112` (`"???"`) prompt to the displaced row. `credits.gui` steps through 26 pages (`500.MSG` cases `1..26`, `27sl.pft` large lines and `'*'`-prefixed `20sl.pft` small lines) for `2000 + 500 * lines` ms (`14000 + 500 * lines` ms plus `kqteam08.pbm` and Connor's score on page 25) before fading out `theme.aud` and returning to Main Menu (`screen 0`).
  - **`Q205` (Replay Intro & AVI movie playback):** Documented in `docs/behaviour/submenus.md` (section 8). `W32opn_1.dll` (1609 frames), `W32mdl_1.dll` (255 frames), and `W32ndg_1.dll` (774 frames) are `640×480` 15.0 fps Intel Indeo Video 5.0 (`iv50`) RIFF AVI files with `.dll` extensions; `Replay Intro` fades out `theme.aud`, suspends game audio during MCI playback (with key/mouse skipping enabled), and restarts `theme.aud` 200 ms after returning to the Main Menu.
- **2026-11-23 (B): M4 step 4f — The Main Menu (`4f-1`..`4f-3` + `4f-F1`, checked live by eye and ear 2026-11-23):**
  - **Live check, `4f-F1`, `4f-F2`, and F12 debug text toggle (all confirmed working live 2026-11-23; F12 ready for eye check):** User confirmed the Main Menu shows at launch, plays `theme.aud`, navigates with arrows, opens the difficulty popup on `New` (with `Enter` pressing the button without moving the mouse pointer), shows the Daventry loading screen with the red progress meter, and cleanly starts a New game from inside a running or post-death game without crashing. In `4f-F2` (also confirmed live), `door_view::trap_step` now syncs `connor_dying = true` and increments `connor_stats_events` when Connor enters `Mode::Dying` or `Mode::Dead` (including fatal fall landings), and `gui_view::gui_step` passes `dead` instead of hardcoded `false` to `gui.meters.send(&stats, dead, red)` (`interface.md` rule 21), so the health bar drops to `0 %` (`0 of 107 px`) on the exact landing update (`update 12`). All 7 on-screen debug text lines (`DebugHudText`) are now hidden by default (`DebugHudShown(false)`) and toggled on/off with **F12** (`terrain_view::toggle_debug_hud`).
  - **Core state & sound pause (`4f-1`, `kq8-core` `main_menu.rs`, `sound.rs`):** 7 menu items (`New`, `Load`, `Save`, `Options`, `Replay Intro`, `Quit`, `Back to Game`), enabled rules (`game_running`, save-folder scan via `Pvol::parse` / `savedGameName` read-only check, corrupt-save Yes/No popup), title lines 1–2 from `starttxt.txt`, 0.2 s real-time input block on menu show and after `Replay Intro`, list wrapping (`Up`/`Down` skipping disabled items with `click.aud`, `Enter` on key-down with `intrface.aud`, mouse click without hover moving the mask cursor, `Up`/`Down` blocked while a popup is open), 4 popups (`NewConfirm`, `CorruptSave`, `QuitConfirm`, `Difficulty`, >38-char 2-line split at middle space, non-wrapping `Left`/`Right` with `click.aud` even at edge, `Enter` press/release picking without moving pointer, `Escape` rules), and `SoundSystem::set_game_paused` pausing/resuming groups `0, 2, 3, 5` while keeping groups `1` (menu SFX) and `4` (`theme.aud`, `1.0/s` fade-out) playing.
  - **Drawing, dithering & theme audio (`4f-2`, `kq8-core` `gui_draw.rs`, `kq8-viewer` `menu_view.rs`, `sound_view.rs`):** 1-in-4 diagonal dithered text (`(x + 2 * y) % 4 == 0`, matching `potions.md` rule 29) for disabled menu items; `Mainmenu.gui` in `Menus.ppl` drawn at 640 × 480 in the centred 4:3 screen frame (`main18.pbm`, `45.pft` title + `45-line.pbm`, `27.pft` items, `Mskcur.pba` animated at 10 fps real time, `Cursgui.pba` pointer, `gm_win2.pbm` + `consoleg.pft` + `g_ybtn.pba`/`g_yhibtn.pba` popups); `menu.log` instrumentation.
  - **Launch options, gameplay pause, New game & death (`4f-3`, `main.rs`, `world_build.rs`, `gui_view.rs`, `terrain_view.rs`, `connor_inventory.rs`):** starts on the Main Menu by default unless `--skip-menu` / `--no-menu` (or `--world` / gameplay test flags without `--menu`) launches straight into the world; `Escape` (including `Escape` on the Portal Yes/No popup per `world-change.md` rule 26) and the top bar's mask button (`IDCTL_INVBAR_MASK`) pause the world clock & sounds, hide gameplay panels, record the 160 × 120 thumbnail in memory, start `theme.aud`, and open the menu with `Back to Game` selected; choosing `New` -> `Easy`/`Normal`/`Hard` clears kept worlds, fades `theme.aud` over 1 s, skips `conStart.cs`, sets combat level `1`/`2`/`3` (`0.66`/`1.0`/`1.5`), and runs `world.cs Daventry Begin` (`stngrl.cs` opening cutscene); Connor's death (`Mode::Dead`) waits 2.0 s in `handsOff` and opens the menu with `New` selected and `Save`/`Back to Game` disabled.
- **2026-11-22 (B): Script Coverage Batch 4 (Gnome) fixes (`B4-F1`..`B4-F7`) + `Q202`:**
  - **Confirmed live (`B4-2`, `B4-F1`..`B4-F7`):** Tunnel alternate lighting (`useAlternateLightmap gnome13|gnome14`), boulder drop cutscene (`Bouldtrp`), Dragon idle brightness after `changeBmp Dragon normal`, Dragon melee combat, Weapons/Apothecary/Armor Gnome shops (including `give leatherarmor` shelf visibility), and Gnome rolling boulders (`rrock1`–`rrock3`) all confirmed working in live play.
  - **Open study question (`Q202`):** User checked the original and confirmed pressure plates come back up when picking up a thrown rock; logged `Q202` in `docs/behaviour/QUESTIONS.md` (`traps.md` rule 8a / `ranged-weapons.md` 8d follow-up to `Q186` d).
  - **`B4-F7` (Moving animated objects vs Connor / Gnome `rrock1`–`rrock3`):** `moving_object_hits_connor` (`crates/kq8-core/src/collide.rs`) and `anim_view::anim_step` (`crates/kq8-viewer/src/anim_view.rs`) now sweep moving animated ball-stack colliders (`colliderMask & CONNOR_TYPE != 0`, `conCollisionAction`) against Connor's cylinder (`CREATURE_BITS`, triggering once per pass on entry via `Active::connor_touch`), so Gnome's rolling rocks (`rrock1`–`rrock3`) knock Connor back (`reactback`) and damage him even when Connor stands still. (`817` workspace tests pass + headless Gnome 3-pass check; confirmed live.)
  - **`B4-F6` (Preload available equipment models for console `give` / shop swaps):** `Placer::item_models` (`crates/kq8-viewer/src/load.rs`) now preloads all non-placeholder equipment `ItemType`s (`extra_equipment_types`) whose `.kqs` model exists in the current world or `GAME/Common` (`INVITEM_LeatherArmor` -> `Leathr.kqs`) before reading `body` transforms, so console-given or carried equipment swapped onto a shop shelf renders instead of remaining invisible.
  - **`B4-F5` (`KQMonster::dropItem` & swap angles for Gnome shops):** `drop_item_command` now sets `NewInvItem`, parses optional `rx ry rz` (`-1.1 0 2.4`), resolves `z == -1 / -2` via `resolve_world_position`, un-applies and moves single non-stacking equipment (`WarHammer`, armor) as the same object (`items.md` rule 9), clears hand/readied weapon/`take_ranged_item(NO_RANGED)`, and restores slot placeholders (`INVITEM_Fists`, `INVITEM_NoRanged`, `INVITEM_NoArmor`, stand-in matching `inventory.md` rule 23); `connor_inventory::receive` preserves world item `angles` when equipment swaps back onto a shelf.
  - **`B4-F4` (`Invinfo.itl` `ID #` & `place_of` items):** `ItemTypes::find` accepts numeric `ID #` strings (`1060`, `1150`, `2050`, ...) passed by `weapngnm.cs` / `armorgnm.cs` / `emptyloc.cs` to `KQMonster::checkInventory`, and `WorldState::place_of` resolves `Place::World` items for `getLoc` / `checkDistance` (`WarHammr.cs`, shop counter/shelf slot checks, `myweapon.cs` / `myarmor.cs` swap-back & purchase deletion).
  - **`B4-F1` + `B4-F1b` (`traps.md` rules 4–6):** `push_apply` sends each pushed object (`BoxCollider` `Visitor` via `Active::object_moved`) to traps so `boulder` (`colliderType = 257`) triggers `Bouldtrp`/`Bouldtp2` (`colliderMask = 1`), `place_of` resolves live traps for `checkDistance`, and `move_object` emits `Request::Move` + syncs `clickables` on translating `KQBoulder` moves.
  - **`B4-F2` (`characters.md` rule 4a):** `anim_view::dedup_texture_names` deduplicates `texture_names` by `(shape_index, material_id)` (plus a duplicate-handle guard in `bmp_saved`) so `changeBmp Dragon drag11.bmp black64.bmp` doesn't overwrite `drag11.bmp` across `dragworm.anm`'s shared `dw_stop.KQS` movements (`run`/`stop`/`walk`), restoring `Dragon`'s idle texture on `changeBmp Dragon normal`.
  - **`B4-F3` (`KQObject::collisionType`):** `WorldState::collision_type` updates `Character::collision_type` via `character_index` so `fusebox.cs`'s `KQObject::collisionType Dragon +64` flips `0x4002 -> 0x4042` and enables melee `SWING_PICK` targeting.
- **2026-11-22 (B): Script Coverage Batch 4 (Gnome) (`B4-1`..`B4-4`):**
  - **`B4-1` (`conClickItem` & `cls`, `script-commands.md` rules 12c–12d):** `conClickItem <obj>` bypasses reach/turn/`handsOff`/queue and synchronously runs empty-hand `ConnorAction` (`do`, `do`) returning `"1"` (or `"0"` on usage/missing), while `cls` safely returns `"0"`. Verified across unit tests and Gnome `doors.log`/`items.log` (`conClickItem NoName55` picking up `INVITEM_BronzePlate` and running `brnzplat.cs` synchronously).
  - **`B4-2` (`useAlternateLightmap`, `object-lighting.md` rule 12 & `script-commands.md` rule 12e):** `KQInterior` loads compatible alternate `.dil` lightmaps (`althwLightmapName`, `usingAltLighting`; `gnome13l.dil`, `gnome14l.dil`, `tmpl401r.dil`), swaps GPU textures immediately via `WallLights::set_alternate`, persists flags across kept worlds, warns on missing objects, and ignores non-interiors. Verified in unit tests and `400`-frame Gnome logs.
  - **`B4-3` (`KQBoulder`, `pushing.md` rules 12a–12d):** `boulder` advances `1` update on add while forced active, freezes on `KQCueEvent 50` at `+0.5 s`, and when pushed in `Mode::Push` (`Δ ≥ 1e-6`) advances `pushston.kqs` `1` update per push while staying frozen and queues `KQMoveEvent` `+0.1 s` later turning to `yaw + π`, keeping `ObjectColliders` synced. Verified in unit tests and `900`-frame Gnome push logs (visual roll direction pending live check by eye).
  - **`B4-4` (`SCRIPT-COVERAGE.md` regenerated):** `cargo run --release -- script-coverage --out docs/SCRIPT-COVERAGE.md` reduced distinct missing commands from `15` to `12` (`0` stubs): Gnome now shows `0 (0)` missing commands (`KQBoulder` `named`), and Barren commands also dropped to `0 (0)`.
  - **Next:** User checks Batch 4 (`B4-1`..`B4-3`) live in Gnome; next coding batch is **Batch 5 (Barren)** (once studied by Session A).

- **2026-11-22 (A): Projectile impact sound rules (`Q201`) studied** (traced
  in `Mask.exe` via Ghidra and checked against `MASK/` data; **not checked by
  hand in the running original**; no Rust code written):
  - **Behaviour (`ranged-weapons.md` rules 30 & 36, `sound.md` rule 41 & Open
    questions 3):** `KQProjectile` plays nothing on contact (`weaponType` 0–3),
    and plays its own `ouchSound` (`rock.aud`) on removal only when
    `weaponType == 4` at its final position. Instead, `KQProjectile` contact
    casts any touched collider's owner to `KQObject` — succeeding for
    `KQInterior` buildings (like `Swamp/fiengate.kq` `[fiengate1]`), `KQDoor`,
    props, characters, and Connor — and sends `KQAttackEvent`. Any `KQObject` /
    `KQInterior` / `KQDoor` omitting `ouchSound=` defaults to **`sword.aud`**
    on ASCII load and plays that target's `ouchSound` as a placed one-shot
    (`5,000 / 25,000`, **sound group `0`**, `1.0 s` per-target cooldown) **at
    the target object's placement origin** (`(65,536, 98,304)` for
    `fiengate1`), skipped for `weaponType == 4` or scripted `0`-damage
    `ProjImmune`. Bare terrain hits send no hit event; `HITWALL.AUD` /
    `BOWHIT.AUD` are unused (`FIREBALL.AUD` is Dead City scripts only,
    `hitdirt.aud` is `.anm` cues only). All 12 `5,000 / 25,000` placed
    one-shot sites in `Mask.exe` are now identified.
  - **Next:** **`Q201`** implemented in **`B3-F4`** and confirmed live by ear
    (`2026-11-22`); next is **Batch 4 (Gnome)** for Implementation Session (B)
    and **Batch 5 (Barren)** for Study Session (A).

- **2026-11-22 (A): Script Coverage Batch 4 (Gnome) + `Q199` (b) studied**
  (traced in `Mask.exe` via Ghidra and checked against `MASK/` data; **not
  checked by hand in the running original**; no Rust code written):
  - **Gnome script commands (`script-commands.md` 12c–12e, `object-lighting.md`
    rule 12):** `conClickItem <obj>` synchronously dispatches an empty-hand
    `ConnorAction` (`do`) from Connor (bypassing reach/turn/`handsOff`/queue)
    and returns `1`; `cls` is a debug-console clear (safe no-op returning `0`);
    `useAlternateLightmap <interior> <0|1>` switches `usingAltLighting`,
    immediately reloads `.dil` (`gnome13`/`14` in Gnome, `temple` in Temple 4),
    and re-uploads lightmap textures.
  - **Gnome's boulder (`KQBoulder`, `pushing.md` 12a–12d):** advances
    `pushston.kqs` 1 frame on add and freezes on `Cue 50` after `0.5 s`; when
    pushed by Connor in `Push` state (`Δ ≥ 1e-6`), queues a `KQMoveEvent`
    `0.1 s` later setting absolute yaw `yaw + π` and advances `pushston.kqs`
    by 1 frame.
  - **Popup sounds (`Q199` b, `interface.md` rules 55–56):** normal popup
    open, Left/Right arrows, button/checkbox clicks, and Enter all play
    `button1.aud` in **sound group 1** (F1 Help Book open plays `intrface.aud`
    in **sound group 1**).
  - **Next:** `Q199`b (`B1-F1c`) and `Q201` (`B3-F4`) are implemented and
    confirmed working live (`2026-11-22`); **Batch 4 (Gnome)** is ready for
    the next Implementation Session (B), and **Batch 5 (Barren)** for Study
    Session (A).

- **2026-11-22 (A): `KQCueEvent 500` object projectile launchers (`Q200`)
  studied** (traced in `Mask.exe` via Ghidra and checked against all 5
  launcher families in `MASK/`; **not checked by hand in the running
  original**; no Rust code written):
  - **Behaviour (`ranged-weapons.md` section 9, `clicking.md` rule 21):**
    `KQCueEvent 500 [<n2>] [<n3>]` on `KQObject` **first** launches
    `projectileFile` and **then** falls through to run the object's
    `script` with `Cue 500 <n2> [<n3>]`. `shootOffset` rotates with the
    launcher's orientation (`dirX`/`Y`/`Z`, no `meshName` lookup), while
    `relAimPoint` stays in world axes (`aim = start + relAimPoint`).
    Damage is `n2` if `1 ≤ n2 ≤ 99,999`, else `objProjDamage` (default
    `20`), with `weaponType` (`1` `Projectile`, `2` `Fire`) and
    `mustReact` from the projectile `.kq`, no built-in launch/hit sounds
    (scripts/victims handle sounds), standard `KQProjectile` collision
    (launcher ignored), and `Die` running on contact, `maxDistance`, and
    floor hits (`PRfire2.kq` → `GAME/Kq/swmpfrbl.cs` → `endfrbl.kqs`).
  - **Next:** `KQCueEvent 500` (`B3-F3`) and `Q201` (`B3-F4`) both implemented
    and confirmed working live in Swamp (`2026-11-22`).

- **2026-11-22 (B): Script Coverage Batch 3 (Swamp) (`B3-1`..`B3-5` + `B3-F1`..`B3-F4`,
  `800` workspace unit tests; headless `--sound off` Swamp viewer logs;
  live user play checks 2026-11-22: `B3-4` Mandragores, safe Swamp tiles,
  rock throws onto unsafe tiles, tile flame damage, `B3-F2` Clarity tile
  highlights, `B3-F3` 6 shooting totems, and `B3-F4` wall-impact & rock
  sounds all confirmed working by eye/ear; `2b` first-person camera note;
  `B3-1` commands & liquid immunity still unit/log-verified only):**
  - **Swamp script commands & liquid immunity (`B3-1`):** `KQConner::pay`
    (`INVITEM_` fallback, `unapply` + empty hand/ready-weapon when spent),
    `KQConner::setRelDamage` (`$CurRelDamage` / `$CurRelHealth`),
    `KQMonster::preSpecial`, `setFirstPerson` (`SetFirstPerson::WasThirdPerson`
    & F2 lock state mirror; note `2b`: clicking `Rtswdoor` plays Connor's
    hand-slot animation/speech in third person until first-person camera
    is built — user to check original later), and `Connor.kq` `immunities` /
    `KQConner::addImmunity` / `Journey::immunities` masking liquid damage
    (Swamp `0x100` vs Poison `0x40`). Intentional `Swamp/boiloil.cs:4` `beep`
    typo left unimplemented (`script-commands.md` rule 5).
  - **`KQSwampTile` gas traps & Clarity Reveal (`B3-2` + `B3-F1`/`B3-F2`):** all 42
    tiles parsed (`heightNum`, `damFactor = 0.48`), clickable (`INVITEM_Rock`),
    multi-pair static/animated `ChangeBmp` highlights only the 12 safe tiles
    (`fiensafe.cs`) on Clarity `Reveal`, `0`-damage projectile hits spawn
    auto-deleted `swmpgas.kqs` at `+750`/`+1,000`/`+1,250` while armed, and
    Connor collisions on `> 2.0 s` resettable cooldown subtract
    `trunc(-level * 10 * damFactor)` health directly + 1 `Fire` hit. **Live
    check 2026-11-22 (`B3-F1`):** safe tiles, rock throws onto unsafe tiles,
    and flame damage on Connor all confirmed working by eye! **`B3-F2` fix:**
    `StaticTexture` strips archive prefixes (`texture_basename`), and **live
    check 2026-11-22** confirmed Clarity highlights the safe Swamp tiles as
    expected.
  - **`Tile2` Connor state & built-in rock throw (`B3-3`):** state `16,384`
    (`10 × 7` grid placing `tile00..tile56` in cols `2..=7` plus row-3 West/East
    door spots), 4 forbidden empty-corner edge blocks, lit stone highlight,
    row-3 door cues (`fiendoor Cue 1`, `Rtswdoor ConnorAction "do"`), `Die`
    allowed while `tileExit 0` holds, weapon-swap refusal `0/0/37/23`, and
    built-in `Tile2` rock throw (`handsOff 1` -> `away` -> `throw` with `Prrock.kq`
    `throw` -> `handsOff 0`, staying in `Tile2`). **Live check 2026-11-22:**
    `Rtswdoor` (`hmhand`), puzzle cutscene start, and `Tile2` play work almost
    flawlessly; **`B3-F3` fix (`Q200`):** `KQCueEvent 500` object projectile
    launchers (`ObjectLauncher` + rotated `shootOffset` + unrotated world
    `relAimPoint` + `mustReact` + fall-through to script `Cue 500` + `Die Normal`
    at dead bolt coords via `KQObject::getLoc`) confirmed working by eye
    (**live check 2026-11-22**): the 6 side towers (`totem.01`–`06`) shoot
    across the puzzle, burst into `endfrbl.kqs`, and hit/damage Connor as
    expected; **`B3-F4` fix (`Q201`):** `KQObject`/`KQInterior`/`KQDoor`
    `ouchSound` overrides loaded (`132` in Swamp) and missing entries default
    to `sword.aud` (`5,000 / 25,000`, group `0`, `1.0 s` cooldown at target
    origin on `weaponType` `0`–`3` and Connor hits), while thrown rocks
    (`prrock.kq` `rock.aud`) play their own `ouchSound` on landing and skip
    the target's — **confirmed working live (`2026-11-22`)**.
  - **Mandragore (`B3-4`, `KQMandragorTree` & `KQMandragorRoot` — confirmed
    working by eye in play 2026-11-22):** `0x4042` (`ProjImmune`) + `0`-damage
    `Special laugh`, `.kq` `alarmRadius` (`15,000`) override, immediate
    `0.00 s` tree alarm + team `mand<N>` alert (`now > 0`), visible roots
    locked to `(±600, −1,000, 0)` shoulders, repel `< 700` -> `800` away
    keeping Z + `Special reactback` (`c_rctbk.kqs` + `conrowbk.aud`), root
    sink (`r_sink.kqs`, `rootDownCount`, tree `noTurn` ON) -> `rebirthDelay`
    -> `Birth` (`r_appr.kqs`, `0x4042`/`0x201f`, `noTurn` OFF when `0`),
    permanent `0`-XP root death when parent tree dies, `20,000` XP, and solid
    `mt_dead.kqs` corpse (`BoxCollider`) on all hit kinds. Live test confirmed
    projectile laugh, roots, killing roots, knockback animation, killing the
    Mandragore tree, and dead trunk transformation.
  - **`docs/SCRIPT-COVERAGE.md` regenerated (`B3-5`):** missing commands
    across the whole game dropped from `20` to `15`; Swamp now has `1 (1)`
    missing command (only `beep`), `0` missing Connor states (`Tile2` is
    `built`), and `KQSwampTile` / `KQMandragorTree` / `KQMandragorRoot` all
    `named`.
  - **Next:** Implementation Session (B) implements **Batch 4 (Gnome)** in
    the next session; Study Session (A) is ready for **Batch 5 (Barren)**.

- **2026-11-20/21 (B): `Q197`–`Q198` + Script Coverage Batch 1 + `B1-F1`/`B1-F1b`/`B1-F2` built**
  (DESIGN "Dead City polish (`Q197`, `Q198`) and Batch 1" and "Batch 1 follow-up fixes";
  780 workspace unit tests; headless `--sound off` viewer logs across `DeadCity`,
  `Snowexit`, `Daventry`, `CastleD`, `Swamp`; user checks on
  2026-11-20/21 for `B1-2`, `B1-3`, `B1-5`, `B1-6`, `B1-F1`/`B1-F1b`, and `B1-F2`;
  `B1-1` and `B1-4` not yet checked by eye):
  - **Dead City polish (`B1-1`, `Q197`–`Q198`):** added `Tile2`/`Tile3`/
    `Scales`/`Fall` state numbers, Scales of Justice six instant cuts and
    `walkTo` exit + post-`onscale2`/`offscale2` remembered-input reset,
    tower skeleton `0.2 s` delayed `KQMusic::pop mtower.aud`, and
    frame-0 follow snap after camera cut.
  - **Script syntax & shared commands (`B1-2`):** unquoted `;` statement
    splitting (user confirmed `Snowexit/worldinv.cs` 11 mushrooms spawn,
    out of bounds with free camera; kept as-is), `inc`,
    `setcat` (512-byte cap), `alias` (`newWorld.cs` aliases + max 20
    expansions), `getConnorFlag`, safe `mouseAction`, `KQGame::selectScreen`,
    and 14 loading/world-start hints.
  - **World toggles, effects & haze (`B1-3`..`B1-6`, `B1-F2`):** `allowShadows`
    (confirmed working by eye) and `KQCamera::shake` (confirmed working by
    eye); dynamic `loadAnim` `KQAnimOnce` spawning; `KQHazer` proximity
    haze zones (`DeadCity/litehaze.kq`: `B1-F2` shared 32-byte GPU `HazeBuffer`
    for O(1) updates on `F8`, `setHaze`, and `KQHazer` ramps, quiet detail-only
    ramp logs, and wireframe-only cube + `radius`/`innerRadius` `H`-key markers —
    **checked by the user by eye on 2026-11-21**).
  - **Help popups & F1 Help Book (`B1-7` + `B1-F1`/`B1-F1b`/`B1-F1c`):** `doPopup`,
    `notStartingHelp`, `stopHelp`, `movekeys.kq` -> `500.MSG` expansion,
    `38×7` wrap, F1 Help Book `intrface.aud` open, normal popup `button1.aud`
    open, game pause, and 24-page F1 Help Book;
    `B1-F1`/`B1-F1b` fixed the 2026-11-20 visual check findings (`Close, <<, >>`
    order, Portal-style highlight/arrow/Enter/mouse animations, instant
    `Panel::Popup` show/hide, and `button1.aud` on popup clicks, arrows,
    and Enter — **checked live in game by the user on 2026-11-21**);
    `B1-F1c` (`Q199` b) moves all popup sounds (`queue_help_sound`,
    `queue_popup_click`) into sound group `1` (`GROUP_MENU`, SFX slider,
    unaffected by speech ducking) and uses `button1.aud` when opening
    normal/starting-help popups (**confirmed working live `2026-11-22`**).
  - **Script coverage regenerated (`B1-8`):** `docs/SCRIPT-COVERAGE.md`
    updated (`37 -> 20` distinct missing commands, `0` stubs remaining
    across all worlds; `CastleD` now `0` missing, `Daventry` `2`,
    `DeadCity` `1`).
  - **Next:** Implement **Batch 3 (Swamp)** steps `B3-1`..`B3-5` (`KQConner::pay`,
    `setRelDamage`, `preSpecial`, `setFirstPerson`, `addImmunity`,
    `KQSwampTile`, `Tile2` + rock throw, `KQMandragorTree`/`KQMandragorRoot`,
    and `docs/SCRIPT-COVERAGE.md` regeneration); `Q199` part (b) remains open
    for Session A.

- **2026-11-20 (A): Batch 3 (Swamp) studied** (traced in `Mask.exe` via
  Ghidra and checked against `MASK/` data; **not checked by hand in the
  running original**; no Rust code written):
  - **`Tile2` & `KQSwampTile` (`tile-puzzle.md` rules 28–41, `ranged-weapons.md`
    8e):** 6 × 7 tiles in columns 2–7 of a 10 × 7 grid with row-3 door
    approaches (`fiendoor` `Cue 1` on cells `30/31`, `Rtswdoor`
    `ConnorAction` `"do"` on cells `38/39`), edge-block jump rules,
    allowing `Die` transitions, built-in `Tile2` rock throw (`away` →
    `throw` with `Prrock.kq`), Reveal texture swaps only on the 12
    `fiensafe.cs` tiles, `0`-damage rock puff (`+750`/`+1,000`/`+1,250`),
    2.0 s cooldown, `damFactor = 0.48` health loss + 1 Fire hit, and
    unused legacy `fienfire*.cs`.
  - **Mandragore (`fighting.md` 7b):** `KQMandragorTree` and
    `KQMandragorRoot`, `0x4042` projectile immunity (`Special laugh`),
    roots locked to tree's `±600, −1,000` shoulders, `tooClose 700` →
    `repelDist 800` + `Special reactback`, root sink (`rootDownCount` +
    tree `noTurn` ON) / rebirth (`5 s` L / `4 s` R), and permanent root
    death when the parent tree enters `Die`; notes unused `tooClose`/
    `repelDist` on `mandrg.kq`.
  - **Swamp commands:** `KQConner::pay` (`inventory.md` 27–30, `INVITEM_`
    fallback, 34 uses), `KQConner::setRelDamage` (`$CurRelDamage` /
    `$CurRelHealth`, `script-commands.md` 12a), `KQMonster::preSpecial`
    (interruptable + `"Stop"`, `script-commands.md` 12b), `setFirstPerson`
    (global `SetFirstPerson::WasThirdPerson`, `camera.md` 8),
    `KQConner::addImmunity` + saved/carried `.kq` `immunities` mask
    (`water.md` 5), and `beep` (`Swamp/boiloil.cs:4` unused typo).
  - **Next:** Build Session (B) for Batch 1 + `Q197`/`Q198` and/or Batch 3
    (Swamp), or Study Session (A) for Batch 4 (Gnome).

- **2026-11-20 (A): Batch 1 (Shared / Everywhere) + `Q197`–`Q198` studied**
  (traced in `Mask.exe` via Ghidra and checked against `MASK/` data;
  **not checked by hand in the running original**; no Rust code written):
  - **`Q197` (`fighting.md` 7a):** Tower Skeleton's second Cue 50 puts the
    camera **in front** of Connor (`−Y` = forward), and `follow Connor`
    immediately pulls it in from ~`5,016` onto `max − 1` (`4,999`) before
    frame 0; `+0.2 s` `mtower.aud` is the music pop.
  - **`Q198` (`tile-puzzle.md` rules 23–26, `characters.md` rule 16):**
    `Scales` state number `131,072` (`Tile2` `16,384`, `Tile3` `65,536`,
    `Fall` `262,144`), all 6 instant camera cuts (correcting `53,490`,
    `49,034`, `214,420`), held-forward step after `onscale2`/`offscale2`,
    `1.57f` tie choosing north dish (`2.207`), instant turn off a dish,
    and stepping away via `walkTo` into `portrap7`.
  - **Batch 1 (`camera.md`, `object-lighting.md`, `interface.md`,
    `script-commands.md`):** `KQCamera::shake` triangular wave across
    3 modes; `KQHazer` 3D entry + 2D XY ramp (only `DeadCity/litehaze.kq`
    loaded); `doPopup`/`stopHelp`/`notStartingHelp`/F1 help book/
    `KQGame::selectScreen`; script parser (`;` statement separator,
    case sensitivity, `.cs` AutoExec fallback); `inc`, `setcat`,
    `alias`, `getConnorFlag`, `loadAnim` (spawns live `KQAnimOnce`),
    `mouseAction`, `IceWorld` `Preload`, and confirmed cache/save hints
    (`preload*`, `purge*`, `lock*`, `letCatchUp`, `activatePersistMgr`).
  - **Next:** Build Session (B) for Batch 1 + `Q197`/`Q198` fixes, or
    Study Session (A) for Batch 3 (Swamp).

- **2026-11-20 (B): U-10 (`RiverControl`) and U-11 (`KQWeepBolt`) built**
  (DESIGN "U-10", "U-11"; 756 workspace unit tests, Dead City viewer logs,
  and **checked in game by the user 2026-11-20**):
  - **U-10 (`RiverControl`):** Dead City's four river-dipping boxes load
    with `acceptsInventory` (`BrokenShield`, `IronLock`) and `1,300`
    reach; clicks handle empty hand, out-of-reach, wrong item, sword/axe
    sheathing when armed, turning toward the river box, camera cut
    (+ following), `river.anm` `dipShield`/`dipLock`, item swaps to
    `RustedBrokenShield`/`RustedLock`, `+2,000` XP once per box
    (`rusted_one` carried across world changes), and returning controls
    when `out` ends.
  - **U-11 (`KQWeepBolt`):** `nShootOffsets`/`shootOffsets0..n` fallback
    when `meshName` is absent; invisible `KQWeepBolt` collider flight;
    vanishes on a target already in `Special`; otherwise spawns the
    `lifesuck.kq`/`lifesuk2.kq` chain pieces, loops `lifesuck.wav`,
    holds shooter (`suck`) and target (`magicReact`), drains 1 plain
    health whenever the accumulator passes `0.25 s` (~11 over 3 s,
    ignoring protection and flinch), and on end (duration, death or
    disappearance) stops sound, removes chain pieces, sends living
    target to `Wait`, and puts living shooter through `Wait` ->
    `suckstop` + `attackDelay`.
  - **Script coverage updated:** regenerated `docs/SCRIPT-COVERAGE.md`
    (`RiverControl` and `KQWeepBolt` both `named`).
  - **Asked (for A):** `Q197` (second Cue 50 camera side) and `Q198`
    (scales cameras and edge cases) remain open.
  - **Batch 2 (Dead City) complete for all traced items;** ready for a
    study session (A) next (open questions `Q197`–`Q198`, Batch 1 shared
    commands, or Batch 3 Swamp in `docs/SCRIPT-COVERAGE.md`).

- **2026-11-01 (B): session A's Q184–Q196 built, U-1 to U-9c** (DESIGN
  "U"; logs and unit tests, **not played by hand**):
  - fixes: the tower skeleton falls in the right order (`fallend` up
    high, `die2` on the ground, then hidden); Cue 201 is sent at the end
    of every camera flight and passed on by Connor (the skeleton wakes
    only after its greeting; the greeting's camera cut and flight back);
    far characters and animated objects are **frozen** (not updated), so
    `gobcon1` no longer resets home over and over; the spirit drain in
    whole numbers; `KQAttackEvent` on a character is the ordinary hit;
    ground flags follow a square's current material (the drained blood
    bed is rock);
  - new: liquid damage for Connor (deep poison, lava, swamp), the scales
    (they load; the `Scales` state: onto and off the dishes, stepping
    away), `KQMonster::dropItem`, throwing a rock (the click, the
    `ThrowRock` state, the arc; Dead City's plates go down and stay
    down).
  - **Please look at:** Daventry's trees (`tree16`–`tree20`, `girltree`)
    and Dead City's tower flames now play their movements (U-8a: they
    were drawn still); a far goblin freezing in the haze; the scales
    (camera spots not built, Q198); a rock thrown at a plate.
  - **Asked (for A):** Q197 (the second Cue 50's camera: in front of
    Connor or behind), Q198 (the scales' camera views and small points).
  - **Left in batch 2 for B:** U-10 river controls (the boxes are only
    markers now: they need to become invisible clickable boxes first),
    U-11 the weeper's bolt.

- **2026-11-01 (A): Q184–Q196 answered** (traced): all built by B the
  same day (above), except Q193 (river controls) and Q194 (the weeper).

- **2026-10-31 (B): batch 2 D-8 to D-11a built** (logs and unit tests,
  **not played by hand**): `matchHeights` and `terAnimSwitch` (the blood
  drains; run from the commands, the scales are not built), the traps'
  `Lookup` call, the spirit zones (Cue 2 counts as "left": the user's
  choice), `ConnorCollision` from Connor's own moves (waterfall, heart),
  `KQAttackEvent` on Connor (the river traps kill). Dead City now misses
  8 commands (30 uses), was 10 (40). **Open for A:** Q186 (rock throw onto
  the plates), Q187 (low), Q188 (the spirit drain in whole numbers), Q189
  (the scales' objects aren't loaded: blocks D-10b), Q190 (low).
  **Left in batch 2 for B:** D-10b the scales (after Q189), `ThrowRock`
  (after Q186), `RiverControl`, `KQWeepBolt`, `KQMonster::add`, the tower
  skeleton (`fighting.md` 7a). Found: after walking into Daventry's
  waterfall Connor stands in its pool (`submerged`) and the turn and back
  keys no longer move him; not looked into.
- **2026-10-31, the user's check of D-8 to D-11a:** D-9b, D-10a, D-11a
  right (D-11a kills only in the river's ten trap boxes: the rest is
  liquid damage, **Q191 for A**). D-8's test command was wrong (one
  rectangle, the wrong animator); the full one drains every blood square.
  **Not fixed (J-1, written up in DESIGN):** `move Sylph 0 0 0 0` does
  nothing, so the Sylph stands at the well at the start; she is a
  still-model `KQMonster` that neither path of `move` finds.
- **The user's second check of D-8:** the rivers drain. Clicks on the
  drained bed hit the pools' click boxes only because the test didn't
  delete them (`scale.cs` does). Wading footsteps stay: the squares'
  ground flags are fixed at load (blood = poison, drained 161 = rock):
  **Q192 for A**, best studied together with Q191 (liquid damage).
- **J-1 done:** the Sylph is a character (leaves the well at the start).
  **Q193, Q194 for A:** the river controls and the weeper's bolt can't be
  built from the notes (direction to the river, camera, timings; how the
  weeper finds its projectile).
- **K tried and undone** (`KQMonster::add`: every use is a respawn of a
  creature the monster list already placed; needs characters made while
  playing, DESIGN K). **T (the tower skeleton) under way:** T-1 (it is a
  character, alarm 0, Cue 201), T-1b (`PreBirth`: it waits visibly and
  rises), T-2 (its standing and moving rules, ground probes) built, logs
  only. **Next:** T-3 (its fall off the tower), T-4 (what it hears and
  says; Q195 for A: nothing in the data sends Cue 201).
- **2026-10-31 (B), later:** T-2b to T-2d (a creature's one-off
  movements move it; its drawing no longer adds them twice: the stagger
  ends where it should, the user's check), T-3 (the fall cutscene; the
  last shot shatters it in mid-air: Q196, left for later by the user),
  T-4a (its greeting on the rope, its crossbow line), K
  (`KQMonster::add`: respawns copied from prototypes), J-1 (the Sylph).
  **Found, not looked into:** Dead City's `rat1` walks off the world's
  south edge in its first second; after walking into Daventry's
  waterfall Connor can't turn in its pool.
  **Open for A:** Q186–Q196 (rock throw, liquid damage, the scales, the
  river controls, the weeper, Cue 201 and the greeting camera, the
  fall's moves). **Left for B in batch 2:** only what those block.

- **2026-10-31 (B): Q176–Q181 applied** (I-1 to I-7, logs only, not
  looked at by eye): the north tile jump lands (steps 325); the teleport
  camera flies at 5,000 a second and follows again when the flight ends,
  with the hold switch; scripts' weapon requests on the stones say the
  line, the Jump key jumps; Death's mouth codes; the camera commands read
  numbers as C's `atof`. **Not done:** I-2 (the stones' bob drift of
  +0.011 per cycle: left out by the user's choice, the stones stay
  level) and Q175 (the
  tower skeleton, a new feature). Also H-1 (armour skins), H-2 (deep
  water run-out) done; **open for A:** Q184 (armour skins), Q185
  (`gobcon1` put back home over and over).

- **2026-10-30 (B): G-1 to G-4, fixes after the user's check of F-4 to
  D-6** (logs and unit tests, **not looked at by eye**): on the stones
  the weapon is put away for good and every swap is refused with "A
  weapon will not help me here." (also said on entering: the user's
  check, Q181); the camera's roll is drawn (sign from the user's check,
  Q182); copies loaded while playing move their collider, so Connor
  rides the bobbing stones; an object a script loads starts its
  movement afresh, so Death's key flies to Connor and is given.
  **Open for A:** Q177 to Q182. **Next for B:** D-8 (batch 2 list below).

- **2026-10-30 (B): F-4 to F-6 and D-6** (logs and unit tests, **not
  looked at by eye**): Death is a character (`KQDeath`): his whole scene
  runs, his lines with mouth movements, the key, Connor sent outside;
  `flyToCamLoc … -.6` read (Q180); the torches and flames of his room
  are made; `changeBmp`, so the Clarity potion shows the five letters
  (and `tileshow`, loaded while playing, now gets the potion's calls).
  **Open for A:** Q177, Q178, Q179 (Death's mouth details), Q180.
  **Left in batch 2 for B:** D-8 `matchHeights` / `terAnimSwitch`, D-9
  `Lookup` and spirit traps, D-10 `ConnorCollision` and `Scales`, D-11
  `ThrowRock`, `KQWeepBolt`, `RiverControl`, `KQAttackEvent` on objects,
  `KQMonster::add`; `KQTowerSkeleton` waits for Q175. `changeBmp` on still
  objects, doors and characters is logged, not drawn.

- **2026-10-30 (B): fixes after the user's check of the death hall**
  (DESIGN "Fixes after the user's check", F-1 to F-3; logs only, **not
  looked at by eye**): the halls' doors now stand where `newWorld.cs`
  moves them (they were all in the hall's middle, blocking Connor);
  Death's trap is armed at the landing on H, so his scene starts at
  once; gravity is off while a tile jump plays, so Connor rises. Still
  wrong: north jumps are about 25 short of the next row (Q177); the
  camera flight after a teleport is too fast (Q178). **Next for B:** F-4
  Death as a character (he is not loaded, so his talk never starts),
  F-5 `flyToCamLoc` with a roll, F-6 the torches `azrieltp.cs` loads,
  then D-6 (the Reveal potion on the letters).

- **2026-10-30 (B): script coverage batch 2 (Dead City), first part
  built** (DESIGN "script coverage batch 2", D-1 to D-5 and D-7; logs and
  unit tests only, **not played by hand**): the death-hall stone puzzle
  runs from start to finish in a scripted test (jumps, lit stone, right
  and wrong stones, teleports, lines, the way out by the door);
  `KQMoveEvent` on objects; copies a script loads are solid; the small
  commands (react percents, Connor's flinch 0.5, required weapon mode,
  `invClick`, `lightOnFire`, `setCamRelConner`, `walkSlope`). Dead City
  now misses 10 commands (40 uses), was 19 (70).
  **Open for A:** Q176 (the stones' bob correction has the same sign as
  their leftover; a stand-in keeps them level), Q177 (north jumps can't
  climb the 500 between rows: Connor hits the stone's side and drops to
  the hall floor; the puzzle still resolves because the landing is judged
  by x and y). **Left in batch 2 for B:** D-6 `changeBmp` (Reveal
  letters), D-8 `matchHeights` / `terAnimSwitch`, D-9 `Lookup` and
  spirit traps, D-10 `ConnorCollision` and `Scales`, D-11 `ThrowRock`,
  `KQWeepBolt`, `RiverControl`, `KQDeath`, `KQAttackEvent` on objects,
  `KQMonster::add`; `KQTowerSkeleton` waits for Q175.

- **2026-10-28 (A): script coverage batch 2 (Dead City) studied, Q174
  answered.** New note `docs/behaviour/tile-puzzle.md`: the death-hall
  stones (jump one stone per key press toward Connor's facing, the
  target stone lit; D-E-A-T-H fixed in the program; a right letter
  teleports him next to the next one, a wrong stone back to the start,
  no damage; `tileExit`, `deadHallTeleport`) and the scales. The other
  batch items went into their notes (see MODLOG 2026-10-28): rock
  throwing, the weeper's bolt, spirit traps, river boxes, Death's lips,
  the tower skeleton, `KQMoveEvent` flags on objects, `changeBmp`,
  `matchHeights`, `terAnimSwitch`, `setCamRelConner`, `Lookup`, and more.
  Corrections: Connor's flinch value is 0.5, not 0.9 (`fighting.md`
  rule 29); the "unlit" switch is used (`object-lighting.md` rule 10).
  For the user to decide: spirit traps may drain on every entry once a
  spirit has passed (`traps.md`, possible original bug); Dead City's
  rats, snakes and spirits probably don't patrol in the original
  (`characters.md`, a data quirk). Next: B builds batch 2.

- **2026-10-27 (B): script coverage checklist** (the user's
  request): `kq8 script-coverage` writes `docs/SCRIPT-COVERAGE.md`,
  every command, Connor state, event, script call and class the game's
  files use, per world, and whether we have it. Study batches for A in
  `docs/DESIGN.md` "script coverage checklist" (batch 1: everywhere;
  batch 2: Dead City, with Q174).

- **2026-10-27 (B): Dead City's Paddle puzzle** (the user's report):
  the Paddle shows on its pedestal and can be clicked back; pushing it
  (Q173 built, P-2) plays Connor's push from his side, the tiki sinks,
  the Paddle comes back; the fourth starts the laser (user: the first
  pedestal works). Fix: the 2nd–4th Paddle showed nothing (a reused
  name found the deleted first one). The user's check (2026-10-27):
  working. Seen on
  the way, not done: the tiki lights' cue to `Terrain`,
  `KQCamera::setCamRelConner` (laser scene).

- **2026-10-27 (B): fix: the Shadow fight on the first arrival in
  Dead City** (the user's report: Connor only played `portalx`). The
  gate's script cues the object `ShadBat`, which our loader had dropped
  (no collision, so no box); scripted objects without a box are now kept
  for their script (`clicking.md` rule 21). The whole scene runs in the
  logs and plays only once; the user's look: it works. Then
  `makeTranslucent Connor` (the Shadow is part of his model there): see-
  through in movements 3, 5, 7 (logs only). The last shot (too close,
  user): Q172 built (P-1): a cut no longer ends a running flight, so it
  is pushed out like the scene's other cuts. The user's check
  (2026-10-27): the fight works perfectly.

- **2026-10-27 (B): fix: the caption stone looked checkered** (the
  user's report). `stontran.pbm` is a one-pixel checkerboard of
  see-through pixels; stretched by uneven amounts (the 800 × 600 layout
  × 1.25, then the window) it broke into stripes and blocks. The caption
  picture is now made at window pixels with each stone pixel a whole
  number of window pixels. The user's look (2026-10-27): looks great, and
  it adapts as the window is resized.

- **2026-10-26 (B): fix: Daventry's small waterfall was missing after a
  return** (the user's report): a kept world now also keeps the files
  scripts loaded while playing and loads them again on return
  (`world-change.md` rules 12, 14.5). **Then (K-1 to K-3):** animated and scripted objects that
  changed keep their movement, phase, place and collision type (the
  bricks stay down, the stream stays blocked; values as in the user's
  `save10.vol`). The user checked it in play (2026-10-27): working.

- **2026-10-25 (B): smooth joins (with `--smooth`, ours)** (DESIGN
  "smooth joins", J-1 to J-4): a change of movement is drawn mixed over
  0.15 s (`smooth join <s>`, 0 = off) where both files share the part.
  The user's look: good; the length stays tunable (`smooth join`), the
  user will fine-tune it later. Still jumps: Connor's
  walk ↔ run (run's body is numbered differently: a tolerant
  renumbering would be a further step), and zombies, spriggans, the
  wizard's other files, skeletons, orcs.

- **2026-10-25 (B): smooth animation (`--smooth`, ours, off by default)**
  (DESIGN "smooth animation", S-1 to S-6): model parts drawn part-way
  between frames, creatures, doors, chests, thrown items and bolts glided
  between updates, Connor's rope climb too. The user's look: all good
  (one fix: Connor's put-away movement). The rope climb's camera now
  glides between updates (always on; user-checked).
  Not done: shadows keep whole frames.

- **2026-10-25 (B): session A's Q167 and Q169 answers built** (plan in
  `docs/DESIGN.md` "building session A's Q167 and Q169 answers", steps
  C-1 to C-3, one commit each; **checked in the logs only, not played by
  hand or looked at by eye**):
  - C-1: model parts with their full placement; items laid on a part
    (`body` on the part, place and turn); `kq8 shape-parts <file>`.
  - C-2 (Q169): a dying character's weapon lies where its death movement
    leaves it (Daventry `sprgnbow`'s crossbow, Dead City `skeleton4`'s
    sword); its line test's blocking types are a stand-in (Q170).
  - C-3 (Q167): `Inv <item>` in Connor's Special list lays a real item;
    the roof kill's crossbow stays to be picked up.
  - Q168 needed nothing (the caption stone was already tiled).
- **2026-10-24 (B): session A's 2026-10-24 answers built** (plan in
  `docs/DESIGN.md` "building session A's 2026-10-24 answers", steps B-1
  to B-8, one commit each; **checked by the user 2026-10-24: all
  good**):
  - B-1 `getConInventory` (Q166): the bell rings with the small axe and
    the third hit brings in the Lady of the Lake.
  - B-2 `exist` (Q162): the roof choice's forward key plays the
    spriggan kill.
  - B-3 the loop speed (Q164) for Connor and characters: walk 1,124,
    run 2,558, back 1,070 units/s (measured 1,119–1,122 / 2,562 /
    1,066); character speeds as `character-movement.md`'s table.
  - B-4 `setState … Wait` (Q160): Connor stands up after `portalx` in
    the Shadow scene.
  - B-5 `setHaze` (Q161): the thick fog in the Shadow's home.
  - B-6 `dithered=` on every class (Q165): Daventry's arrow doors,
    Gnome's lock and characters.
  - B-7 panel pictures (Q108 b): stretched to their box, the bars' empty
    part `4black.pbm` (the caption stone tiled again: Q168 says tiled).
  - B-8 Q163 checked: one gap fixed (a character first seen in a real
    state now reports `0 -> new`).
- **2026-10-24 (B): session A's 2026-10-22 answers built** (steps A-1 to
  A-12; **checked by the user 2026-10-24**: the Shadow scene with fists
  out, the roof Choice, the ravens, the experience sound, the dither, the
  popup on Yes and the spinning mask work; the conversation camera looks
  the same as the original).
- **2026-10-23 (B):** the frame for a phase is cut down (Q153; the
  King's portrait stays pushed, user-checked); objects a script loads
  while playing get their click box (the key behind the portrait, user:
  works); the Shadow scene at the Dead City portal plays (user: works).
- **2026-10-22 (B, M6 6e): moving between worlds built** (the loading
  screen checked by the user, the rest in the logs; the popup's look
  "good enough"; Castle voices and the mirror scene user-checked).
  Console words `reload`, `goworld <World> [x y turn]`, `goworld portal
  <file>`. A world takes about 3.4 GB, so left worlds are not kept alive.
- **Earlier (2026-10-18 to 2026-10-21):** M2 and M3 done; M4's speech,
  interface, inventory, characters and conversations; M5's fight, ranged
  weapons, potions; M6's rope, hammer and magic map. Details:
  `docs/FEATURES.md` and `MODLOG.md`.
- **Later for A:** Dead City's flames (11,000 vs 12,100, open
  question 9); Connor against monsters.

## Goal

A Rust rewrite of *King's Quest: Mask of Eternity* that reads the player's
own install at runtime. Roadmap M0–M7 in `docs/DESIGN.md`. Current
milestone: **M4** (remarks and speech, the interface and the inventory,
characters and conversations done; the menus postponed) and **M5**
(characters moving on their own done; the fight next). M0–M3 are done.
M6 has started with the Rope and Hook (6a).

## Setup

- Game: GOG.com release, "Version 1.3" (`MASK/Version.txt`; `MASK/readme.txt`
  says 1.0.0.3), in `./MASK/` (read only, never committed). KQ8FixWin11
  installed there (Windows 11 fix, no-CD).
- Rust stable (MSVC), Bevy 0.20 for the viewer (`crates/kq8-viewer`).
- Two-session workflow (`docs/SESSIONS.md`): **A** studies `Mask.exe` in
  Ghidra and writes `docs/behaviour/*.md` (no code); **B** writes code from
  those notes and the data, never sees the exe.
- Ghidra 12.1.4 at `C:\Tools\Ghidra`, project `re/ghidra/KQ8`, program
  `re/Mask.exe`; GhidraMCP 2.0 via `.mcp.json` (session A only).
  `re/` (Ghidra project, scratch notes, throwaway scripts) is never
  committed.
- Measuring the running original: a read-only memory reader
  (`re/dbg/mem_fall.py`; start the game normally, run
  `python -I re\dbg\mem_fall.py <log>`, play, stop it **by its own
  process only**). It gave the fall speed, slopes, movement, turning,
  jumps, walls and floor heights. Running the game under the x32dbg
  debugger with stops did not work (the game crashed or froze when
  resumed from a stop); that route is not in use.
- Builds: close the viewer before building, so no side build folder
  (`target/side`) is needed. `cargo clean --profile dev` now and then
  keeps `target/` small.

## Code layout

- `crates/kq8-data` (114 unit tests): file formats, also fonts and
  `.pba` arrays (`font.rs`), screen layouts and the tag file (`gui.rs`). Sound files and
  their lookup (`aud.rs`). VOL archives, bitmaps,
  palettes, materials, `.kqs` shapes, terrain (surface and floor grids),
  `.dig` buildings, `.kq` text, world scripts (start-up, incl. item
  lines), `.sae` key maps, object placement rules, the `BOUNDS.KQ` box
  table, `.anm` transition lines, `envInfo.kq` ground flags, the ground's
  light and shadow maps (`lightmap.rs`), object lights (`lights.rs`),
  building light maps (`dil.rs`), emitter /
  particle catcher / ground animator settings, the item type list
  (`Invinfo.itl`), the haze rules (`haze.rs`: objects, ground, palette
  colour, `newSky`), object near / far / off rules (`objects.rs`), the
  lights a `.kqs` carries per frame (`shape.rs` `sequence_lights`), point
  lights on building surfaces (`wall_light.rs`).
- `crates/kq8-core` (406 unit tests; named `kq8-game` until 2026-10-13):
  game rules without drawing. Connor: `connor_mover.rs` (steps, gravity,
  landing, Fall, fall death, building and object hits, Jump, pushing),
  `connor_auto.rs` (scripted turns and walks: `walkTo`, `pointAndCue`),
  `connor.rs` (keys → movement, turning, banking, steps from the
  animation, start/stop transitions, crash, wall blocks, jumps, wading),
  `connor_update.rs` (one update of Connor), `collide.rs` (ball stack,
  building BSP sweep, object box sweep, type/mask rule, line tests),
  `water.rs` (the wading test). World: `camera.rs` (the following camera
  with the obstacle check), `camera_flight.rs` (cutscene camera flights
  and cuts), `script.rs` (the `.cs` script runner),
  `events.rs` (`sendEvent` queue), `door.rs`, `chest.rs`, `item.rs`
  (item objects and inventories), `trap.rs`, `click.rs` (picking and
  reach), `named_anim.rs` (an object's named animations, e.g. `open`),
  `active.rs` (doors, chests, items, scripted objects, buildings as click
  targets, accept lists, `EndLoop`/`getEndLoop`, `deleteObject`, the
  collider switch, events and scripts together), `emitter.rs` (particles and catchers), `ground_anim.rs`
  (flowing ground textures), `anim.rs` (looping animations of objects),
  `sound.rs` (sound rules: groups, distance, balance, mix limit, sound
  objects, ducking; no sound card), `talk.rs` (speech queues, line
  timing, mouth schedule; M4 4a; the conversation queues, 4e),
  `character.rs` (characters' states, M4 4d; walking, M5 5a), `character_ai.rs` (sight, the active list, wandering, fidgets, alarm and chase, M5 5a), `conversation.rs` (the
  conversation command and Connor's talk state, M4 4e).
  `kq8-data/src/msg.rs`: message,
  talker and lip-sync files. Viewer `talk_view.rs`: voices, captions,
  Connor's mouth. M4 4c: `caption.rs` (wrap, the box's place),
  `panels.rs` (shown/hidden, sliding, pop-ups), `meters.rs` (bar
  percents and widths), `gui_draw.rs` (a panel drawn from its layout),
  `inventory.rs` (slot pictures), `connor_inventory.rs` (adding,
  stacking, equipment, applying, slot clicks, the hand). M5 5g:
  `potions.rs` (timers, icon places, the four effects, pickup
  experience); M6 6a: `rope.rs` (rope places, the hook icons, the rope
  state's sequence, camera spots and ranges) and viewer `rope_view.rs`
  (runs it on Connor, the camera, the rope model); viewer `potion_view.rs` (the orbit, Connor's skin, faces
  and Invisible look, `dither`). Viewer
  `gui_view.rs`: the panels, the pointer, clicks and keys on the bars.
- `crates/kq8-audio` (5 unit tests): our mixer and the sound card (cpal).
  Runs at a fixed **15 updates per second**; the ground animators run on
  continuous game time.
- `crates/kq8-cli`: `kq8` checks (`vol-verify`, `bitmap-verify`,
  `bitmap-png`, `shape-verify`, `terrain-verify`, `building-verify`,
  `item-verify`, `lightmap-verify`, `lighting-verify`, `aud-verify
  [--wav <file>]`, `msg-verify`, `font-verify`, `gui-verify`,
  `character-verify`, `conv-verify`) and `kq8 text <file>` to print a game text file
  (`vol:<World>/<volume>/<NAME>` for a file inside an archive).
- `crates/kq8-viewer`: Bevy viewer. `[--world <W>]` shows a world (the
  default); `--model NAME` shows one model; `--renderer auto|vulkan|dx12` the
  graphics API (`renderer.rs`); `--light x1|x2|off` the
  light at start; `--haze on|off` the haze at start; `--dynamic on|off`
  overrides `Options.cs`'s `useDynamicLighting`; `--sound on|off` the
  sound card (`sound_view.rs`). The full option list with descriptions is in
  `docs/FEATURES.md` ("Launch options"). Test options: `--frames N`, `--lift N`, `--at X,Y,H`,
  `--hold F,T,R[,N]`, `--jump N` (repeatable), `--turn N[,1|-1]`, `--click NAME,N`
  (repeatable; skips the line-of-sight test), `--aim NAME,N` (a click
  with the line-of-sight test), `--item TYPE` (a real held `TestItem`),
  `--key NAME,N` (`space`, `1`–`8`, `left:`/`right:` + a layout control
  name); `--corners on|off` (the corner panels, F6). Haze and drawing: the
  ground's material `ground_haze.rs`, walls `building_light.rs`, models
  `object_light.rs` (each with its `.wesl` shader), near / far / off and
  the collider switch `draw_distance.rs`, point lights on models
  `scene_lights.rs`, on building surfaces `wall_lights.rs`.
- Logs go to `kq8-artifacts/logs/`: `viewer.log`, `connor.log` and
  `camera.log` (one line per update), `doors.log` (clicks, scripts,
  events), `talk.log` (speech), `conversation.log` (conversations),
  `characters.log`, `gui.log` (panels, stats sent, the bars'
  contents, the hand), `traps.log`, `items.log`, `effects.log`, `ground_anim.log`,
  `anim.log`, `sound.log`, `lightmap-verify.log`, `lighting-verify.log`,
  `aud-verify.log`. `viewer.log`
  also logs the ground light under Connor and the camera, and every
  second how many objects and wall surfaces the haze leaves out and how
  many objects are near / far / off (plus every change of state), every
  collider switch, and the scene's lights (how many, what the nearest
  gives Connor), and per point light what it does to building surfaces
  (tested, skipped, not in front, out of reach, blocked, lit).

## What works (tested)

- M1 (checked by eye in Daventry): ground with textures; 30 buildings; the
  objects the world scripts load; see-through objects. All 12 worlds load.
  Lighting of the ground, models and buildings, and the haze/fog (see
  `docs/FEATURES.md`). F7 (light) and F8 (haze) switch them; start options
  tested, the key presses not tested by a test option.
- Viewer helpers: H shows invisible, unused and hidden objects; U shows
  the floor grid under the water (key presses not tested by a test
  option); camera position shown bottom left; F switches to a free flying
  camera.
- M2 (all checked by eye unless marked): Connor at his start point; walk,
  run, back, turn (arrows, End = run on/off); slopes and falls with the
  measured gravity; buildings and objects are solid (stop, slide, steps,
  floors, crash when running head-on, the wall blocks); start and stop
  animations; standing, running and backward jumps; a held turn key keeps
  turning him at a wall (key repeat; checked in the logs only); water:
  Connor and objects stand on the floor grid under the water, he wades
  (`waterwalk`/`waterrun`) where the water is deep enough, and can do a
  standing jump while wading (that jump: checked in the log only).
  Banking: he leans into turns while running (up to 0.18 rad, as traced;
  checked by eye at 0.15, the 0.18 end value in the logs only), also while
  wading, and straightens up in a jump (Q59, the user's check).
- Camera (checked by eye): follows Connor on a leash (1,500–5,000),
  keeps at least 1,400 above the ground, right mouse swings and zooms
  (Shift: tilt), Page Up/Down tilt, Home resets, F11 fixed distance.
  It keeps out of walls: buildings, closed doors and hills block its
  view, trees and plain objects don't; when blocked it swings round to
  look along the way Connor came and comes closer if it has to; dragging
  it into a wall only creeps it closer. The view lets Connor drift about
  14° off the middle before it catches up; the right button held keeps
  him at his spot on screen; it points at about his chest (M3 3o,
  checked by the user against the original 2026-10-19).
- M3 (checked by eye unless marked):
  - Doors: left click with the mouse opens them within reach (4,700);
    from too far Connor's "too far" remark is only logged; the open door
    is out of the doorway but still solid; the castle keep's doors open
    only with the key (test option `--item`).
  - Clicks: walls, floors and ceilings in front take the click (and
    swallow it), the ground doesn't (A's Q63 answer, 2026-10-16; checked
    in the logs only, the older stand-in was checked by eye).
  - Emitters: Daventry's falling leaves and stream drips; leaves vanish
    inside the cottage (particle catcher); IceWorld's snow follows Connor
    and stays out of buildings.
  - Flowing ground textures (river, stream, Swamp, DeadCity blood) with
    each square keeping its own orientation, timed 0.3 s from each change.
  - Animated objects play their starting movement (fountain, windmill,
    mill wheel, signs, torches, fish). Gnome's three rolling rocks roll
    out and come back each cycle, and their collision boxes move with
    them. Gnome's pushable `boulder` stands still, as in the original.
  - Traps: Daventry's 52 trap boxes switch on and off and run their
    scripts; walk and run zones change Connor's pace and the camera's
    leash (1,000–2,500 inside). Teleporters and cutscenes are only
    logged (ropes: M6 6a).
  - Items: the 22 items Daventry puts out at the start are drawn and can
    be picked up (counted in `items.log`); item scripts run (farm coins).
  - Chests: the pub's big chest and the keep's chest of coins (open,
    take, "empty"); the wizard's hidden chest stays hidden.
  - Scripted objects: the small chests, the jar and the mushroom baskets;
    clicking a swimming fish makes it disappear (sound and health only
    logged); other scripted things (signs, stone villagers) run their
    scripts, their remarks logged.
- Checked by eye by the user (2026-10-16): point lights on building
  surfaces, `KQPointLight` always shining, reach to a building in its
  own axes. F9 (dynamic lighting) checked by the user 2026-10-17.
- Sound effects (M3 3h, 2026-10-17): see `docs/FEATURES.md`. Checked by
  ear by the user. World music (3h-5) too.
- Remarks and speech (M4 4a) and the click turn and turn keys (4a-7
  to 4a-9): checked by the user against the original, 2026-10-18.
- The interface and inventory (M4 4c): checked by the user against the
  original, 2026-10-18 (the corner panels option: looked at by the user,
  no complaint). The back flip at a wall: checked by the user.
- Conversations (M4 4e): built from the logs, then checked by the user
  (walking away and back, the cuts, the Uglybeast; `docs/FEATURES.md`).
- Health items and potions (M5 5g, 2026-10-21): checked in the logs only
  (`MODLOG.md`); not looked at by eye yet.
- The Rope and Hook (M6 6a, 2026-10-21): **checked by the user by eye
  at two rope places: "working perfectly"**.
- Tests: 618 unit tests pass (131 + 482 + 5), 2026-10-21.

## What doesn't work yet / next

- **After U-1 to U-9c (2026-11-01):** not built: river controls (U-10)
  and the weeper's bolt (U-11); the scales' camera spots (Q198); liquid
  damage for characters, immunities, burning objects and the `ontop`
  sinking (Barren); the Swamp's `Tile2` rock throw; the music's second
  notice at the tower skeleton's second Cue 50. Ours until A answers:
  the second Cue 50's camera side (Q197). Found: Dead City's plates have
  `colliderType=0`, so a click never picks them (the throw goes to the
  ground point under the pointer and still lands on the plate).

- **Kept worlds after K-1 to K-3 (2026-10-26):** still fresh on a
  return: doors and chests opened without a variable (and what was taken
  from chests), characters' place and health, hidden switches, items on
  the ground, copies a `loadKQ` made with a name or place.

- **After C-1 to C-3 (2026-10-25), not checked by the user yet:** the
  roof kill's crossbow lying where the movement drops it (and picking it
  up); a dead bow spriggan's crossbow (e.g. console `kill sprgnbow` with
  Connor at the roof) and a Dead City skeleton's sword lying where the
  death leaves them, while coins fly. Not tested in the viewer: a burnt
  bow spriggan throws its crossbow (its fire death has no `SmCrossbow`
  part); the line test blocked by a wall (unit test only).
  Rule 6's speed and wrap now also for doors, chests and every animated
  object (2026-10-25, logs only).

- **Left over from B-1 to B-8 (the user's look: all good, 2026-10-24),
  not built:** our camera's projection far plane does not follow
  `setHaze` (the ground and objects stop at `visibleDistance` anyway);
  `setState Connor Wait` from his jump, push, rope, talk or throw states
  (not described, nothing done); the status icons and popup buttons keep
  their picture's own see-through flag; `KQObject::changeBmp` is a stub.

- **Allocator: `mimalloc`, purge delay 0 (chosen by the user
  2026-10-22).** Tour of all 10 worlds, then Daventry ↔ Castle twice
  (`--world Daventry --frames 30000 --sound off` with one
  `--console "goworld <World>",30` per world; ~4.5 minutes; summary in
  `kq8-artifacts/logs/bench-allocators.txt`). Daventry's read, fresh →
  3rd return: Windows 3.5 → 14.6 s; `mimalloc` 3.1 → 3.5 s; with purge
  delay 0, 3.2 → 3.7 s. Memory at the end (working set / private):
  3.3 / 5.4 GB, 3.5 / 5.4 GB, 3.0 / 5.1 GB. Purge delay 0 against
  1000 ms, 3 tours each (`bench-purge.txt`): same read times, ~350 MB
  less working set on average, ~550 MB less at the highest. To turn it
  off for one run: `$env:MIMALLOC_PURGE_DELAY = "1000"`. `memory.rs`
  is Windows-only (Linux needs `/proc/self/status`). The bigger saving
  is ours. Measured (`world.log` "memory by kind"): identical copies are
  already shared; Daventry's animation frames are 56,468 meshes, 955 MB
  of 1,063 MB of meshes (textures 233 MB), 95,441 entities. Options:
  animate by moving parts: **measured, not worth it** (`viewer.log`
  "parts count": 85-91 % of the triangles stay, over half the parts
  change form every frame). **Plan chosen (DESIGN "Animation memory"):
  step 1 (no normal-memory copy of animation meshes; **done 2026-10-22**,
  Daventry in play 2.64 → 1.51 GB, checked by the user). **2026-10-23:
  step 3 skipped, step 4 (frames on the graphics card) now, in sub-steps
  4a-4g (DESIGN). 4a done (the compact data checked in all worlds:
  Daventry 71 MB instead of 955 MB). 4b built (still animated objects
  drawn the new way; F5 compares) and 4c (doors, chests, scripted
  objects) and 4d (characters) checked by the user. 4e built (copy
  templates and script copies; items and effects are still models, left
  as they are) and 4f (Connor) checked by the user; **4g done: the old
  drawing removed. Daventry in play 787 MB (was 2.64 GB), 3,565 entities
  (was 133,200).** Drawing work is open again.**
- **Loading time (2026-10-23, DESIGN "loading time"):** Daventry reads in
  1.3 s (was 3.5 s), everything drawn about 2.8 s after the start;
  a local `play.cmd` (not in the repository) skips cargo's 0.7 s. The timeline is in `viewer.log`. Smooth
  animation after M7. Other drawing work waits until step 4 is done.**
- **Moving between worlds, what is missing (6e):** worlds kept in full
  (positions, chests without a variable, items dropped, bodies, terrain
  changes, the frozen world clock): with saved games. Reading slows down
  with each change: fixed with `mimalloc` (see "Allocator" above). Building after the read
  still stops the window 0.5–0.9 s. The full-armour arrival list (rule
  5.2); Escape on the popup doesn't open the main menu (not built); a
  Clarity potion running on arrival doesn't reveal the new world's
  objects. Not yet looked at by eye: the popup, the arrivals. Help
  popups (`doPopup`, the "Go" help 151) are logged only.
- **Suggested next:** the user plays a few world changes by eye
  (Daventry ↔ Castle through the cave, the keep's teleporter with
  `--kept-maps`); then saved games (the same kept-world record).
- **Stand-ins of 6d:** the follow margin (20 px inside every edge);
  layout pixels at 800 × 600 for the view and the mouse; Connor's place
  given to the map once per update; a world never left shown from its
  shipped map file; the mini-map's view taken from Connor's when the
  map is set up.

- **Stand-ins of 6b (Q148):** where the hammer turns back without a touch;
  the model drawn pointing along its flight; requests during the throw wait for the catch; the
  throw leaves the panels as they are. Not run: a throw from a real walk,
  Dead City's lever.

- **Stand-ins of 3m** (not traced; none reached in Daventry): a
  state request refused during an unfinished jump is tried again every
  update; objects later in the collision list after a push are not
  tested; `follow Connor` during a flight ends it.
- **Stand-ins of 3n and 3o:** one camera update on the first tick,
  looking straight at Connor (Q27 d); the view heading's state around
  cutscene cameras (Q113 a–c; the user's check matched ours after the
  watermill scene); the mouse's recentring near the window's edges is
  not built (not settled; the note says it may be left out).
- **Stand-ins of 4d (characters):** a character's facing taken as
  Connor's (−Y). Q116–Q124 are all built (Q123 on buildings with Q135,
  4d-7b-5). Q127 (doors and chests keep the old load names: fine as they are) and
  Q130 (Connor's shadow test) answered by A, not built yet; Q128 and Q129
  built in M5 5a. Our
  readings: the shadow's terrain search uses the model's points, not
  its box; multiply by 0.5 for "strength 0.5"; a transition's target
  first moves in the next update. Not built: `changeAnmFile`, the
  `endLoop` cue (the fight). Not tested: the
  characters scripts load while playing (the Lady, three ravens, the
  Unicorn), a real turn in the viewer. `sprdump`'s scene (the outhouse
  door) runs and the spriggan is drawn (fixed 2026-10-25; logs only).
- **temple4's `LucEnd` / `LucEndFar`** (class `KQLucreto`, the final
  Lucreto) are not loaded as characters: no model, never drawn (found
  2026-10-25).
- **Stand-ins of 4a:** the caption panel's look. Two details of `eval` (`anim-scripts.md` rule 18) are not
  built, as no data uses them: `eval` alone gives 1 (the note: 0), and
  its words are not read again as a new line.
- **Stand-ins of 4c** (Q108–Q111): the 800 × 600 screen and how the
  layout's rectangles scale with it (× 1.25; pictures stretched to them
  since B-7); the panels' animations at 15 frames per second; counts of 0
  not written; the rocks picture; the blink's order; a `give`'s
  pushed-out piece at Connor's feet; the
  pointer's click point at its top-left. Not built: the map (M6), the
  help popup and F1, the level-up flame (not traced). Escape still quits: the original's main menu pauses
  the game (a menu step must stop the updates and the panels' timers).
  When standing, an automatic turn plays `Stop` for its first update
  even if he was already turning on the spot (as rules 24–25 say).
  Q111 (Space's sounds, the mask's place and size, black behind the
  bars) built from the user's checks; the exact rules are not traced.
- **Stand-ins and gaps of 5g (potions):** the spinning mask takes the
  first free status place like a potion, and the potion icon's used
  part is its `.pba`'s frame 0 (Q143); `KQObject::dither` draws half
  see-through, `dithered=1` ignored (Q144); the orbit's angle 0 along +x
  and the shape turning with it (ours). Not built: the hurt line while
  invisible (rule 27), the same lowering of Connor's reported place
  while he talks (Q146 a) (cutscenes done in 5g-9: every handsOff, Q146
  b; the rope in M6 6a-6), first-person arms,
  armour skins (the temple armour's `con65`), the help pop-ups (logged).
  The helmet's face set `chf` exists in no world, so his face stays.
  Potions are not kept across saves or worlds (we have neither yet).
- **Stand-in of the back flip at a wall (Q112):** the game may test the
  back key or the movement asked for rather than the back wall block;
  it only differs in cases not seen yet.
- **Stand-ins of 4e (conversations):** the keys are ignored during the
  walk to the spot, no Jump or push while talking (Q125); the camera
  aims 1,400 above the partner and swings around it like the following
  camera (Q126); the talk state waits while a jump is unfinished
  (`conversation.md` open question 3); Connor's state changes one step
  after core decides (same update). Not built: weapons away (`away` /
  `out`, no weapons yet), first person, the right button's lock release
  on entering. Not run: the horn on the Uglybeast, `clearSpeak` on a
  partner, a real mouse drag during a talk.
- **Stand-ins of 5c (the fight):** his swing and flinch play as one-item
  Special lists (so a weapon request during a swing waits for its end:
  `ranged-weapons.md` open question 1); a swing click on nothing turns
  him toward where the line meets the level of his feet. Game over
  (Connor stays dead). The corpse has no draw-distance test and no skin
  swap (bossprig). The flinch pause is fixed at 2 s (Q136,
  `reactPause`). Not built: fleeing / keeping distance (rule 37; none
  in Daventry), the tips' texts, surprise lines (none in Daventry). Not
  run in the viewer: the real mouse swing, fire / ice / projectile
  deaths, picking up an item in the air, the other two bow spriggans.
  Seen in the logs: rule 26's alarm with "run" also reaches far
  characters that are active and see Connor (as written; not checked
  in the original).
- **Stand-ins and open points of 5f (ranged weapons):** the bolt's own
  shape is its box's ball stack (one ball, radius 235: Q140 a); a
  character aims at Connor + 975 (0.75 × his box top 1,300; the note
  says 1,200: Q140 b); the `arrow` part is taken from the frame at the
  `do` cue's own phase (Q140 c); a script's `walkTo` right after
  `setDoMode` cuts the swap (the axe cutscene, Q141); `setDoMode` doesn't
  end a jump; the right button held (open question 2) and first person
  not done; the run comes back the simpler way (1 s after the last
  moving shot); how objects take damage is still the barrel stand-in
  (Q139 e); fire / ice bolts' sparks (`emitter`) not drawn.
- **Stand-ins of 5a / 5b (characters moving):** the idle list kept in the
  same player as `idle:<name>` (the same result as the original's swap,
  rule 18); the stuck line 1 above the feet (the note's recommendation).
  Not run in the game yet: losing sight, leaving / re-entering the
  graveyard trap, `wanderAndStop`, random wander points, landing on a
  goblin's top (unit test only), ranged characters (`doMode=1`).
- **Left in 6a (the rope):** the top trap's `On` comes at his first
  move (in `taway`), not during the climb as in the original (cause not
  found: the note's open question 7); the grab tie's 0.5 tolerance is
  ours. Not built: first person (only logged), saved games (none
  yet), rock throws (none yet: "ignored on the rope" by construction).
  Not run: a ranged weapon held at the start, the cave rope
  (`ropetrp3/4`), other worlds' ropes, a chaser losing him on the rope
  (only the report line and far bats seen), `setRopeCam` spots and the
  camera limits in the viewer (unit tests only).
- **Next step, suggested:** for the user: the rope by eye in Daventry
  (`ropeandhook.md` "How to check"). Then: check ranged weapons by eye
  (`ranged-weapons.md` "How to check" 1–9) and the fight
  (`fighting.md` "How to check" 1–8) in ours and the original. For A:
  Q140, Q136, Q143, Q144, Q146, game over. For the user: potions by eye
  in Daventry (`potions.md` "How to check" 2–7). **The main
  menu is postponed (the user, 2026-10-20):** starting straight in
  Daventry keeps testing quick; when it comes, keep a launch option
  that skips it.
- Sound, not done: pause, and `setActiveCamera` / `makeActive` for
  sound objects.
- Speech, not done: the Daventry monster-death remark, helmets' and
  armour's faces (M5).
- Clicking: only doors, chests, items, scripted objects, buildings and
  characters with a script react. `checkInventory` by id number (Q62 b)
  not built.
- Camera, still missing: first person (F2), shake; the roll of `move
  KQCamera` and of flights is not drawn (logged).
- Cutscenes: a request from a cue reaches Connor one update after the
  cue (our order).
- Animated objects: scenery animations' cues (sounds) don't fire.
  `loadKQ` with a name or position while playing is not done; a copy
  that comes in is not solid or clickable.
- Collision, not done: Connor against monsters (none drawn);
  objects with no box in the game's table stay
  walk-through. Hidden, far and off objects are not solid (rule 41; not
  checked in the original). A deleted or far building's walls stay
  solid.
- Loops (`walk`, `run`) still spread their step evenly over the loop
  (Q24); one-shot animations use their frame steps.
- Lighting still lacks: the brightness setting (rule 17). Point lights
  on building surfaces light every surface of a drawn building, not only
  those in view (same picture, more work).
- Not drawn yet: the
  teleport pad's look (Q14b), arrow sparks and the dragon fire (they come
  with fighting).
- Nothing yet of: menus, fighting, saving, travel between worlds.
- **Not M3 (M3 is Daventry only, the user 2026-10-19):** things of later
  worlds wait for M6 (listed there in `docs/DESIGN.md`): Gnome's rolling
  rocks hurting Connor, Gnome's pushable boulder, damaging water.

## Open questions (`docs/behaviour/QUESTIONS.md`)

- **Answered by A (2026-11-20): `Q197`** (second Cue 50 camera in front
  of Connor, `4,999` on frame 0), **`Q198`** (`Scales` cameras, held
  forward, `portrap7` walk, state numbers, `1.57f` north-dish tie), plus
  **Batch 1** shared commands/classes (`script-commands.md`, `camera.md`,
  `object-lighting.md`, `interface.md`). Awaiting B implementation.
- **Answered by A (2026-11-01): Q184–Q196, Q110 (a)**; built by B the
  same day except Q193 and Q194 (U-10, U-11 not built yet). **Still open for A (older, low priority, not done):** Q24
  (frame-by-frame steps), Q28 (b)(c), Q30 (b), Q41 (rest), Q106, Q108
  (a)(c), Q109 (a gold/rocks, b, c, e, f), Q110 (c)(d)(e), Q111, Q113
  (a)–(c).
- **Built 2026-10-24 (B-1 to B-8):** Q160, Q161, Q162, Q163 (one gap
  fixed), Q164, Q165, Q166, Q108 b. Still open for A: Q108 a, c, d;
  whether a saved game keeps `setHaze`'s values (we have no saving yet).
- **Built 2026-10-25 (C-1 to C-3):** Q169, Q167; Q168 needed nothing.
  The user's look at B-1 to B-8 and the two fixes: all good (2026-10-24).
- **New for A (2026-10-25): Q170**: which collision types block the
  dropped weapon's line test (`fighting.md` rule 31a.2: "any solid
  object"); B uses every type as a stand-in.
- **New for A (2026-10-25): Q171**: the level-up flame and the slot
  flashes are see-through in the original although rule 20a says
  attribute 0x8 is solid; B uses their files' own transparent flag.
- **Built 2026-10-27 (P-1): Q172** (a cut during a running flight).
- **Built 2026-10-27 (P-2): Q173** (the Paddle's push).

- Inside `magic-map.md` (not in QUESTIONS.md): 2 and 3 answered by the
  user's check (2026-10-21); 4 and 5 answered in `world-change.md`
  (2026-10-21); 6 (800 × 600) built with a stand-in.
- Inside `world-change.md`: three small points (not blocking):
  left-world variables in memory, the rope / movement list after
  arrival, `worldState.kq`'s events.
- **Built 2026-10-24 (A-1 to A-12):** Q112, Q125, Q126, Q138 (e and the
  swap during a swing), Q140 c, Q143 c, Q144, Q145, Q146, Q148, Q149,
  Q150, Q151, Q152, Q153 (Connor's frames; the speed and wrap: Q164),
  Q154, Q155, Q156, Q157, Q158 a-b, Q159, Q42; Q14 b and Q136 needed
  nothing. Small parts left: the level flame's speed and length, whether
  `LEVEL.AUD` / `STATS.AUD` play at a world start (not traced); Q81 c's
  forward-wrap transition detail (cues skipped when a waiting
  transition's phase lies in the wrap) not built.

- Open points inside `object-lighting.md` (not in QUESTIONS.md): only
  the flames' 12,100 (traced and built) vs the user's ~11,000 (open
  question 9, kept for a later session) and the Direct3D renderer (6,
  not studied; Glide only). The rest was answered 2026-10-17.

- `talking.md` open questions 3 and 5 (folders, a line with no voice)
  are still open; 1 and 2 (conversations, shapes above 7) answered in
  `conversation.md`, 4 (the caption panel) in `interface.md`.
- `conversation.md` open question 3 (states that delay the talk
  state): small, not blocking (1 and 2 answered); B's stand-in: an
  unfinished jump.
- **Q147** answered by A and built by B (2026-10-21). Left open, small:
  `ropeandhook.md` open question 7 (what sets off the top trap
  mid-climb).
- `characters.md` open questions 1, 2 and 4 (`flags` bit 0x20, how the
  renderer blends shadows, `changeBmp` / `changeAnmFile`): not blocking;
  question 3 (the AI) answered 2026-10-19 in `character-movement.md`,
  whose own open questions are now: 1 water for walking characters
  (small), 3 the stuck line's exact ground test at foot height (not
  worth copying); 2 (the fight) answered 2026-10-20 in `fighting.md`.
- `fighting.md` open questions (not blocking the Daventry fight):
  Connor's death (the input side and the
  bolt's flight answered 2026-10-20 in `ranged-weapons.md`, built in M5
  5f).
- Q131–Q134: answered by A and built 2026-10-20 (M5 5b).
- Q106 (partly) and Q107 (mostly) answered 2026-10-18 in
  `interface.md` and built (4c-1); still open: index 0 in fonts, font
  flag bit 6, the picture attribute bits.
- For A (asked 2026-10-18 by B, M4 4c): **Q108** (the 800 × 600 screen:
  how rectangles and fonts scale; the panels' animation speed; (b) how
  pictures fill their box answered and built 2026-10-24), **Q109** (counts of 0 for
  gold and rocks, the rocks picture, the blink's order, a `give`'s
  pushed-out piece, the top bar in a window; (d) the potions' clock and
  (a) the slots' count 0 answered in `potions.md` and built in M5 5g), **Q110** (the scroll's and rock's remark
  numbers in `inventory.md` rule 9; the pointer's click point; the gold
  button while the coins are held; the rope's numbers and "held or not"
  answered 2026-10-21 in `ropeandhook.md`), **Q111** (answered by the user's checks
  and built; the exact rules are worth tracing).
- `interface.md` open questions 1–6 and `inventory.md` open questions
  1–4 (level-up flame, rocks picture, held item on world
  change, applied quest items).
- For A (asked 2026-10-19 by B, M3 3o; small, not blocking): **Q113**
  a–c (the view heading's state around cutscene cameras: rule 1 from
  idle only, the exact aim before unlocking, the mill wheel's turn past
  Connor); d and e were settled by the user's checks.
- For B (answered 2026-10-17, not built): Q81 (c) (stand-in already
  right; only the forward-wrap transition detail is new).
- `sound.md` open questions 5–6 (music after a video; whether a world
  change cuts the old tune): not traced, checks by ear suggested.
- Q41: jumps: (a) jump during the wait before a stop, (c) the 250 limit,
  (d) a running jump's landing with only a turn key held. Stand-ins.
- Q27 a, a detail: the step from the mouse's window fraction to the
  camera (signs, centring) was not found; the user's checked directions
  stand.
- Q24: partly answered (steps spread within each frame; not compared
  frame by frame).
- Q29 (e): why Connor climbs so little into a steep hillside (the rest
  answered).
- Q30 (b): what keeps Connor on a slope going downhill; "likely answered"
  by the stronger gravity, but the re-check A asked for was not recorded.
- All others are answered or closed (Q27, Q53, Q100, Q102 built
  2026-10-19 (3o), Q128 and Q129 built 2026-10-20 (M5 5a-3, 5a-9), Q101 and Q48 closed; Q105 answered and built
  2026-10-18 (4c-5); Q103–Q104 answered, built and
  checked by the user 2026-10-18; Q94–Q96 answered and built
  2026-10-18; Q84–Q93 answered 2026-10-17 and built 2026-10-18; Q80 answered 2026-10-17; Q79 answered by A 2026-10-17 and checked
  by B in 7k; Q75–Q78 answered by A and built
  2026-10-16; Q54, Q60–Q64, Q70–Q74 built 2026-10-16; Q73 checked;
  Q68–Q69 answered and built 2026-10-16; Q65–Q67 answered and built, the
  lighting session 2026-10-14/15; Q55 answered in
  `connor-collision.md`, not built yet; Q56 answered by A's trace and
  built 2026-10-13; Q59 closed by the user's check).

## Files that matter

- `docs/behaviour/*.md`: the rules (session A).
- `docs/behaviour/QUESTIONS.md`: B's questions and A's answers.
- `docs/provenance/README.md`: which note each piece of code follows, and
  how it was checked.
- `docs/DESIGN.md`: architecture, roadmap, step plans.
- `docs/FEATURES.md`: what works, in detail, and how each was checked.
- `MODLOG.md`: every change with its test.

## Prompt for a fresh session

See  [docs/SESSIONS.md](docs/SESSIONS.md)
