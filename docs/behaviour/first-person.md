# First-person camera and mode

Study session A, 2026-12-23. Traced in `Mask.exe` and cross-checked against
`MASK/GAME/Kq/` data files (`Connor.kq`, `connerFp.anm`, `conbsFp.anm`,
`Consbowfp.anm`). Extends `camera.md` "First person (F2)" and answers its
open question 5, as well as the untraced shadow detail in `characters.md`
rule 36.

## Purpose

Explain exactly how first-person mode (toggled by **F2** or forced by
`setFirstPerson`) places and aims the camera, handles terrain slope tilt,
draws Connor's first-person arms and shadow, maps controls and combat
aiming, restricts toggling during specific states, and swaps animations
when toggled mid-movement.

## Units

- Game units (very likely millimetres; see `connor-movement.md`).
- Angles in radians. Negative tilt looks **down**; positive tilt looks
  **up**.
- "Per update" means per 15 Hz game update (`KQGame::FPSLimit 15`).
- Mouse values are fractions of the game window's width (horizontal) or
  height (vertical), as in `camera.md` "Swinging and zooming with the
  mouse".

## Rules

### 1. Eye placement and bobbing

1. When entering first person, the camera saves the active third-person
   offset and rotation, switches to following Connor, and sets a fixed
   local camera offset of **(0, +50, +1,200)** in Connor's own space:
   - **X = 0** (centred left/right);
   - **Y = +50** (50 units **behind** Connor's centre, because Connor
     faces along his local **−Y** axis);
   - **Z = +1,200** (1,200 units above Connor's feet).
2. Each first-person camera update rotates that local offset by Connor's
   current orientation matrix and adds Connor's mover position to get the
   camera's world position.
3. Running bank/lean is **disabled** in first person (even when
   `allowLeaning` is on), so Connor's orientation matrix contains yaw
   only (no sideways roll).
4. There is **no synthetic head-bob** during walking, running, wading, or
   jumping. The camera moves vertically only when Connor's mover moves
   vertically (steps, terrain slopes, jumps, falls, wading). Visual bob
   comes solely from the first-person arm animations.
5. Leaving first person restores the saved third-person camera offset and
   rotation, then runs one normal follow-camera update.

### 2. Orientation, tilt defaults, and slope tilt

1. **Entering first person** sets the camera's player rotation to:
   - **tilt (pitch):** **−0.175 rad** (about 10° down);
   - **roll:** **0 rad**;
   - **base yaw offset:** **+3.14 rad** (rotates the camera's +Y look
     axis round to match Connor's −Y forward axis).
2. **Tilt limits:** the camera's player tilt is clamped to
   **[−0.54, +1.57] rad** (about −31° down to +90° straight up).
3. **Two different "default" tilts in the original:**
   - Entering first person and the end of `KQCamera::shake` set player
     tilt to **−0.175 rad**.
   - The camera's stored default tilt remains **−0.2 rad** (about 11.5°
     down), so pressing **Home** or moving horizontally by more than
     **10 units** (`|Δx| + |Δy| > 10`) while not tilting with the mouse
     snaps player tilt to **−0.2 rad**.
4. **Slope tilt** is recomputed on every first-person camera update with
   **no smoothing or easing** (see "Do not reproduce" for the original's
   clamp-sign quirk):
   - **Airborne grace counter:** if Connor is **not** on the ground, an
     off-ground counter increments by 1 each update:
     - for counts **1, 2, and 3**, the previous slope-tilt angle is kept;
     - at count **4 and above**, slope tilt becomes **0**.
   - **On the ground:** the off-ground counter resets to **0**. Let
     `n = (nx, ny, nz)` be the unit ground normal under Connor from his
     mover, and let `v` be the unit horizontal (XY) projection of `n`.
     Let `f` be Connor's local backward horizontal vector `(0, +1, 0)`
     rotated by Connor's yaw. Then:
     - `α = acos(clamp(f · v, −1, 1))`, in `[0, π]`;
     - directional weight `w = (π/2 − α) × (2 / π)`, which is **+1**
       facing directly along one slope direction, **0** facing sideways
       across the slope, and **−1** facing the opposite slope direction;
     - slope magnitude `m = asin(−(nx² + ny²) / nz)` (see "Edge cases"
       for flat ground and steep slopes);
     - raw slope tilt `s = w × m`.
   - **How slope tilt combines with camera rotation:** the camera builds
     one rotation matrix from `(player_tilt, 0, 3.14)` and a second from
     `(s, 0, connor_yaw)`, then multiplies them. Because the first
     rotation includes the `3.14 rad` flip about Z, the second rotation's
     pitch `s` is negated relative to the player's view axis. The
     effective pitch is therefore **`player_tilt − s`** (looking uphill
     pitches the view up; looking downhill pitches it down; standing
     sideways across a slope gives 0).
   - Note that slope tilt uses the mover's ground normal from the last
     step/floor contact directly, so a sudden change in triangle slope
     changes the camera angle on the next update immediately.

### 3. First-person arm rendering and Connor's shadow

1. **No separate viewmodel object:** Connor's own animated object is
   reused. Toggling into first person switches his active animation list
   to the matching first-person list (`FpAnimList`, `ShortFpAnimList`,
   or `LongFpAnimList` from `GAME/Kq/Connor.kq`) and his skin list to
   `ConnerFpSkinList` (`armcon*.bmp`).
2. **Placement and rotation of the arm models:** because the arms are
   Connor's own model, they are placed at **Connor's world position** and
   rotated by **Connor's yaw only** (no running roll, since banking is
   disabled). They do **not** pitch up or down with the player's camera
   tilt or with terrain slope tilt.
