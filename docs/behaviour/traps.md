# Traps (trigger boxes)

Study session A, 2026-10-13. Sources: Daventry's trap `.kq` files and
scripts (`MASK/daventry/kq/`), all 12 worlds' trap settings, and
`Mask.exe` (studied, described here in our own words).

## Purpose

A `KQTrap` is an invisible box in the world. When Connor walks into it, or
out of it, the trap runs its script. Daventry uses 50 traps for: switching
between walking and running near houses and the camera range that goes
with it (`walk_la.cs` / `run_la.cs`), music zones (church, wizard), rope
climbing spots, teleporter pads, the cliff-edge cutscene, telling monsters
to go home, and save-game prompts. Nothing in a trap is drawn, and a trap
never blocks anything.

## Rules

### What a trap is made of (data)

1. Keys a trap reads (all optional except the box): `loc` (`locX/Y/Z`),
   `BBMinX/Y/Z`, `BBMaxX/Y/Z` (the box, in the trap's own local space),
   `script`, `colliderMask`, `trapType`, `innerPercent`. The `.kq` file
   does not read `dirX/dirY/dirZ`, so a trap placed from `.kq` alone
   starts unrotated; however, when a script places a trap with `loadKQ`
   and angles (9 words) or turns it with `move`, both its position and
   its rotation are stored in its transform and rotate the box for both
   swept entry and static-overlap leave tests (corrected 2026-12-23,
   Q216; see "Staying" and "Do not reproduce" for the original's bug in
   the quick centre check). Unknown to traps and ignored: `keepOnGround`
   (22 Daventry traps have it; a trap is never moved onto the ground by
   it).
2. `locZ = -1` means "on the floor grid" (the ground under water,
   `water.md`): the z is replaced by the floor height at the trap's x, y
   when the trap enters the world. Only −1; a −2 is not special for traps.
3. Traps without `locX/Y` (e.g. `conwalk`, `conrun`) are templates; world
   scripts place copies with `loadKQ` and a position (`objects.md`).
4. **Who sets a trap off** (corrected 2026-10-13, Q57, Q58). A trap's own
   collision type is 0x10; its mask is `colliderMask`. **Only the trap's
   own mask counts:** a trap is told about a touch when its mask covers
   the visitor's `colliderType` (`connor-collision.md` rule 2; the
   two-sided rule only decides which pairs are looked at). Connor's own
   mask has bit 0x10, but that only means Connor is told too, and he
   ignores traps (rule 5). Any object can be a visitor, not only Connor.
   The masks in the data:

   | Mask | Set off by | Traps |
   | --- | --- | --- |
   | 4 | Connor (type 4) | 285 traps, all 58 in Daventry |
   | 516 (4 + 0x200) | Connor, inventory items (type 0x220) | 17 in Temple1 (`trap01.kq`: ";Collide with Conner=4, Inventory=512"), IceWorld `pondtrap`, Swamp `platrap` |
   | 517 (4 + 0x200 + 1) | the above and anything with type bit 1 | Gnome `triptrp1–4` |
   | 519 (4 + 0x200 + 2 + 1) | the above and anything with type bit 2 | DeadCity `triptrp2–5`, `trptrp12–15` |
   | 5 (4 + 1) | Connor and type bit 1 | Gnome `agtrap`, `aptrap`, `aptrap2`, `wgtrap`, `wgtrap2` |
   | 1 | type bit 1 only, **not Connor** | Gnome `bouldtrp`, `bouldtp2`; DeadCity `girltrap`; Temple2 `booktrap` |
   | 2 | type bit 2 only | DeadCity `fightrp3` |
   | 6 (4 + 2), 7 (4 + 2 + 1) | Connor and type bit 2 (and 1) | Temple4 `vortrap`; DeadCity `coaltrap` |
   | 0 | **nobody**, until a script adds bits | Barren `gongtp*`, `tiletpn`; DeadCity `portrap2–5`, `portrp2b–5b` |

   Type bit 1 is on most solid objects and many monsters (0x21, 0x101
   `boulder`, 0x121 `pushbook`, 0x141 push blocks, 0xC021 monsters, the
   rolling rocks' 0x1). Type bit 2 is on creatures (monsters 0x42,
   0x4042, 0xC022, 0x8022 gnomes, 0x4002 …). The scripts fit: `bouldtrp`
   checks for the `boulder`, `booktrap` for `pushbook`, `girltrap` for
   the pushed box `girlbx.02`, `coaltrap` sets whatever entered on fire.
   Mask 0 traps get bits from scripts (`KQObject::collision portrap2 +4`,
   `KQObject::collision gongtpX 4`).
