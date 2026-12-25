# Wandering Spirits (Dead City)

Study session A, 2026-12-23. Traced in `Mask.exe` and verified against
Dead City's game files (`MASK/data/DeadCity/kq.vol`,
`MASK/data/DeadCity/KQ/Terrain/terrain.kq`, `MASK/GAME/Kq/Monstats.mtl`,
`MASK/GAME/patch/BOUNDS.KQ`). Live original game behaviour was **not
checked** by hand. Answers `Q217` in `docs/behaviour/QUESTIONS.md` and
completes the shapeless-character note in `character-movement.md` rule 28.

## Purpose

How Dead City's wandering spirits (`spirit1`–`spirit4` and `spiritW`)
wake from `Unborn`, glide through walls and terrain toward their home
points, and hurt Connor when flying near him — without a collision shape,
script, or animation `Do` cue.

Builds on: `characters.md` (states, `BOUNDS.KQ` lookup, near/far/off),
`character-movement.md` (sight check, active list, `goHome`, going home),
`fighting.md` (stats, combat level, receiving a `Normal` hit), and
`objects.md` (`translucency`, animation frame steps). (Dead City's
separate altar-room spirit traps `KQSpiriTrap` `spirtp1`–`spirtp4` are
covered in `traps.md`.)

## Rules

### 1. Why wandering spirits have no collision shape

1. **Shapeless by case-sensitive `BOUNDS.KQ` miss** (traced and data).
   Like every `KQMonster` (`characters.md` rule 9, `Q211`), each spirit
   looks up a collision box in `BOUNDS.KQ` using exact, case-sensitive
   matching in order: its monster type (`spirit`), its object name
   (`spirit1`–`spirit4`, `spiritW`), and its starting shape filename
   (`spiritfl.KQS`, uppercase `.KQS` in `spirit.anm`). `BOUNDS.KQ` only
   contains lowercase `spirit.kqs`, `spiritbr.kqs`, and `spiritfl.kqs`,
   so all three lookups miss and the spirit has **no collision shape**.
2. **Consequences of having no collision shape** (traced):
   - **Sight eye height**: because no box top exists to overwrite it, the
     spirit's sight-check eye stays at the built-in default **1,000 units**
     above its feet (`character-movement.md` rule 20).
   - **Near/far sphere**: falls back to center `(0, 0, 0)` and radius
     **1.0** (around its own position).
   - **Special shapeless-character paths**: the engine explicitly branches
     on "no collision shape" in four places: `KQMonster::goHome`, alarm
     handling, rising from `Unborn` into `Wait`, going-home proximity
     zapping in `Move`, and deactivating off-range while going home (rules
     3–9 below). There is no special check for the name or type `spirit`;
     all wandering-spirit behaviour is driven by having no collision shape.

### 2. Waking from `Unborn` (`goHome` and `sptrap01`/`sptrap02`)

3. **Starting state** (traced and data). Because `spirit.anm` includes a
   `birth` movement (`spiritbr.KQS`), all five spirits start in
   **`Unborn`** (hidden, not drawn) at Dead City's map corners.
4. **Waking via `KQMonster::goHome <name>` (crate break: `boxsmspx.cs`)**
   (traced). When `KQMonster::goHome <name>` (or `goHome <name> 1`) runs
   on a character with **no collision shape**:
   - First, it calls the character's alarm handler. For a shapeless
     character, the alarm handler does **not** set Connor as its target
     and does **not** add it to the active monster list (`KQWorld::MaxMonsters`
     is unaffected). Instead, if the character is currently in `Unborn`,
     it schedules a state change to **`Wait`** after `birthDelay` seconds
     (`0.0 s` for spirits, so immediately on the next event pump) and
     clears its reaction delay. (If the spirit is already awake, the alarm
     handler only clears the reaction delay.)
   - Next, `goHome` sets the forced-go-home flag (`mustGoHome = true`) and
     runs the go-home helper: clears any target, sets `goingHome = true`,
     checks if the character is already within 100 units in X and Y of
     home (if so, clears `goingHome` and switches to `Wait`), and
     otherwise starts turning toward the home point at `3.5 rad/s`.
   - `KQMonster::goHome <name> 0` only clears `mustGoHome = false` and
     does not wake an `Unborn` character.
5. **Entering `Wait` from `Unborn` without a collision shape** (traced).
   When a shapeless character enters `Wait` from `Unborn`, it skips the
   usual check that waits for Connor to step away from its collision
   radius. It immediately plays **`birth`** (`spiritbr.KQS`, 20 frames /
   `1.333 s`, non-interruptible, no root movement) and **unhides** itself.
   Because `monUseGravity=0`, gravity remains off.
