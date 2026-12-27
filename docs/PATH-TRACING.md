# Path tracing in KQ8R

**Daventry prototype · 2026-12-27 · branch `path-tracing` · base `5e87b3f`**

## Next session and lighting roadmap

**Start with Daventry's atmosphere.** The player tried the prototype,
liked the direction and found it much brighter than the original. Keep
the gloomy mood while retaining the detail that bounced light brings to
shadows. The existing prototype traces terrain lighting once at load time.
The following stages are proposals. Each should be useful on its own.

1. **Brightness and fog.** First tune the sun, sky and minimum light in
   `crates/kq8-pt-lab/src/sun.wesl`. Compare the same camera positions
   at spawn, in open sunlight and beside a shaded wall with **]**.
   Log ground colours at each spot. The original 47% grey at spawn is
   a reference, not a target for every surface. Then try a separate
   fog adjustment for distance and colour, preserving scripted haze
   changes and keeping distant silhouettes readable. Keep the comparison
   mode faithful to the existing lighting and fog.
2. **Buildings.** Extend the bake to walls, roofs and interiors. Preserve
   authored light switches and check for seams where walls meet terrain.
3. **Real-time shadows.** Start with a moving door and Connor, then
   monsters. Check moving silhouettes against the displayed pose.
4. **Moving and changing lights.** Try a torch, then spells and fire.
   Check that light follows its source and disappears when it goes out.
5. **Reflections.** Start with water, then try armour and weapons where
   the material warrants it.
6. **Full real-time path tracing.** Compare tracing multiple bounces each
   frame with the hybrid approach in motion. Measure noise, trails and
   frame times before deciding whether to replace any more baked lighting.

Continue in the `path-tracing` worktree. Keep all enhancements opt-in,
preserve the `--original` bypass and use the launch instructions below.
If already in the worktree, skip the `Set-Location` line.

## Try it in Daventry

From the main project folder, run these commands in PowerShell.

```powershell
Set-Location .worktrees\path-tracing
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --path-tracing
```

Walk outside and press **]** (right bracket) to switch the ground
between the newly traced map and the original. Try the same view in
open sun and beside a building. Press again to restore traced lighting.
Use normal lighting strength for comparison. Full-bright debug lighting
ignores both maps. The key is only active in the opt-in prototype.
Adding `--original` overrides the request. The regular build and an
Enhanced launch without the request keep the usual lighting.

**What this tests.** The card traces paths once while Daventry loads.
This is called baking. The viewer feeds the actual ground triangles
and placed opaque building geometry into a temporary GPU scene.
At each ground sample the shader checks the direction of Daventry's sun,
then traces 24 directions over the surface. Light can come from open
sky or reflect once off another surface. The reflected colour uses a
texture average. The warm sun, cool sky and minimum brightness are
experimental art choices. The ordinary ground shader uses the result
in place of the stored map and still handles fog and moving lights.

**Limits.** Only terrain receives the new illumination. Buildings
can block and reflect light but retain their own authored shading.
Props, characters, doors and particles are outside this static pass.
The grid and four-bit colour channels limit shadow detail. Seams,
leaks, noise and lighting differences at walls are possible. A separate
graphics device adds load time and temporary memory. Auto can select
a different adapter for the bake than for display. Select
`--renderer vulkan` or `--renderer dx12` to choose the same API for both.
No persistent cache or setting is written. Reloading reconstructs
the map and starts with tracing enabled again. Other worlds retain the
normal renderer. Check `kq8-artifacts/logs/viewer.log` for `PT:` to see
whether the bake succeeded or the original map was kept.

### In-game measurements on the RTX 4060 Ti

Daventry supplied 32,768 terrain and 39,284 building triangles. The
2,049 × 2,049 map took 715 ms on Vulkan and 838 ms on DX12 in separate
launches. Both lit 892 ground meshes. At Connor's starting point the
ground multiplier changed from 47% grey to 67% red, 67% green and 60%
blue. The scripted comparison switched to 513 × 513 and back. A reload
rebuilt the larger map in 781 ms on Vulkan. These are log checks.
The player reported the brighter appearance. Physical keyboard input
and live frame rate are **not tested** by the implementation session.

## Hardware test

Run from the project root in PowerShell. The lab does not open the game
or require an install. It creates its own test room in memory.