3. **Depth buffer and near plane:** the first-person arm models do
   **not** use a separate overlay pass, depth clear, or custom near-plane
   override. The camera keeps its standard near plane of **1.0 unit**.
   In normal play, Connor's collision radius (200) plus pull-back (25)
   plus the camera's backward local offset (50) keep walls roughly 275
   units or more in front of the eye, while the arm models sit right in
   front of him.
4. **Connor's shadow:** entering first person sets Connor's `shadowMask`
   to **0**, so **no shadow is drawn for Connor** while in first person
   (this answers the untraced point in `characters.md` rule 36). Leaving
   first person restores his `shadowMask` to **1**.

### 4. Controls and combat / aiming

1. **Right-mouse drag:**
   - **Vertical movement** tilts the view:
     `player_tilt -= 0.1 × ΔmouseY × 10` (i.e. **−1.0 × ΔmouseY** per
     window-height unit).
   - **Horizontal movement** is completely ignored in first person — it
     neither swings the camera nor turns Connor.
   - As in third person, the first update after pressing the right mouse
     button produces zero delta, and releasing clears the stored mouse
     values.
2. **Page Up / Page Down:** always tilt the view at
   `0.1 × 3 × 0.05 =` **±0.015 rad per update** (**0.225 rad/s** at
   15 Hz), even if fixed-distance mode (**F11**) is active.
3. **Home (`ResetX`):** resets player tilt to the stored default
   (**−0.2 rad**) and updates the camera immediately.
4. **Turning Connor:** performed only with Connor's normal turn keys
   (left/right), just as in third person.
5. **Combat and aiming differences from third person:**
   - **Melee click on an attackable target:** attacks immediately in
     Connor's current facing **without** turning him toward the target.
     (Clicking empty ground or a building with a melee weapon ready still
     turns Connor toward the clicked point.)
   - **Ranged weapon click / shot:** fires immediately in Connor's
     current facing without turning him toward the target.
   - **Azriel's Hammer throw:** throws immediately without turning.
   - **Rock throw (clicking without walking up to an accepting plate):**
     throws without turning.
   - **Normal melee animation choice:** always plays **`Attack`** (never
     randomly switches to `AttackB`). Alt-attack still plays `Attack2`.
   - **Weapon swap with Shift held:** always plays **`away`** (never
     `away2`).
   - **Projectile spawn points:** identical to third person (uses
     Connor's `shootOffsets` table and weapon/throw model parts such as
     `arrow` or `rock`).

