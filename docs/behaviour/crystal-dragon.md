# Crystal Dragon (`IceWorld`, `Dragon`)

Study session A, 2026-12-25. Traced in `Mask.exe` and cross-checked against
the IceWorld data files (`DragQeen.kq`, `DragQeen.anm`, `DragQeen.cs`,
`DragTrap.kq`, `DragTrap.cs`, `newWorld.cs`, `WorldVar.cs`, `TERRAIN.KQ`,
`BOUNDS.KQ`). **Not tested** by hand in the running original game.

Answers **Q221** and **Q222**.

## Purpose

Describes how IceWorld's Crystal Dragon (`Dragon`) behaves on world load,
during startup, when shown/hidden, when sleeping or waking, and how her
translucent model (`Translucency=200`) is rendered in the original engine.

## Rules

### Identity and class (Q221)

1. There is no special Crystal Dragon code or subclass in `Mask.exe`.
   `Dragon` is a plain `KQGeometryTalker`, which differs from `KQMonster`
   only in destructor cleanup and its lip-sync handler (whole-model mouth
   poses `ah`, `e`, `f`, `ih`, `m`, `r`, `rest`, `w` instead of face
   texture swaps; see `characters.md` rule 1 and rule 27).
2. `KQGeometryTalker` has no special rules for `Wait`, character start-up,
   `KQAnimPlayEvent`, or `currAnimName`.
3. `flags=32` in `DragQeen.kq` replaces the default character flags (`0x10`,
   which randomizes `Stop` start frame and speed). Bit `0x20` (`32`) only
   clears the object's terrain link when it is added to the world; it does
   not suppress `Wait`'s `Stop` request or protect `crysleep`.

### `isActive3D=1` typo and initial range

4. The base object property reader looks up **`active3DFlag`**, never
   **`isActive3D`**. The string `isActive3D` does not appear anywhere in
   `Mask.exe`, so `isActive3D=1` in `DragQeen.kq` is ignored.
5. `active3DFlag` starts at `0`, so the active-3D manager controls
   `Dragon` by distance from Connor using IceWorld's `visibleDistance`
   (`27,000`).
6. When `IceWorld` loads (`newWorld.cs`), Connor spawns at
   `(308,456, 304,807, 17,169)` and `Dragon` at
   `(331,557, 329,500, 23,500)` — about `34,402` units apart (minus her
   `BOUNDS.KQ` bounding-sphere radius of about `820` units, leaving
   about `33,582 >= 27,000`). Therefore `Dragon` starts **inactive**, and
   character start-up does not run at `t = 0`.
7. In addition, the object add routine only runs character start-up right
   away when purging is switched off (`doPurging 0`). Purging defaults to
   on (`1`) and no script turns it off, so start-up waits for either
   activation in range or the first movement request.

### What actually happens at `t = 0.2 s` (Q221)

8. `DragQeen.cs` `Init` checks `IceWorld::Crystal::Awake == 0` and sends
   `sendEvent 0.2 Dragon KQAnimPlayEvent crysleep`.
9. At `t = 0.2 s` on a **fresh** `IceWorld` load (no prior state saved):
   - Because `Dragon` has not started an animation yet, the
     `KQAnimPlayEvent` handler first runs character start-up.
   - Start-up begins `currAnimName` (`crysleep`, which repeats and can be
     cut short), sees that `Dragon` is still in "no state" and has no
     `Birth` movement in `DragQeen.anm`, and queues the transition to
     `Wait` at `currentTime + birthDelay` (`0.2 + 0.0 = 0.2 s`).
   - The `KQAnimPlayEvent` handler then starts `crysleep`.
   - Immediately afterward, in the **same** event-queue drain at
     `t = 0.2 s`, the queued `Wait` event fires.
   - Entering `Wait` from "no state" (not from `Birth`) requests `Stop`
     (`crystp1.kqs`). Because `crysleep` has `cut_short = 1`, `Stop`
     replaces `crysleep` immediately.