6. **Starting the flight home (`Wait` → `Move`)** (traced). On the next
   update in `Wait`, because `goingHome` is true (checked before the
   active-list check) and `chaseRadius > 0` (`6,000`), the spirit selects
   its fast movement (`run`, which falls back to **`walk`** because
   `spirit.anm` has no `run`) and switches to **`Move`**. Because `birth`
   cannot be cut short, `walk` (`spiritfl.KQS`) waits for `birth` to
   finish while the spirit steers toward home on the spot at `3.5 rad/s`.
   Once `birth` finishes, `walk` loops continuously.
7. **Waking without `goHome` (`sptrap01.cs` and `sptrap02.cs`)** (traced
   and data). Both traps teleport a spirit (`spirit4` or `spirit1`) to
   `5,657` units from the trap (`(∓4,000, +4,000, 0)`, heading `0`,
   height `889`) without calling `goHome`, and disable both traps.
   - Because `5,657` is within Dead City's near range (`11,880`) and within
     the spirit's `alarmRadius` (`30,000`, inherited from `Monstats.mtl`
     via `@` in `monsters.kq`, overriding `spirit.kq`'s `alarmRadius=0`),
     as soon as its 1-second sight check sees Connor, `Unborn` adds it to
     the **active list**, calls the shapeless alarm handler (queuing
     `Wait` immediately, with no target), and spreads the alarm.
   - **Emerging from the terrain wall in `Unborn` (traced 2026-12-24,
     `Q218`):** `sptrap01.cs` places `spirit4` inside the terrain wall
     with heading `0`. Because `Unborn` does **not** pause animation
     playback or skip the per-tick animated-object mover update
     (`characters.md` rule 16), `spirit4` advances its starting `stop`
     movement (`spiritfl.KQS`) and applies its root-motion steps every
     1/15 s tick while still hidden in `Unborn`, gliding straight south
     out of the terrain wall. Once its eye (`z + 1,000`) clears the
     terrain wall, its 1-second sight ray (which blocks rays crossing the
     terrain surface from below just as from above, with no special case
     for shapeless characters) sees Connor and wakes it into `Wait`.
   - In `Wait`, it plays `birth` and unhides. If `goingHome` is false
     (e.g., no crate has been broken yet):
     - While `mustGoHome` is false and it can see Connor within `30,000`
       units, `Wait` repeatedly invokes the shapeless alarm handler (a
       no-op once out of `Unborn`) and returns without switching to
       `Move`; after `birth` ends, `Wait` loops `stop` (`spiritfl.KQS`),
       gliding straight along its heading. If it loses line of sight to
       Connor, `Wait` switches to `Move` and patrols its `monsters.kq`
       points (without `goingHome`, so it does **not** zap Connor).
     - If `mustGoHome` was left true from an earlier crate break (and
       `goingHome` was cleared when it went off-range), `Wait` skips both
       alarm and wandering and stays in `Wait` looping `stop`.
   - If the spirit was already flying home (`goingHome` true) when the
     trap moved it, it keeps flying from its new position toward its
     existing home point and can zap Connor along the way.

### 3. Zapping Connor (proximity damage in `Move`)

8. **When and how a wandering spirit hurts Connor** (traced). In `Move`,
   while the spirit has no target and is in the **going-home branch**
   (`goingHome` is true or `mustGoHome` is true — regardless of whether
   `mustGoHome` blocks normal re-alarming):
   - Every update, if the spirit **can see Connor** (standard 1-second
     line-of-sight check from `spirit.z + 1,000` to `connor.z + 1,250`,
     blocked by terrain, buildings, and plain objects), **3D distance
     between their positions is strictly less than `attackDist`** (`750`
     units), the spirit has **no collision shape**, and **current game
     time ≥ `nextAttackTime`**:
     - It sends an immediate **`Normal` attack hit** to Connor:
       - **Raw damage**: the spirit's **hand damage** stat (`20` at combat
         level `1.0`, `13` at `0.66`, `30` at `1.5`, from `Monstats.mtl`
         `Damage=20` scaled by combat level and truncated).
       - **Hit kind**: `Normal` (0).
       - **Forced react**: off (`mustReact = 0`).
       - **Attacker**: the terrain/environment object (not the spirit
         itself), so Connor applies his normal protection, damage roll,
         flinch/react rules, and hurt sound (`fighting.md` rules 17–24)
         with no monster-specific damage-spread override.
     - It sets **`nextAttackTime = currentTime + attackDelay`**. Because
       `nextAttackTime` starts at `0.0`, the first zap fires immediately
       on contact; subsequent zaps repeat at most once per `attackDelay`
       while Connor stays in sight and within `750` units.
   - The spirit does **not** stop moving, does **not** play its `attack`
     movement, and does **not** turn toward Connor when zapping.
   - Zapping only runs in `Move`'s going-home branch; a spirit in `Wait`
     or patrolling without `goingHome`/`mustGoHome` never zaps Connor.