5. **A trap is never solid** (traced 2026-10-13). Connor's reaction to a
   touch with type 0x10 is nothing, and a plain object's is nothing too
   (`connor-collision.md` rule 3), so nobody is stopped or pushed by a
   trap.

   **Only moving things set traps off.** A touch is only found while the
   visitor moves (`connor-collision.md` rule 1). An object lying still in
   a trap's box doesn't count until it moves; an item counts while it is
   tossed or falls (its throw moves it through its mover), a pushed box
   while it is pushed.

   **Placed by a script (traced 2026-10-19, Q102).** A script's `move
   <object> …` (Connor or any other object) goes through the same
   movement routine as an ordinary step, but as a move that takes no
   time. For such a move the routine does **not** sweep: the object's
   collision shape is simply put at the new spot (its "last checked"
   spot becomes the new spot too), and the move is committed at once.
   So:
   - **(a) The path is not tested, and neither is the new spot at that
     moment.** No trap between the old and the new spot is entered, and
     a trap whose box contains the new spot is not entered yet. It is
     entered at the object's **next ordinary move** that sweeps (one that
     changes his position or facing): that sweep starts from the new
     spot, so a box that contains it counts as touched ("starts inside",
     rule 6). For Connor in Daventry's cutscenes that is the first update
     he moves again (an animation with no steps does not count).
   - **(b) The trap he was in is told at the move itself.** Committing
     the move sends the usual "moved" message; the trap runs its stay
     test (rule 7) when that message is handled, which is right after the
     script that did the `move` (and the event that ran it) has finished,
     in the same update. If he is now outside: `Off` (or `Cue 302`) then,
     not at his next move. (Daventry's mill wheel: `wheeltp2` gets `Off`
     right after its cue 2 moves him under the wheel; its script does
     nothing on `Off`, so nothing visible changes.)
   - **(c) `loadKQ`** puts a new object's shape at its spot when it is
     added, with no sweep, so it does not set off a trap it lands in
     until it moves itself through its mover (a tossed item, a pushed
     box); an object that never moves never does. (That no trap checks
     its box when it is itself added was looked for and not found.)

### Entering and leaving

6. **Entering.** When a visitor's collision shape touches the trap's box,
   it is added to the trap's "inside" list (once; touching again while
   inside does nothing). If it is the **first** one inside, the script
   runs with `$1` = trap name, `$2` = `On`, `$3` = the visitor's object
   name. If someone else was already inside, it runs with `$2` = `Cue`,
   `$3` = `301`, `$4` = the newcomer's name. In Daventry only Connor sets
   traps off, so there it is always `On` with `$3` = `Connor`.
   **"Touches" (traced 2026-10-13):** found by the same swept test as
   walls (`connor-physics.md` "Collision shape"), using the visitor's own
   shape: for Connor, items and other ball stacks, each ball's path is
   tested against the trap's box (in the trap's rotated local space,
   widened by the ball's radius); for a box object, its box. It is
   tested **along the whole intended move before solid-wall pull-back**,
   so a fast move that passes right through a thin trap in one update
   still enters it, and a trap co-located with a solid wall (such as
   `temple4`'s `firetrap.0..3` and `altrfr.0..3`, `temple4-flames.md`)
   still fires `On` even when the solid wall stops the visitor 25 units
   short. A visitor whose shape **starts inside** the box also counts as
   touching, at its next move.
7. **Staying.** Whenever a visitor inside commits a move whose position
   changed by at least **0.1 units** or whose orientation changed by at
   least **0.0001 radians**, its mover sends a "moved" notice to the
   watching traps. (A blocked push that ends with zero net displacement
   and zero turn does **not** send the notice, so the visitor remains
   inside until it moves or turns — see `temple4-flames.md`.) On that
   notice, the trap checks whether the visitor is still inside: first,
   is the **centre of the object's box** (its position plus the middle
   of its `BOUNDS.KQ` box) inside the trap's box (both corners
   included)? If yes, still inside. If not, is the object's collision
   shape still touching the trap's box (tested in the trap's rotated
   local space)? If yes, still inside. Only when both fail has it
   **left**. (Bug in the original: the quick centre-in-box check forgets
   to rotate the trap's box; see "Do not reproduce".)
8. **Leaving.** The object is taken off the list. If the list is now
   empty, the script runs with `$2` = `Off`, `$3` = the object's name.
   Otherwise `$2` = `Cue`, `$3` = `302`, `$4` = the name. While the world
   is being shut down, no `Off` is sent.
8a. **Deleted visitors do leave** (corrected 2026-11-24, Q202 a; replaces
   the earlier Q186 d reading): when a visitor enters a trap, the trap
   registers **both** a move notification and a **delete notification** on
   that object. If the visitor is deleted while still inside (such as a
   thrown rock projectile at `Die`, or a world item merged into an
   existing inventory stack on pickup), the delete notification calls the
   trap's normal leave path (rule 8): the visitor is removed from the
   list, both notifications are cleared, a sticky trap shrinks back, and
   (unless the world is shutting down) the trap sends **`Off`** if the
   list is now empty or **`Cue 302`** if other visitors remain.
8b. **Objects placed in or picked up from a trap** (traced 2026-11-24,
   Q202 b–c):
   - **Entering on placement:** whenever any object's collision shape is
     added to the collision world (including a `KQInventoryItem` placed
     still by `KQMonster::dropItem` / `KQMonster::inventory world` when it
     activates within range of Connor), the collision manager immediately
     tests it for overlap against all other active colliders whose
     `(new.mask & other.type) != 0` or `(other.mask & new.type) != 0`. If
     it overlaps a matching trap box (such as `INVITEM_Rock`, type
     `0x220`, inside `triptrp1`–`5`, mask `517`/`519` with bit `0x200`),
     the trap receives a collision event and the object enters at once
     (`On` if the list was empty, else `Cue 301`).
   - **Leaving on pickup:** picking up a world `KQInventoryItem` removes
     it from the trap in both cases:
     - if it **merges** into an existing stack in Connor's inventory, the
       picked-up object is **deleted**, firing delete-notify → rule 8;
     - if it **does not merge** (first rock, or a non-stacking item),
       adding it to Connor's inventory moves its transform to the world
       origin `(0, 0, 0)`, immediately sends a **move notification** to
       watching traps, and disables its collision shape; the trap sees
       `(0, 0, 0)` is outside its box and calls rule 8 (`Off` or `Cue
       302`).
8c. **Saved/pending visitor list (`trappedObject`) and 1.03 patch trap
   commands (traced 2026-12-21, Q213):** each `KQTrap` keeps two separate
   visitor lists: its **live visitor list** (objects currently inside)
   and a **saved/pending visitor-name list** loaded from `trappedObject`
   entries in a saved game or kept-world snapshot (`savefile.md` rule
   30).
   - **Rehydrating saved visitors on touch:** while any saved visitor
     name is still pending, when an object touches the trap, the trap
     checks the object's name (ignoring case) against the pending list:
     on a match it silently adds the object to the live visitor list and
     decrements the pending count **without** firing `On` or `Cue 301`
     (and clears the pending list once all saved visitors have matched).
     While the pending count remains non-zero, normal `On` / `Cue 301`
     entry is blocked — which is why a stale saved `trappedObject` entry
     for Connor on the Barren/IceWorld elevator portal traps
     (`portalt6`, `portalt6.01`) needed clearing in the official 1.03
     patch.
   - **`KQConner::inTrap <trapName>`** checks **only the live visitor
     list** for Connor (exact, case-sensitive trap lookup; no geometric
     test; ignores the pending `trappedObject` list; sets
     `$Console::Return` to `1` or `0`).
   - **`KQConner::removeFromTrap <trapName>`** removes Connor's name
     (matched ignoring case) **only from the saved/pending
     `trappedObject` list** and decrements the pending count (exact,
     case-sensitive trap lookup; always sets `$Console::Return` to `0`).
     It does not modify the live visitor list, does not unregister
     move/delete notifications, does not shrink a sticky trap, and does
     not fire `Off` or `Cue 302`. Full command details:
     `script-commands.md` rule 12o.
9. So `On` comes when he first **touches** the box, and `Off` only once
   he is **out of touch and his middle is outside** it.

### `trapType` (bit flags)

10. **Bit 2 (`trapType=2`), the "sticky" trap.** When the trap enters the
    world, its box is shrunk once to `innerPercent` of its size (every
    one of the six `BB` numbers multiplied, so it shrinks towards the
    trap's own `loc`, not towards the box's middle). When Connor enters,
    the box grows back to full size (all six divided by `innerPercent`);
    when he leaves, it shrinks again. So he has to get into the **inner**
    box to start the trap, and out of the **full** box to stop it. This
    stops music zones from flickering on and off at the edge. All 14
    such traps in the game are music zones (`chrchtrp` 0.9, `mugltrap`,
    `mwiztrap`, `mwzhtrap` 0.8 in Daventry).
11. **Bit 1 (`trapType=1`): one-shot.** After the `On` call the trap
    deletes itself. Not used by any trap in the data.
12. No `trapType` (0, the usual): the box is used as written.

### Other script calls

13. **`Init`**: when the trap enters the world, the script runs with
    `$2` = `Init` (no other arguments).
14. **`Cue`**: `sendEvent … <trap> KQCueEvent n1 n2` runs the script with
    `$2` = `Cue`, `$3` = n1, `$4` = n2 (and a fifth word when the event
    carries one), as for doors (`doors.md` rule 23). `clifTrap.cs` uses
    this: it sends itself `Cue 10` to switch running back on.
15. Traps also pass on `TalkComplete` (when a conversation they started
    ends) and `StateChange` (a monster's state change they asked to hear
    about) to their script. Those belong to M4/M5. `StateChange`'s
    arguments (`$4` old state, `$5` new state) and the state numbers:
    `characters.md` rules 14–17.
15a. **`Lookup`** (traced 2026-10-28, batch 2): when a trap enters the
    world it runs `Init`, then posts **itself** a "lookup" notice through
    the event queue, so it arrives after the current load or script step
    (the exact moment: not sure). When it arrives, a trap with
    `lookupCall=1` and a script runs `<trap> Lookup`. The same notice is
    posted after a saved game is restored (from earlier study, not
    re-checked). Data: Dead City `trptrp12`–`15` (the Sylph's plates) use
    it to `makeActive` their objects and to sort out the Sylph's position
    once every object of the world exists.
16. Scripts commonly turn a trap off for good with
    `KQObject::collision <trap> -4` (removes bit 4 from its mask, so
    Connor no longer counts; `clifTrap.cs` does it on its first `On`).
    `KQObject::collision <trap> n` adds the bits of n when n is above 0
    (with or without a `+`), removes them when n is below 0, and refuses
    0 with a message; it works on the trap's live mask, the same for any
    bits (traced 2026-10-13, Q57 d).
    **An object already inside stays inside** (traced): removing a bit
    sends nothing at that moment and doesn't empty the list. The stay /
    leave test (rules 7–8) doesn't look at the mask, so when that object
    later leaves, the trap still sends its `Off` (or `Cue 302`). Only new
    entries need the bit. (`clifTrap.cs` has no `Off` branch, so for it
    this changes nothing.)

### Spirit traps (`KQSpiriTrap`, traced 2026-10-28, batch 2)

A `KQTrap` with a box (Dead City `spirtp1.kq` … four of them) that drains
Connor when a spirit is passing. Extra key: `damage` (a fraction; data
`.2`), plus save-only `spiritState` and `trapStatus`.

- Cue 1 (sent by the spirits' movements, `spiritst.KQ`, `spirits2.kq`)
  = a spirit is in the area; Cue 0 = it has left. Cue 2 (also sent by
  the spirits) is ignored.
- When Connor **enters** (as the first object inside) while a spirit is
  there, or Cue 1 arrives while he is inside, he loses `damage` × his
  **maximum** health (20%), never below 1% of maximum (if it would go
  lower, it is set to 1%), and takes a 1-point hit that makes him flinch.
  Leaving clears "Connor inside".
- **The drain in whole numbers** (traced 2026-11-01, Q188):
  - loss = whole part of (level × `damage` × 10) (cut, not rounded);
    with `damage` .2 that is **2 × level** (20 % of the maximum, which
    is 10 × level);
  - if (health − loss) ÷ maximum would be **below 0.01**, health is set
    instead to the whole part of (level × 0.1), and the program's 0.1
    is slightly under 0.1, so this is **0 for levels 1–10** and **1 for
    levels 11–20**;
  - the change is sent as a plain health change (no roll, no
    protection), queued for "now";
  - right after it, queued behind it, comes an **ordinary hit** from the
    trap: kind 0 (Normal), damage **1**, "must react" on (rule
    `fighting.md` 16, so he always flinches). It is a real hit: roll,
    protection, and a loss of **at least 1** unless his protection is
    100 (then nothing). So after the floor he can **die**: at level 10
    or below the floor is 0 and the hit takes him to −1 (death,
    `fighting.md` rule 18). B's stand-in floor (round(0.01 × max))
    differs: it gives 1 from level 5 and 2 from level 15; the original
    gives 0 up to level 10 and 1 from 11 to 20.
  - it is **not** a hit "by a character": the first-hit tip of
    `fighting.md` rule 29 is not given (that needs a character or kind
    1); the low-health tip (health under half) can be;
  - Connor's state is not looked at by the trap. While he is dying the
    hit part is ignored (his hit handler ignores the dying states) but
    the health change still happens; on the rope the hit does nothing
    (the rope state takes no damage) and the health change still
    happens; in a `Special` state the hit goes through that state's own
    hit handling (not traced separately).
- **Possible original bug** (traced): since Cue 2 is ignored and only
  Cue 0 clears the spirit, once a spirit has passed every later entry
  may drain him. Not checked in play; the user should decide whether to
  keep it. Log it in our build.
- `ALTAR_A1.CS` deletes all four traps (data).
- How to check: log health on each entry and Cue: −20% of maximum,
  floor 1%.

## Numbers and units

| What | Value | Source |
| --- | --- | --- |
| trap's own collision type | 0x10 | traced |
| `colliderMask` in trap data | 4 in 285 traps (all of Daventry); 0, 1, 2, 5, 6, 7, 516, 517, 519 elsewhere (rule 4) | data |
| cue numbers for a second object entering / leaving | 301 / 302 | traced |
| `innerPercent` values in the data | 0.8, 0.85, 0.9 | data |
| `trapType` values in the data | only 2 (14 traps) | data |

## Data used

- Trap `.kq` files: `classType=KQTrap`, `loc`, `BBMin/BBMax`, `script`,
  `colliderMask`, `trapType`, `innerPercent`.
- Their scripts (`*.cs`), the shared ones in `GAME/Kq/` (`walk_la.cs`,
  `run_la.cs`, ...), and the official 1.03 patch callers
  `MASK/barren/patch/Elevator.cs` and `MASK/iceworld/patch/WORLD.CS`.
- `GAME/patch/BOUNDS.KQ` for the box of the object inside (Connor's).

## Edge cases

- Template traps placed several times (`walktp1`, `runtp1` ...): each
  copy is its own trap with its own "inside" list.
- Two traps overlapping (e.g. a walk zone inside a music zone) are fully
  independent; both get their `On`.
- A trap whose box is only touched at its very edge: `On` is sent
  (touching counts), and `Off` comes on the next move that takes him out
  of touch, because his centre is already outside.
- Saved games store each trap's "inside" names and whether its box is
  currently shrunk (M6).

## Do not reproduce

- Nothing wrong with the asymmetric enter/leave test itself — keep it
  (touch to enter, centre-outside-and-not-touching to leave); it is what
  makes a trap feel forgiving at its edge.
- **Unrotated centre-in-box bug in the stay/leave fast-path** (traced
  2026-12-23, Q216). When checking whether a visitor is still inside a
  rotated trap, the original adds `trap.loc` directly to `BBMin..BBMax`
  without rotating the box (only the fallback overlap check applies the
  trap's rotation). On `temple4`'s `firetrap.0..3` (`dirZ = 1.57`), this
  creates a phantom unrotated rectangle sticking sideways into the arena
  where Connor keeps burning far from the flame. Transform the visitor's
  box centre into the trap's rotated local space instead.

## How to check

- **In our logs:** for every trap event: trap name, `On`/`Off`/`Cue`,
  Connor's position, the box used (shrunk or full). Walk Connor into
  `chrchtrp` from outside: `On` once his shape reaches the inner (90%)
  box; walk back out: `Off` only after his centre leaves the full box.
- **In the original, by ear:** near the wizard's house (`mwzhtrap`, a
  sticky trap, about (143974, 206673)), walk slowly in until the wizard
  music starts, then step back a little: the music should keep playing
  until you are clearly further out (the full box).
- **Checked by the user (2026-10-13):** entering the areas around
  Connor's house and near the wizard starts their music, and leaving
  switches back to the world music. (Connor's house area is a plain
  walk zone, `walk_la.cs`, which also pushes `minside.aud`; not
  sticky.) The church music plays inside the church; the user can't
  walk in and out there. `chrchtrp`'s box (x 201,730–217,023, y
  180,518–186,681) covers the church and some ground around it; the
  stickiness itself (step back a little, music stays) is not checked
  yet.

## Open questions

1. ~~Whether removing a trap's mask bit (rule 16) sends `Off` for whoever
   is inside.~~ Answered 2026-10-13: no; they stay inside and get the
   normal `Off` when they leave (rule 16).
2. ~~The exact contact test used for "touching" (rule 6).~~ Answered
   2026-10-13: the swept shape test, along the move (rule 6).
3. ~~Whether an object placed inside a trap by `move` or `loadKQ`, without
   moving there, sets it off (rule 5).~~ Answered 2026-10-19 (Q102): not
   at once; at its next ordinary move. The trap it left hears of a
   `move` at once (rule 5, "Placed by a script").