```powershell
Push-Location .worktrees\path-tracing
cargo test --offline --locked --release -p kq8-pt-lab
cargo run --offline --locked --release -p kq8-pt-lab
Get-Content kq8-artifacts\logs\pt-lab.log
Pop-Location
```

Expect five tests to pass. On this PC the last line is
`passed=2 failed=0`. Append `-- --vulkan` or `-- --dx12` to the run
command for one API. The lab skips software adapters and missing ray
support. It exits with an error if no hardware test passed or any
attempt failed. Each run replaces the log and successful previews for
the tested adapters. Check the log before relying on earlier files.

In the branch folder, open `kq8-artifacts/pt-lab/Vulkan-0/` or
`kq8-artifacts/pt-lab/Dx12-0/`. Compare `direct.png` with `bounce.png`
at the floor beside the red wall. The first has only direct light.
The second averages 256 random paths at each visible surface, with one
diffuse bounce per path. In `no-wall.png` the red wall is removed.
`one-sample.png` and `four-samples.png` show the cost of using fewer
paths in image quality. All five use the same camera and exposure.

**Evidence from three runs on the NVIDIA GeForce RTX 4060 Ti** using
the project's locked wgpu 30.0.1 (Vulkan driver 621.47 and DX12 driver
32.0.16.2147). Both APIs enabled experimental ray queries, built the
triangle search tree and ran the shader. Microsoft's software adapter
also advertised the feature and was excluded. No engine upgrade needed
for this test.

Both APIs measured the same 2,295 sheltered floor pixels. Their average
red light in linear units went from 0 with direct light alone to 0.09758
with one bounce. Removing the wall reduced it to 0.02271. This isolates
the wall's contribution. With four samples the typical red error against
the 256-sample image fell from 0.11778 to 0.05833 (root mean square,
which weights large errors more heavily). The short renders use the first
samples of the same sequence, so the reference is approximate.

| Resolution | Paths per visible surface | Vulkan median, ms | DX12 median, ms |
| --- | ---: | ---: | ---: |
| 480×360 | 1 | 0.063–0.073 | 0.064–0.065 |
| 480×360 | 4 | 0.143–0.166 | 0.146–0.148 |
| 960×720 | 1 | 0.235–0.272 | 0.236–0.237 |
| 960×720 | 4 | 0.548–0.635 | 0.548–0.552 |

Ranges cover three runs of 32 timed passes per setting. The slow end
varied more. At 960×720 with four samples, the highest 95th percentile
was 1.009 ms. These are **graphics card timings for one shader** in a
fixed 28-triangle scene with one point light. The test excludes tree
construction, moving meshes, textures, noise filtering, display, image
copies and simulation. It cannot predict game FPS or pick a winning API.

The remaining sections describe the longer-term renderer design.
The hardware figures above apply only to the standalone lab.

## What would change on screen?

Today the graphics card projects triangles onto the screen and colours
their pixels. This is **rasterization**. Much of the light and shadow
already lives in lookup images called **light maps**.

Imagine a torch beside a red wall. A ray from the floor towards the
torch can tell us whether a barrel blocks the light. That gives a shadow.
A path tracer also samples a route from the camera to the floor, to the
red wall and then to the torch. Some red light reaches the floor even in
shadow. Averaging many such random paths estimates indirect light. A few
paths give a grainy result. Reusing earlier frames helps until something
moves, when old light can leave a trail.

| Option | What we would get | Where to decide |
| --- | --- | --- |
| Traced shadows alone | Moving silhouettes and contact with the ground. No bounce. | Use as a cheaper comparison if that accounts for most of the improvement. |
| Hybrid lighting | Keep drawing visible surfaces as today, trace selected light paths from them. Can include real bounces. | Best candidate for play if the experiment succeeds. |
| Full path tracing of the 3D world | Follow rays from the camera through multiple surface interactions. Can include reflections and light from outside the view. | First use as a slow reference for a still scene. Consider real time only if it beats the hybrid in motion at acceptable cost. |

Menus, text, inventory, maps and movies keep their existing drawing.
Better lighting cannot add detail to a flat texture or round off a
low-polygon face. It can make both more obvious.

## Boundaries for future viewer integration

