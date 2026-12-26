# Cutscene Audit — Problematic Cutscenes

Short list of the cutscenes that showed issues across the 12-world automated audit (initial sweep + Option 2 Batches 1–3), grouped by severity so you can inspect them manually. See [CUTSCENE-AUDIT.md](CUTSCENE-AUDIT.md) for the full audit plan and batch details.

**Status:** All 5 sections have now been manually verified in-game — **0 KQ8R-specific cutscene bugs** (1 original-game bug left as a known bug, all others non-issues or verified working).

## 1. Known bug — confirmed softlock / original-game crash (1)

- **`Swamp` — `Chest1` (`Swamp/chest1.cs`)**
  - **Status:** Known bug — left unfixed for now (also broken in the original game).
  - **What happens:** Opening `Chest1` while Connor carries `Fists` (or another weapon whose `.anm` lacks a `rise` movement) leaves input locked in `handsOff 1` forever.
  - **Why:** `KQConner::setDoMode 0 rise` falls back to `confists.anm/draw`, so `chest1.cs` line 83 (`if test $5 == rise`) never fires.
  - **Original game behavior (verified by user):** Spawning in Swamp, equipping `Fists` (`give fists`), and clicking `Chest1` freezes right after the Henchman's line as the camera cuts to Connor, popping up `KQAnimObject::playAnim: 'Connor' could not load anim 'rise'` and crashing.
  - **Affected weapons (verified from `MASK/GAME/con*.anm`):** `SmallAx`, `BroadSword`, `LakeSword`, `Mace`, and `SkelKingSword` have `rise`; `Fists`, `Dagger`, and all post-Swamp melee weapons (`WarHammer`, `LongSword`, `BattleAx`, `Pike`, `TempleSword`, `FlameSword`) lack it.
  - **Impact:** Cannot occur in normal progression up through Swamp (player must have at least `SmallAx` to leave Daventry); only reachable via cheats or skipping `Chest1` and backtracking with a post-Swamp weapon.
  - **Why it hides in solo tests:** Launching `Swamp` directly runs `conStart.cs`, which gives Connor `SkelKingSword` (`conkng.anm`, which *does* have `rise`), so it passes solo (`363` u). In batch mode (`repro-swchest.ini`), `start_audit_world` resets to a New-Game `Fists`-only inventory, and the softlock reproduces 100%.
  - **Possible future fix (not applied):** In `crates/kq8-viewer/src/connor_view.rs` (`ready_set`), when `setDoMode` falls back due to a missing movement name, emit that requested name to `EndLoop` once the fallback draw finishes.

## 2. Timing race — non-issue / test-harness artifact (1)

- **`Gnome` — digging gnomes (`Gnome/gnometlk.cs`)**
  - **Status:** Non-issue — original-script quirk, impossible in normal play.
  - **What happens:** If you click a digging gnome within the first ~1 second of entering the world for the very first time (`u6`), `handsOff 1` stays stuck.
  - **Why:** `Init`'s 1 s `Cue 1` timer (`u15`) overwrites `Special turn` with looping `Special walk` (digging), preventing `EndLoop turn` from firing. However, `Init` schedules `Cue 1` only once per gnome and immediately sets persistent flags (`Gnome::Dig::One` through `Eight = true`), so even saving right next to a digging gnome and reloading will not re-trigger it.
  - **Impact:** On first entry into `Gnome`, Connor spawns far from all digging gnomes. The automated audit only hit it because the harness teleported Connor in front of `Gnome` at `u3` (0.2 s) and clicked at `u6` (0.4 s).
  - **When clicked later:** Passes cleanly at `u20` (`Gnome_gnometlk_u20`, `292` u, `1.5 s`).

## 3. Original-script `ERROR` log noise — verified harmless (2)

- **Status:** Harmless — verified working in-game by the user; no hangs or broken behavior (only flagged because the audit watchdog treats any engine `ERROR` log line as a failure).

Both cutscenes finish cleanly, but log `ERROR` lines because of quirks in the original scripts:

- **`Gnome` — Armory Gnome (`Gnome/armorgnm.cs`, `Gnome_armorgnm_greet`)**
  - Lines 161, 173, 179, 185, and 191 pass `0` for empty armor slots (such as `$ConInv::FullArmor`) into `checkInventory`. KQ8R returns `0` cleanly, but logs `ERROR checkInventory Connor 0: no such item type; 0`.
