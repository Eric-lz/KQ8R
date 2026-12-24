# Temple 4 altar side flames (`altrfr.0..3` and `firetrap.0..3`)

Study session A, 2026-12-23. Sources: `Mask.exe` (traced, described here
in our own words), `temple4` data (`altar.cs`, `altrfire.kq`,
`firetrap.kq`, `firetrap.cs`), `GAME/patch/BOUNDS.KQ`, and the user's
checks in the running original game (2026-12-23). Answers
`QUESTIONS.md` Q216. Builds on `traps.md`, `water.md`, and
`connor-physics.md`.

## Purpose

During the Temple 4 altar finale, four animated flame walls (`altrfr.0`
through `altrfr.3`) block Connor like solid walls along the sides of the
arena. Four invisible trigger boxes (`firetrap.0` through `firetrap.3`)
sit at the exact same positions, angles, and horizontal footprints as
the flames; entering a trigger sets Connor on fire (`lightOnFire`),
which applies continuous fire damage using the liquid-damage rules
(`water.md` "Liquid damage").

## Rules

### Placement and matching shapes (data)

1. `altar.cs` spawns four paired flame walls and fire traps, all rotated
   by `dirZ = 1.57` radians (about 90°):

   | Pair | Position (x, y, z) | Rotation (dirX, dirY, dirZ) |
   | --- | --- | --- |
   | `altrfr.0` / `firetrap.0` | (97,300, 95,800, 5,950) | (0, 0, 1.57) |
   | `altrfr.1` / `firetrap.1` | (97,300, 100,100, 4,750) | (0, 0, 1.57) |
   | `altrfr.2` / `firetrap.2` | (102,700, 100,100, 4,750) | (0, 0, 1.57) |
   | `altrfr.3` / `firetrap.3` | (102,700, 95,800, 5,950) | (0, 0, 1.57) |

2. Each `altrfr` is a solid `KQAnimObject` (`colliderType = 8193`,
   which combines the solid world-object bit `1` with projectile
   pass-through bit `8192`). Its `BOUNDS.KQ` collision box
   (`altrfire.kqs`) is `(-2080, -340, 0)` to `(2020, 250, 2410)`.
3. Each `firetrap` is a `KQTrap` (`colliderMask = 4`, Connor only). Its
   box is `(-2080, -340, 0)` to `(2020, 250, 4410)` — identical in X and
   Y to the solid flame wall, and 2,000 units taller in Z.
4. `firetrap.cs` toggles Connor's burning flag (`KQObject::lightOnFire`):
   - `On` (first visitor) or `Cue 301` (additional visitor): turns it **on** (`1`).
   - `Off` (last visitor leaves) or `Cue 302` (another visitor leaves): turns it **off** (`0`).

### Rotated trap boxes (traced)

5. A `KQTrap` stores a full position-and-rotation transform. Its `.kq`
   file only sets `loc`, not angles, so traps placed from `.kq` alone
   start unrotated.
6. When a script spawns a trap with `loadKQ` and angles (9 words) or
   moves it with `move`, both the position **and** the 3×3 rotation
   are applied to the trap's transform.
7. Both the swept entry test (visitor ball stack moving into the trap)
   and the static overlap fallback used when checking whether a visitor
   is still inside transform the visitor's balls into the trap's **own
   rotated local space** before testing `BBMin..BBMax`. (See "Do not
   reproduce" for a bug in the quick centre-in-box check before that
   fallback.)

### How the trap fires despite the 25-unit wall pull-back (traced)

8. **Entry happens during the full intended sweep, before pull-back.**
   During Connor's horizontal across-pass, the collision system sweeps
   his balls along his **full intended move** (from his old position to
   his wanted position) and notifies **all** matching colliders whose
   paths intersect — both the solid flame `altrfr` and the non-solid
   trigger `firetrap`. The 25-unit pull-back applied when Connor reacts
   to hitting `altrfr` happens *after* that sweep has already notified
   `firetrap`. So pushing into the flame triggers `firetrap.cs On
   Connor` and turns `lightOnFire` on even though `altrfr` prevents
   Connor from ending the update inside the flame box.
9. **Staying active relies on the mover's commit threshold.** At the
   end of each update, Connor's mover only sends a "moved" notice to
   traps watching him if his committed position changed by at least
   **0.1 units** or his orientation changed by at least **0.0001
   radians**.
   - Once Connor is stopped right against the flame wall (at the
     25-unit pull-back limit, where the wall collision returns his old
     position with zero net displacement), pressing straight into the
     flame still runs his intended sweep into `firetrap`, firing `On
     Connor` and setting `lightOnFire` on.
   - Because his final committed position changed by less than 0.1 units
     and he did not turn, **no "moved" notice is sent** and `firetrap`
     never runs its leave test.
   - As a result, Connor stays on `firetrap`'s live visitor list with
     `lightOnFire` enabled even after releasing the movement keys and
     standing completely still, until he moves at least 0.1 units or
     turns at least 0.0001 radians away.