### 5. When F2 is blocked, what forces third person, and mid-movement switching

1. **Three gates checked when F2 is pressed:**
   - `handsOff` must be **0**;
   - animation hands-off (`animSetHandsOff`) must be **0**;
   - first-person switching must be allowed (`bCanChangeFPMode` nonzero).
   If `handsOff` or animation hands-off is nonzero, the toggle is
   rejected and the refusal/feedback helper is called. If only
   `bCanChangeFPMode` is 0, the press is silently ignored.
2. **Actions and states that force third person and block F2:**
   Each of these saves whether Connor was in first person, switches him
   to third person if needed, sets `bCanChangeFPMode` to 0, and (except
   for death/fatal falls) restores first person and re-enables F2 on exit:
   - **`setThirdPerson`** script command (cutscenes; see `camera.md`
     rule 7);
   - **`Talk`** (conversations; see `conversation.md`);
   - **`Climb` / `Rope`** (rope interactions and climbing; see
     `ropeandhook.md`);
   - **`Push`** (pushing blocks/objects) and Dead City's
     **`KQPaddleObject`** interaction;
   - **`ThrowRock`** (from entry until the throw finishes);
   - **Dead City `Tile` teleport sequence** (`teleportdown` → camera
     flight → `teleportup`; see `tile-puzzle.md` rule 13);
   - **Dead City `RiverControl` dip** (from start until done);
   - **Dead City Tower Skeleton** greeting and death scenes;
   - **Fatal fall** (drop > 3,840 units) and **`Die`** state (switches
     to third person with no restore).
   - Mirror case: **`setFirstPerson`** forces **first** person and blocks
     F2 until paired back (see `camera.md` rule 8).
3. **States that do NOT block F2:**
   - `Wait` (standing), `Move` (walking, running, wading);
   - non-fatal `Jump` and non-fatal `Fall`;
   - ordinary melee swings and ranged shots (when not locked by
     `handsOff`);
   - Dead City `Tile` stone-jumping outside the teleport sequence.
4. **Switching mid-movement (animation mapping):**
   When F2 switches mode, the game immediately:
   1. flips Connor's first-person flag and sets `shadowMask` (0 in FP,
      1 in 3P);
   2. switches the active `.anm` list to the FP or 3P list matching his
      current weapon mode (`0` hand, `1` ranged, `4` none);
   3. re-requests Connor's **current movement name** in the new `.anm`
      list starting at **phase 0** (if the new list lacks that name, it
      falls back to movement index **0** of the new list);
   4. reapplies Connor's current armour skin using `ConnerFpSkinList`
      (in FP) or `ConnerSkinList` (in 3P).

## Numbers and units

| Item | Value |
| --- | --- |
| First-person local offset | `(0, +50, +1,200)` in Connor's local space |
| Entry tilt / roll / yaw offset | `−0.175 rad`, `0 rad`, `+3.14 rad` |
| Tilt reset default (Home, move > 10) | `−0.2 rad` |
| Tilt clamp range | `[−0.54, +1.57] rad` |
| Right-mouse vertical tilt factor | `−1.0 × ΔmouseY` (`0.1 × 10` per window height) |
| Page Up / Page Down tilt speed | `±0.015 rad` per update (`0.225 rad/s` at 15 Hz) |
| Horizontal move threshold for tilt reset | `|Δx| + |Δy| > 10` units |
| Airborne slope-tilt grace | 3 updates hold previous value; ≥ 4 updates use `0` |
| Slope-tilt directional scale | `2 / π` (`≈ 0.63661975`) |
| Near plane | `1.0` unit (unchanged from third person) |
| Connor `shadowMask` in FP / 3P | `0` / `1` |

## Data used

- `GAME/Kq/Connor.kq`: `FpAnimList`, `ShortFpAnimList`, `LongFpAnimList`,
  `skinList_firstperson=ConnerFpSkinList`, `shootOffsets*`.