- **`IceWorld` — Electric Chair control (`IceWorld/control.cs`, `IceWorld_control_empty` / `IceWorld_control_full`)**
  - Lines 26–28 unconditionally send `KQAnimPlayEvent go` to `eltongue`, `elgem`, and `elschrom` both before those items exist and right after lines 10–12 delete them when all 3 items are placed, logging `ERROR sendEvent to unknown object 'eltongue'; not sent`.

## 4. Camera-not-following warning on unlock — working as intended (5)

- **Status:** Working as intended — verified in-game by the user. All five are `Choice`-state cutscenes where the camera is supposed to stay fixed while the player chooses an action.

- `Daventry/rooftrap.cs` (`Daventry_rooftrap`)
- `Barren/basilisk.cs` (`Barren_basilisk`)
- `Barren/bastrap.cs` (`Barren_bastrap`)
- `Barren/bastrap1.cs` (`Barren_bastrap1`)
- `IceWorld/killorc.cs` (`IceWorld_killorc`)

## 5. Previously not triggered in automation — verified working (2)

- **Status:** Verified working — both pass `--turbo --audit-watchdog` (`PASS UNLOCK`, 0 errors, 0 warnings) and were verified in-game by the user.

- **`Barren` — `Barren/Shaftman.cs` (`Barren_shaftman`):** `FrghillmanInfo`'s conversation spot is `(75942, 93273, 11744)` (`box0` `y` from `91425` to `96136`; the earlier audit stood Connor at `y=91000`, causing `TooFar`). Passes cleanly (`557` u, gives `INVITEM_MetalShaft`, camera returns to Connor).
- **`IceWorld` — `IceWorld/snoqseat.cs` (`IceWorld_snoqseat`):** Loaded by `PERMWRLD.CS` as instance name `snoqseat.01` (not `snoqseat`). Triggered by a hidden Sierra developer easter egg (`snownym.cs` clicking `nguard.03` → `nguard.02` → `nguard.01` with a melee weapon drawn, then clicking `click14` at `(321550, 278960, 19135)` 3 times). Passes cleanly (`719` u, unlocks normally).

## 6. Context notes (no confirmed bugs)

- **Static `HIGH` flags that passed dynamically:** `Daventry/girl.cs`, `DeadCity/Girl.CS`, `Barren/Altar1.cs`, `Barren/razetta.cs`, `IceWorld/iceluctp.cs`, `Swamp/kettle.cs`, and others passed in turbo runs (see [CUTSCENE-AUDIT.md](CUTSCENE-AUDIT.md) for the full batch notes).
- **Notable original-script / test-setup quirks (not KQ8R bugs):**
  - `DeadCity/azriel.cs` `left` branch relies on `scale.cs` already holding `handsOff 1` (covered by `DeadCity_scale_left`).
  - `DeadCity/portrap2..5.kq` and `portrp2b..5b.kq` start with `colliderMask=0` until `portrap6..9.cs` enable them (`+4`).
  - `Barren/razetta.cs` requires `bridge.cs 7 1` to raise `dock7`; without the bridge, Connor falls mid-`Special`.
  - Superseded/unused scripts: `Barren/tw_pike.cs` (merged into `tw_weird.cs` Cue 100) and `IceWorld/icefttp.cs` (merged into `grate.cs`).
- **Not yet tested:**
  - The combined `curated-batch1.ini`, `curated-batch2.ini`, and `curated-batch3.ini` manifests were each verified via an initial batch run plus smaller tail runs, not re-run in a single pass after tail edits.
  - A `save_reload = true` pass over passing cutscenes has not been run yet.

## How to re-run

The manifests live in gitignored `kq8-artifacts/scratch/`:

```powershell
# 15-second repro of the confirmed Swamp_chest1 softlock
.\target\release\kq8r.exe --audit-file kq8-artifacts\scratch\repro-swchest.ini

# Curated batches (all 12 worlds)
.\target\release\kq8r.exe --audit-file kq8-artifacts\scratch\curated-batch1.ini
.\target\release\kq8r.exe --audit-file kq8-artifacts\scratch\curated-batch2.ini
.\target\release\kq8r.exe --audit-file kq8-artifacts\scratch\curated-batch3.ini
```

To test `Swamp_chest1` with `Fists` manually in-game, start a run without `SkelKingSword` (or switch to `Fists`), go to `Swamp`, and open `Chest1` — Connor should stay locked in `handsOff 1`.
