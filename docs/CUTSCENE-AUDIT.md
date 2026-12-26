# Automated Cutscene Audit Plan

How to systematically find cutscenes that get stuck, softlock, or fail cleanly across all 12 worlds without manually playing through the entire game.

For the short list of problematic cutscenes to investigate manually, see [CUTSCENE-AUDIT-ISSUES.md](CUTSCENE-AUDIT-ISSUES.md).

## How KQ8 Cutscenes Work (Relay-Race Model)

Almost every cutscene in *King's Quest: Mask of Eternity* is driven by a `.cs` script acting like a relay race:

1. Something triggers the script (walking into a trap, clicking an object, defeating a boss, or entering a world) and locks player input (`handsOff 1`).
2. Each step hands off to the next step via one of a few engine signals:
   - An animation ends (`getEndLoop` → `Cue 300`, or `EndLoop`)
   - A voice line ends (`stateChangeNotify` → `TalkComplete`)
   - Connor finishes walking or turning (`walkTo`, `pointAndCue` → `Cue`)
   - A timer fires (`sendEvent <delay>`) or a camera flight finishes (`flyToCamLoc`)
3. The final step releases control (`handsOff 0` + `KQCamera::follow Connor`), or exits cleanly via a world change (`goworld`), ending credits (`doCredits` / `killGame`), or Connor dying (`Die`).

