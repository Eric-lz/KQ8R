# Swamp bubble monster: `specialConnorReactAnim` and `bubbles.aud` gap

Answers `Q226` and `Q227` from `docs/behaviour/QUESTIONS.md`. Traced in
`Mask.exe` and checked against Swamp and `GAME/Kq` data files on
2026-12-26; **not tested** by hand in the running original game.

## Purpose

Explains how a monster's `specialConnorReactAnim` key (`pullunder` on
Swamp's `swmpbub`) triggers Connor's special flinch animation, and
whether `swmpbub`'s silent gap in `bubbles.aud` after a standing attack
matches the original game.

## Rules

### 1. `specialConnorReactAnim` (`Q226`)

1. **Ordinary melee hit trigger — no proximity or water check.**
   `specialConnorReactAnim` is a plain `.kq` string key on `KQMonster`
   (default unset / none, persisted in saved games). There is no
   special-case code for `pullunder` or `swmpbub`, no proximity trigger,
   and no water or surface check. It is triggered only when a character
   whose `specialConnorReactAnim` is set lands a hit (`KQAttackEvent`)
   on Connor — for `swmpbub`, when its `attack` movement crosses its
   `Do` cue (phase `0.653846`) with Connor in front and within its
   `3,000`-unit reach (`fighting.md` rule 13).
2. **Temporary override of Connor's `specialReactAnim`.** When Connor
   receives a non-zero-damage hit (and is not dying), the hit handler
   looks up the attacker by object ID. If the attacker is a character
   with `specialConnorReactAnim` set:
   - it saves Connor's current `specialReactAnim` and
     `specialReactPercent`;
   - it temporarily sets Connor's `specialReactAnim` to the attacker's
     `specialConnorReactAnim` and Connor's `specialReactPercent` to
     Connor's own `normalReactPercent` (default **`0.5`**);
   - it runs Connor's normal state hit handler (damage roll, protection,
     death check, flinch check, ouch sound — `fighting.md` rules 16, 23,
     29);
   - immediately after the state hit handler returns, it restores
     Connor's previous `specialReactAnim` and `specialReactPercent`.
3. **When Connor plays `pullunder` vs `ouchSound`.** Because the
   temporary `specialReactPercent` equals Connor's `normalReactPercent`
   (`0.5`), the standard flinch check (`fighting.md` rules 23, 29)
   applies:
   - Damage is rolled as usual for Connor (**25 %–100 %** of the
     attacker's hand damage *D*; for `swmpbb1a`–`4a`, *D* = `20` from
     `Swamp/monsters.kq`, scaled by combat level) and reduced by
     Connor's rolled protection. If Connor's health falls below `0`, he
     dies normally and does not play `pullunder`.
   - If Connor survives and is in a flinch-capable state (`Wait`,
     `Move`, etc.), he flinches when all three conditions hold: the
     unmitigated roll *R* is strictly greater than
     `normalReactPercent × D` (`0.5 × D`, ~2/3 of hits), his current
     movement can be cut short or has ended, and his previous flinch
     cooldown (`2 s`) has expired.
   - Whenever that flinch check passes on a normal melee hit (where
     `mustReact` is `0`), the inner check
     `R > specialReactPercent × D` (`0.5 × D`) is identical and
     therefore **always** passes too, so Connor plays `pullunder`
     instead of `React`. (Only if a hit had `mustReact != 0` and
     `R <= 0.5 × D` would it fall back to `React`.)
   - If the flinch check fails (e.g., low roll, or Connor is already in
     a non-interruptable animation such as `pullunder` itself or mid-swing),
     Connor does not play `pullunder` and instead plays his `ouchSound`
     (`conrow3.aud`, at most once per second).
4. **How `pullunder` plays (input, movement, sound, camera, cooldown).**
   - `pullunder` is played as an ordinary animation in Connor's current
     state (`Wait` or `Move`), with no special camera or input-lock
     code.
   - In third-person `.anm` lists (`Conner.anm` and every third-person
     weapon `.anm`), `pullunder` is a **69-frame** (`70` for
     `conbax.anm` / `Conhamr.anm`), **`4.533 s`**, **non-repeating,
     non-interruptable** (`0 0`) animation (`c_drdn.kqs` and per-weapon
     `*_drdn.kqs`) with **zero root motion** on every frame and
     `cue0=0.000000 playsound under.aud` (`Confbow.anm` and
     `Consbow.anm` omit the cue). Because it cannot be cut short,
     Connor cannot walk, run, jump, attack, or flinch again until it
     finishes, though he can still take damage and play `ouchSound` if
     hit again while pulled under.
   - In first-person `.anm` lists (`Connerfp.anm` and weapon FP lists),
     `pullunder` maps to the short first-person react animation
     (`fp_react.kqs` / `fp_*rct.kqs`, 7–30 frames, non-interruptable,
     with `conrouch.aud`, `conrowbk.aud`, `Under.aud`, or silent).
   - **No 2-second flinch cooldown after `pullunder` ends.** The base
     end-of-movement handler only starts the 2-second flinch immunity
     timer when the finished movement is `React` or matches the
     character's *current* `specialReactAnim`. Because `specialReactAnim`
     was restored to its previous value (none in Swamp) right after the
     hit, finishing `pullunder` does **not** set the 2-second flinch
     cooldown. (It does still set the 1-second `ouchSound` timer when
     the hit lands.)
