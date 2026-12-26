# Barren region startup and `KQConner` built-in cues

Study session A, 2026-12-25. Traced in `Mask.exe` and cross-checked against
the Barren data files (`MASK/data/Barren/kq.vol`: `newWorld.cs`,
`WorldVar.cs`, `Teletrap.kq`, `Teletrap.cs`; `MASK/barren/patch/`:
`WORLD.CS`, `Teletrap.cs`, `Elevator.cs`, `portalt6.CS`;
`MASK/data/Barren/English/5000.MSG`, `A3UW0000.191`, `S3UW0000.191`;
`MASK/data/Daventry/English/1000.MSG`). **Not tested** by hand in the
running original game.

Answers **Q223**.

## Purpose

Describes what happens when Connor first enters the Barren Region — in
particular how `Teletrap.cs` triggers Connor's opening remark through the
hardcoded `KQCueEvent 3456` handler — and catalogues every hardcoded
`KQCueEvent` number handled by `KQConner`.

## Rules

### Barren region startup sequence

1. **`WORLD.CS` (`Init` and `Load`):**
   - `Init` sets sky background `14`, `KQWorld::MaxMonsters` to `6`,
     `KQWorld::FastPoisonTime` to `0`, `KQWorld::PoisonTime` to `5`, and
     uses `barren.ppl` for object, Connor, terrain, interior, and loading
     palettes.
   - `Load` enables shadows (`allowShadows 1`), runs `newWorld.cs`, blacks
     out and selects the gameplay screen, loads `barren.ppl`, sets the haze
     colour to `(30, 0, 0)`, and — if Connor's `UsedElevator` flag is `1`
     (returning from Ice World via the elevator) — clears `UsedElevator` to
     `0` and plays `invisible` on `elevator`.
2. **`newWorld.cs` and `WorldVar.cs`:**
   - Applies combat level `1`, runs `WorldVar.cs` (which initializes
     `Barren::Been::Here` to `0` and `Barren::Elevator::On` to `0`), loads
     terrain, spawns Connor at `(182,971, 95,489, 1,867)` facing `0`,
     loads the follow camera, world inventory, permanent world, map
     (`barrmap.kq`), monsters, puzzles, `Teletrap.kq` (`GnomeTeleport`),
     music, preloads nearby models, and sets the camera to follow Connor.
3. **`GnomeTeleport` trap (`Teletrap.kq` / `Teletrap.cs`):**
   - `GnomeTeleport` is a `KQTrap` at `(183,000, 95,500, 1,450)` with box
     `[-500..500, -500..500, 0..500]` (`colliderMask=4`, `keepOnGround=0`),
     enclosing Connor's arrival point.
   - When Connor enters `GnomeTeleport`, `Teletrap.cs` runs `On Connor`:
     - In the official 1.03 patch (`MASK/barren/patch/Teletrap.cs`), it
       first resets `Barren::Elevator::On` to `0` (stock `Teletrap.cs` in
       `kq.vol` omits this line).
     - Calls `onTeleport`.
     - If `Barren::Been::Here == 0`, it queues
       `sendEvent 2 Connor KQCueEvent 3456` and sets
       `Barren::Been::Here` to `1`.

### `KQConner` handling of `KQCueEvent 3456` (Q223 a)

4. When `Connor` receives `KQCueEvent 3456`, the cue handler unconditionally
   triggers Connor's normal speech routine with:
   - **Message file:** `5000` (`5000.MSG`)
   - **Tuple:** noun `0`, verb `0`, case `45`, first sequence `1`, last
     sequence `0` (all consecutive sequences from `1` onward)
   - **Turn / delay:** none (no listener turn, queued immediately)
   - **Sound ducking:** normal fade (`nofade` off)
5. This is **identical** in effect to running
   `KQMonster::speak Connor Connor 5000 0 0 45 1 0`.
6. The handler checks **nothing** before calling speech: it does not test
   `handsOff`, `KQWorld::Name`, `Barren::Been::Here`, or Connor's movement
   state, and it performs no other side effect. The only built-in gate is
   the speech routine's own standard rule (`talking.md` rule 8): a speak
   call is ignored if Connor is currently in the `Talk` (conversation)
   state. Normal speech-queue deduplication (`talking.md` rule 9) also
   applies.