- Keep viewer integration in `crates/kq8-viewer/src/path_tracing.rs`
  with GPU code in the optional lab library. Use a default-off Cargo feature
  named `path-tracing` and a separate runtime request `--path-tracing`.
  Keep the normal build free of extra runtime
  libraries, shader compilation and graphics requirements.
- Resolve launch mode once in `main.rs` **before** graphics setup. Follow
  the existing `GameMode` check. Keep `--renderer` for the graphics API
  (the way the program talks to the card). Lighting is a separate choice.

| Launch condition, checked in order | Required outcome |
| --- | --- |
| `--original`, even with both flags in either order or a saved preference | Original wins. Skip all enhancements, enhanced config, tracing probes, plugins, buffers and passes. Preserve the classic menus, isolated config, 15 FPS cap and existing saves. |
| Enhanced without a request | Existing renderer and settings. No tracing work. |
| Enhanced request, feature absent or unsupported on the selected device | Explain once in `viewer.log` and use existing rendering. No silent API switch. |
| Enhanced request, feature built and supported | Enable only for a compatible world view. Keep a way back to normal drawing. |

Parse the request even in a normal build so it cannot defeat Original by
causing an unknown-option error. Never require tracing features on the
ordinary device. Check support **before** requesting optional device
features. If safe negotiation fails, keep the experiment in a separate
test build. A driver crash may need a restart. No automatic retry loop.
Leave the setting launch-only until stable. A future menu choice belongs
only in Enhanced Graphics and `kq8r.cfg`, with a restart if needed.

Give the renderer a **read-only snapshot** of the current view after
camera, animation blending, visibility, lights and transforms settle.
Reuse the loaded meshes, texture handles, poses and light lists. Keep
small hooks at startup and world teardown. No second loader, script
interpreter, camera, collision or save system. Use the same fresh-install
sources through `kq8-data`. No generated game files or new art packs.

## Work in separately reversible steps

### 1. Establish cost and prove the off switch (Daventry launch checks done)

Record the ordinary build first. Then test the launch table with simulated
capabilities, including a forced failure. Count tracing allocations and
passes. Both must be zero in Original and ordinary Enhanced. Compare the
same scripted inputs, camera and game state to the baseline.

The workspace locks Bevy 0.20.0 and wgpu 30.0.1. The current lockfile
has no `bevy_solari`. Treat Solari, the optional lighting approach in
[M7 ideas](M7-IDEAS.md), as a candidate. Its fit here is **not tested**.
First prove a tiny scene on the locked versions. Check whether it can
consume our surface data, moving geometry and light types, how it filters
noise, and whether it changes startup in the off modes. A lighting demo
alone does not prove full path tracing.

Test the actual card, driver, graphics features, memory limits and shader
compilation separately with Vulkan and DX12. Start with one working
combination. A working normal renderer proves little about ray support.
If necessary, try a small custom shader that asks the card which triangle
a ray hits. A slow CPU reference can answer art questions on an unsupported
card, but cannot predict play speed. Defer engine upgrades, native graphics
backends and external noise filters pending a separate cost, licence,
offline packaging and compatibility review. Stop for discussion before a
large refactor.

### 2. Answer the lighting question cheaply

1. **Done in the lab.** Verify a tiny test with a blocker and coloured wall. Fix the random
   seed. With direct light blocked, enabling one diffuse bounce should
   raise the nearby floor's red channel. Remove the wall and repeat.
2. Freeze a snapshot of Daventry ground, one building and opaque props.
   Reuse `to_bevy` for orientation and scale (100 game units per display
   metre), triangle winding, texture coordinates and palette colours.
   Build a **BVH**, a tree of boxes that lets a ray skip most triangles.
   Include nearby blockers outside the camera view. Check hit distances,
   missed surfaces, backwards faces and light leaking through seams.
3. Use matte surfaces, one sun and an existing point light. Start with
   camera rays and one indirect bounce. Average samples while stationary.
   Compare direct-only and bounced results at identical exposure. Record
   brightness in lit and sheltered regions, noise and time to settle.
4. For the playable comparison, keep rasterized camera visibility. Supply
   depth, surface direction and unlit colour to a separate lighting pass.
   Trace at reduced resolution first. Run the same camera route with
   ordinary lighting, direct shadows, then one bounce. Get the player's
   preference in motion before investing in the other worlds.

**Stop here** if even a still scene needs extensive repainting, if the
ordinary build changes, or if the cheaper version already delivers the
desired look. Judge the moving test separately from the still image.