10. On a **saved-game reload** (`RestoreWorld`), `Dragon` is restored
    already in `Wait`. Start-up sees she is no longer in "no state" and
    skips queueing the `Wait` event, so `sendEvent 0.2 Dragon
    KQAnimPlayEvent crysleep` leaves her sleeping in `crysleep`.

### Visibility and sleeping/waking scripts

11. `DragTrap.kq` / `DragTrap.cs` hides `Dragon`, `crysdor1`–`crysdor6`,
    and `collider1`–`collider7` if `IceWorld::Queen::Met == 0`, and reveals
    them (while deleting `OpenDoor1`–`OpenDoor6` and adding the map icon)
    once `IceWorld::Queen::Met == 1`, setting it to `2`.
12. Waking and sleeping after load are driven by `DragQeen.cs`: giving
    `INVITEM_DragonKey` sets `IceWorld::Crystal::Awake 1` and plays
    `crywake`, whose `EndLoop` plays `stop` and starts the conversation.
    If the conversation exits (`TalkExit`) with
    `IceWorld::Crystal::DontSleep == 0`, the script plays `crygosl`, whose
    `EndLoop` sets `IceWorld::Crystal::Awake 0` and plays `crysleep`.
    (By then `Dragon` is already in `Wait`, so `crysleep` is not
    overwritten.)

### Translucent 3D model rendering (Q222)

13. `DragQeen.kq` sets `Translucency=200` (opacity `200 / 255`, about
    78%; see `objects.md` "See-through objects (Q14)").
14. Both original renderers keep **depth-buffer writes enabled** while
    drawing translucent (`translucency < 256`) 3D models, with **no**
    triangle or mesh-part sorting and **no** depth pre-pass:
    - **Glide:** Before drawing any 3D object groups, the scene renderer
      sets the depth compare function to less-or-equal and enables the
      depth mask (writes on). That is the only place in the game that
      calls the Glide depth-mask setting. When a model has translucency
      below `256`, the mesh renderer enables standard alpha blending
      (source alpha, one minus source alpha; destination/alpha factors
      one, one), applies the object's opacity (with distance fade past
      haze `0.5`), and submits each triangle straight through in mesh
      order with depth writes still on.
    - **Direct3D:** Polygons are split into two queues: opaque polygons
      (sorted by texture/state) and translucent polygons (flushed after
      all opaque polygons, in submission order without depth sorting).
      For translucent mesh polygons, Direct3D sets alpha blending
      (source alpha, inverse source alpha) and explicitly sets
      **depth-buffer writes on** (`TRUE`).

## Numbers and units

| Value | Meaning |
| --- | --- |
| `308,456, 304,807, 17,169` | Connor's starting position in `IceWorld` (`newWorld.cs`) |
| `331,557, 329,500, 23,500` | `Dragon` starting position in `DragQeen.kq` |
| `~34,402` | Straight-line distance between Connor and `Dragon` at load |
| `(-250, -250, 0)..(910, 260, 1,050)` | `Dragon` box in `BOUNDS.KQ` (sphere radius `~820`) |
| `27,000` | `IceWorld` `visibleDistance` (`TERRAIN.KQ`) |
| `0.0 s` | Default `birthDelay` for characters (not set in `DragQeen.kq`) |
| `0.2 s` | Delay of `DragQeen.cs` `Init`'s `KQAnimPlayEvent crysleep` |
| `flags=32` (`0x20`) | Clears terrain link only; turns off default `0x10` random `Stop` |
| `Translucency=200` | Opacity `200 / 255` (≈ 78.4%) |

## Data used

- `IceWorld/kq.vol`: `DragQeen.kq`, `DragQeen.anm`, `DragQeen.cs`,
  `DragTrap.kq`, `DragTrap.cs`, `newWorld.cs`, `WorldVar.cs`