Past cutscene softlocks in `MODLOG.md` (such as `temple2/gldchest.cs` weapon-sheath clobbering `Special`, `temple2/pushbk2.cs` missing `changeAnmFile` preload, and Swamp's `Swhnchmn` missing `kill2`) occurred because one of these hand-offs was dropped, leaving the game locked in `handsOff 1`.

## How Automated Softlock Detection Works

Because the engine knows every active timer, listener, and animation, a watchdog can spot a softlock automatically using three checks:

- **Instant deadlock:** `handsOff` is on while the simulation is quiescent (empty event queue, no active speech queue, no camera flight, no active play-once animation tracked by `getEndLoop`/`EndLoop`, no pending `walkTo`/`pointAndCue`). Stops immediately and prints the last script lines and active state.
- **Timeout / stuck walk:** `handsOff` stays on beyond a generous game-time cap (e.g., 90–120 s of game time), or `walkTo` makes no progress toward its target for several game seconds.
- **Dirty exit:** Even when `handsOff` turns back off, flag any `ERROR` logged during the scene, a camera left un-returned to Connor, or Connor left stuck in `Special` or with gravity disabled.

## Two-Layer Architecture

### Step 1 — Static Cutscene Catalog & Checker (`kq8 cutscene-audit`)

**Status:** Done (2026-12-26).

First sweep against `MASK/` (`1,058` scripts, `195` cutscene scripts across 12 worlds + `Common`): **31 `HIGH`** (`23` `unpaired-handsOff`, `8` `looping-under-endloop`), **41 `WARN`**, **7 `INFO`**, with **0** missing `.anm` files, **0** missing movements, **0** missing `.MSG` tuples in `TalkComplete` scripts, and **0** missing `Cue` handlers for `getEndLoop`. Full details are written to `kq8-artifacts/logs/cutscene-audit.log` (never committed).

A CLI subcommand in `crates/kq8-cli/src/cutscene_audit.rs` that reads all 12 worlds directly from the fresh-install layout (`data/<World>/*.vol` overlaid by `<world>/patch/`, `data/<World>/English/`, `GAME/patch`, `GAME/Kq`, `GAME/ENGLISH`, `GAME/Resource`) and checks every script without launching the game window:

- **Catalog:** Every `.cs` script that uses `handsOff`, `getEndLoop`, `flyToCamLoc`, `changeAnmFile`, `walkTo`, `pointAndCue`, or `KQMonster::setState ... Special`, grouped by world, recording triggers (`$2 == ...`, owning `.kq` objects, callers), branch variables, and `handsOff` exit kinds.
- **Static checks (`HIGH` / `WARN` / `INFO`):**
  1. Unpaired `handsOff 1` (no `handsOff 0`, `goworld`, `doCredits`, `killGame`, `Die`, or hand-off to a script that unlocks `handsOff`).
  2. Missing `.anm`, movement name, or `.kqs`/`.dts` referenced by `KQMonster::setState ... Special`, `KQMonster::changeAnmFile`, `KQConner::setDoMode`, or `loadAnim` (including checking Connor's `Conner.anm` and weapon lists from `GAME/Kq/Connor.kq`).
  3. Looping movement (`repeat == true`) played while `getEndLoop` is enabled for the actor.
  4. Broken hand-offs: `getEndLoop <who> <listener> 1` where `<listener>`'s script has no `Cue 300` handler; `stateChangeNotify` + `speak` / `TalkComplete` `testMessage` tuples missing from `.MSG` files.
  5. Missing static target objects in `sendEvent`, `getEndLoop`, `setState`, `speak`, or `changeAnmFile` (reported as `WARN`/`INFO` so dynamically spawned names don't drown out `HIGH` findings).
- **Outputs:** Detailed log in `kq8-artifacts/logs/cutscene-audit.log` (never raw script text in the repo); optional markdown summary via `--out FILE` containing only identifiers, counts, and findings.

### Step 2 — Turbo Headless Mode + Watchdog + Batch Runner (`kq8r`)

**Status:** Done (2026-12-26).

Implemented in `crates/kq8-viewer/src/audit_view.rs` and wired into `main.rs`, `world_build.rs`, `door_view.rs`, `game_camera.rs`, `movie_view.rs`, `gui_view.rs`, `console.rs`, and `kq8-core/src/talk.rs`:

- **`--turbo`:** compact `320x240` borderless window, `AutoNoVsync`, sound off, disabled console stdin thread, `TimeUpdateStrategy::ManualDuration(66_666_667 ns)` (1 fixed `1/15` s update per frame), skips `playAvi` movies, and auto-dismisses help popups so cutscenes never stall on UI tips.
- **`--audit-watchdog`:** detects quiescent deadlocks (`handsOff` locked for 45 updates with empty event queue, idle speech/camera/auto-walk, and no play-once `getEndLoop` actor), stuck `walkTo` moves (75 updates without progress), script `ERROR` lines, timeouts, and missing triggers; logs a diagnostic dump (`connor_mode`, position, `end_loop_listeners`, `notify`, last 15 log lines).
- **`--audit-file <manifest>`:** runs INI-style `[scenario]` blocks back-to-back with clean world reloads (`WorldChange::start_audit_world`), optional `save_reload = true` post-cutscene check, and writes a scorecard to `kq8-artifacts/logs/cutscene-audit-run.log`. Verified on `smoke-audit.ini` (`daventry_intro` PASS in `2.2 s`, `temple2_gldchest_no_armor` PASS in `1.5 s`, `temple2_gldchest_with_armor` PASS in `1.5 s`, `intentional_softlock` FAIL `SOFTLOCK` in `0.3 s`; `13.3 s` total for 4 scenarios across 2 worlds).

- **`--turbo`:** Drive Bevy's virtual clock by a fixed `1/15` s per frame without waiting for wall-clock time (VSync off, sound off). A 30-second cutscene (450 updates) finishes in well under a second using the exact same physics, scripts, weapon requests, speech timing, and draw-distance rules as live play.
- **Watchdog:** Monitors `handsOff`, Connor's mode, event queue, active speech, camera flights, `walkTo` progress, and logged `ERROR` lines. Exits each scenario immediately on `PASS` or `FAIL` (`SOFTLOCK`, `TIMEOUT`, `WALK_STUCK`, `SCRIPT_ERROR`) with a trace of the last events and active listeners.
- **Non-blocking movies / choices:** In `--turbo`, `playAvi` completes cleanly and optional auto-choices step past conversation/choice popups.
- **`--audit-file <manifest>`:** Loads each world once, runs all scenarios for that world back-to-back (reloading cleanly via `world_build.rs`), and writes a consolidated scorecard to `kq8-artifacts/logs/`.

### Step 3 — Cutscene Test Manifest

**Status:** Done (2026-12-26).

- Fixed `.kq` `script=` (alongside `scriptName=`) owner resolution in `crates/kq8-cli/src/cutscene_audit.rs`, dropping static `HIGH` findings from `31` → **`14`** (`6` `unpaired-handsOff`, `8` `looping-under-endloop`; `CastleD`, `Gnome`, and `Snowexit` all at `0 HIGH`).
- Added `kq8 cutscene-audit --manifest <FILE>` generating INI scenarios from `world.cs Begin`, `KQTrap` `On` triggers, `ConnorAction` clickables (with `acceptsInventory` / `INVITEM_` detection), and `KQMonster` `Die` triggers, plus `# NEEDS_MANUAL_TRIGGER` stubs for the rest. First generation (`kq8-artifacts/scratch/auto-cutscenes.ini`): **`121` runnable scenarios**, **`16` manual-trigger stubs** (**88.3%** auto-generated across all 12 worlds).
- Added `item = <Type>` and reload-safe `at = X,Y,H` support to `kq8r --audit-file` (`audit_view.rs`, `world_build.rs`, `main.rs`).
- Verified an 8-scenario curated multi-world sweep (`kq8-artifacts/scratch/curated-cutscenes.ini` across `Daventry`, `DeadCity`, `Swamp`, `temple2`) in **`29.2 s` total wall-clock time** (`daventry_intro`, `temple2_gldchest_no_armor`, `temple2_gldchest_with_armor` PASS).
- **Small polish items queued for Step 4:**
  1. Treat any scripted `AnimObject`/`ActiveObject`/`ActiveDoor` playing a play-once movement (`EndLoop`, not only `getEndLoop`) as busy in `audit_view.rs` (preventing false `SOFTLOCK` on `temple2/pushbk2.cs` during `four` and `swamp/kettle.cs`!).
  2. Track `audit_failed` via an `Arc<AtomicBool>` in `Shared` so process exit code reliably returns `1` on audit failure after Bevy's `App::run()`.
  3. Skip `acceptsInventory=All` when auto-generating `item = ...` in `cutscene_audit.rs` (falling back to `checked_items`).

### Step 4 — Sweep, Triage, Fixes & Save/Reload Check

**Status:** Initial full 12-world sweep **done** (2026-12-26); triage/fixes pending.

All 3 Step 3 polish fixes were applied first (`has_busy_scripted_anim` checks `end_loop_listeners` + scripted doors/objects/non-character anims + characters in `State::Special`; `Shared::audit_failed` propagates exit code `1` after `App::run()`; `INVITEM_All` filtered out of `cutscene-audit --manifest`), plus modal-pause handling in `audit_advance_step` (`menu.state.open` death/credits/unexpected menu and `portal_asking()`).

**Full sweep result (`kq8r --audit-file kq8-artifacts\scratch\auto-cutscenes.ini`):**
- **Total:** `121` scenarios across all 12 worlds finished unattended in **`595,422 ms` (~9 min 55 s)** with **`0` crashes** and **`0` stalls** (`FULL_EXIT=1`).
- **By tag:**
  - `PASS UNLOCK`: **`49`** (`4` with `WARN: camera not following Connor`: `Daventry_rooftrap`, `Barren_basilisk`, `Barren_bastrap1`, `IceWorld_killorc`)
  - `PASS DEATH`: **`2`**
  - `FAIL NO_TRIGGER`: **`59`** (auto-manifest trigger/position/prerequisite misses)
  - `FAIL TIMEOUT`: **`7`**
  - `FAIL SOFTLOCK`: **`3`**
  - `FAIL ERROR`: **`1`**

**Triage results (Option 1 diagnostics completed 2026-12-26):**

*Watchdog fix applied (`has_busy_scripted_anim` in `audit_view.rs`):* previously restricted characters to `State::Special`, which cut off `KQAnimPlayEvent` one-shots running in `State::Wait` (`Daventry_ugly`'s `pivot`, `Barren_altar1`'s `blow`). Now any live scripted door/object/character playing a play-once movement counts as busy.

| Scenario | World | Verdict | Exact Finding |
| --- | --- | --- | --- |
| `Barren_altar1` | Barren | **PASS** (was false `SOFTLOCK`) | Verified `PASS UNLOCK` with watchdog on (`337` u, `5.3 s`); `blow` finishes at u321 and unlocks at u322. |
| `Daventry_ugly` | Daventry | **PASS** (was false `SOFTLOCK`) | Verified `PASS UNLOCK` with watchdog on (`1,224` u, `8.4 s`); `pivot` + `UG_CUT1..4` + `Unicorn` complete cleanly. |
| `Daventry_henchman` | Daventry | Test setup (off-range) | `Henchman` starts off-range until `ax.cs` moves him; attacking him before `ax.cs` runs puts him in `Die` while off-range. |
| `Gnome_gnometlk` | Gnome | **Timing race (u6 vs u15 `Init`)** | At u6, `Init`'s 1 s `Cue 1` (`u15`) overwrites `Special turn` with looping `Special walk` (digging), preventing `EndLoop turn` and leaving `handsOff 1` stuck. |
| `IceWorld_iceluctp` / `IceWorld_grate` | IceWorld | False alarm (long cutscene) | Verified `PASS UNLOCK` solo at **1,293 updates (86 s game time)** in `13.5 s` real time; raise manifest `timeout = 120`. |
| `Swamp_kettle` | Swamp | False alarm (long cutscene) | Verified `PASS UNLOCK` solo at **1,602 updates (107 s game time)** in `20.8 s` real time; raise manifest `timeout = 150`. |
| `Swamp_chest1` | Swamp | Passed solo (`349` u) | Passed in `5.4 s` solo (`unlocked after 328 locked updates`); check why batch run differed. |
| `IceWorld_control` | IceWorld | `ERROR` (needs check) | `control.cs line 26: ERROR sendEvent to unknown object 'eltongue'` (check if `eltongue` spawns later or is missing). |
| `IceWorld_deathtrp` | IceWorld | No trigger | `hands_off=false` (`expect=death` skips `NO_TRIGGER`). |
| `temple4_vortrap` | temple4 | No trigger | `hands_off=false` (`expect=credits` skips `NO_TRIGGER`). |

**Next steps:**
1. Expand dynamic coverage via Option 2 world-by-world (Batch 1 done below; Batch 2 is `Swamp`, `Gnome`, `Barren`; Batch 3 is `IceWorld`, `Snowexit`, `temple1`–`temple4`).
2. Re-run with `save_reload = true` on passing cutscenes to catch post-cutscene reload softlocks.

## Option 2 Coverage Progress

### Batch 1 — `Daventry`, `CastleD`, `DeadCity` (Done, 2026-12-26)

All **35** previously uncovered Batch 1 scripts (`2` `CastleD` + `18` `Daventry` + `15` `DeadCity`, including the `6` manual stubs and `Daventry_henchman`) were curated in `kq8-artifacts/scratch/curated-batch1.ini` (**37** runnable scenarios, including extra branches like `wizard_map` vs `wizard_ring`, `wizbook_write` vs `wizbook_rip`, and `henchman_ax` vs `henchman_die`).

- **Harness fixes made for Batch 1:**
  - `crates/kq8-viewer/src/audit_view.rs`: defer `NO_TRIGGER` while `connor_talking` is true (`Mode::Talk` or `talk.is_busy()`), so conversation-first cutscenes (`Daventry_wizard_map`, `Daventry_wizard_ring`) aren't cut off before `TalkComplete` calls `handsOff 1`.
  - `crates/kq8-viewer/src/console_words.rs`: run console script commands via `Active::command_event` (instead of `test_command`) so `console: loadKQ` / `setScript` flush `Init` calls just like in-script calls; added `run <script.cs> [args...]` calling `Active::run_script`.
- **Results:**
  - Full batch run (`38` scenarios, `3m33s`): **`33 passed, 5 failed`**.
  - Follow-up tail run (`batch1-tail.ini`, `4` fixed triggers, `22 s`): **`4 passed, 0 failed`** (`Daventry_ravengrv`, `DeadCity_ddoor4`, `DeadCity_laser2`, `DeadCity_sylph_spell`).
  - Combined Batch 1 result: **37 / 37 runnable scenarios PASS (`UNLOCK`)**, **`0` confirmed softlocks**, **`0` engine errors**. (Full 37-scenario combined manifest not re-run together after the 4-line edit.)
- **Notable findings (all original-game quirks or setup facts, no KQ8R softlocks):**
  - `DeadCity/azriel.cs` `left` branch never calls `handsOff 1` (only `right` does), relying on `scale.cs` (`Cue 1`) already holding `handsOff 1` — covered inside `DeadCity_scale_left` (`DeadCity_azriel_left` commented out).
  - `DeadCity/portrap2..5.kq` and `portrp2b..5b.kq` start with `colliderMask=0` until `portrap6..9.cs` enable them (`+4`); all 8 pass cleanly once collision is enabled.
  - `DeadCity/azrieltp.cs` → `Death.cs` is a ~137 s cutscene (`2,054` u); needs `timeout = 240`.
  - `Daventry/girl.cs` (`kneelstop`) and `DeadCity/Girl.CS` both pass dynamically despite the static `looping-under-endloop` `HIGH` flag.
  - `DeadCity/ddoor4.cs` expects `DeadHal2` already deleted (done by `dhalltrp.cs` during normal play), and `DeadCity/laser2.cs` already calls `loadKQ laserctr.kq` on `Init`.
  - `Daventry/sprgnbow.cs` (`ax` branch) passes cleanly when triggered outside `roofTrap`; firing during `roofTrap`'s `Choice` state correctly refuses `setState Special`.

### Batch 2 — `Swamp`, `Gnome`, `Barren` (Done, 2026-12-26)

All **25** uncovered Batch 2 scripts (`3` `Swamp`, `7` `Gnome`, `14` `Barren` + `gnometlk.cs` at `u20`, plus Option 1 triage items `Swamp_chest1`, `Swamp_kettle`, `Barren_altar1`) were curated in `kq8-artifacts/scratch/curated-batch2.ini` (**33** scenarios; `Barren/tw_pike.cs` is unused/superseded by `Barren/tw_weird.cs` Cue 100).

- **Results:**
  - First run (`curated-batch2.ini`, `33` scenarios, `3m24s`): **`24 passed, 9 failed`**.
  - Tail run 1 (`batch2-tail.ini`, `6` setup fixes, `29 s`): **`5 passed, 1 failed`** (`Barren_elevator_lidup`, `Gnome_apothgnm_suntzu`, `Barren_tw_weird_pike`, `Barren_bastrap`, `Gnome_gcpsw_dark` all PASS).
  - Tail run 2 (`batch2-tail2.ini`, `2` scenarios, `8 s`): **`1 passed, 1 failed`** (`Barren_razetta_with_bridge` PASS after `run bridge.cs 7 1`).
  - Combined Batch 2 result: **30 / 33 scenarios PASS (`UNLOCK`)**, **2 real findings** (`Swamp_chest1` confirmed softlock, `Gnome_armorgnm_greet` `ERROR` log noise), **1 unlocated conversation area** (`Barren_shaftman`). *(Combined 33-scenario manifest was not re-run in one pass after the tail edits.)*
- **Real findings & notable quirks:**
  - **`Swamp_chest1` (CONFIRMED SOFTLOCK, 100% reproducible after `Swamp_whisp_eat`):** Passes solo (`363` u, `4.6 s`) when Connor has `SkelKingSword` (`conkng.anm`, which has `rise`), but **times out locked in `handsOff 1`** in batch mode (`start_audit_world` resets to a New-Game `Fists`-only inventory without `conStart.cs`). `confists.anm` (and ~10 other weapon `.anm`s) has no `rise` movement, so `KQConner::setDoMode 0 rise` falls back to `confists.anm/draw`, and `chest1.cs` line 83 (`if test $5 == rise`) never fires. Not yet documented in `docs/behaviour/ranged-weapons.md` rule 9.
  - **`Gnome_armorgnm_greet` (`ERROR` log noise, not a softlock):** `armorgnm.cs` lines 161/173/179/185/191 pass `$ConInv::FullArmor` = `0` when Connor wears no full armor; KQ8R returns `0` cleanly but logs `ERROR checkInventory Connor 0: no such item type; 0`.
  - **`Barren_razetta`:** Passes (`112` u, `719 ms`) once `bridge.cs 7 1` raises `dock7` under `(185250, 252975, 5650)`; without the bridge, Connor falls mid-`Special` (`normal -> fall`, replacing `gongcon.anm/seven` with `jumphold`).
  - **`Barren_bastrap`:** Passes with `WARN: camera not following Connor`.
  - **`Barren_shaftman`:** Still `NO_TRIGGER` (`FrghillmanInfo`'s conversation area not yet located; clicking at `(75858,91000)` returns `TooFar`).
  - **`Gnome_apothgnm_suntzu` & `Barren_tw_weird_pike`:** Both pass once their prerequisite `getEndLoop Connor <npc> 1` from the greeting cutscene is in place.
  - **`Swamp_kettle` (`1,616` u), `Gnome_gcpsw_crystal` (`1,643` u), `Gnome_gnometlk_u20` (`292` u):** All pass cleanly in-batch.

### Batch 3 — `IceWorld`, `Snowexit`, `temple1`–`temple4` (Done, 2026-12-26)

All **22** remaining Batch 3 scripts (`15` `IceWorld`, `1` `temple1`, `3` `temple2`, `2` `temple3`, `1` `temple4`) were curated in `kq8-artifacts/scratch/curated-batch3.ini` (`24` initial scenarios; `22` runnable after commenting out superseded `IceWorld_icefttp` and redundant `IceWorld_choice_left`).

- **Results:**
  - First run (`curated-batch3.ini`, `24` scenarios, `1m35s`): **`13 passed, 11 failed`**.
  - Tail run 1 (`batch3-tail.ini`, `7` scenarios, `16 s`): **`1 passed, 6 failed`** (`temple2_cauldtp` PASS; revealed `vortexTrap` and `icewater` needed `loadKQ`).
  - Tail run 2 (`batch3-tail2.ini`, `3` scenarios, `8 s`): **`2 passed, 1 failed`** (`temple4_vortrap_finale` **PASS `CREDITS`**, `IceWorld_icewater_gem` **PASS `UNLOCK`**).
  - Tail run 3 (`batch3-tail3.ini`, `3` scenarios, `8.5 s`): **`3 passed, 0 failed`** (`temple4_vortrap_connor` **PASS `DEATH`**, `IceWorld_cryslock` **PASS `UNLOCK`**, `IceWorld_grifnymp_trap` **PASS `UNLOCK`**).
  - Combined Batch 3 result: **19 / 22 runnable scenarios PASS** (including both ending branches of `temple4/vortrap.cs`: death + credits!), **2 superseded/redundant** (`IceWorld_icefttp` merged into `grate.cs`; `IceWorld_choice_left` covered by `IceWorld_killorc`), **2 original-script `ERROR` noise** (`IceWorld_control_empty`/`full`), **1 not yet triggered** (`IceWorld_snoqseat`). *(Combined 22-scenario manifest was not re-run in one pass after the tail edits.)*

## All-12-Worlds Audit Summary (Initial Sweep + Option 2 Batches 1–3)

Across the full-sweep auto-manifest (**51** initial passes) and Option 2 curated Batches 1–3 (**86** additional passing scenarios across `curated-batch{1,2,3}.ini`), all 12 worlds including the final `temple4` ending/credits have been dynamically exercised.

**Confirmed real finding (actionable):**
1. **`Swamp_chest1` softlock (100% reproducible, `repro-swchest.ini`):** Opening `Swamp/Chest1` while carrying `Fists` (or any weapon whose `.anm` lacks `rise`) falls back to `draw` on `KQConner::setDoMode 0 rise`, so `chest1.cs` line 83 (`if test $5 == rise`) never fires and `handsOff 1` stays locked forever. Needs a `docs/behaviour/QUESTIONS.md` check on how the original game handles a missing custom movement in `setDoMode` (`ranged-weapons.md` rule 9).

**Real `ERROR` log noise (original-script quirks, not softlocks):**
2. **`Gnome_armorgnm_greet`:** `armorgnm.cs` passes `0` for empty armor slots into `checkInventory`, which returns `0` cleanly but logs `ERROR checkInventory Connor 0: no such item type; 0`.
3. **`IceWorld_control`:** `control.cs` lines 26–28 send `KQAnimPlayEvent go` to `eltongue`/`elgem`/`elschrom` unconditionally even when those items do not exist yet.

**Remaining not-yet-triggered / minor items:**
- **`Barren_shaftman`:** needs `FrghillmanInfo`'s conversation area coordinates.
- **`IceWorld_snoqseat`:** `snoqseat` remained unknown even after `loadKQ snoqseat.kq`.
- **Minor `WARN` (camera not following Connor on unlock):** `Daventry_rooftrap`, `Barren_basilisk`, `Barren_bastrap`, `Barren_bastrap1`, `IceWorld_killorc`.
- **Next optional pass:** run passing cutscenes with `save_reload = true` to catch post-cutscene reload softlocks.

## Continuing with Option 2 (Curating the 59 `NO_TRIGGER` & 16 Manual Stubs)

When you are ready to expand automated coverage from the `51` auto-passing cutscenes toward all `195` cutscene scripts:

- **Where the files live (gitignored, regenerated anytime):**
  - Auto-generated manifest: `kq8-artifacts/scratch/auto-cutscenes.ini` (`121` runnable scenarios + `16` commented `# NEEDS_MANUAL_TRIGGER` stubs).
  - Last sweep scorecard & diagnostics: `kq8-artifacts/logs/cutscene-audit-run.log`.
  - Static catalog (all `195` cutscene scripts with owners, callers, triggers, and branch variables): `kq8-artifacts/logs/cutscene-audit.log`.
- **How to list what still needs triggers:**
  ```powershell
  # The 59 auto-generated scenarios that didn't start (missing flag, item, push, or position)
  Select-String -Path kq8-artifacts\logs\cutscene-audit-run.log -Pattern "\[FAIL\].*NO_TRIGGER"
  # The 16 scripts whose trigger could not be inferred statically
  Select-String -Path kq8-artifacts\scratch\auto-cutscenes.ini -Pattern "NEEDS_MANUAL_TRIGGER"
  ```
- **Why they didn't start (common fixes when curating):**
  - **Missing story flag:** add `cmd = 2: set World::Flag value` (e.g. `DeadCity::Azriel::TrapOn true`).
  - **Missing item:** add `item = <ItemName>` (e.g. `SmallAx`, `Ladle`, `RingOfDeadHero`) or `cmd = 2: give <ItemName> 1`.
  - **Walk/push instead of click:** use `hold = <from>..<to>: 1,0,0` toward the object (e.g. `Daventry/Bricks`, `temple2/pushbook`).
  - **Wrong starting position / `(0,0,0)`:** grab the real coordinates from `docs/MAIN-QUEST-CHECKLIST.md` or the world's `newWorld.cs` / `.kq` files, and use `at = X,Y,H` when the object uses ground height (`z = -1`).
  - **Long cutscene (>60 s):** raise `timeout = 180` (e.g. `Swamp/kettle.cs` takes ~107 s).
  - **Cutscene ends in death or credits:** set `expect = death` or `expect = credits` (and `expect = goworld` for portals).
- **How to run your curated manifest:**
  Put curated `[scenario_name]` sections in `kq8-artifacts/scratch/curated-cutscenes.ini` (one world at a time or all 12 together) and run:
  ```powershell
  .\target\release\kq8r.exe --audit-file kq8-artifacts\scratch\curated-cutscenes.ini
  ```
  Tip: work world-by-world in progression order (`Daventry`, `CastleD`, `DeadCity`, `Swamp`, `Gnome`, `Barren`, `IceWorld`, `Snowexit`, `temple1`–`temple4`), checking each world's failures in `kq8-artifacts/logs/cutscene-audit-run.log`.

## What Automation Will and Will Not Catch

- **Will catch:** Dropped cues (`Cue 300`, `EndLoop`, `TalkComplete`, `walkTo`, `pointAndCue`), missing/unpreloaded `.anm`/`.kqs` files, state collisions (e.g., `setDoMode` clobbering `Special`, `changeAnmFile` interrupting playback), actors frozen out of draw distance, script `ERROR`s, camera not returned to Connor, alternate-branch bugs (armor/weapon states), and post-cutscene reload softlocks.
- **Will not catch automatically:** Purely visual glitches where the cutscene still completes cleanly (bad camera framing, minor clipping, wrong texture), though extreme cases like Connor falling out of the world can be flagged.