### 4. Flight motion, height, range, and lifecycle

9. **Flight motion and constant height** (traced and data).
   - Spirits use the ordinary animated-object movement path (no
     `flyingObject` mover and no special movement code). Movement comes
     solely from the current `.kqs` animation's frame steps, rotated by
     the spirit's heading as it steers toward home at `3.5 rad/s`.
   - Because `spirit.kq` sets `useGravity=0`, `monUseGravity=0`,
     `keepOnGround=0`, and `colliderMask=0`, and because the spirit has
     no collision shape, all three mover sweeps (up, across, down) return
     "no hit" immediately (skipping buildings, objects, Connor, and
     terrain) and the ground-snap step is skipped.
   - Consequently, a wandering spirit **passes straight through all walls,
     buildings, objects, terrain, and Connor**, keeping the exact `z`
     height it was placed at (the broken crate's ground height for
     `boxsmspx.cs`, or `889` for `sptrap01`/`sptrap02`, plus any vertical
     animation step).
10. **Draw distance (`tooFar=.99`), reaching home, and going off-range**
    (traced and data).
    - Dead City's `visibleDistance` is `12,000`. Because `spirit.kq` sets
      `tooFar = 0.99`, a spirit stays **near** (updating and moving) up to
      `11,880` units from Connor, freezes only in the narrow `11,880`–`12,000`
      **far** band, and goes **off** at `12,000`.
    - **Reaching home**: if a spirit gets within `100` units in X and `100`
      units in Y of its home point, `goingHome` and its hit count are
      cleared and it switches to `Wait` (where `stop` is also `spiritfl.KQS`).
    - **Going off-range (`≥ 12,000`)**:
      - If the spirit is **not** on the active monster list (the normal
        `boxsmspx.cs` wake-up path), deactivation cleanup does **not** run;
        the spirit simply stops updating and drawing in place (still in
        `Move` with `goingHome` true) until Connor comes within `12,000`
        again or breaks another `boxsmsp` crate.
      - If the spirit **is** on the active list (e.g., woken by `sptrap01`
        / `sptrap02`), going off-range removes it from the active list. If
        `goingHome` is true, because it has **no collision shape**, it
        immediately switches back to **`Unborn`** (hidden), snaps to its
        home point (`z = -1` resolved to floor height), and clears
        `goingHome = false` (leaving `mustGoHome` unchanged). If
        `goingHome` is false, it only snaps home if Connor is beyond
        `2 × alarmRadius` (`60,000`, never true at `12,000`) and switches
        `Move` → `Wait`.
    - **Breaking another crate later**: `boxsmspx.cs` reuses the same four
      instances (`spirit1`–`spirit4`), teleporting them to the new crate,
      assigning their four home points again, and calling `goHome` (waking
      any that returned to `Unborn`, or redirecting any that were still in
      `Move` or `Wait`).
11. **`spiritW`** (data). `DeadCity/monsters.kq` defines a fifth spirit,
    `spiritW`, at `(0, 255,000, -1)` patrolling to `(255,000, 128,000, -1)`.
    No Dead City script references `spiritW`; it remains `Unborn` and
    hidden unless Connor walks within `11,880` units of `(0, 255,000)`.

## Numbers and units

| Quantity | Value | Source |
| --- | --- | --- |
| Dead City `visibleDistance` | `12,000` units | data (`DeadCity/KQ/Terrain/terrain.kq`) |
| `tooFar` / near limit | `0.99` (`11,880` units) | data (`spirit.kq`) |
| `translucency` | `125` (~49% opacity) | data (`spirit.kq`) |
| Eye height (no box) | `+1,000` units above feet | traced |
| Culling sphere fallback | center `(0, 0, 0)`, radius `1.0` | traced |
| `alarmRadius` | `30,000` units (`Monstats.mtl` via `@`, overrides `spirit.kq` `0`) | data |
| `homeRadius` / `chaseRadius` | `3,000` / `6,000` units | data (`Monstats.mtl`) |
| `attackDist` (zap reach) | `750` units (3D distance) | traced & data (`Monstats.mtl`) |
| Raw zap damage (`Damage`) | `20` (combat level `0.66`: `13`, `1.0`: `20`, `1.5`: `30`) | traced & data (`Monstats.mtl`) |
| Zap hit kind / `mustReact` | `Normal` (`0`) / `0` | traced |
| Zap cooldown (`attackDelay`) | `1.0 s` (`monsters.kq` overrides `Monstats.mtl` `0.5 s`); first zap at `0.0 s` | traced & data |
| `birthDelay` | `0.0 s` | data (`monsters.kq`) |
| `birth` (`spiritbr.KQS`) | 20 frames (`1.333 s`), play-once, non-interruptible | data (`spirit.anm`) |
| `walk`/`stop` (`spiritfl.KQS`) | 40 frames (`2.667 s`), looping, interruptible | data (`spirit.anm`) |
| Steering turn rate | `3.5 rad/s` | traced |
| Home arrival radius | `< 100` in X and `< 100` in Y | traced |