- `IceWorld` `TERRAIN.KQ`: `visibleDistance=27000`
- `GAME/patch/BOUNDS.KQ`: `Dragon` collision/visibility box
- `DragQeen.anm` movements referenced here: `crysleep` (`crysleep.kqs`,
  repeat `1`, cut_short `1`), `crywake` (`crywake.kqs`, repeat `0`,
  cut_short `0`), `crygosl` (`crysgosl.kqs`, repeat `0`, cut_short `0`),
  `stop` (`crystp1.kqs`, repeat `1`, cut_short `1`)

## Edge cases

- **Fresh load vs saved-game reload:** On a fresh load, `Dragon` is in "no
  state" when the `t = 0.2 s` `KQAnimPlayEvent crysleep` arrives, so
  start-up queues `Wait` for `t = 0.2 s` and `Wait` immediately replaces
  `crysleep` with `Stop` (`crystp1.kqs`). On a saved-game reload,
  `Dragon` is already in `Wait`, so `crysleep` stays playing.
- **No `Birth` movement:** `DragQeen.anm` has no `Birth` entry, so
  start-up always transitions to `Wait` rather than `Birth`.
- **Self-overlapping translucent models:** With depth writes on and no
  sorting, closer triangles written first reject farther triangles behind
  them so back parts never draw over front parts; however, if a farther
  triangle is submitted before a closer triangle of the same model, the
  farther triangle blends over the background and the closer triangle
  then blends over that (order-dependent double-blending, not back-over-front
  overwrite).

## Do not reproduce

- **Q221 original bug (`isActive3D=1` typo / fresh-load wake-up):** On a
  fresh `IceWorld` load without saving and reloading, `Mask.exe` itself
  overwrites `crysleep` with `Stop` (`crystp1.kqs`) at `t = 0.2 s`
  because `DragQeen.kq` wrote `isActive3D=1` instead of `active3DFlag=1`.
  To match the designer's intended sleeping pose in KQ8R, pick one of:
  1. Treat `isActive3D=1` as `active3DFlag=1` (keeps `Dragon` active at
     `t = 0`, so start-up and `Wait` finish before `t = 0.2 s` and the
     `KQAnimPlayEvent crysleep` at `0.2 s` sticks — note that this may
     affect other `.kq` files that also wrote `isActive3D=1`).
  2. Do not let `Wait`'s initial `Stop` overwrite a non-`Stop`
     `currAnimName` (narrower change, avoids altering active-range
     behaviour of other objects, but differs from `Mask.exe` if any other
     character relies on `Wait` overriding a non-`Stop` `currAnimName`).
- **Q222 translucent depth handling:** Do not leave depth writes off
  without sorting on translucent 3D models (`translucency < 256`), because
  back parts then draw over front parts. Keeping depth writes enabled
  matches the original Glide and Direct3D renderers; adding a depth
  pre-pass before the alpha-blended pass is a clean improvement that
  prevents back-over-front artifacts *and* eliminates order-dependent
  double-blending within the same model.

## How to check

*All findings above were traced in `Mask.exe`; **not tested** by hand in
the running original game.*

- In `IceWorld` data files, verify `DragQeen.kq` has `isActive3D=1` (not
  `active3DFlag=1`), `flags=32`, `currAnimName=crysleep`,
  `Translucency=200`, and no `birthDelay`.
- Verify `Dragon`'s starting distance from Connor in `newWorld.cs` is
  about `34,402` (`> 27,000` `visibleDistance`).
- In the original game, compare visiting the Crystal Dragon's room on a
  fresh `IceWorld` load vs after saving and reloading in `IceWorld` to
  confirm whether she sits up (`crystp1.kqs`) on a fresh load and sleeps
  (`crysleep.kqs`) after a reload.
- In the original game, observe `Dragon` from different angles to confirm
  front parts occlude back parts with no back-over-front sorting glitch.

## Open questions

None for `Q221` or `Q222`. Note that how many other `.kq` files use the
misspelled key `isActive3D=1` was not surveyed here.