### 3. Budget for moving scenes

- **Animation is the main geometry risk.** `anim_gpu.rs` stores point
  indices and poses. `object_light.wesl` assembles the final shape on
  the card. Merely copying a mesh can leave a moving door casting a
  closed-door shadow. Share static geometry, move rigid copies by
  transform, update the boxes for deformations and rebuild changed
  triangle layouts. Use the same smooth joins as the displayed pose.
  Start with a door and Connor. Check sampled pose positions against
  the animation pack. Avoid copying every frame back to the CPU.
- **Noise and motion.** Track where each surface was last frame. Average
  only matching samples and filter neighbours without crossing edges.
  Reject newly uncovered pixels and reset history on cuts, F2/F5,
  teleport, resize, load and world changes. Test trails behind weapons,
  flashes, moving lights, thin grass and fast mouse turns. The game
  updates at 15 Hz while drawing can be much faster.
- **Visibility.** Follow live hidden, deleted, copied and distance states
  without changing AI activation. Distinguish off-camera objects from
  deliberately hidden ones. Handle cutout holes before taking a hit.
  Exclude projected shadow meshes, debug helpers and first-person arms
  from world blockers. Keep translucent effects, particles and animated
  water on existing passes initially, with correct depth. Refraction,
  mirror water and volumetric fog can wait.

### 4. Preserve the game's lighting cues

KQ8R shades ground, buildings and models differently. The current shaders
already combine textures with brightness, haze and lighting. Adding a
second lighting pass to their final colour would count light twice.

| Input | First policy | Failure to test |
| --- | --- | --- |
| Ground maps and building `.dil` maps | Start from unlit texture colour where tracing replaces lighting. Keep the original maps as a comparison. Keep entire special interiors on existing lighting until their switches work. | Double shadows, missing indoor illumination or a puzzle switch with no visible effect. |
| Ambient, suns and carried or scripted lights | Reuse directions, colours, ranges and enable states. Tune intensity separately. Give each contribution one owner. Preserve dynamic lighting, `allowShadows` and category switches. | A torch lighting the room twice, a hidden lamp left on, or darkness in Temple 3 where sun strength is zero. |
| Full-bright puzzle surfaces, swapped textures, invisible objects | Follow current material and visibility changes. A bright surface need not emit light. | Lost Dead City clue or Swamp reveal, glowing labels, solid shadows from holes. |
| Haze, brightness and distance cuts | Accumulate light in linear colour, where doubling a number doubles light. Convert to display brightness once, preserve scripted haze and apply UI afterwards. | Washed-out menus, exposed distant scenery, seams between old and new surfaces. |

Test Gnome's fuse box (`gnome13`, `gnome14`) and Temple 4's altar
(`temple`) in both states. Log the selected map and resulting change
on affected surfaces. The maps encode artistic choices. They do not
uniquely identify the position or power of the lamps that produced them.

### 5. Measure manual work before expanding

The prototype needs **no hand-painted texture set**. Reuse colours and
transparency, default to matte, and count visible uses by world and
material. Review the most visible exceptions first. Add small rules for
metal, water and actual emitters only where justified. Record ambiguous
cases for review. Work from stable material identities, since the same
filename may have different uses across worlds.

Budget one initial review each for outdoor Daventry, a dark Temple 3
interior and Gnome's switching lights. Count unique overrides, rooms
needing hand-placed lights, minutes per fix and retest time. Separate
shared fixes from world-specific ones. For example, 10 unique fixes per
world at 10 minutes each across 12 worlds would be 20 hours **just for
edits**. This illustrates the calculation, not a measured workload.
If every room needs rebuilding, keep authored lighting there or stop.

For one developer familiar with Rust graphics, allow **days** for a
capability check, **weeks** for a useful static and moving comparison,
and **months** for robust animation, noise reduction and all-world
testing. These are rough planning ranges assuming the locked stack works.
A custom real-time renderer or manually relighting every room could
dominate the project. Re-estimate after steps 1 and 2.

## Acceptance checks for future implementation

Proposed performance target for discussion, **not a measurement**.
Start at 960×720 output. At 60 FPS the whole frame gets 16.7 ms, at 30
it gets 33.3 ms. Half width and height give 172,800 samples per frame
at one sample per pixel, versus 691,200 at full size. A sample can take
several rays. Keep the UI at output resolution.