## Data used

- `MASK/data/DeadCity/kq.vol`: `spirit.kq`, `spirit.anm`, `monsters.kq`
  (`monster137`–`monster141`), `boxsmsp.kq`, `boxsmsp.cs`, `boxsmspx.kq`,
  `boxsmspx.cs`, `sptrap01.kq`, `sptrap01.cs`, `sptrap02.kq`,
  `sptrap02.cs`. (Also `spirit2.kq` / `spirit2.anm`, unused by any
  monster-list entry or script.)
- `MASK/data/DeadCity/resource.vol`: `spiritfl.kqs`, `spiritbr.kqs`.
- `MASK/data/DeadCity/KQ/Terrain/terrain.kq`: `visibleDistance=12000`.
- `MASK/GAME/Kq/Monstats.mtl`: `type19` (`spirit`).
- `MASK/GAME/patch/BOUNDS.KQ`: `spirit.kqs`, `spiritbr.kqs`, `spiritfl.kqs`
  (lowercase — missed by `spiritfl.KQS`).

## Edge cases

- **Active monster cap (`KQWorld::MaxMonsters = 6` in Dead City)**:
  spirits woken by `boxsmspx.cs` (`goHome`) never join the active list, so
  breaking a crate spawns all four spirits even when 6 other monsters are
  already active.
- **Line of sight required to zap**: a spirit passing through a wall does
  not zap Connor while the wall blocks the ray from `spirit.z + 1,000` to
  `connor.z + 1,250`, and sight only updates once per second (every 15th
  update).
- **Cannot be killed by normal melee/ranged hits**: with no collision
  shape and `Protect=100`, `Health=1000`, `Experience=0`, spirits are
  effectively invulnerable obstacles rather than fightable enemies.
- **Stuck check**: `Move` still runs the standard stuck check (1 s after
  `walk` starts, then every 0.5 s, threshold `< 200` units). As long as
  `spiritfl.KQS` advances the spirit by ≥ 200 units per 0.5 s, it never
  triggers.

## Do not reproduce

- None identified beyond the general non-reproductions in `characters.md`
  and `character-movement.md`. (The case-sensitive `BOUNDS.KQ` miss for
  `spiritfl.KQS` is **load-bearing** here: giving `spirit1`–`spirit4` a
  collision shape would disable `goHome` waking, disable proximity
  zapping, and turn them into ordinary melee fighters with no `Do` cue.)

## How to check

1. In Dead City, break any `boxsmsp` crate (`crate.02`, `crate.07`,
   `crate.08`, `crate.19`, `crate.21` in `newworld.cs`). Log `spirit1`–
   `spirit4`: all four should move to the crate, wake from `Unborn` to
   `Wait` → `Move`, play `birth` (`1.333 s`) while unhiding, then loop
   `walk` (`spiritfl.KQS`) flying straight through buildings toward their
   four home points at constant `z`, staying near up to `11,880` units.
2. Stand in the path of a flying spirit (within `750` units in 3D, with
   unobstructed line of sight): log a `Normal` hit on Connor with raw
   damage `20` (at combat level `1.0`), `mustReact = 0`, repeating no
   faster than once per `1.0 s` while the spirit keeps gliding past.
3. Break a second `boxsmsp` crate afterwards: the same four spirits should
   relocate to the new crate and fly out again.
4. Walk into `sptrap01` (`(135,840, 47,311, 889)`) or `sptrap02`
   (`(133,840, 47,311, 889)`): `spirit4` or `spirit1` should appear
   `5,657` units away at `z = 889`, wake from `Unborn` via sight/alarm
   onto the active list, play `birth`, and glide out.

## Open questions

- None for `Q217`. (The exact `spiritfl.kqs` sequence frame-step vectors
  vs. its `body` mesh-node translation were not inspected byte-for-byte
  in this session; session B can read them directly from
  `vol:DeadCity/resource/spiritfl.kqs` using `kq8-data`.)
