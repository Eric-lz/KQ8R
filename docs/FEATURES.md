# What works, in detail

Enhanced live ray tracing supports Daventry, the Swamp, CastleD and IceWorld. [Volumetric Fog](VOLUMETRIC-FOG.md) uses shared settings with blue-gray mist in Daventry, slower olive mist over Swamp water and low ground, cool shafts in the castle halls, and light, drifting mist beneath IceWorld snowfall.

During play, the ray-tracing overlay [collects GPU timings](PATH-TRACING.md#frame-62-lighting-diagnostics) without pausing for diagnostic renders.

Enhanced live tracing [checks which surfaces are visible](PATH-TRACING.md#timing-overlapping-lamps) before calculating their lighting, saving work in rooms with overlapping lamps.

Enhanced path tracing samples sunlight across the branches of large static pines in Daventry, including the exposed areas between shaded edges.

The [live plate settings](PATH-TRACING.md#live-plate-settings) adjust shine, roughness, relief and painted shading without a rebuild.

Daventry [plate shading](PATH-TRACING.md#plate-scale-trial) estimates the relief and roughness of individual scales from the original texture.

Third-person Daventry bounce mode adds [metal highlights](PATH-TRACING.md#connor-metal-highlights) to selected armour and weapons with **Ctrl+Shift+]** for comparison.

Daventry bounce mode defaults to matte water with optional [water reflections](PATH-TRACING.md#water-reflections), toggled with **Ctrl+Shift+Backslash**.

In [dim areas with dynamic lights](PATH-TRACING.md#dim-surfaces-with-dynamic-lights), Enhanced mode smooths indirect light more strongly within each frame.

Enhanced bounce lighting uses a [short history](PATH-TRACING.md#short-history-for-indirect-light) to reduce grain and limits reuse while moving.

Enhanced bounce lighting smooths partial sun and lamp shadows on dry ground and buildings with [the existing ray budget](PATH-TRACING.md#soft-shadow-smoothing).

Daventry bounce mode uses [filtered indirect light](PATH-TRACING.md#live-indirect-filter) on terrain and buildings, with **Ctrl+Backslash** for comparison.

The [indirect lighting study](PATH-TRACING.md#indirect-lighting-study) compares GPU time and lighting error on a fixed scene.

The [chandelier study](PATH-TRACING.md#pub-chandelier-investigation) isolates shadows from the wood, lamp housings and chains.

The [pub GPU profiler](PATH-TRACING.md#pub-gpu-profile) compares lamp shadow quality and GPU time on the same scene.

The Daventry prototype includes [soft object shadows](PATH-TRACING.md#object-shadows) and a windowless Vulkan check.
Daventry [statues and props](PATH-TRACING.md#lighting-statues-and-props) receive traced sunlight, bounced light and lamp light on Vulkan.
Nearby [monsters and characters](PATH-TRACING.md#lighting-monsters-and-other-characters) cast animated shadows in Daventry and receive traced lighting on Vulkan.

In Daventry, [Connor](PATH-TRACING.md#connor-model-lighting) casts a traced shadow and receives traced light in third person on Vulkan.

The [pub door](PATH-TRACING.md#moving-door-shadows) blocks traced light as it moves in Daventry.

Daventry [shadow fill](PATH-TRACING.md#shadow-detail-under-the-balcony) lifts deep shadows and uses nearby geometry to retain contact shadows.

Daventry [bounce materials](PATH-TRACING.md#compare-bounce-materials) can change reflected light while keeping the original visible textures.

The [pub chandelier](PATH-TRACING.md#pub-chandelier-flicker) uses three independent gentle flickers and a longer fade in bounce mode.

Daventry [point lights](PATH-TRACING.md#dynamic-point-lights) follow active animations and cast shadows and reflected light on static terrain and buildings in bounce mode.

Daventry [adjustable bounce mode](PATH-TRACING.md#compare-bounce-counts-in-the-pub) traces sky visibility and reflected light for terrain and buildings, measured in shade on Vulkan and DX12.

Daventry [real-time sunlight](PATH-TRACING.md#try-real-time-sunlight) traces shadows on static terrain and buildings with an original lighting comparison (Vulkan and DX12 log checks).

The optional [display ray check](PATH-TRACING.md#check-the-display-gpu) verified ground and building hits on Vulkan and DX12 in Daventry.

Daventry [surface diagnostics](PATH-TRACING.md#check-the-surface-inputs) cycle through the inputs for dynamic lighting on the path-tracing branch (log checked on Vulkan and DX12).

The full list behind the short summary in [README.md](../README.md): what
each feature does, how close it is to the original, and how it was
checked ("by eye" = the user looked at it in the viewer; "in the logs" =
checked from the numbers in `kq8-artifacts/logs/`). Newest details are in
[MODLOG.md](../MODLOG.md); open questions in
[behaviour/QUESTIONS.md](behaviour/QUESTIONS.md).

## Reading the game's files

Archives, images, palettes, 3D models, buildings, the ground of every
world, the scripts that set up each world, and the list of all 135 item
types (coins, crystals, weapons...; checked with `item-verify` against
every item name in the game's data). All sound files: every `.aud` and
speech file decodes, with the lengths and rates the study measured
(`aud-verify`; `--wav <file>` writes one as a `.wav` to listen to).

## Seeing a world

In Enhanced ray tracing, large rectangular doors sample light across each panel so the frame can shade the edges independently of the centre.

In Enhanced bounce mode, enclosed Daventry lanterns light nearby surfaces while open fixtures such as the Pub chandelier keep casting shadows.

The ground, the buildings and the objects the game places at the start,
each where the original puts them, with animated objects at their
starting pose and see-through things (waterfalls, fountains) see-through.
Checked by eye in Daventry; the other 11 worlds load but have only been
looked at in a few places. The ground is lit by the game's light maps
(hill shadows), compared with the original by eye in Daventry
(2026-10-14): as stored (x1) matches. Since 2026-10-16 the map is blended
bilinearly between its points, as the original's card does it (checked
by eye by the user). Objects (and Connor) are lit by the
world's ambient light and sun (2026-10-15): in Daventry 30-42% of their
texture's brightness, the sunny side a little lighter. Checked in the
logs (Connor and the three objects nearest his start stay within
0.30-0.42, as the behaviour note says) and by eye against the original
(user, 2026-10-15: much closer to the original).
Buildings are lit by their own pre-made light maps (`.dil`, 2026-10-15):
every building in 10 worlds, Connor's hut's numbers match the behaviour
note; checked by eye by the user (2026-10-15). Where the light maps sit
on the walls was checked against the original's placement (2026-10-17,
Q79, `kq8 lighting-verify`): no wall corner falls outside its map, and
point lights paint at the same texel positions the maps are drawn at.
Haze (2026-10-15): objects (and Connor, items, leaves) fade into the
world's haze colour with distance from the camera and are left out past
the haze end (Daventry 18,000 to 22,950 units, as the behaviour note
says), unless their file sets `b_hazeSolid`. Checked in the logs and by
eye by the user (2026-10-15).
Haze as the original does it (2026-10-16, behaviour note answers to Q68
and Q69): the haze colour is the world palette's colour nearest to the
script's, the background is the palette colour `newSky` names (Daventry:
the same dark blue); the ground fades per corner up to 99% at
`visibleDistance` and ends there; building walls fade per surface and
drop out at 99% (except buildings marked `b_hazeSolid`, like Daventry's
tomb); falling leaves fade together per emitter; objects switch off when
they are `visibleDistance` from **Connor** (Dead City's flames at about
12,100, checked in the log). Checked by eye by the user (2026-10-16):
matches the original.
Draw distance details (2026-10-16, answers to Q70, Q71, Q74; checked in
the logs only): how far an object reaches is measured from its box in
the game's box table (not its model); items far from Connor are not
drawn; objects that are far or switched off (and hidden ones) are not
solid and can't be clicked, and come back when Connor gets near.
Point lights on models (2026-10-16, answer to Q72; checked in the logs
and by eye by the user: the portal lights Connor): Dead City's seven point lights and the lights
some models carry (the arrival portal's circling green light, torches,
coals; in Daventry lamps, candles, chandeliers, fireplaces) light
nearby objects and Connor, as in the original. Since 2026-10-16 they also
paint soft patches of light on the ground (Dead City's arrival portal
and torches; checked by eye by the user: like the original).
Point lights on building surfaces (2026-10-16, answer to Q78; checked in
the logs and by eye by the user: "looks great"): walls, floors and
ceilings near a light get brighter, rebuilt every frame (a moving light
leaves no trail), only on the side facing the light, not through the
building's own walls; a lit surface stays visible further into the fog.
Daventry, Connor's hut: the fireplace lights 24 surfaces. Only with
dynamic lighting on (`Options.cs`, `--dynamic on`, or **F9** while the
viewer runs, which also swaps the ground's shadow and light maps as the
original's option does; checked by eye by the user 2026-10-17). Dead City's point
lights now shine whatever Connor's distance (Q77). Clicking a building
measures reach to its box in the building's own axes (Q75).

## Connor

- **Walking:** he stands at the world's start point, walks, runs, steps
  back and turns with the original's keys and speeds, with his
  animations.
- **Start and stop:** starting to walk or run plays the original's short
  start animation first (with its small step to his left), then the walk
  or run. Letting go, he finishes his step and plays the matching stop
  animation. Both checked by eye.
- **Leaning into turns:** running and turning at the same time, he leans
  into the turn, up to about 10° (0.18 rad, as traced), from the running
  start on, and straightens up when he stops turning or running or jumps,
  also when running through water. Checked by eye against the original at
  0.15 rad and for jumps; the 0.18 end value only in the logs so far.
- **Hills and falls:** he follows hills, runs down steep walkable slopes
  without falling, can't climb slopes steeper than about 37° (he slides
  back), and falls off high places with the falling, landing and death
  animations. Falls and slides are as fast as in the original (gravity
  measured in the running game).
- **Buildings are solid:** he stops when he walks straight into a wall,
  slides along it at an angle, climbs low steps, and stands on building
  floors. Checked by eye: he goes inside houses, crosses bridges and
  slides along walls. After walking into a wall he stands idle until
  forward is released and pressed again, or a turn key is pressed, as in
  the original (the turn key part checked in the logs, not yet by eye).
  Holding a turn key there keeps him turning until he slides off the
  wall, as in the original (checked in the logs, not yet by eye).
- **Jumps:** a standing jump (Insert) from standing or walking, with the
  original's arc, and running and backward jumps (Insert while running or
  stepping back), all checked by eye. Jumping into a wall or steep slope:
  a standing jump stops him, a running jump crashes, a back flip slides
  along and plays on, as in the original. Backed against a wall with
  the back key still held, Jump is a back flip, as in the original
  (checked by the user 2026-10-18; the exact rule is a stand-in, Q112).
- **Crashing:** running straight into a wall knocks him back (the crash
  animation), as far as in the original (checked by eye). A turn key
  turns him while he stumbles, as in the original (2026-10-18, M3 3l-5;
  checked by eye by the user).
- **Objects are solid too** (trees, signposts, doors, crates, stone
  villagers…), with each object's box from the game's table (checked by
  eye).
- **Characters are solid** (M4 4d-12, 2026-10-20): Connor can't walk
  through the goblins, the Wizard, the Uglybeast and the others while
  they are near. Each is a round pillar for him (its size is our
  stand-in, Q131): he never bumps into one "head-on" as into a wall, so
  he keeps his walk and slides round it; walking straight at its middle
  he stays put. He can always walk away. Checked in the logs
  (`characters.log`: every hit, at 1,000 from a goblin, 600 from the
  Wizard, 940 from the Uglybeast) and **checked by the user against the
  original** (2026-10-20): he stops about as far from a goblin and
  slides round it, as in the original; walking away and the Wizard's
  conversation work.
- **Water:** he walks into water on the bottom, with the water up to his
  chest, and switches to the wading walk and run while it is deep.
  Buildings and objects stand on the ground under the water where the
  original puts them (e.g. the Swamp shack). Checked by eye (2026-10-12).

## The camera

Follows Connor like the original's: it trails behind him, keeps above the
ground, and can be swung, zoomed and tilted. It doesn't go through walls,
closed doors or hills: when a building gets between it and Connor it
swings round to look along the way he came, and comes closer if it has
to; dragging it into a wall only creeps it closer. Trees and plain
objects don't stop it, as in the original. It recalculates only when
Connor moves, after `follow`, in flights and while the player uses it,
so a script's camera spot holds while he stands (M3 3n). Its position
never swings behind him by itself; only the view turns: Connor may drift
about 14° off the middle before the view catches up and locks on him.
Holding the right mouse button keeps him at the same spot on screen and
the camera at the same place relative to him; letting go lets him drift
again. The view looks a little below the point 1,400 above his feet, so
it points at about his chest (M3 3o). Checked in the logs (`camera.log`)
and by eye: the user (2026-10-19) found it matches the original.

**Enhanced 3rd-Person Camera (M7 Step 2, 2026-12-27):** optional toggle
under **Options → Enhancements → 3rd-Person Camera** (`kq8r.cfg`:
`enhanced_3p_camera`, locked off in `--original`). Hold right mouse button
and drag to freely orbit around Connor (left/right yaw and up/down pitch),
scroll the mouse wheel to zoom in and out, use `Page Up`/`Page Down` to
tilt, and press `Home` to re-center behind Connor. Uses a padded 5-ray
spring-arm cone with instant wall pull-in, smooth ease-out recovery, and
ground clearance to avoid snagging on walls and corners. Verified by unit
tests, headless menu/save-reload/`--original` runs, and live playtest
(confirmed by user, 2026-12-27).

**Enhanced third-person trailing** gently brings the camera behind Connor while he moves and the camera controls are idle.

**First-person mode (F2 / `setFirstPerson`, 2026-12-23):** toggles between
third person and Connor's eye view (`(0, +50, +1,200)` in his local space,
with terrain slope tilt and a 3-update airborne grace counter), lazy-loads
his `...FpAnimList` arm animations and `ConnerFpSkinList` armour/Strength
skins on demand, disables running lean, hides his shadow and skips mouth
swaps, uses the FP aiming/animation rules, honours `F2` locks and
forced-3P scopes (conversations, ropes, pushing, rock throw, tile
teleports, river dip, paddle, tower skeleton, death), and saves/restores
the mode. Checked in unit tests, headless Daventry/Swamp logs, and live
by the user (2026-12-23), including the Swamp `Rtswdoor` cutscene.

**Enhanced first-person camera** shows the active interaction or combat cursor at the aim point and releases it from the center on right-click, confirmed in live play by the user.

**Camera Sensitivity** under **Options → Enhancements** adjusts and saves the enhanced first-person mouse speed from 30% to 150%.

**Enhanced first-person inventory clicks** keep the cursor free for remarks, and mouse look uses only the center aim point.

**Enhanced first-person mouse look** holds the chosen look angle over hills and ramps.

**Enhanced first-person pushing** keeps the view at Connor's eyes and uses the game's hand animation.

**First-person save reloads** return to a view behind Connor when switching back to third person.

**F2** plays the refusal sound and keeps the current view while Connor is airborne. It can switch views again after landing.

## Daventry comes alive (milestone M3)

- **Doors:** a left click on a door uses it, as with the game's play
  cursor. In reach (the original's 4,700 units from the door) the door's
  own script runs, which opens it: it swings open on its hinge in the
  original's time, and its box swings with it, so the doorway is free and
  the open door still blocks Connor where it stands. Plain house doors
  stay open on a second click; from too far nothing happens (Connor's
  remark is only written to the log); the castle keep's doors open only
  with the key (test option `--item`; there is no inventory screen yet).
  Checked in the logs (`doors.log`) and by eye with real mouse clicks.
- **Clicks and walls:** a wall, floor or ceiling between the camera and
  an object takes the click and nothing happens, as the original does it
  (behaviour note answer to Q63, 2026-10-16). The ground no longer stops
  a click, and the church, cave and wizard's house don't either (their
  files say so). Checked in the logs (the pub's ceiling takes the click
  aimed at the chest upstairs); the earlier version (walls and ground
  block) was checked by eye.
- **Items an object accepts:** lists of several items and "accepts
  anything" work, and scripts can add to them (2026-10-16; the keep's
  doors with the key checked in the logs).
- **Script details (2026-10-16, logs and unit tests):** an object's
  script hears when its play-once movement ends one update later (as the
  original's event queue does), doors too; `getEndLoop`; scripts can
  delete any object; new items are named `NoName0`, `NoName1`, ... as in
  the original.
- **Falling leaves and stream drips:** the small particles the game keeps
  flying around Daventry's trees and over the stream, with the original's
  speeds, lifetimes, swaying and gravity. Leaves that drift into the
  cottage vanish at its box, as in the original. In IceWorld it snows
  around Connor wherever he goes, but not inside buildings. Checked in
  the logs (`effects.log`) and by eye.
- **Flowing water:** the rivers and the stream flow: their ground
  textures change every 0.3 s (timed from each change, as the original
  does). Also Swamp's water and DeadCity's blood. Checked in the logs
  (`ground_anim.log`) and by eye.
- **Scripts switch animations** (2026-10-17, M3 step 3i): a movement
  asked for waits until the running one can be cut short or has ended;
  `pauseAnim` pauses. Checked in the logs (`doors.log`): the star globe
  given the spell page (`--item INVITEM_SpellPage --click starball.01,N`)
  plays `open` for 1.93 s, then `lid`. Not checked by eye.
- **Pushing** (2026-10-17, M3 step 3j; as traced 2026-10-18, 3l-4):
  walking into the windmill's hay bale with empty hands, facing it,
  pushes it along the floor at about half walking speed; pushed at an
  angle it slides along a wall, pushed straight in it stops; letting go
  plays his step back. Barrels move too: nothing stops them (they go
  through walls, as in the original), but a barrel pushed uphill stays.
  Checked in the logs (`connor.log`); the hay bale checked by eye by the
  user (2026-10-18: like the original). A barrel pushed into the pub
  goes into the wall while the wall stops Connor; once his step no
  longer reaches it he stops pushing and stands at the wall (Q95, M3
  3m-2; checked by eye by the user, 2026-10-18: like the original). Walking into Daventry's bricks (by the waterfall) runs
  their puzzle to the end (M3 step 3k): Connor's push animation, the
  table and bricks hidden then shown, the bricks go down, the waterfall
  and its sound are replaced (so the way behind it is open), the water
  changes, the camera stops following and takes the script's three
  places and views, the controls are off until the end. Connor lands
  on the cave floor in the same update as the push, so nothing pops up
  (3l-1). Checked by eye by the user (2026-10-18): matches the original.
- **Cutscenes** (2026-10-18, M3 3l-2, 3l-3): `handsOff` takes the
  controls (keys, Jump, run, mouse look, clicks) and gives them back with
  any held key acting at once; `move KQCamera` places and aims the camera
  (tilt and heading); `follow Connor` starts from where the camera is;
  `walkTo` / `runTo` / `pointAndCue` walk or turn Connor and cue the
  script. The watermill room's cutscene now ends and gives control back
  4.2 s after Connor's turn, as A traced. Checked by eye by the user
  (2026-10-18), before the camera flight was built. During a scripted
  turn Connor plays `Stop`, then `Left`/`Right`, then walks while the
  turn finishes (Q94, 3m-3). The user's check (2026-10-18): at the end of
  the watermill walk he goes on a bit further, turning left, than in the
  original (Q98); checked again after 3n: walking into the room matches
  the original; the extra step only shows when the test starts him
  inside the trap (`--at`), where the walk ends at another phase.
- **Camera flights and cuts** (2026-10-18, M3 3m-4): `addCamLoc`,
  `flyToCamLoc` and `cutToCamLoc`: the camera flies in a straight line
  at an even speed to the spot nearest it, turning to look just above
  the aim point, and on the last update jumps onto the range around it
  (the watermill room: 31 updates, then about 1,227 closer; the mill
  wheel: 46). Checked in the logs (`camera.log`) against A's numbers;
  the watermill room's flight checked by eye by the user (2026-10-18):
  looks like the original. The mill wheel cutscene (`wheeltp1.cs`)
  checked by eye after 3n (2026-10-18): no difference from the original.
  Entering the wheel from the other side (`wheeltp2.cs`) also set off
  `wheeltp1` (fixed 2026-10-18: a script's `move Connor` no longer sweeps
  the traps along the jump; Q102); checked by eye by the user after
  the fix (2026-10-18): works as expected.
- **The windmill tumble** (2026-10-18, M3 3m-1): jumping into the
  windmill's sails plays the tumble without a weapon; the script's
  `KQConner::endJump` finishes the jump, so he stands on the floor
  afterwards and can jump again; `KQConner::JumpDir` picks the back-flip
  tumble after a back flip. Checked in the logs (`connor.log`); the
  both tumbles (forward and after a back flip) checked by eye by the user
  (2026-10-18): like the original.
- **Connor's scripted animations** (2026-10-17, M3 step 3i-7): a
  script's `KQMonster::setState Connor special` list plays its movements
  one after another (also from the extra lists such as `bricks.anm`),
  then he stands. Checked in the logs with the test option `--special`;
  no Daventry script can start one yet without talking, fighting or
  pushing. Not checked by eye.
- **Animated objects:** the windmill sails, mill wheel and gears,
  swinging signs, shutters, torches, lamps, waterfalls, fish and the
  fountain's water move as the game's files say, rows of things with
  their own random start out of step as in the original; Daventry's
  torches, dead birds and fish start in step, as A traced (3l-6). Checked in the logs
  (`anim.log`) and by eye. Gnome's three rolling rocks roll out and come
  back each cycle, and their collision boxes move with them (checked by
  eye and by walking to a rock's start spot while it is away). Gnome's
  pushable `boulder` stands still, as in the original (checked by eye);
  it can't be pushed yet.
- **Traps:** Daventry's 52 invisible trap boxes are loaded and switch on
  and off as Connor walks in and out of them (including the music zones'
  smaller "get in" box), running their scripts. Walk and run zones work:
  inside Connor's house (and the other houses with such zones) he drops
  to a walk and the camera follows closer (1,000–2,500); outside he runs
  again (1,500–5,000). Checked in the logs (`traps.log`) and by eye, the
  same as in the original. Music zones play their tune (see "World
  music"); rope places work (see "The Rope and Hook"); teleporters and
  cutscenes started by traps are later milestones (their commands are
  only logged).
- **Items lying around:** the coins, mushrooms, crystals, weapons and
  other things the original puts in Daventry at the start (22, from its
  start-up scripts), each with its own model. Clicking one near Connor
  picks it up: it disappears into his inventory (which can't be seen yet;
  `items.log` counts it), and items with their own script run it (the
  farmhouse coins). Checked in the logs and by eye (the crystal).
- **Chests:** the big chest upstairs in the pub opens on the first click
  and three crystals appear in it; the second click takes them, the third
  only logs Connor's "it's empty" remark. The same for the chest of coins
  in the keep. The wizard's hidden chest stays hidden (it needs a Reveal
  potion). Checked in the logs and by eye (the pub chest, also that it
  can't be clicked through the ceiling or walls).
- **Small chests, the jar and the mushroom baskets:** the small chest by
  the pub's keg and the one at the farm drop their coins beside them and
  open, then only "it's empty"; the baskets give Connor their mushrooms
  and turn into empty baskets. Checked in the logs and by eye.
- **Fish and other scripted things:** clicking a swimming fish near
  Connor makes it disappear, as in the original (checked by eye; its
  eating sound plays since 2026-10-17; the health it gives is only
  logged). Other clickable things with a script (signs, the stone
  villagers...) run it too; most only make Connor speak, which is logged.

- **Sound effects** (2026-10-17, `docs/behaviour/sound.md`): doors,
  chests and scripted objects play the sounds in their movements, placed
  where they are; picking up an item and `KQSound::play` in scripts play
  plain sounds; Daventry's water wheel, mill, waterfall, windmill and
  fountain loop. Placed sounds get quieter with Connor's distance (the
  original's curve: a sudden step down at the near distance, silent
  before the far one) and come from the side of the screen they are on.
  Loudness follows the sliders in `MASK/Options.cs` (effects 0.14). At
  most 8 (+1) one-shots at once. Looping sounds pause when Connor is too
  far and switch off with the draw distance (27,100 in Daventry).
  Every start and stop is in `kq8-artifacts/logs/sound.log`. Checked in
  the logs and by ear by the user (doors, chests, pickups).
- **Footsteps and Connor's own sounds** (2026-10-17): his animations'
  cues fire (two steps per walk cycle, others in starts, stops, jumps
  and landings; his crash and falling sounds too). The step sound
  follows the ground: dirt, grass, rock or water from the ground's
  material, rock on the big bridge, silence in the cave. House floors
  without their own setting use dirt, and on a crate or table the steps
  sound like the ground under it (`sound.md` rules 39, 39a).
  Checked in the logs (`connor.log`, `sound.log`) and by ear by the user
  against the original (2026-10-17).
- **World music** (2026-10-17, `sound.md` rules 57–57l): Daventry's
  `forest.aud` plays from the start at the music volume (0.14). The
  music zones (wizard, unicorn, church) cross-fade to their tune over
  about 1.4 s when Connor walks in, and back to `forest.aud`, from its
  beginning, when he walks out; `mbattle.aud` too when scripts ask for
  it. Checked in the logs (`sound.log`, `traps.log`; the wizard's zone)
  and by ear by the user (2026-10-17). Not built: pausing music (there is no pause),
  videos, changing worlds.

## Remarks and speech (milestone M4, steps 4a-1 to 4a-9)

From `docs/behaviour/talking.md` (2026-10-18). Checked in the logs
(`talk.log`, `sound.log`, `connor.log`) and by the user against the
original (2026-10-18): the sign's turn, line, caption, background drop
and mouth; a movement key stopping a tombstone's reading; "too far".
The two differences the user found then (a held turn key cancelled the
automatic turn; some tombstones didn't turn him) were fixed in steps
4a-7 and 4a-8 (Q104, below). Also checked by the user (2026-10-18): an empty
chest says "'Tis empty."; with an item in hand (`--item`) an object that
doesn't take it gives "This will not work."

- **Lines:** the message files (`.MSG`), voices and lip-sync files are
  read (`kq8 msg-verify` matches the note's counts: 2,080 lines, 476
  that can't be cut short).
- **Scripts:** `KQMonster::speak` queues a character's lines, once (a
  remark already waiting is not added again); Connor first turns to
  what he talks about (in Wait or Move), then speaks 0.5 s later.
  `clearSpeak`, `testMessage`, `stateChangeNotify` and `TalkComplete`
  (scripts hear when a line ends) work.
- **Hearing it:** Connor's voice plays plain, others' placed at the
  speaker; the speech slider (0.34); effects and world music drop to
  0.2 of their loudness while a line plays.
- **Captions:** the line's text at the bottom of the screen while he
  talks (`Options::Captions` is true in `Options.cs`), in the game's own
  gold font on its stone strip, centred, the strip growing upwards one
  line at a time (M4 4b-3). Checked by the user: colours right. Since
  2026-10-27: the stone's fine see-through pattern stays even at any
  window size (it was stretched unevenly into stripes); checked by the
  user, also while resizing the window. 4c-1 the stone covers the whole caption box (400 pixels of an
  800 × 600 screen), rows break as the original's rule says, and the
  box sits a little left of the middle (the map is closed).
- **Mouth:** Connor's face texture follows the lip-sync file (`CF0`–`CF7`).
- **Connor's own remarks:** "'Tis beyond my reach." (too far), "This will
  not work." (an item not taken), the chests' "'Tis empty." with a turn
  to the chest, in any state of his (also mid-jump; 4a-9).
- **Turning to what he clicks (4a-8):** after any click that runs an
  object's script (doors, signs, tombstones, buildings and items with a
  script), Connor turns to face the object, standing or moving, unless
  the object says `doNotPointAt` (items never turn him). Only one turn
  at a time: a remark's turn and the click's are one turn. Stock
  remarks ("too far", "will not work") don't turn him. Checked by the
  user (2026-10-18): `tmbstn1` reads at once and turns while reading,
  `tmbstn2` turns first and reads half a second later; the wizard's book
  turns him, the church urn doesn't.
- **Turn keys during an automatic turn (4a-7):** only pressing a turn
  key cancels the turn; a key already held does nothing, and when the
  turn ends he stops turning until the key is pressed again. Held
  forward keeps him walking through the turn. Checked by the user
  (2026-10-18).
- **Cutting short:** a movement key, turn key, Jump or a click stops
  Connor's line unless it is marked as not stoppable (most remarks are).
- Checked runs: the alchemist's sign (turn, 0.5 s, 3.542 s line, clicks
  during it ignored), `smlchst3` ("'Tis empty."), a tombstone cut short
  by a turn key, a tombstone clicked from too far.

## Conversations (milestone M4, step 4e)

From `docs/behaviour/conversation.md` (2026-10-19). Checked in the logs
(`conversation.log`, `talk.log`, `camera.log`, `connor.log`), **not yet
by eye**.

- **Starting one:** clicking the wizard or the beast at the pond. Where
  Connor stands decides, not how far he is: in the area in front of the
  partner the talk starts; behind the wizard's back he says "Come around,
  lad..."; farther away "Hello, there, sir wizard!" (`kq8 conv-verify`
  checks the areas and cameras of all 17 partners in the data).
- **Called over:** when Connor is in the wizard's area but more than
  5,000 away, the wizard says "Come closer, lad!" (then every 8 s until
  clicked); scripts' distance checks (`checkDistance`) work, so the
  windmill's axe can't be taken from the floor.
- **Getting to his spot:** close by, Connor is put on his talking spot;
  from farther inside the room he turns, starts walking and is brought
  to the spot by his walk-stop movement, then turns to the partner.
- **During the talk:** the lines play one after the other with voices,
  captions and lip sync; the bottom bar slides away and comes back at
  the end; the camera cuts between the partner's fixed cameras (for the
  wizard's first meeting 2, 3, 3, 5, 2, 1, 1, 1, 1, 3, 5, 2, 3, 6, as the
  study found); Connor and the wizard gesture with their hands; clicks
  in the world and the movement keys don't cut lines short. Holding the
  right mouse button stops the cuts and lets the camera turn around the
  partner.
- **Walking away:** leaving the area ends the talk; with lines left the
  partner says goodbye ("Well, then, off with you!..."); clicking him
  again plays the welcome back and the talk carries on from the line
  that was cut.
- **An item on the partner during the talk** ends it and offers the
  item (`InvConv`).
- Checked by the user (2026-10-19): offering an item, the camera cuts
  and the right button (turning between the two, as in the original),
  walking away and coming back; the Uglybeast's turn and lines without
  snapping or flickering.
- Stand-ins until the study session answers: Q125 (keys during the walk
  to the spot, Jump and pushing while talking), Q126 (where the
  conversation camera aims).

## Characters moving on their own (milestone M5, steps 5a, 5b; done)

From `docs/behaviour/character-movement.md` (A, 2026-10-19, completed
2026-10-20). **Checked by the user against the original (2026-10-20):**
creatures move as in the original, the chickens and bats keep to the
same routes, goblins, spriggans and zombies follow Connor; a goblin
follows a walking Connor at reach, stops when he stands, and runs home
when he gets far enough away; zombies rise, follow, sink when he is far
and rise again from their graves when he comes back (the graveyard's
too). Details and numbers in `kq8-artifacts/logs/characters.log`.

- **Walking:** a character moves only by its `walk` / `run` model's steps
  (goblin22 917 / 3,068 units a second, chickens 119 / 947, bats 1,159),
  turns at 3.5 rad/s while walking, slides along walls, and gets "unstuck"
  by snapping to a free diagonal and running (the chickens do it all the
  time, as the note predicts). Its own moves meet objects, other
  characters and Connor.
- **Noticing Connor:** every second each character tests its line of
  sight from the top of its box (the ground, objects and buildings block
  it, characters don't); at most 6 in Daventry become "active".
- **Wandering and fidgeting:** active characters follow their points
  (`loop`, `patrol`), and goblins and spriggans stop now and then for a
  fidget from their idle list.
- **Alarm and chase:** seen within its alarm radius, a character reacts
  after up to a second, tells its team and walks or runs after Connor; it
  follows him at reach while he walks and stops when he stands (where the
  fight will start); it gives up when it loses sight of him for 3 s or
  goes beyond its leash, and goes home. Scripts can set its home
  (`getLoc`, `setHome`), its radii and `goHome`.
- **Zombies:** they rise when Connor comes within their alarm radius
  (after their `birthDelay`), sink back when they give up, and rise again
  from their home when he comes back.
- **Bats:** they fly their loop and sit on the water surface over the
  lake.
- Built from A's answers Q131–Q134 (M5 5b): the exact character
  cylinder, landing on a character's top pushes Connor off, the stuck
  escape's compass diagonals, following a walking Connor at reach (the
  user's check in the original), zombies sinking home and rising again
  from there.
- Where its attack is due it attacks (M5 5c, below).

## The fight (milestone M5, step 5c, 2026-10-20)

From `docs/behaviour/fighting.md` (A, 2026-10-20). Every attack, hit,
miss, roll, flinch, death, drop and shot is in
`kq8-artifacts/logs/fight.log`. **Checked in the logs only, not by eye.**

- **Numbers:** every Daventry fighter's health, damage, protection,
  experience, attack delay, drops and corpse from the monster lists and
  the item list (`kq8 character-verify` prints them; all match the
  note's table).
- **Creatures attack:** at once when they reach Connor, then every swing
  plus attack delay (goblin22: every 2 s); they stand still while swinging
  and keep turning to him. A chasing creature always swings in full on
  arriving (the original's "swallowed swing" is not reproduced: the
  user's decision).
- **Hits on Connor:** at the swing's hit moment, within reach (a step
  back gives 1.25 × reach) and in front of it; damage rolled 25–100 %,
  then his protection; he flinches now and then (`react`) or says ouch;
  below 0 health he dies and stays dead (game over is not built).
- **Readying weapons (M5 5f-3, 5f-4):** a weapon slot readies that
  weapon (again: puts it away); Delete swaps between the hand and the
  ranged weapon (with nothing ready: the one put away last), Alt puts it
  away; only while Connor stands or walks. The fists come up with
  `draw` and go down with `undraw`; every other change puts the old
  weapon away and takes the new one out, and his whole set of
  movements becomes the weapon's. The pointer: sword, crossbow arrow or
  the golden one (Ctrl held with a weapon ready: the golden one). The
  Small Crossbow (`sprgnbow`'s drop) can be readied.
  `KQConner::setDoMode` / `getDoMode` work.
- **Shooting (M5 5f-5):** with the crossbow ready a left click aims at
  what it points at (a creature, an object, a building, the ground, or
  far away into the sky; never steeper than about 33°); Connor turns to
  it (far behind him he shoots near the end of the turn), plays his
  shot and the bolt leaves from the crossbow's tip, flies straight to
  the spot and on. No ammunition. A click on the Wizard or the Knight
  talks instead. Walking or running he shoots at once without stopping,
  at most twice a second, and a run slows to a walk until a second after
  the last shot (M5 5f-6). Checked by the user against the original
  (2026-10-21). Test options `--aim NAME,N`,
  `--aim-point X,Y,Z,N`.
- **Connor hits back (M5 5f-7):** with his fists ready a left click
  swings (`attack` / `attackb`; Shift: `attack2`, × 0.75–4 damage; Ctrl:
  the normal click). A creature or object clicked within his reach
  becomes his target and stays it, so a click on the ground still swings
  at it; far behind him he turns first. The Wizard and the Knight get
  the normal click. Test option `--swing NAME,N[,big]`.
- **Hit creatures:** they flinch (`react`, never twice within 2 s of the
  last) or say ouch, run after him from then on, and alarm everyone who
  sees him; hit unseen, a lone one runs about beside him until it finds
  him.
- **Barrels (M5 5d):** a punch breaks Daventry's barrels: each bursts,
  leaves its wreck, and the crystal and mushroom barrels throw their
  items (objects loaded by scripts while playing, `copies_view.rs`).
- **Dying:** its die movement; its drops fling up and land with their
  sound, except its weapon, which lies where the death movement leaves
  it; when the death ends Connor gets its experience, a body stays
  where it fell, and it is removed.
- **Thrown items (M5 5e):** drops and barrel items fly in the traced arc;
  walls, roofs, floors and objects stop them (at a wall they drop to its
  foot), barrels and other scripted or animated objects throw them up
  again; they tumble about one axis and end lying flat; the land sound
  plays at the first touch. Characters are flown
  through.
- **Bow spriggans:** they never move, and shoot a bolt every swing plus
  delay (`sprigwnd1`: 1.7 s), aimed ahead of a running Connor; the
  bolt flies straight and tilted toward its aim, no gravity, and stops
  at the first building, object, character or Connor, the ground or
  after its range (M5 5f-1).
- **Combat level:** `--combat-level 1|2|3` (0.66 / 1.0 / 1.5 × the
  creatures' health and damage; stand-in for the menu).
- Not built: Connor's bows and other weapons' full movement sets, game
  over, fleeing (no Daventry creature flees), the tips' texts.

## The on-screen interface (milestone M4, step 4c)

- **The bottom bar (4c-2):** the original's panels from `Gplayscr.gui`
  in the world's pictures and fonts: armour, hand-weapon and ranged
  slots with their numbers (0, 10, 0 at the start), the eight
  health/potion slots (empty for now), the red health and green
  experience bars with the level between them, and the rope, rocks and
  map icon on the right (empty). **Space** slides the whole bar away or
  back in a fifth of a second. A change of health or experience while
  the bar is away pops the meters up alone for 1.5 s. A changed number
  flashes its slot. A level-up plays the flame over the level number
  and a sound (checked by the user against the original). Cutscenes (`handsOff`) slide the bar away and show
  the spinning mask; afterwards it comes back only if it was shown.
  The caption sits on top of the bar. Clicks on the bar don't reach the
  world. Logged in `gui.log`. Checked by the user 2026-10-18.
- **The inventory bars (4c-3):** the top bar (mask button, the quest
  strip with its arrows, gold and its count) comes down when the pointer
  reaches the top of the window and goes up when it moves away; it also
  drops down for 1.5 s when a quest item comes in. The eight slots show
  mushrooms, crystals, waters, elixirs and the four potions with their
  counts; keys **1–8** or a click use one (health added, capped; potions:
  see "Health items and potions"). Picked-up stacks join (one gold entry);
  a new weapon or armour piece pushes out the old one, which drops
  where the new one lay, and its numbers change the bar; Connor's
  clothes show the armour he wears (H-1, logs only). New items and
  higher counts blink. A right click on an item: Connor describes it
  (voice only). Logged in `gui.log` and `items.log`. Checked by the
  user 2026-10-18.
- **The item in hand (4c-4):** a left click on a quest item, the gold,
  the rope (at a rope place only) or the rocks puts it on the mouse pointer (the game's own
  pointer pictures; the play pointer otherwise) and takes it out of the
  quest strip; clicking it again puts it back. Clicking something in the
  world with it offers it: if the object takes it (its accept list, as in
  the original) the hand empties, otherwise "This will not work." and it
  stays on the pointer. The scroll can't be taken: Connor reads it out.
  Escape and the top bar's mask button open the main menu, which pauses
  the game (4f, below). Checked by the user 2026-10-18.
- **The main menu (milestone M4, step 4f, 2026-11-23):** from
  `docs/behaviour/main-menu.md` (`Mainmenu.gui` in `Menus.ppl`, 640 × 480
  centred in the 4:3 screen frame, logged to `kq8-artifacts/logs/menu.log`;
  checked in unit tests and headless logs, **not yet checked by eye/ear in
  live play**). Opens at launch (unless `--skip-menu` / `--no-menu` or a
  `--world` / test option launches straight into a world), from gameplay
  on **Escape** (including Escape on a portal's Yes/No popup) or the top
  bar's mask button (outside `handsOff`), and 2 s after Connor dies.
  Shows the stone background (`main18.pbm`), the two title lines from
  `starttxt.txt` (`45.pft`) and separator (`45-line.pbm`), the seven items
  (`New`, `Load`, `Save`, `Options`, `Replay Intro`, `Quit`, `Back to Game`
  in `27.pft`, disabled ones dithered on a 1-in-4 diagonal grid), the
  spinning mask cursor (`Mskcur.pba` at 10 fps), and the menu pointer
  (`Cursgui.pba`). Opening from play hides the gameplay panels, records a
  160 × 120 thumbnail in memory, pauses the game clock and world sound
  groups (0, 2, 3, 5), and plays `theme.aud` (group 4); returning to play
  or starting a New game fades `theme.aud` out over 1 s. **Up/Down** wrap
  around enabled items (`click.aud`), **Enter** (on key-down) or a click
  picks the item (`intrface.aud`), and popups (`New` confirmation when a
  game is running, corrupt-save question on `MASK/save/*.vol` scan, `Quit`
  confirmation, and `Easy`/`Normal`/`Hard` difficulty setting combat level
  0.66 / 1.0 / 1.5) use `gm_win2.pbm` with `g_ybtn.pba`/`g_yhibtn.pba`.
  Starting a `New` game clears kept worlds, skips `conStart.cs`, and runs
  `world.cs Daventry Begin` (playing Daventry's opening scene). (Sub-screens
  `Load`, `Save`, `Options`, `Graphics`, `Remap Move Keys`, `Credits`, and
  `Replay Intro` are built in `4g` and `4h`.)
- **A 4:3 screen in a wide window (4c-6):** the panels and the caption
  stay in the original's 4:3 shape, centred in the window; the world
  fills the whole window around them.
- **Corner panels (4c-11, not in the original, off by default):** on
  a wide window, F6 (or `--corners on`) moves the bottom bar's left
  panel (armour, weapons), the magic map, and the right panel (rope,
  rocks, map icon) to the window's edges; the rest stays centred.
- **Corrections after the user's checks (4c-7, 4c-8):** Space plays the
  top bar's sounds the other way round as the bottom bar moves
  (cutscenes don't); the spinning mask sits whole in the screen's bottom
  right corner at its own size, standing on the bottom bar and rising
  and falling with it (4c-9); the empty part of the meters' bars is
  black; the meters fit the bar without a gap (4c-9).

## Health items and potions (milestone M5, step 5g, 2026-10-21)

Checked in the logs only (`items.log`, `gui.log`, `characters.log`);
not looked at by eye yet.

- **Using one:** keys 1–8 or a click use the slot at once, even while
  jumping, talking or fighting; refused only in cutscenes (handsOff) or
  while Connor is dying. The use sound plays only when it takes effect;
  no remark. A health item heals (capped at 10 × level) even at full
  health. The same potion again while it runs does nothing.
- **The timer:** whole seconds of game time (Clarity 60, Invisible 15,
  shield and Strength 20); nothing ends a potion early. Its icon sits in
  the status icons at the bottom right (first free place) and drains
  from the top, the used part black with a gold outline; the spinning
  mask shares the places. The last dose's slot looks empty while it runs.
- **Shield:** armour → itself + half, at least 50, at most 100, shown in
  red; three see-through shields circle Connor (checked by the user). At the end only what it added
  is taken off, so armour put on meanwhile is kept (the original loses
  it). In the last temple it gives half per hit (`setConnorFlag
  InTemple4`).
- **Strength:** hand-weapon number + half, in red; Connor turns iron
  grey with the iron face.
- **Invisible:** characters lose him (a chasing goblin gives up within
  3 s and walks home); Connor is drawn as a see-through mesh (the game's
  `I_` pictures for weapons and items).
- **Cutscenes:** characters lose Connor during cutscenes too, the same
  way (a chasing goblin gives up and goes home).
- **Clarity:** the clarity face; hidden things show for 60 s (Daventry:
  the keep wall turns see-through, the wizard's hidden chest appears and
  can be opened).
- **Starting a world directly:** its `conStart.cs` gives Connor its items
  (equipment put on), its level and its stats (Dead City: level 8).
- **Experience at pickup:** the candle +25 (never taken back) and the
  game's other built-in amounts for quest items.

## The Rope and Hook (milestone M6, step 6a, 2026-10-21)

Checked by the user by eye at two rope places (2026-10-21: "working
perfectly"); logged in `rope.log`. Built from `ropeandhook.md`.

- **Rope places:** each pair of rope traps tells Connor he is at the foot
  or the top of a rope, only if he carries the Rope and Hook; the
  `HookUp` / `HookDown` icon shows in the status icons meanwhile.
- **The rope button:** away from a rope place Connor says "I am not
  near anything to climb."; at one the rope goes on the pointer (at the
  top the camera first moves to the place's own view); clicking it
  again puts it back.
- **The climb:** with the rope on the pointer, any click in the world
  starts it: Connor puts his weapon away, takes the rope out, throws it
  up (a separate rope swings up) or hooks it over the edge, and gets on.
  Forward climbs up, back climbs down, other keys do nothing; the camera
  rises and falls with him. He gets off at whichever end he reaches and
  takes his weapon out again only if he held one.
- **While on the rope:** no damage, no other state (scripts, jumps,
  weapons are ignored), characters lose him; items can still be clicked
  and picked up.
- **Not yet:** saving mid-climb, first person (not built).

## Azriel's Hammer (milestone M6, step 6b, 2026-10-21)

Checked in the logs only (`fight.log`), **not by eye**. Built from
`azriel-hammer.md`.

- **The throw:** with the hammer ready (its slot, or Delete), a left click
  turns Connor toward the point at once and he throws; only while standing
  or walking, never in a jump, landing or stumble. He can't act until he
  has caught it.
- **The flight:** straight at the point, hits the first thing (a creature
  takes the file's modifier + his ranged damage, up to its cap), then flies
  back along the same line and he catches it, even if it falls short.
  Walls and the ground send it back too.
- **Where:** Swamp gives it at the start; in Daventry the console's
  `give AzrielHammer`. Dead City's lever by hammer is built but not run
  (no Dead City yet).

## The magic map (milestone M6, step 6d, 2026-10-21)

Checked by the user by eye (2026-10-21: "works as expected"); logged in
`map.log`, `gui.log`. Built from `magic-map.md`.

- **Getting it:** the `MagicMap` item switches the map on (the Wizard's
  scene, or `give MagicMap`); the bottom-right slot blinks, then shows a
  live mini-map centred on Connor with his arrow.
- **The window:** Tab (or a left click on the mini-map) slides the map in
  and out from the left, also during cutscenes and conversations; a
  cutscene's start hides it. Borders, the world's name on the plate, the
  page arrows and the "Go" button.
- **Fog and arrow:** places Connor walks near are drawn in (a disc about
  10,000 units wide in Daventry), the rest stays blank; north is up; the
  arrow turns in 16 steps. Scripts' icons and `KQMap::` commands work.
- **Mouse:** left drag moves the map, right drag sideways zooms (×2 per
  64 pixels, ×¼ to ×8); the view follows Connor when he moves (20 pixels
  inside the edges: a stand-in). The mini-map keeps its own size.
- **Other worlds:** the page arrows show the maps of other visited
  worlds in this world's colours (as you left them); walking snaps back.
  `--kept-maps` can still add maps from an original saved game.
- **Teleporters:** on a pad with another earned world's map shown, the
  "Go" button lights; it asks "load a new region?" and teleports
  (`teleportdown`, the loading screen, `teleportup` on the other pad).
- **Not yet:** help popups, saving the map.

## Moving between worlds (milestone M6, step 6e, 2026-10-22)

The loading screen checked by the user by eye (2026-10-22); the rest
checked in the logs only (`viewer.log`, `world.log`, `doors.log`,
`traps.log`). Built from `world-change.md`.

- **Walking exits and teleporters:** walking into an exit (Daventry's
  cave to Castle Daventry and back, the gate to Dead City, elevators, …)
  or using a teleporter opens the question "You are about to load a new
  region. Are you sure you want to do that?" with Yes (left) and No
  (right). The game pauses meanwhile; music and sounds go on.
  Yes is highlighted when it opens; Left / Right move the highlight
  (gold outline); a button goes down while the mouse button or Enter is
  held and answers when let go; Escape is No (nothing during a
  cutscene). No puts Connor a step back, standing; walking in again
  asks again.
- **Yes:** Connor plays the exit's movement (`portal`, `teleportdown`,
  the elevator's, …), then the loading screen: the world's picture with
  the red meter growing in its frame, kept at 4:3. The window keeps
  drawing while the world is read.
- **Arriving:** Connor and the camera at the exit's places, his arrival
  movement (`out`, `portalx`, `teleportup`, …), then the exit's own
  script; then control comes back. The world's `Begin` script runs on
  every arrival. The first arrival in Dead City plays Connor's fight
  with the Shadow (2026-10-27, logs only).
- **What Connor brings:** his stats, level, items (with what is worn
  and readied), running potions with their time left, flags and the
  map's marks.
- **A world you come back to:** its map with its fog, its story's
  variables (scenes that played don't play again) and the objects taken
  or killed there stay gone; objects scripts brought in come back
  (Daventry's small waterfall); animated objects keep their movement and
  place (the bricks stay down, the stream stays blocked). Other things (positions, opened chests
  without a variable, items dropped there, bodies) start fresh for now:
  full kept worlds come with saved games. Temple 1 drops kept worlds.
- **Worlds with a parent** (Castle Daventry, Snow exit, Temples 2–4)
  use its voices and sounds (Castle checked by ear by the user).
- **Not yet:** the full-armour movement list on arrival; the main menu
  from Escape on the question.

## Session A's 2026-10-22 answers (2026-10-24, steps A-1 to A-12)

Checked in the logs and unit tests, not by eye. Details and test
commands in `MODLOG.md`.

- **Scripts:** `StateChange` messages (old and new state numbers; the
  Shadow scene starts with a weapon out), `setScript` runs the new
  script's `Init`, characters and items get `Init`, `loadObject` (still
  objects such as a body), `random`, and `sendEvent` in a movement's cue
  (the ravens caw now and then).
- **Connor's Choice state:** forward or back picks one of the script's
  directions (the roof jump; its kill waits for an answer about
  `exist`).
- **Sounds and meters:** the experience sound when the experience
  percent goes up; the level flame and its sound when the shown level
  changes (`setLevel` alone sends nothing).
- **Connor:** frames cut down like every object's, movements start at
  their `loop=` start (the fists' put-away), the jump comes from the
  held keys (the back flip with back held), turn keys work during a
  conversation's approach, hidden from characters while talking, a
  weapon swap while moving cuts a swing.
- **Fights:** a bolt starts from the frame after the update's step;
  Azriel's Hammer flies back to its start point (Daventry: 1.33 s).
- **Looks:** `dither` draws a screen-door pattern (the keep wall, the
  wizard's chest), every 8-bit texture uses the world palette, the
  shield orbits start from world north, the spinning mask fits its own
  status place.
- **Interface:** black only inside the loading meter's slot; map icons
  on another world's map keep their own colours; the mini-map shows at
  once (no blink).

## Session A's 2026-10-24 answers (2026-10-24, steps B-1 to B-8)

Checked in the logs and unit tests, not by eye. Details and test
commands in `MODLOG.md`.

- **Scripts:** `getConInventory` (what Connor carries in each place: the
  bell outside the Wizard's house rings with the small axe, the third
  hit brings the Lady of the Lake), `exist` (the roof's forward choice
  kills the bow spriggan), `setHaze` (the Shadow's home is thick with
  fog), `setState … Wait` (Connor stands up after a script's movement).
- **Movement:** Connor's and the characters' walking and running loops
  move as traced (Connor: walk 1,124, run 2,558, back 1,070 units/s).
- **Looks:** every kind of object with `dithered=` in its file is drawn
  with it (Daventry's arrow doors, Gnome's lock and characters).
- **Interface:** panel pictures are stretched to their box; the bars'
  empty part is the game's own black picture; the caption's stone is
  tiled (Q168).
- **State messages:** a character killed or started before it was ever
  updated reports leaving "no state" (Daventry's `bossprig`).

## Session A's Q167 and Q169 answers (2026-10-25, steps C-1 to C-3)

Checked in the logs and unit tests, not by eye. Details and test
commands in `MODLOG.md`.

- **Dropped weapons:** a dying character's weapon is not thrown; it
  lies where its death movement leaves it, tilted as in the movement
  (Daventry's roof spriggan's crossbow, Dead City's skeletons' swords);
  coins, mushrooms and the rest still fly.
- **Scripted movements:** `Inv <item>` in Connor's Special list lays a
  real item where the movement holds it: the crossbow stays on the
  ground after the roof kill, to be picked up.
- **Tools:** `kq8 shape-parts <file>` prints a model's named parts.
  `kq8 script-coverage` lists every command, Connor state, event,
  script call and object class the game's files use, and whether we
  have built it (2026-10-27).
- **Smooth animation (`--smooth`, ours, off by default):** Connor,
  creatures and objects move their parts smoothly between the stored
  frames (96 % of parts in Daventry; the rest still jump), and creatures,
  doors, chests, thrown items and bolts glide between the game's 15
  updates a second. Connor's rope climb too. The user's look
  (2026-10-25): limbs, gliding and the climb good.
- **Smooth joins (with `--smooth`, ours):** a change of movement is
  drawn mixed from the old pose to the new over 0.15 s (console `smooth
  join <seconds>`, 0 = off) where both movements' files share the part
  (Connor's own list: 83 % of changes; characters vary). Still jumps:
  Connor's walk ↔ run, and characters whose files are numbered
  differently (zombies, spriggans, the wizard, skeletons, orcs). Same
  frame time (logs). The user's look (2026-10-25): good; the length is
  left to tune with the console word.
- **Rope camera:** while Connor climbs, the camera glides along its path
  between updates (always, not only with `--smooth`; the user's look:
  good).
- **Animation timing:** doors, chests and every looping object (the
  windmill, torches, the well) play their loops at the traced speed and
  wrap, as Connor and the characters already did.

## Session A's Q172 and Q173 answers (2026-10-27, steps P-1, P-2)

Checked in the logs and unit tests; played by the user (2026-10-27):
working.

- **Camera cuts during a flight:** the flight goes on to its end, so
  later cuts keep their distance (Dead City's Shadow fight's last shot).
- **Dead City's Paddle puzzle:** the Paddle shows on its pedestal;
  walking into it plays Connor's push from his side, the pedestal turns
  and sinks, the Paddle comes back; the fourth one starts the laser.

## Script coverage batch 2, Dead City (2026-10-30, steps D-1 to D-7, fixes F-1 to F-6, G-1 to G-4)

Checked in the logs and unit tests; the hall and the jumps (F-1 to F-3)
also played by the user.

- **The death-hall stones:** Connor jumps from stone to stone, one jump
  per press toward his facing (or back), with the jump's own arc; the
  stone he would land on is lit; D-E-A-T-H in order teleports him on,
  a wrong stone back to the start; jumping back off the start strip
  leaves through the door. Connor rides the bobbing stones; his weapon
  is put away and can't be drawn there ("A weapon will not help me
  here."). The Clarity potion shows the five right letters. Not yet: climbing onto a stone 500 higher (Q177); the camera
  flight after a teleport is too fast (Q178).
- **Death's room:** after H, Death's scene starts at once: the far doors
  open, the torches light, Death talks (his mouth movements), the camera
  rolls as it flies, the key spins, flies to Connor and goes into his
  inventory, and Connor is sent back outside.
- **The halls' doors** stand where the start-up script moves them.
- **Objects moved by events** (`KQMoveEvent`), and copies a script
  loads while playing are solid when their type says so.
- **Script commands:** `tileExit`, `deadHallTeleport`, the react
  percents (Connor flinches on about two thirds of hits), the required
  weapon mode, `invClick`, `lightOnFire`, `setCamRelConner`, `walkSlope`
  (kept only), `changeBmp` (drawn on animated objects).

## Script coverage batch 2, Dead City, second part (2026-10-31, steps D-8 to D-11a)

Checked in the logs and unit tests only, **not played by hand**.

- **The blood drains** (`matchHeights`, `terAnimSwitch`): the liquid's
  surface sinks to its bed and the rivers switch to their drained
  picture (run from the commands; the scales themselves are not built).
- **Traps that look up the world** (`Lookup`): the Sylph's plates sort
  out her place once the world exists.
- **Spirit zones:** a passing spirit drains 20 % of Connor's maximum
  health if he is in its zone; a zone is safe once the spirit has gone
  (our fix of a likely original bug, the user's choice).
- **Wandering Spirits (`spirit1`–`spirit4`, `spiritW`, `Q217`):**
  breaking a `boxsmsp` crate wakes the four shapeless spirits from
  `Unborn` without joining the active monster list; they glide through
  walls and terrain at constant height toward Dead City's corners and
  zap Connor (`Normal`, raw damage `20` × combat level, `1.0 s`
  cooldown) while in sight and within `750` units (`sptrap01`/`sptrap02`
  wake them onto the active list without zapping; confirmed live by
  the user 2026-12-24).
- **Touching objects** (`ConnorCollision`): an object can react when
  Connor walks or falls into it, once per touch (Daventry's waterfall
  remark, Dead City's heart).
- **Attacks from scripts** (`KQAttackEvent`): traps hurt Connor by the
  game's hurt rule; the River of Death kills him.

## Session A's Q184–Q196 answers (2026-11-01, steps U-1 to U-9c)

Checked in the logs and unit tests only, **not played by hand**.

- **The tower skeleton's fall** in the right order, and its greeting's
  camera; it wakes when the camera flight back ends (Cue 201).
- **Far characters and animated objects freeze** in their last pose and
  wake when Connor comes near again; only those out of range go home.
- **Liquid damage:** deep poison, lava and swamp hurt Connor while he
  moves through them (by his level and the world's timers).
- **Drained rivers are dry ground** (footsteps and the water test follow
  the ground's current material).
- **The Scales of Justice:** the scales are in the world; Connor steps
  onto and off the dishes (the puzzle's scripts run).
- **Throwing rocks:** a click with the rock in hand throws it in an
  arc; it presses Dead City's plates, lies where it lands, and picking
  the rock back up raises the plate again (checked live by eye 2026-11-28).
- **Dead City's river-dipping boxes (`RiverControl`):** clicking a
  river box with `BrokenShield` or `IronLock` dips it with a camera
  cut, sheathing any weapon first, swaps it to `RustedBrokenShield` or
  `RustedLock`, and gives 2,000 experience once per box (checked in game
  by the user 2026-11-20).
- **Dead City's weepers (`KQWeepBolt`):** weepers fire invisible
  draining bolts that build an animated energy chain, loop their drain
  sound, hold Connor in `magicReact`, and drain plain health over 3 s
  until release or death (checked in game by the user 2026-11-20).
- **Smaller:** scripted attacks on characters, the spirit drain in whole
  numbers, `dropItem`; animated objects drawn from their movements
  (trees and flames that stood still now move).

## Dead City polish (Q197–Q198) and Script coverage batch 1 (2026-11-20, steps B1-1 to B1-8)

Checked by the user on 2026-11-20/21 for camera shake, `allowShadows`,
`Snowexit` mushrooms, `litehaze` (`B1-F2` haze buffer + `H`-key wireframe),
and help popups (`B1-F1`/`B1-F1b`); `Q197`–`Q198` and `loadAnim` checked in
the logs and unit tests only.

- **Dead City polish (`Q197`, `Q198`, logs only):** `Tile2`/`Tile3`/
  `Scales`/`Fall` state numbers, all six Scales camera cuts and `walkTo`
  exit, tower skeleton `0.2 s` delayed `KQMusic::pop mtower.aud`, and
  instant frame-0 follow snap after a camera cut.
- **Script language & shared hints:** unquoted `;` statement splitting
  (`Snowexit`'s 11 mushrooms spawn — seen out of bounds with the free
  camera, kept as-is per user), `inc`, `setcat`, `alias`,
  `getConnorFlag`, safe `mouseAction`, `KQGame::selectScreen`, and 14
  loading/world-start commands.
- **World shadows, dynamic `loadAnim`, camera shake & haze zones:**
  `allowShadows` on world load and live toggle (**checked by eye: works**);
  `KQCamera::shake` (**checked by eye: works**); dynamic `KQAnimOnce`
  spawning (`loadAnim`, logs only); and `KQHazer` proximity haze zones
  (`DeadCity`'s `litehaze`, `B1-F2` shared GPU haze buffer for O(1)
  `F8`/`setHaze`/`KQHazer` updates, quiet detail-only ramp logging, and
  wireframe+rings `H`-key marker: **checked by eye 2026-11-21**).
- **Help popups and F1 Help Book:** scripted (`doPopup`) and built-in
  beginner tips with `1.5 s` delay, `1.0 s` deferral, `3.0 s` cooldown,
  `Options.cs` `notStartingHelp`, startup `stopHelp`, `38×7` wrapping
  with key-name expansion, `intrface.aud` on open, `button1.aud` on popup
  clicks / arrows / Enter (confirmed live 2026-11-21; `Q199` part b
  group check open), game pause, instant close, and the 24-page **F1** Help
  Book (`Close`, `<<`, `>>` with Portal-style highlight and animations;
  **checked live by eye and ear 2026-11-21**).

## Script coverage batch 3 — Swamp (2026-11-21/22, steps B3-1 to B3-5)

Verified across `794` workspace unit tests and headless Swamp `--sound off`
viewer logs; checked live by the user on `2026-11-22` (Mandragores confirmed
working by eye; gas-tile puzzle mostly working with open bugs noted below;
other Swamp commands and liquid immunity not yet played by hand):

- **Swamp script helpers and liquid immunity:** `KQConner::pay`,
  `KQConner::setRelDamage`, `KQMonster::preSpecial`, `setFirstPerson`
  state tracking (note `2b`: clicking `Rtswdoor` plays Connor's hand-slot
  animation and speech in third person while first-person camera awaits its
  own step; user to verify original behavior later), and `Connor.kq` /
  `KQConner::addImmunity` / `Journey` liquid damage immunity masking (Swamp
  `0x100` vs Poison `0x40`) — still unit/log-verified only.
- **Swamp gas-tile puzzle (`KQSwampTile`, Connor `Tile2` state, Clarity
  highlights, 6 shooting totems, and projectile impact/rock sounds —
  checked live `2026-11-22`):** `Rtswdoor` (`hmhand`), puzzle cutscene start,
  10 × 7 `Tile2` movement/rock throws, safe tiles (`fiensafe.cs`), rock
  throws onto unsafe tiles, tile flame damage on Connor, Clarity
  highlighting the safe tiles (`B3-F2`), all 6 side shooting towers
  (`totem.01`–`06` firing `PRfire2.kq` / `endfrbl.kqs`, hitting and
  damaging Connor, `B3-F3`), and `B3-F4` (`Q201`: `KQObject`/`KQInterior`/
  `KQDoor` `ouchSound` defaulting to `sword.aud` at target origin on
  `fiengate1` wall impact and `prrock.kq`'s `rock.aud` on rock landings)
  all work (checked by eye and ear `2026-11-22`).
- **Mandragore (`KQMandragorTree` and `KQMandragorRoot` — checked live by eye
  `2026-11-22`):** shoulder-linked roots that follow tree turns, knock
  Connor back with `reactback`, sink temporarily when killed while freezing
  the tree's turn (`noTurn`), laugh at projectile hits (`0x4042`), and die
  permanently alongside the tree transforming into a solid `mt_dead.kqs`
  dead trunk (`20,000` XP).

## Script coverage batch 4 — Gnome (2026-11-22, steps B4-1 to B4-4)

Verified across `805` workspace unit tests and headless Gnome `--sound off`
viewer logs (**not yet checked live by eye in Gnome**):

- **Shop click helper & console clear (`conClickItem`, `cls`):** `conClickItem`
  synchronously clicks named objects (`INVITEM_BronzePlate` in Gnome's armory)
  without reach or `handsOff` checks, and `cls` cleanly returns `0`.
- **Alternate interior lightmaps (`useAlternateLightmap`):** `gnome13` and
  `gnome14` preload compatible alternate `.dil` lightmaps (`gnome13l.dil`,
  `gnome14l.dil`) and swap them on demand (persisted when returning to a kept
  world).
- **Rolling boulder (`KQBoulder`):** Gnome's `boulder` (`pushston.kqs`) freezes
  after `0.5 s` (`KQCueEvent 50`), rolls one animation update per Connor push
  step in `Push` state while staying frozen at rest, turns toward its push
  direction `+ 0.1 s` later (`KQMoveEvent`), and keeps its collider synced.

## Script coverage batch 5 — Barren (2026-11-28)

Verified across `875` workspace unit tests and headless Barren `--sound off`
viewer logs (**live re-check of solved `tiletps` re-entry and mid-puzzle/solved
save/load pending**; live check on 2026-11-28–29 confirmed initial puzzle completion,
iron center bridge crossing, prime locks, and vibrating tiles at full height):

- **Lava bridge tiles (`KQLavaTile`):** Barren's 35 lava tiles (`tile00`–`tile46`)
  unhide and bob on `Cue 2403` / `Cue 2402` (`0.1 s` / `7.0 s` rise/sink cycle),
  reverse smoothly mid-rise/sink on `Cue 2400` / `2401` / `2402`, keep animated
  root `travel` (`loops_move_base`) across animations so tiles vibrate at full
  rise height before sinking, lock onto permanent `*1` poses with `lvtile01`–
  `19.bmp` swaps, keep colliders synced, and preserve full state across saves
  and world changes (`SavedLavaTile`).
- **Lava prime puzzle (`Tile3`):** 5 × 7 grid state (`65,536`) with south/north
  bridges (`tiletps.cs`/`tiletpn.cs` -> `tiletps2.cs`/`tiletpn2.cs StartExit`,
  including `move Connor 0.` and `KQMoveEvent` re-entry teleport after solving),
  `mlava.aud` music push/pop, weapon sheathing, prime order `3 → 5 → 7 → 11 → 13 → 17 → 19`
  (`T3`–`T19.aud` + `lvtile03`–`19.bmp`), column-3 lock + `+50,000` XP +
  `Barren::Tile::Complete` + `ba_Order.bmp`, `Die` exit while locked, and
  `solved_tile3` + active `Tile3` save persistence (`SavedTile3`).

## Script coverage batch 6 — IceWorld & Snowexit (2026-11-28)

Verified across `875` workspace unit tests and headless `IceWorld` / `Snowexit`
`--sound off` runs (**live check confirmed Ice Dragon combat and `Snowexit`
`Archon` cutscene progression; live re-check of `chains.bmp` transparency and
mid-fight dragon save/load pending**; `Q210`–`Q211` open):

- **Ice Dragon (`KQDragonHead`, `KQDragonBody`):** `KQDragonHead` keeps gravity
  disabled (`Q210` open) so both heads stay suspended on the wall, home snap on
  `Wait`/loop end, 50/50 bite (`3000` Normal) vs fire breath (`6000` Fire +
  `draglfir.kq`/`dragrfir.kq` particle emitters + `5.0 s` cooldown), Flame Sword
  (`ID 1110`) melee cauterizing (`synge` + `6000/35/14/106/1`) vs regrowing
  (`lopt`, `dl_cut.kqs`/`dr_cut.kqs` `KQAnimOnce` `Cue 300`, `3.0 s` `deadPause`
  -> `rebirth`), `chains.bmp` pure-black colour-key cutout (`0x1000`, nearest
  filtering, `lighting=none`), mid-fight `SavedDragonHead` save/load preservation
  (keeping severed/cauterized heads intact and advancing cauterized count), and
  full dragon defeat (`ic_cave.bmp` map icon, `dragbody` Die `+50,000` XP,
  `dragdbox.kq` crystal box, and cleanup of heads/`dragwall`).
- **Ice pond & scripts:** `KQPuzzleCommand` (`pond.kq` 4-square step/remainder
  surface sequence), `KQObject::setGroupsActive3D[Far]` (live active-group masks),
  `playAvi` full-screen non-skippable movies, and Connor `"sendevent"` animation
  cues (`conpyr.anm` -> `shpyrmid` `Cue 1` fixing the `Archon` cutscene soft-lock).

## Script coverage batch 7 — Temples & stragglers (2026-11-28)

Verified across `875` workspace unit tests and headless `Daventry`, `temple1`,
`temple3`, and `temple4` `--sound off` runs (**Temple 1 sloshing footsteps,
Temple 3 sliding tile puzzle completion & door unlock, and Daventry house-doorway
`checkSave` popup all confirmed live by the user on 2026-11-28–29**; `Q212`
`camHeight2` default for Temple 3 camera height and Temple 4 live check pending):

- **Temple 3 sliding tiles (`KQPushTile`):** `order01`–`order09` push chain
  checks on a 5 × 5 grid, Connor snap + `tempush.anm` (`tempush`/`trypush`),
  `780`-unit slide step, `originalBmp`/`alternateBmp` skin swaps across all 4
  directional `.kqs` shapes so `order01`–`order09` show distinct puzzle pieces,
  and `11..33` solve cueing `door03a` (`Cue 1`) and locking all 9 tiles
  (confirmed completable and unlocking `door03a` live on 2026-11-29).
- **Temple 4 Lucreto & ending (`KQLucreto`):** `LucEnd` / `LucEndFar` 0-damage
  taunt (`7000 0 0 51 1`), `moveTime` idle guard, `changeDist` (`2000`) melee ↔
  ranged swaps, `KQConner::reduceHealth`, `KQMonster::setState Connor Die [Now]`,
  `killGame`, and `doCredits` (opening Credits when `playAvi` ends).
- **Temples 1/3/4 & Daventry stragglers:** `KQObject::setFootStepSound` (`temple1`
  sloshing footsteps confirmed live 2026-11-28), `KQCamera::setHeight2` /
  `setHeight` follow-camera height switch (`Q212` open for default `camHeight2`),
  `checkSave` session flag (triggered once across Daventry's 6 house doorways via
  `GAME/kq/walk_la.cs`, confirmed live 2026-11-29; `Daventry/savegmh.cs` is
  unused), and `KQMonster::clearstateChangeNotify` (`SCRIPT-COVERAGE.md`:
  `10/10` Connor states, `7/7` event kinds, and `133/136` commands built — only
  unregistered `beep` remains missing).

## The main menu (milestone M4, step 4f, 2026-11-23; done)

From `docs/behaviour/main-menu.md` (A, 2026-10-21). **Checked live by eye and
ear by the user (`2026-11-23`):**

- **Startup and `--skip-menu`:** `cargo play` opens the Main Menu at launch with
  `theme.aud` playing and `New` selected (`Save` and `Back to Game` dithered,
  `Load` enabled when valid saves exist in `MASK/save/`); `cargo play --skip-menu`
  (or `--no-menu`, `--world`, or gameplay test flags without `--menu`) skips the
  startup menu and launches straight into the world.
- **Navigation and popups:** `Up`/`Down` wrap around enabled items (`click.aud`),
  `Enter` or clicking picks an enabled item (`intrface.aud`), and popups
  (`NewConfirm`, `CorruptSave`, `QuitConfirm`, `Difficulty`) split lines over 38
  characters, move the button highlight with `Left`/`Right` (`click.aud`), press
  and hold buttons on down / trigger on release (`4g-F3`, checked live 2026-11-28)
  without moving the mouse pointer (`Cursgui.pba` matched to gameplay scale,
  `4f/4g-F4`, checked live 2026-11-28), and close or return to gameplay on `Escape`.
  Options/Graphics sliders and Credits pages/score layout (`Q206`) are also
  checked live by eye (2026-11-28).
- **In-game pause, New game, and death:** pressing `Escape` or clicking the top
  bar's mask button pauses the world clock and gameplay sounds (`0, 2, 3, 5`),
  hides the bars, captures a live 160 × 120 screenshot thumbnail in memory
  (nearest-pixel downsample quantized against `Saveload.ppl`, never written to
  `MASK/current.bin`, stored as `current.bin` with palette ID `999` in saved
  games; original 8-bit saves decode with the archive's `worldName` palette),
  starts `theme.aud`,
  and opens the menu with `Back to Game` selected; choosing `New` ->
  `Easy`/`Normal`/`Hard` fades `theme.aud` over 1 s, shows the Daventry loading
  screen with the red progress meter, sets the chosen combat level (`0.66` /
  `1.0` / `1.5`), and starts Daventry's opening scene (`stngrl.cs`); when Connor
  dies, the menu opens after 2.0 s (`handsOff`) with `New` selected and `Save` /
  `Back to Game` disabled. (`Load`, `Save`, `Options`, `Graphics`,
  `Remap Move Keys`, `Credits`, and `Replay Intro` are built in `4g`/`4h`.)

## Saved games (milestone M4, step 4h, 2026-11-26; confirmed live in `cargo play`)

From `docs/behaviour/savefile.md` (A, 2026-11-24; answers `Q207`). **Checked
via workspace unit tests, `kq8 save-verify`, headless Save/Load runs, and
live interactive `cargo play` checks (`4h-F1`–`4h-F4` confirmed 2026-11-26);
one-way compatibility only (original `Mask.exe` → KQ8R; KQ8R writes compact
delta `save<N>.vol` archives by user decision 2026-11-26):**

- **Binary `PERS` archives (`kq8-data` `save_pers.rs`, `kq8 save-verify`):**
  reads and writes 2-byte aligned `"PERS"` / `"DICT"` game-object blocks
  across all 28+ persistent classes (`KQGameState`, `KQWorldState`, `KQMusic`,
  `KQCamMover`, `KQMap`, `KQInventory` / `KQInventoryItem`, `KQDoor`,
  `KQChest`, `KQAnimObject`, `KQConner`, `KQMonster`, interiors, river
  controls, `KQState*`); `kq8 save-verify` parses all 24 saves in `MASK/save/`
  (`9,686` binary `PERS` chunks, `30` ASCII `.kq` chunks, `30` kept `.vol`
  archives) with `0` failures.
- **Saving and loading (`save_export.rs`, `save_import.rs`):** saving writes
  compact delta `PVOL` `save<N>.vol` archives in `kq8-artifacts/user/save/`
  with current world binary `PERS` chunks, `WorldVar.cs`, `newWorld.cs`
  (`setCurrentTime`), embedded ASCII kept `.vol` archives (`worldVolumes`),
  ASCII maps (`maps`), `current.bin`, and `kq8r_meta.txt` for KQ8R-specific
  extras (intended for KQ8R, not full `Mask.exe` world snapshots); loading
  reads original `Mask.exe` `save<N>.vol` archives directly
  (`MASK/save/save1.vol` and `save18.vol` verified headlessly) as well as
  KQ8R saves (including legacy `4g-4` `kq8r_state.txt` fallback), restoring
  Connor's exact 3D pose, mid-climb rope state, camera view, doors, opened
  chests, corpses, active speech, loose world items, music stack, clock,
  timed events, `prior_gone`/`prior_kept_states`/`came_in` across re-saves,
  and `world.cs <World> Begin` without replaying first-time cutscenes.
  (`Q208` and `Q209` remain open for `worldFlags`, `KQDoor::state` `0`/`3`,
  `KQConner::doMode`, `STATS.AUD` load silence, and bottom-bar slot blink.)

## Optional lighting experiment (path-tracing branch)

[Volumetric fog](VOLUMETRIC-FOG.md) adds drifting mist with ray-traced sunlight, shadows and dynamic point lighting in Daventry with tracing enabled and Enhanced height fog on. Choose Options > Graphics > Volumetric Fog or launch with `--pt-fog`. Quality starts Off. Medium, High and Ultra support adjustable density, ground mist, sunlight and local glow. Local glow uses Bounce with Local Lights enabled. Turn on Ground Mist and Interactive Mist for a short wake behind Connor as he walks or runs. Interactive Mist starts off.

On the [experimental launch](PATH-TRACING.md#try-one-real-time-bounce),
Daventry terrain and static buildings receive sunlight, skylight and up to
eight diffuse bounces. [Lighting reconstruction](PATH-TRACING.md#fullscreen-lighting-reconstruction)
adapts these samples to the display size. Press **]** to compare with the
usual maps. The launch request is ignored with `--original`.

`cargo run --release -p kq8-pt-lab` checks hardware ray queries in a
synthetic room, measures one diffuse light bounce and writes comparison
images. Vulkan and DX12 passed on one RTX 4060 Ti. This separate tool
does not change either game mode. See the [test results](PATH-TRACING.md#hardware-test).

## Viewer helpers (not in the original)

- **H:** shows things the game hides or never uses: triggers and
  invisible click boxes appear as translucent bounding boxes with
  wireframe outlines matching their real volumes, color-coded by what
  their script does: **red** damage/death (`KQSpiriTrap` or scripts with
  `KQAttackEvent`, `KillConnor`, `lightOnFire`, `reduceHealth`,
  `setRelDamage`), **orange** rope zones (`setRope`), **purple**
  portals (`Portal`), **blue** music zones (`KQMusic`), **soft gray**
  walk/run zones (`walk_la.cs`, `run_la.cs`, `setRun`), **cyan**
  generic triggers (voice lines, cutscenes, plates, etc.), **yellow-gold**
  `RiverControl` click boxes, and **green** for other boxed unmodeled
  objects; `KQHazer` proximity haze zones draw **wireframe-only** (no fill
  walls) with a **teal-mint** outer cube and 3 orthogonal `radius` sphere
  rings plus **yellow-lime** `innerRadius` horizontal ring and vertical
  cylinder guides; single-point objects (sound sources, emitters, point
  lights, music, or unmodeled `.anm` characters) appear as 1 m cubes
  resting at their origin; unused models appear normally.
- **U:** shows the hidden ground under the water (the "floor"): first
  press both (the visible ground see-through where the floor differs, the
  floor tinted blue where lower, red where higher), second press the
  floor only, third press back to normal.
- **F:** a free flying camera.
- **F5:** free flying camera and back. Connor's movement controls pause while flying.
- **F6:** teleport Connor to the camera's current position (exiting free camera if active).
- **F7 / F8:** lift Connor high / a little and let him fall.
- **F7:** the light of the ground and the objects as in the game (x1,
  default), doubled (x2), or off (full bright); the mode is shown on
  screen. x1 is the default because it matches the original by eye
  (user, 2026-10-14, ground).
- **F8:** haze (distance fog) on or off; shown on screen.
- **F9:** dynamic lighting on or off, like the original's video option:
  point lights on the ground, walls and floors come and go, and the
  ground swaps between its shadow map and light map; shown on screen.
  Models keep their point lights either way. Checked by eye by the user
  (2026-10-17): the moving lights go, the baked ones stay, and all come
  back.
- **F12:** shows or hides the on-screen debug text overlay (`H`, `U`,
  `F7`/`F9`, `F8`, `F4`, `F3`, and the bottom-left camera coordinates;
  hidden by default).
- **Command console:** type script commands in the terminal that runs
  the game (`give SmCrossbow`, `move Connor 3 0 0 2000`, `where`,
  `help`); each runs at the next update as if a script ran it, and the
  terminal shows its result. You type on the terminal's bottom line
  (Up/Down: earlier commands); the game's output scrolls above it.
  Own words: `list items|weapons|armor|potions|quest|creatures|doors|
  chests|objects [word]`, `find`, `inv`, `stats`, `heal`, `xp`, `god`,
  `ai`, `goto <name>`, `spawn <item>`, `kill <name>` / `kill near`,
  `reload` (takes the world down and builds it again, Connor where he
  stands; entity, asset and memory counts in `viewer.log`), `goworld
  portal <file>` (through a portal file: Connor and the camera at its
  places, its arrival movement, then its exit script), `goworld
  <world> [x y turn]` (to another world; Connor's stats, items, ready
  weapon, running potions, flags and map marks go along; each change in
  `kq8-artifacts/logs/world.log`). Also in `kq8-artifacts/logs/console.log`.
- **Graphics API** (`--renderer`): draw with Vulkan or DirectX 12 instead
  of letting the graphics library choose; `viewer.log` says which one
  ran. Checked by the user 2026-10-16 on Windows with one NVIDIA card;
  not tested on Linux or other graphics cards. OpenGL is not built in.

## Launch options (viewer)

Add them after `cargo play`, for example
`cargo play --world Daventry --frames 120` (the same as
`cargo run --release -p kq8-viewer -- --world Daventry --frames 120`).
With no model name the world's ground opens; `--model` opens one model.
`cargo play --help` prints the list of options.
"Test" options drive Connor from the command line so a run can be
repeated and checked in the logs. They do not change the game's rules.

### Showing things

- `--original`: classic 1998 mode — caps the frame rate at **15 FPS**,
  uses the untouched original Options and Graphics menus, stores its own
  isolated `Options.cs` and `movekeys.kq` under `original/` (starting
  from stock `MASK/` defaults while sharing `save/`), ignores `kq8r.cfg`,
  and locks all M7 enhancements off (including `--smooth`, `--corners`,
  and `F6`). Without `--original`, KQ8R launches with the Enhanced Options
  menu (**Enhanced Graphics** with Windowed/Borderless/Fullscreen display
  mode, optional `FPS Limit` `Unlimited`/`15`/`30`/`60`/`120`/`144`,
  lighting, shadows, and brightness; **Enhancements** with Smooth
  Animations, a `Smooth Join` blend slider (`0–500 ms`, default
  `150 ms`, active when Smooth Animations is on), Widescreen HUD,
  Enhanced `3rd-Person Camera` orbit toggle, and Enhanced `1st-Person
  Camera` FPS toggle) using the original KQ8 fonts, background, and
  sounds. Default Enhanced first launch is
  Windowed `960×720` (4:3) with Unlimited FPS, Smooth Animations off, and
  Widescreen HUD off; M7 settings are saved in `kq8r.cfg` alongside
  `Options.cs`.
- `--skip-menu`, `--no-menu`: skip the startup Main Menu and launch
  straight into the world (`--world` and gameplay test options also imply
  `--skip-menu`; pass `--menu` to start on the Main Menu even with other
  options).
- `--world <name>`: which world to load (default `Daventry`; implies
  `--skip-menu`). The names are listed in [README.md](../README.md);
  `--world` with no name prints them.
- `--model <file>`: show one model on its own, e.g. `--model smlchest.KQS`
  (default: no model, so the ground opens). Add `--palette <file>` to
  colour it with another palette; that option works only with `--model`.
- `--light x1|x2|off`: how the ground and the objects are lit at the
  start (default `x1`). F7 changes it while the window is open.
- `--corners on|off`: the bottom bar's left and right panels at the
  window's edges on a wide window (default `off`, as the original). F6
  changes it while the window is open.
- `--haze on|off`: haze at the start (default `on`). F8 changes it while
  the window is open.
- `--smooth`: smooth animation (ours; off without it): models drawn
  part-way between their frames, creatures, doors, chests, thrown items
  and bolts between the game's updates, and a change of movement mixed
  over 0.15 s. The console words `smooth [on|off]` and `smooth join
  <seconds>` change them while playing. Drawing only: the game keeps
  its 15 updates a second.
- `--dynamic on|off`: dynamic lighting (point lights painting the
  ground and building surfaces), instead of what `Options.cs` says. The
  game's own files are not changed.
- `--sound on|off`: play sound through the sound card (default `on`).
  `off` still runs the sound rules and writes `sound.log`.
- `--renderer auto|vulkan|dx12`: which graphics API draws the picture
  (default `auto`: the graphics library chooses, Vulkan on our test PC,
  and the `WGPU_BACKEND` environment variable still works). `vulkan` and
  `dx12` force that one. OpenGL is not built in. `viewer.log` says which
  one was used (`renderer: asked ... got ...`).
- `--game <folder>`: where the game's files are (default `MASK`). The
  environment variable `KQ8_GAME_DIR` sets the same folder.
- `--frames <number>`: close the window by itself after that many frames,
  and write the result line in the log. Useful for tests.

### Starting Connor somewhere (ground view only)

- `--at X,Y,H`: start him on the ground at X, Y, facing heading H in
  radians (instead of where the world's script puts him).
- `--lift <number>`: lift him that high once at the start, then let him
  fall. Same as the F7 and F8 keys (5,000 and 2,000).

### Moving Connor (ground view only)

- `--hold F,T,R[,N]`: hold forward (1 forward, -1 back), turn (1 left,
  -1 right) and run (1 on, 0 off) instead of the keys. With the fourth
  number N, forward and turn are let go after N updates. The turn key
  counts as pressed once at the start and let go at N. `F,T,R,FROM,N`
  holds them from update FROM to N; repeatable.
- `--turn N[,1|-1]`: press a turn key before update N + 1 and keep it
  pressed (1 left by default, -1 right). It is one press: after an
  automatic turn it does not turn him again (as a held key in the
  original).
- `--jump N`: press Jump once, before update N + 1 (repeatable).

### Clicking and items (ground view only)

- `--click NAME,N`: click the object called NAME before update N + 1. Can
  be given more than once. It skips the line-of-sight test (see below).
- `--aim NAME,N`: like `--click`, but the click only works if the camera
  can see the object, as in the game.
- `--swing NAME,N[,big]`: at update N ready Connor's hand weapon (if none
  is ready) and swing at the creature NAME (`big`: the Shift swing).
- `--combat-level 1|2|3`: the combat level before the creatures enter
  the world (0.66 / 1.0 / 1.5).
- `--item TYPE`: give Connor an item of that type (called `TestItem`)
  and put it in his hand, for example the key that opens the castle
  keep's doors.
- `--key NAME,N`: press a panel key before update N + 1 (`space`: put the
  bottom bar away or bring it back; `tab`: the map; `1`–`8`: use a slot),
  or click a control of the bars or the map (`left:IDCTL_INVBAR_GOLD`,
  `right:IDCTL_HEALTHBAR_1`, `left:IDCTL_MAPWIN_RIGHT`, names as in
  `Gplayscr.gui`); `mappan:DX:DY` / `mapzoom:DX` drag the magic map by so
  many layout pixels; `menu:open`, `menu:up`, `menu:down`, `menu:left`,
  `menu:right`, `menu:enter`, `menu:escape`, and `menu:click:<item>` drive
  the Main Menu. Can be given more than once.
- `--kept-maps SAVE`: other worlds' maps from an original saved game
  (`MASK/save/save18.vol`, read only), marked visited, for the map's page
  arrows.
- `--command "WORDS",N`: run one script command before update N + 1,
  as if a script did (words split at spaces; no variables). For example
  `--command "KQMonster::speak Wizard Connor 1000 4 0 8 1 1",30` makes
  the Wizard say a line. Can be given more than once.
- `--begin`: run the world's `world.cs Begin` at launch too (it runs on
  every world change anyway); Daventry's plays the opening scene.
- `--console "WORDS",N`: type one console line before update N + 1 of
  the world shown then, e.g. `--console reload,40`. Each is used once;
  after a world change the updates count from 0 again, so for three
  reloads use rising numbers (`reload,40`, `reload,80`, `reload,120`).
- `--right N`: the right (camera-move) button counts as held from update
  N on, for a conversation: the camera stops cutting between the
  conversation cameras and turns around the person Connor talks to.

An "update" is one step of the game's rules, the same step each time you
run the test. Unknown options and bad values stop the viewer with a
message that shows the usage.

## What doesn't work yet / known issues

- **Known bugs:** Dead City's `rat1` walks off the world's south edge in its first second; walking into Daventry's waterfall leaves Connor `submerged` in its pool where turn/back keys no longer move him.
- **Original-game bug kept as-is:** Opening Swamp's `Chest1` while carrying `Fists` (or a weapon lacking `rise`) softlocks in `handsOff 1`, matching the original game's crash (unreachable in normal progression).
- **Low-priority parity details (non-blocking):** `setState Connor Wait` from jump/push/rope/talk/throw, camera far plane following `setHaze`, deleted/far building walls staying solid, point lights lighting non-visible surfaces of a drawn building, `--smooth` shadows/some transitions, and mouse recentring near window edges.
- **Intentionally deferred:** Barren lava `ontop` sinking (barely works in original), monster liquid/poison damage (monsters don't die in poison/lava in original), and minor easter eggs (`KQCueEvent 9877`, `offej.cs` `KQObject::setGroupsAlways`).
- **Untested live:** Full start-to-finish live playthrough, Linux build/runtime, and `Q224`–`Q226` / ranged fleeing if not checked yet.
- **Collision:** some objects have no box in the game's table and stay walk-through (as in the original).