5. **Where `specialConnorReactAnim` is used.** Checked across all 182
   character `.kq` files in all 12 worlds' `kq.vol` archives, all 79
   `Monstats.mtl` monster files, all loose `.kq`/`.cs`/`.anm` files in
   `MASK/`, and all strings in `Mask.exe`: **`vol:Swamp/kq/swmpbub.kq`**
   (`specialConnorReactAnim=pullunder`) is the **only** file in the
   entire game that sets `specialConnorReactAnim`, and no script command
   sets or clears it.

### 2. `swmpbub` `bubbles.aud` silent gap after `Attack` (`Q227`)

6. **The original has the exact same silent gap.** There is no special
   handling for `swmpbub` or `bubbles.aud`, and starting an animation
   or seeking to a random frame never fires phase-`0.0` cues:
   - When `swmpbub` finishes `Attack` (`26` frames / `1.733 s`, which
     played `bubbles.aud` at phase `0.0`) while in `Wait`, `Wait`'s
     end-of-movement handler (`characters.md` rule 18) starts `Stop`
     and immediately seeks it to a random frame `0..25` at a random
     speed `0.9..1.1` (unconditionally for every non-Connor character).
   - Cues fire only when the per-tick phase advance crosses them
     (`[old_phase, new_phase)` or `[old_phase, 1.0)` + `[0.0, new_phase)`
     on wrap). Thus, whenever the random start frame is non-zero (25
     out of 26 times), `cue0=0.000000 playsound bubbles` on `Stop` is
     **skipped** until `Stop` wraps past frame `0` — leaving a silent
     gap of up to **`~1.85 s`** (average **`~0.87 s`**).
   - Only when the random frame happens to be `0` (1 in 26), or when
     `swmpbub` attacked from `Move` and stayed in `Move` (so `Move`
     restarts `Walk` at phase `0.0` without a random-frame seek), does
     `bubbles.aud` fire on the next tick without a gap.

## Numbers and units

| Value | Meaning |
| --- | --- |
| `0.5` | Connor's `normalReactPercent`, also used as the temporary `specialReactPercent` for `specialConnorReactAnim` |
| `20` | `swmpbb1a`–`4a` hand damage in `Swamp/monsters.kq` (`25` in `Monstats.mtl`) |
| `3,000` | `swmpbub` melee reach (`attackDist`, world units) |
| `0.653846` | Phase of `Do` cue in `swmpbub.anm` `attack` (frame 17 of 26, `~1.13 s`) |
| `69` frames (`4.533 s`) | Third-person `pullunder` (`c_drdn.kqs` and weapon variants; `70` frames for `conbax`/`Conhamr`) |
| `1.733 s` | `swmpbub` `attack`/`stop`/`walk` length (`26` frames) and `BUBBLES.AUD` length |
| `0`–`~1.85 s` | Post-attack `bubbles.aud` silent gap in `Wait` (`(26 - k) / 26 × 1.733 / speed`, `k` in `0..25`, `speed` in `0.9..1.1`) |

## Data used

- `vol:Swamp/kq/swmpbub.kq`: `specialConnorReactAnim=pullunder`,
  `animFile=swmpbub.anm`, `ouchSound=bubouch`, `keeponground=1`.
- `vol:Swamp/kq/swmpbub.anm`: `attack`, `stop`, `walk` (26 frames each,
  `cue0`/`cue1=0.000000 playsound bubbles`; `attack` `cue2=0.653846 Do`).
- `vol:Swamp/kq/monsters.kq`: `swmpbb1a`–`swmpbb4a` (`Damage=20`,
  `attackDelay=1.5`).
- `MASK/GAME/Kq/Conner.anm` and weapon `.anm`s: `pullunder` movement
  (`c_drdn.kqs` / `*_drdn.kqs`, `under.aud`; FP lists use
  `fp_react.kqs` / `fp_*rct.kqs`).

## Edge cases

- **No `specialConnorReactAnim` on non-monster attackers:** only
  attackers that are `KQMonster` instances are queried; traps, terrain,
  or projectiles without a `KQMonster` attacker ID do not trigger it.
- **No `pullunder` movement in Connor's current `.anm`:** falls back to
  movement `0` of that `.anm` list like any missing animation name
  (every standard Connor and weapon `.anm` in `GAME/Kq` defines
  `pullunder`).

## Do not reproduce

- **Dangling pointer on save/restore of `specialReactAnim`:** in the
  original, setting Connor's temporary `specialReactAnim` frees his old
  `specialReactAnim` string before saving a copy of it, so if Connor
  already had a `specialReactAnim` set (e.g., from `setSpecialReact`),
  restoring the saved pointer after the hit would read freed memory.
  In Rust, clone or swap the `Option<String>` safely instead.

## How to check

- **Q226:** In Swamp, stand within `3,000` units in front of `swmpbb2a`
  (`178103, 62225`) in third-person mode and let it finish its `attack`
  swing (`Do` cue at `~1.13 s`). On any surviving hit whose roll *R*
  exceeds `0.5 × D` (~2/3 of hits) while Connor is interruptable,
  Connor plays `pullunder` (`c_drdn.kqs` or equipped weapon `*_drdn.kqs`,
  `4.533 s`, playing `under.aud`) instead of `React`, stays locked in
  place for the full `4.533 s`, and has no 2-second flinch immunity
  once it finishes.
- **Q227:** Let `swmpbb2a` attack Connor while standing (`Wait`) and
  log `PlaySound` cues: `bubbles.aud` plays at `Attack` start, and
  after `Attack` ends at `+1.733 s`, `Stop` starts at a random frame
  `0..25` without re-triggering `cue0=0.0`, producing the `0`–`~1.85 s`
  silent gap until `Stop` wraps to frame `0`.

## Open questions

None.