- `GAME/Kq/connerFp.anm`, `conbsFp.anm`, `Consbowfp.anm` and the other
  first-person `.anm` files referenced by the three FP anim lists.
- `GAME/Kq/armcon*.bmp` (first-person arm skins).
- `MASK/Connor.sae`: `CameraFirstPerson` (F2), `RotateX` (Page Up /
  Page Down), `ResetX` (Home), `MoveCamera` (right mouse).

## Edge cases

- **Flat ground (`nx² + ny² = 0`):** the horizontal projection `v` of the
  ground normal has zero length. Guard against dividing by zero and
  return slope tilt `0`.
- **Very steep / vertical normal (`nz` near 0):** guard `asin(−(nx² + ny²) / nz)`
  so the argument is clamped to `[−1, 1]` (or return `0` when `nz <= 0`).
- **Missing movement name on F2 toggle:** falls back to movement index 0
  in the newly selected `.anm` list (for example, `fp_stop` in
  `connerFp.anm` or the attack movement in a weapon list — check the
  specific `.anm` file's index 0).
- **Mid-`KQCamera::shake` in first person:** shake overrides rotation to
  `(pitch − 0.175, 0, yaw + 3.14)` each update and resets to
  `(−0.175, 0, 3.14)` when finished.
- **Calling `KQCamera::setHeight` in first person:** updates only the
  saved third-person follow height (`camera.md` "Height above the
  ground" rule 1), leaving the first-person eye height at 1,200.

## Do not reproduce

- **Slope-tilt clamp sign quirk:** when clamping slope tilt against
  `[−0.54, +1.57]`, the original checks `player_tilt + s` instead of the
  effective `player_tilt − s` caused by the `3.14 rad` yaw flip. Clamp
  the **effective** pitch (`player_tilt − s`) to `[−0.54, +1.57]` instead,
  and guard flat normals (`nx² + ny² ≈ 0`) to return `0`.
- **Inconsistent −0.175 vs −0.2 default tilt:** the original enters FP
  and ends shake at `−0.175 rad` while Home and move-reset snap to
  `−0.2 rad`. That tiny 0.025 rad (~1.4°) difference is harmless to
  match, or a single consistent default (`−0.175 rad` or `−0.2 rad`) can
  be documented if preferred.
- **Double movement re-request on F2 toggle:** the original re-requests
  Connor's current movement name twice back-to-back during the toggle;
  doing it once is sufficient.
- **Per-update Page Up/Down tilt rate:** express as `0.225 rad/s` so it
  matches at 15 Hz regardless of frame rate.

## How to check

- **Logs (Session B):** log on F2 toggle (mode, `shadowMask`, old/new
  `.anm` list, re-requested movement name), and periodically in FP log
  camera world position, Connor position + yaw, `player_tilt`, `slope_tilt`,
  effective pitch, and off-ground counter.
  - Standing on flat ground at yaw 0: camera is at Connor + `(0, +50, +1,200)`,
    no shadow drawn, `slope_tilt = 0`.
  - Walking up/down a slope: `slope_tilt` tracks uphill/downhill
    immediately with no smoothing; facing across the slope gives `~0`.
  - Jumping off a slope: `slope_tilt` holds for 3 airborne updates and
    drops to `0` on the 4th.
  - Holding Page Up for 1 s (even after F11): pitch rises by ~0.225 rad.
  - Right-dragging sideways: camera heading does not change and Connor
    does not turn.
- **Original game (by eye):** press F2 while running in Daventry, climb a
  hill to confirm the view pitches smoothly with the slope (and levels out
  after a jump), look down to confirm no Connor shadow, drag right-mouse
  vertically vs horizontally, and press F2 during a conversation, rope
  climb, or push to verify it is blocked.

## Open questions

1. Which exact sound (if any) plays when F2 is blocked by `handsOff` or
   `animSetHandsOff`? The toggle calls a shared refusal/feedback helper
   with `(0, 0, 0)` whose exact audio mapping was not traced here.