### Standing-still damage (traced, user-confirmed)

10. On every 1/15 s update, Connor (and every other active, ticking
    animated object or character) runs his post-move water/liquid/fire
    check unconditionally — even when he is standing still with zero
    displacement.
11. When `lightOnFire` is on (always-active group bit `0x1000`), the
    check treats the object as standing on poison + fire (`0x240`)
    regardless of the ground material underneath, applying Fire damage
    every update according to `KQWorld::PoisonTime` and Connor's level
    (`water.md` "Liquid damage" rules 1–4 and 7).

## Numbers and units

| What | Value | Source |
| --- | --- | --- |
| `altrfr` / `firetrap` horizontal box | `(-2080, -340)` to `(2020, 250)` | `BOUNDS.KQ` / `firetrap.kq` |
| `altrfr` / `firetrap` height (`Z`) | `0..2410` (`altrfr`), `0..4410` (`firetrap`) | `BOUNDS.KQ` / `firetrap.kq` |
| Rotation (`dirZ`) | `1.57` rad | `altar.cs` |
| Solid wall pull-back | `25` units | traced (`connor-physics.md`) |
| Trap leave-check commit threshold | position change ≥ `0.1` units, or orientation change ≥ `0.0001` rad | traced |
| `lightOnFire` liquid/fire flags | `0x240` (poison + fire) | traced (`water.md`) |
| Update rate | 15 updates/s | traced |

## Data used

- `temple4` `altar.cs` (spawns `altrfr.0..3` and `firetrap.0..3`).
- `temple4` `altrfire.kq` (`KQAnimObject`, `colliderType = 8193`).
- `temple4` `firetrap.kq` (`KQTrap`, `colliderMask = 4`, `script = firetrap.cs`).
- `temple4` `firetrap.cs` (`KQObject::lightOnFire`).
- `GAME/patch/BOUNDS.KQ` (`altrfire.kqs` box).

## Edge cases

- **Initial arrival with net move ≥ 0.1 units:** on the update Connor
  first reaches the flame wall from farther away, his displacement is
  usually ≥ 0.1 units, so the mover sends the "moved" notice at the end
  of that update. Outside the buggy unrotated band described below,
  `firetrap` sends `Off Connor` right after that update (he still took
  one tick of fire damage on the update if the timing aligned); pressing
  forward again from the 25-unit stop enters `firetrap` with zero net
  move and keeps him burning continuously.
- **Turning in place while burning against the flame:** rotating by at
  least 0.0001 radians triggers the "moved" notice, so `firetrap` runs
  its leave test and turns `lightOnFire` off if Connor is outside the
  trap box.

## Do not reproduce

- **Unrotated centre-in-box bug in trap stay/leave checks.** When a
  watching trap receives a "moved" notice, its quick first check tests
  whether the visitor's box centre lies inside `trap.loc + BBMin..BBMax`
  *without* rotating the trap's box (only the fallback overlap check
  applies rotation). For `firetrap.0..3` (`dirZ = 1.57`), that creates a
  phantom unrotated rectangle running ~2,020–2,080 units sideways into
  the arena along the middle 590-unit Y band of each flame (`Y` roughly
  `95,460–96,050` for `.0`/`.3` and `99,760–100,350` for `.1`/`.2`),
  keeping Connor burning far away from the flame wall.
  **What to do instead:** transform the visitor's box centre into the
  trap's rotated local space before comparing against `BBMin..BBMax`.

## How to check

- **Original game (user-checked 2026-12-23):**
  - Stand still in Swamp poison water: Connor continues to take damage.
  - Walk into one of Temple 4's side flames (`altrfr.0..3`): the flame
    blocks Connor like a wall and Connor takes continuous fire damage
    while pressed against or standing right next to it.
- **In our logs:**
  - Log `firetrap.0..3` spawn transform (position and `dirZ = 1.57`),
    swept entry (`On Connor`) during the across-pass before pull-back,
    whether a "moved" notice was suppressed by the `0.1` / `0.0001`
    commit threshold, `lightOnFire Connor 1/0`, and per-tick fire damage.
  - Confirm pressing into `altrfr.0` at the 25-unit stop enters
    `firetrap.0` (`On Connor`), does not fire `Off Connor` while net
    displacement stays `< 0.1` and heading delta stays `< 0.0001`, and
    deals fire damage on every update while standing still.
  - Confirm backing away or turning clears `firetrap.0` (`Off Connor`)
    and stops fire damage (without the phantom unrotated X band).

## Open questions

- None for `Q216`.
- Note: live confirmation in the original of the exact phantom unrotated
  Y band (when walking sideways away from a flame after arriving) was
  not performed; it is traced from the executable only.