- After warm-up, repeat the same route three times per mode with the
  same resolution, cap and API. Log median and 95th percentile frame
  times (95% of frames finish within that time), graphics pass times
  when available, build and update cost of the tree, peak graphics
  memory, load stalls, sample count and history resets. Separate first
  launch from steady play. Record missing counters as unavailable.
- Aim for the 95th percentile within 33.3 ms on the chosen test machine,
  then try 16.7 ms. If movement is grainy or slow even after reducing
  resolution and bounces, keep a hybrid or a still-image tool only.
  Neither performance nor appearance can be inferred from triangle count.
- Compare save, reload, leave and return, including a moved door, an
  alternate light map and a carried light. Check `save_state.rs`,
  `save_game.rs`, `save_export.rs`, `load.rs`, `door_view.rs` and
  `world_build.rs`. Reconstruct from restored state. Never serialize the
  tree, light history or graphics mode. Clear old world resources and
  check for growing memory over repeated visits. Verify cross-mode saves,
  thumbnail capture and normal camera, hit and script results.
- Before release, test every world, both APIs where available, absent
  features and forced fallbacks. Use numeric logs in
  `kq8-artifacts/logs/` for automated checks. Player judgement in motion
  is the final check for readability, atmosphere and trails.

### Proposed test commands

Run inside the branch working folder. These broader scenarios are
**not tested** as a set. Gnome still uses authored lighting. The last
command uses a disposable save called `test` in that folder. Use
`--turbo` for repeatable logic checks only, never for speed comparisons.

```powershell
cargo play --game ..\..\MASK --world Daventry --renderer vulkan --frames 600
cargo play --game ..\..\MASK --world Daventry --original --frames 120
cargo test -p kq8-viewer --features path-tracing path_tracing::
cargo run --release -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --path-tracing --original --frames 120
cargo run --release -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --path-tracing --renderer vulkan --frames 600
cargo run --release -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Gnome --path-tracing --turbo --command "useAlternateLightmap gnome13 1,10" --console "save test,30" --command "useAlternateLightmap gnome13 0,50" --console "load test,70" --frames 400
```

Check the launch table in the log, repeat with `dx12` where available
and reverse the two flags. Require an actual traced frame for a positive
test. Gnome should report on, off, then restored on with fresh history.

## Keeping pace with main

**Continue fixing main.** A Git worktree is a second checkout with its own
files and staging area. The project root stays on `main`. The experiment
lives in `.worktrees/path-tracing`. Run from there with the explicit game
path above so development logs and test saves also stay separate.
Uncommitted files live only in that folder. A branch name alone does
not back them up.

At the base revision, the last 40 commits (`git log -40 --name-only`)
touched `MODLOG.md` in 37, `menu_view.rs` and `door_view.rs` in 13 each,
`main.rs` and `world_build.rs` in 11 each, and each of the three main
lighting shaders in one. These are overlap indicators, not conflict odds.

- **Usually small effort** for independent gameplay fixes. Keep the
  experiment in its own files and postpone menu edits. Expect occasional
  manual combinations of log entries at the top of the same file.
- **Review carefully** after changes to camera order, material layouts,
  visibility, animation packing, save restoration or world teardown.
  A clean text merge can still leave shadows one frame behind.
- **High effort** if both branches redesign rendering or upgrade Bevy
  independently. Coordinate upgrades on main and bring them across early.

After the branch work is committed with approval and the worktree is
clean, bring main into the experiment weekly while active and after
renderer changes. These future commands run from the project root.

```powershell
git -C .worktrees/path-tracing status --short --branch
git -C .worktrees/path-tracing log --oneline HEAD..main
git -C .worktrees/path-tracing merge --no-commit --no-ff main
```

The merge pauses before creating a commit. Resolve overlaps, rerun the
mode, moving scene and save tests, then finish the merge with approval
or use `git merge --abort` to return to the clean starting point. Once
both branches have unique commits, a simple fast-forward cannot combine
them. Merging preserves both histories. If the experiment is kept, sync
and test against the latest main first. Main can then fast-forward to the
tested result if it has not moved again. If rejected, leave main alone.

[Design overview](DESIGN.md) · [Source map](provenance/README.md#path-tracing-proposal)
