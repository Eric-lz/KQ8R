# Cutscene Audit — Problematic Cutscenes

Short list of the cutscenes that showed issues across the 12-world automated audit (initial sweep + Option 2 Batches 1–3), grouped by severity so you can inspect them manually. See [CUTSCENE-AUDIT.md](CUTSCENE-AUDIT.md) for the full audit plan and batch details.

## 1. Confirmed softlock (1)

- **`Swamp` — `Chest1` (`Swamp/chest1.cs`)**
  - **What happens:** Opening `Chest1` while Connor carries `Fists` (or another weapon whose `.anm` lacks a `rise` movement) leaves input locked in `handsOff 1` forever.
  - **Why:** `KQConner::setDoMode 0 rise` falls back to `confists.anm/draw`, so `chest1.cs` line 83 (`if test $5 == rise`) never fires.
  - **Why it hides in solo tests:** Launching `Swamp` directly runs `conStart.cs`, which gives Connor `SkelKingSword` (`conkng.anm`, which *does* have `rise`), so it passes solo (`363` u). In batch mode (`repro-swchest.ini`), `start_audit_world` resets to a New-Game `Fists`-only inventory, and the softlock reproduces 100%.
  - **Next check:** `docs/behaviour/ranged-weapons.md` rule 9 doesn't yet document what the original game does when the optional movement passed to `setDoMode` is missing. Add a question to `docs/behaviour/QUESTIONS.md` if investigating engine behavior.

## 2. Timing race (1)

- **`Gnome` — digging gnomes (`Gnome/gnometlk.cs`)**
  - **What happens:** If you click a digging gnome within the first ~1 second of entering the world (`u6`), `handsOff 1` stays stuck.
  - **Why:** `Init`'s 1 s `Cue 1` timer (`u15`) overwrites `Special turn` with looping `Special walk` (digging), preventing `EndLoop turn` from firing.
  - **When clicked later:** Passes cleanly at `u20` (`Gnome_gnometlk_u20`, `292` u, `1.5 s`).

## 3. Original-script `ERROR` log noise (2 — not softlocks)

Both cutscenes finish cleanly, but log `ERROR` lines because of quirks in the original scripts:

- **`Gnome` — Armory Gnome (`Gnome/armorgnm.cs`, `Gnome_armorgnm_greet`)**
  - Lines 161, 173, 179, 185, and 191 pass `0` for empty armor slots (such as `$ConInv::FullArmor`) into `checkInventory`. KQ8R returns `0` cleanly, but logs `ERROR checkInventory Connor 0: no such item type; 0`.
- **`IceWorld` — Electric Chair control (`IceWorld/control.cs`, `IceWorld_control_empty` / `IceWorld_control_full`)**
  - Lines 26–28 unconditionally send `KQAnimPlayEvent go` to `eltongue`, `elgem`, and `elschrom` even before those items exist, logging `ERROR sendEvent to unknown object 'eltongue'; not sent`.

## 4. Camera-not-following warning on unlock (5 — finish cleanly)

All five unlock control normally, with `WARN: camera not following Connor` (all are `Choice`-state cutscenes):

- `Daventry/rooftrap.cs` (`Daventry_rooftrap`)
- `Barren/basilisk.cs` (`Barren_basilisk`)
- `Barren/bastrap.cs` (`Barren_bastrap`)
- `Barren/bastrap1.cs` (`Barren_bastrap1`)
- `IceWorld/killorc.cs` (`IceWorld_killorc`)

Worth checking visually in-game whether the camera feels right after each choice finishes.

## 5. Not yet triggered in automation (2)

Not confirmed broken — automation just couldn't trigger them yet:

- **`Barren` — `Barren/Shaftman.cs` (`Barren_shaftman`):** Couldn't locate `FrghillmanInfo`'s conversation area coordinates; clicking at `(75858,91000)` returned `TooFar`.
- **`IceWorld` — `IceWorld/snoqseat.cs` (`IceWorld_snoqseat`):** `snoqseat` remained unknown even after `loadKQ snoqseat.kq`.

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