7. In `MASK/data/Barren/English/5000.MSG`, entry `(0, 0, 45, 1)` belongs to
   talker `4` (`CONNOR`), uses voice file `A3UW0000.191` and lip-sync file
   `S3UW0000.191`, and carries the text:
   `([#]ALMOST IN HORROR) Alas! In what scorching land have I found myself?`
   (shown with the stage direction stripped and the `[#]` no-stop mark set).

### Complete list of hardcoded `KQCueEvent` numbers on `KQConner` (Q223 b)

8. `KQConner` has its own cue-event handler that **replaces** the base
   `KQObject` cue handler (it does not chain to the base handler, so base
   cues `500` and `3333` and script `Cue` dispatch do not run on `Connor`).
9. Every hardcoded `KQCueEvent` number recognised by `KQConner` is listed
   below:

| Cue number | Trigger / source | What `KQConner` does |
| --- | --- | --- |
| `100` | Internal (automatic turn / movement freeze) | If `info2` is non-zero and `<=` Connor's pending turn/freeze counter, toggles his mover freeze as flagged, notifies the current state, and clears the counter. |
| `101` | Internal (`walkTo` / `runTo` arrival) | Clears the scripted walk/run flag and counter, resumes `Move` if flagged, and sends the stored arrival `KQCueEvent` to the named recipient object if one was registered. |
| `151` | Internal (`pointAndCue` / turn arrival) | If a turn-completion callback is armed, sends the stored `KQCueEvent` to the named recipient object and clears the callback. |
| `201` | Internal / `.anm` cue (rope & animation forwarder) | In `Rope` state, forwards to the rope state's cue handler (`ropeandhook.md`); otherwise forwards a cue if a cue-forward target is active. |
| `300` | Internal (`EndLoop`) | Calls the current Connor state's end-of-movement handler. |
| `400` | Internal (Azriel's Hammer throw) | In `ThrowHammer` state, runs the hammer release/catch step (`azriel-hammer.md`). |
| `600` | Internal (ranged-attack movement unfreeze failsafe) | Scheduled at `0.98 × attackDelay` after firing a ranged weapon; if Connor's mover is still frozen and `currentTime >= nextAttackTime + 0.98 × attackDelay`, unfreezes his mover. |
| `700` | Internal (Yes/No popup result) | Forwards `info2` (`1` = Yes, `2` = No) to the current state's popup handler (`world-change.md`). |
| `800` | Internal (poison hurt-sound cooldown) | Re-enables Connor's poison hurt sound (`poison1.aud`–`poison3.aud`) and advances the sound index `1 → 2 → 3 → 1`. |
| `1111` | Demo / automation script | Moves the OS mouse cursor to `(info2 / 1000, info2 % 1000)`. |
| `1112` | Demo / automation script | Posts a synthetic keyboard event with key code `info2` to the game/GUI manager. |
| `1113` | Demo / automation script | Uses the cue's string argument: `"none"` (case-insensitive) clears the held cursor item and restores the default cursor; otherwise looks up the named `KQInventoryItem` and puts it on the cursor. |
| `2222` | Internal (conversation camera cut) | Sent by the talker when a line has a `[n]` camera tag; in `Talk` state, switches the camera to index `info2` from `<partner>Info` (`conversation.md`). |
| `2300` | Internal / scripts (help popups) | Shows help popup `info2` if Connor is in `Wait` or `Move`, not `handsOff`, not talking, and at least `3.0 s` after the last help popup; otherwise defers by `1.0 s` (or `3.0 s` if already queued) (`help.md`). |
| `2301` | Game startup (non-demo) | Only runs when `KQGame::Demo` is `0`. If `KQWorld::Name` is `"Daventry"` (case-insensitive), makes Connor speak `(1000, 0, 0, 62, 1, 1)` (`"Whence came these foul creatures? This is madness!"`, no turn, normal fade). In any world, schedules `KQCueEvent 2300 137` after `6.0 s` and `KQCueEvent 2300 149` after `9.0 s`. |
| `3456` | `Barren` `Teletrap.cs` | Unconditionally makes Connor speak `(5000, 0, 0, 45, 1, 0)` (no turn, normal fade). |
| `9876` | Internal (death / game over) | Scheduled `3.0 s` after Connor's death finishes when `KQConner::reincarnate` is `0`; if still in `Die` state, turns off `handsOff`, hides gameplay panels, and opens the death/game-over menu. |
| `9877` | Script / cleanup | Searches for objects named `orbit4` through `orbit12` and deletes any that exist. |

10. Any other `KQCueEvent` number sent to `Connor` is silently ignored.

## Numbers and units

| Quantity | Value | Source |
| --- | --- | --- |
| Barren Connor spawn | `(182,971, 95,489, 1,867)`, heading `0` | `Barren/newWorld.cs` (data) |
| `GnomeTeleport` trap | `(183,000, 95,500, 1,450)`, box `[-500..500, -500..500, 0..500]` | `Barren/Teletrap.kq` (data) |
| Delay before `Cue 3456` | `2.0 s` | `Barren/Teletrap.cs` (data) |
| `Cue 3456` speech tuple | `5000 / 0 / 0 / 45 / 1..0`, no turn, normal fade | traced in `Mask.exe` |
| `Cue 2301` help popup delays | `6.0 s` (`137`), `9.0 s` (`149`) | traced in `Mask.exe` |
| `Cue 2300` cooldown / retry | `3.0 s` cooldown / queued retry, `1.0 s` busy retry | traced in `Mask.exe` |
| `Cue 600` unfreeze threshold | `0.98 × attackDelay` | traced in `Mask.exe` |
| `Cue 9876` death menu delay | `3.0 s` | traced in `Mask.exe` |
| `Cue 9877` orbit range | `orbit4` through `orbit12` (inclusive) | traced in `Mask.exe` |

## Data used

- `MASK/data/Barren/kq.vol`: `newWorld.cs`, `WorldVar.cs`, `Teletrap.kq`,
  `Teletrap.cs`.
- `MASK/barren/patch/`: `WORLD.CS`, `Teletrap.cs` (overrides `kq.vol`),
  `Elevator.cs`, `portalt6.CS`.
- `MASK/data/Barren/English/`: `5000.MSG`, `A3UW0000.191`, `S3UW0000.191`.
- `MASK/data/Daventry/English/1000.MSG` (for `Cue 2301`'s Daventry line).

## Edge cases

- **Second visit or save reload:** `Teletrap.cs` sets `Barren::Been::Here 1`
  immediately when `GnomeTeleport` fires `On Connor`, so stepping onto the
  pad again or reloading a saved game made in Barren does not re-queue
  `KQCueEvent 3456`.
- **Entering a conversation within the 2-second delay:** because `Cue 3456`
  goes through the normal speech routine, if Connor were somehow already in
  the `Talk` state when `t + 2 s` arrives, the line would be skipped.
- **Outside Barren:** if a script or console command sends
  `KQCueEvent 3456` to `Connor` in another world, `KQConner` still attempts
  to speak `5000 / 0 / 0 / 45 / 1..0`; missing message file `5000.MSG`
  simply drops the line.

## Do not reproduce

- **Demo/automation cues `1111` and `1112`** warp the OS mouse cursor and
  inject synthetic OS/GUI keyboard events; no playable world script uses
  them and KQ8R does not need to reproduce OS cursor warping.

## How to check

- Start a fresh Barren visit (either via the Gnome-to-Barren portal or a
  fresh `--world Barren` launch where `Barren::Been::Here == 0`).
- Confirm in the logs that `GnomeTeleport` fires `Teletrap.cs` `On Connor`,
  sets `Barren::Been::Here = 1`, queues `KQCueEvent 3456` for `+2.0 s`, and
  two seconds later Connor speaks `5000/0/0/45/1` (`A3UW0000.191`:
  `"Alas! In what scorching land have I found myself?"`) with caption and
  mouth movement.
- Save and reload after arrival: confirm `Barren::Been::Here` remains `1`
  and the line does not replay.

## Open questions

- None for Barren startup or Q223.
