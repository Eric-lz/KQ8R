# Path tracing in KQ8R

**Daventry prototype · 2026-12-28 · branch `path-tracing` · base `5e87b3f`**

## Next session and lighting roadmap

**The goal is dynamic hybrid lighting.** Keep Bevy drawing visible
surfaces and calculate lighting every frame on the display GPU. Only
geometry needs a search structure at load time. Ship no lighting files.
Keep Original mode isolated. Art tuning and presets can wait.

1. **Surface inputs (implemented).** Check unlit colour, face direction
   and world position on Daventry ground and buildings.
2. **Ray queries (implemented).** Check support on the display device. Index
   terrain and opaque buildings in the same coordinates for ray hits.
   Fall back to normal lighting on unsupported devices.
3. **Sun and shadow (implemented).** Check for blockers towards the sun per visible
   surface. Log occlusion and frame times.
4. **Bounce and skylight (implemented).** Trace sky visibility and up to eight diffuse bounces in shade.
5. **Dynamic lights (surface point lights implemented).** Next, check
   emitting materials, spells and switches.
6. **Movement.** Connor, nearby characters and solid world props cast shadows. Connor, characters and solid world models receive traced lighting on Vulkan.
7. **Noise.** Spatial filtering is live for bounced surface lighting. Temporal filtering remains open.
8. **Materials.** Daventry water reflections are experimental and off by default. Connor's armour and weapons have procedural per-pixel PBR maps (normals, coverage, roughness, conductor/dielectric F0) controlled by **Plate Armour Scales** (`Ctrl+Shift+[`) and **Metal Highlights** (`Ctrl+Shift+]`).
9. **Expansion.** Profile both APIs and test other worlds and reloads.


### Live plate settings

From the path-tracing worktree, launch the [gear test](#connor-metal-highlights).
Use the default experimental plate in third person. Open the settings
in another PowerShell window with `notepad .\kq8-artifacts\user\plate.cfg`.
Edit the whole percentages without adding a percent sign and save.
Bounce mode reads this file twice a second. Resume play if paused.
The file stays local and applies on later launches. Deleting it before
launch restores the defaults. A missing or invalid edit during play
keeps the last valid values. Check the PT entries in viewer.log.

| Setting | Default | Range | Effect |
|---|---:|---:|---|
| shine | 200 | 0-200 | Reflection strength. 100 restores the previous trial. |
| roughness | 50 | 50-150 | Lower gives sharper glints, higher gives a softer finish. |
| relief | 100 | 0-200 | Strength of the scale tilt. Zero flattens the surface. |
| paint | 10 | 0-100 | Original shading retained on fully exposed metal. |

Try changing only shine to 100 and back to 200. Dark seams stay protected.
The sword, other outfits, basic and matte modes are unaffected. The
reader and default template are in `crates/kq8-viewer/src/path_tracing/plate.rs`.
The scale mask is in `potion_view.rs` and the shading in `object_light.wesl`.
Source edits require a new build. Config edits apply live.

The targeted test `cargo test --release --offline --locked -p kq8-viewer --features path-tracing plate_settings` checks the template and parser.
An earlier muted Vulkan run with an isolated config loaded 115, switched to 100,
rejected 999 and restored 115 in the same session.

### Plate scale trial

Use the [Connor gear command](#connor-metal-highlights) in third person
with just PlateMail as body armour. **Ctrl+Shift+[** switches between
the default experimental plate and the previous **Basic plate** sheen.
It also re-enables metal if it was off. **Ctrl+Shift+]** still compares
against matte gear. The sword keeps its existing response.

The 256 by 256 Daventry CON18.BMP atlas shows overlapping scales with
painted highlights, dark seams, shoulder pieces and a belt. Comparison
with CON0.BMP shows the head, hands and boots share the same sheet.
When the stock plate-only skin is loaded, generate a linear texture in
memory. Use the scale regions and neutral colours for metal coverage,
a shallow lateral curve and a consistent tilt towards the lower lip.
Brightness estimates roughness. The darkest gaps remain matte.
The map assumes the stock layout. Other equipment combinations can
select different skins and keep the previous response.

A separate shader for this material derives texture directions on each
animated triangle. It reduces relief at a distance and evaluates a GGX
sun highlight per pixel. It reuses the model's 17 sun visibility tests
and existing lamp highlights. A half-step on the negative seed selects
the alternate packed blue channel, storing a visibility count and nine
bits of highlight above the original half-float diffuse value. A neutral sky
and ground brightness gradient approximates reflected surroundings.
The light supplies the colour. The
trial does no scene reflection tracing. Painted highlights remain partly
visible and inferred slopes can disagree with the original geometry.

The first trial showed blue reflections. The shader replaced its packed
blue word with diffuse blue before extracting the highlight and sun
visibility. A temporary windowless Vulkan check ran the viewer decode
block on model output. At 0.15 diffuse blue the old code read a false
0.00957 highlight and 5.118 visibility. Keeping the original word gave
zero and 1.0 respectively, and blocked visibility was zero. A separate
encoded blue highlight near 1 returned 1.004. The steel and sky estimates
also had a blue bias, now removed. The initial model sample check alone
missed the bug because it examined the encoder output before decoding.

The player found the corrected scales too reflective. The next trial
reduces the environment contribution by 20% and compresses bright glints
more strongly. At input strengths 0.1, 1 and 10, the highlight term
falls by 15%, 25% and 32% respectively before display conversion.
That adjustment left the relief and painted shading unchanged.

The player then reported a bubble effect and loss of overlap depth.
The previous pass turned every highlight into a dome and kept only
22% of the painted colour at full coverage. The current pass retains
10% there with the player settings and 100% in dark seams. Highlight coverage ramps smoothly
from 60 to 144 on the original 8-bit brightness scale. The shader
reduces the reflected contribution to compensate for the restored base.

The stock map test counted 6,724 pixels with some coverage, down from
12,040. All 150 dark pixels in the sampled chest patch had zero
reflection weight. Run it from the worktree root.

```powershell
$env:KQ8_GAME_DIR=(Resolve-Path ..\..\MASK).Path
cargo test --release --offline --locked -p kq8-viewer --features path-tracing daventry_plate_map -- --ignored --nocapture
```

An earlier muted Vulkan run used the gear command below with
`--key pt-plate,80 --key pt-plate,106 --sound off --turbo --frames 136`.
All 239 model samples matched and both switches were logged in
`kq8-artifacts/logs/plate-viewer.log`. The original log calls these
highlight samples. The counter now says packed samples because the
plate trial also packs shadowed points with no highlight.

### Connor metal highlights

From the worktree root, start outdoors in third person. The give
commands equip test gear in the running game. Avoid saving over an
existing adventure with this loadout.

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 284684,192527,-1.57 --god --command "give PlateMail 1,1" --command "give LakeSword 1,2" --key delete,7
```

Turn in sunlight and near a lamp. **Ctrl+Shift+]** toggles highlights.
**Matte gear** appears when disabled. Compare the sword and plate with
his face and clothing. Watch for shine on pale cloth, missed metal,
bright edges in shadow or a highlight that pops between poses.

Daventry bounce mode uses the current third-person skin list entry for
plate, bronze, full armour and mail, plus exact weapon textures
`ldysword.bmp`, `axdagger.bmp` and `gldsword.bmp`. A colour estimate
favours lighter neutral pixels for steel and warm pixels for bronze
and gold. Mixed textures can fool it. Faces, first-person arms, invisible
skins, ordinary clothes and unknown weapons receive no added highlight.

This is a broad view-dependent highlight. It uses existing direct light
and shadow rays. It does not reflect scenery or introduce new maps.
While gear is active, negative sample seeds request highlights in
Connor's row. The GPU restores the seed for diffuse lighting. Negative
RGB channels each carry a pair of half floats for diffuse and highlight,
leaving the normal key intact. The model shader decodes them before
interpolation, applies the colour mask and adds the highlight before haze.
No inventory, world or save fields change.

Windowless verification uses these two commands.

```powershell
cargo test --release --offline --locked -p kq8-viewer --features path-tracing metal_response
cargo test --release --offline --locked -p kq8-pt-lab --lib prop_shadows_without_window -- --ignored --nocapture
```

Both passed. On a synthetic surface the sun and lamp each measured
1.600 head-on, 0.345 at a grazing view and zero behind a blocker.
The first trial measured 1.0, 0.067 and zero. The player found it
too subtle. We widened the highlight and allowed darker, slightly
coloured steel. In a temporary numerical check of stock Daventry
textures through the object palette, the fraction of pixels with
steel weight above 0.25 rose from 7.3% to 11.8% for plate and from
10.4% to 12.5% for the Lake Sword. Those are whole texture counts,
not visible screen coverage. A looser mask also selected 8.6% of the
ordinary body texture, so we kept the intermediate setting (0.17%).
Ordinary clothes are also excluded by the equipment check.

The first trial's scripted Vulkan check appended
`--key pt-metal,80 --key pt-metal,106 --sound off --turbo --frames 136`
to the launch above. It selected con18.bmp and the Lake Sword, matched
239/239 samples, found 36 with highlights before masking, then selected
matte and restored highlights. Water stayed off. See
`kq8-artifacts/logs/metal-viewer.log`. Appearance, physical shortcut,
other gear in play, performance and DX12 **not tested**.

### Water reflections

In Daventry bounce mode, look north from the bank and compare with
**Ctrl+Shift+Backslash**. The label says **Water reflections** when on.
Reflections start disabled. The player confirmed that the effect works
but found the appearance unsatisfactory. Keep the matte default until
the reflected colours, silhouettes and lack of distortion are reviewed.
The scripted equivalent is `--key pt-water,75`.

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 186368,192102,3.14159 --god --key f2,2
```

Look across the water, then down. More sky and shoreline should show
at shallow angles. The original animation tints the reflection.
The renderer tags 394 of 32,768 ground triangles at load. It excludes
four mixed swamp squares. Changes to flags during play do not rebuild
that classification. Direct sun and Original keep their old appearance.

Each water sample traces one reflection ray, plus a sun visibility ray
for a sun-facing static hit. The sky uses the existing sky lighting.
Terrain and buildings reflect their average colour under sky and sun.
Other casters give dark silhouettes. There is no refraction, wave
distortion, local lamp reflection or recursive reflection. The filter
keeps reflected light separate and rejects bounce across the water edge.

Windowless checks from the worktree root use the following commands.

```powershell
$env:KQ8_GAME_DIR=(Resolve-Path ..\..\MASK).Path
cargo test --release --offline --locked -p kq8-viewer --features path-tracing daventry_water_material -- --ignored --nocapture
cargo test --release --offline --locked -p kq8-pt-lab --lib prop_shadows_without_window -- --ignored --nocapture
```

The terrain check found 14 consecutive water squares ahead of this
bank. On synthetic geometry, Vulkan measured blue light of 0.182
looking steeply down, 0.668 at a shallow angle and 0.070 with the
reflection blocked. Signed depth stayed unchanged.

### Live indirect filter

From the path-tracing worktree with the optional profiler off, run:

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 196155,263105,3.14 --god --key f2,2
```

**Ctrl+Backslash** switches between **4 rays + 5x5** and **8 rays**.
Compare the stone floor, plaster, dark corners and contact shadows
under the tables. Turn slowly to check for shimmer. Watch the GPU
time and FPS label after the measurement settles. **Ctrl+[** hides
or restores the label. The filter switch also works as
`--key pt-filter,N` at update N. It stays selected across world loads
during the session. Startup follows the saved indirect filter setting.

For indirect light and shadow fill, four rays use a 5 by 5 area and
eight rays use a 3 by 3 area on dry surfaces. Both settings smooth direct
sun and lamp shadows on dry terrain and buildings. Models still use
eight paths per lighting point. Original, direct-only sunlight and the
offline profilers bypass the live filter.

For a timed comparison append
`--sound off --key pt-filter,85 --key pt-filter,160 --frames 690`.
Before the short history change, the RTX 4060 Ti Vulkan run at 960 by 720 measured median GPU times
of 16.195 ms filtered, 23.461 ms unfiltered and 16.784 ms filtered
again, including the filter. Stable two-second intervals counted
107, 80 and 109 frames respectively. These are fixed-camera results.
Exclude the short measurement pause after each switch. This run
tested the scripted switch. The physical shortcut and visual appearance
are **not tested**.

### Soft shadow smoothing

From this worktree, check the hill shadow near Connor with

```powershell
.\target\release\kq8r.exe --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --dynamic on
```

For the cemetery append `--at 204100,176500,0`. Press **Ctrl+]** to compare with the lamps off. The dark centre
between the lanterns can remain because the structure blocks both lights.

Each pixel rotates the existing sample pattern and shifts the centre
sample by 18% of the source radius. The pattern repeats exactly at rest.
The five-ray shortcut stays in place. The maximum stays at 17 sun rays
and nine rays per ground lamp. Partial shadows average direct light in a
5 by 5 area before texturing. The filter rejects water, different surface
directions and mismatched signed depths. It retains the centre depth.
This direct shadow filter uses only the current frame.

### Short history for indirect light

Use the Daventry command above. Pause in a dark area, turn past a doorway
and switch cameras with F2. Check the floor behind moving objects for
trails. Add `--pt-fog-quality off` to isolate the surface lighting or
`--original` to bypass tracing altogether.

The renderer cycles through four ray patterns on static ground and
buildings. Each frame stores only its own spatially filtered indirect
light and shadow fill. The history uses about 42 MiB at 960 by 720.
Direct sunlight, lamp shadows, reflected water and model lighting stay
out of this average. Textures and fog are applied separately.

At rest the filter can average up to four frames. It compares each
pattern with its last appearance to distinguish repeatable sampling
differences from changes in lighting. The older value used for that
check contributes no colour. A change in signed depth, surface direction
or direct brightness rejects old samples. Large changes in indirect
light also reject them unless the patterns repeat exactly at stored
precision.

While moving, the filter projects each surface into the preceding
camera view. It allows at most 20% from that one frame. It discards
samples beyond the screen or more than eight tracing pixels away.
A camera jump over two metres resets reuse. World, viewport, lighting
mode and light count changes also start fresh. Short-lived grain during
motion is preferable to dragging an outdated shadow across the view.

For numerical checks run

```powershell
cargo test --release --offline --locked -p kq8-pt-lab --lib prop_shadows_without_window -- --ignored --nocapture
cargo test --release --offline --locked -p kq8-viewer --bin kq8r -- path_tracing::tests::bounce_
```

The Vulkan test measures a flat wall under sky and lamp lighting and checks a
one-pixel pan, depth mismatch, fast pan and lighting changes. The viewer
tests check camera transforms, resets and the direct-only comparison.

### Cost of overlapping soft lamp shadows

**2027-01-02 decision.** Keep the current five initial rays and four extra rays at partial shadows. The best tested speed tradeoff for a possible performance setting was three outer rays plus three inner rays on disagreement. It lost accuracy, especially near narrow shadows. No quality setting or renderer change was made.

A temporary study replayed trace frame 62 on an RTX 4060 Ti with Vulkan. Each replay fixed the camera, geometry, lamps, flame brightness and indirect pattern. It used the live depth pass, surface lighting and filter at 960 by 720. The older offline profiler skips the depth pass. Only direct lamp shadows on terrain and buildings varied. The hard control used one ray per eligible lamp. Timing includes changes to the amount of filtering at shadow edges. All timings below are GPU milliseconds for this pass, excluding presentation, models and fog.

| Daventry camera | Current soft | Hard control | Three or six rays | Soft minus hard |
|---|---:|---:|---:|---:|
| Pub | 8.262 | 5.224 | 6.890 | 3.038 |
| Cottage | 8.021 | 4.912 | 6.615 | 3.109 |
| Spawn | 3.637 | 3.148 | 3.260 | 0.489 |
| Cemetery | 3.369 | 2.472 | 2.869 | 0.897 |
| Cottage with eight indirect paths | 12.250 | 9.084 | 10.916 | 3.166 |

Each column uses the median of 16 interleaved draws per variant. The four-path pub and cottage rows use the median of three such runs. All used turbo with fog off. A normal-speed pub replay with high fog also saved 1.34 ms in the three-or-six variant. This does not predict a whole-frame FPS gain.

**Accuracy.** A separate 128-ray disk covered equal areas with a spiral pattern. The comparison kept current-frame smoothing and disabled contributions from earlier frames. For each pixel, take the largest absolute difference among the three linear colour channels, then average over all 691,200 pixels. In the pub the current error was 0.001888 and the cheaper pattern gave 0.003341. In the cottage it rose from 0.001309 to 0.002455. The cemetery gave 0.003595 and 0.006592. Hard shadows gave 0.029144 in the pub. The reference is an estimate. Motion and subjective appearance **not tested**.

**Same rays.** Generating opposite offsets in pairs matched every pixel in all five tests. Early timings suggested a gain, but a 48-draw repeat measured 8.115 versus 8.019 ms in the pub and 8.379 versus 8.016 ms in the cottage. Expanding the entire loop took 9.234 and 9.911 ms. Neither justified a replacement.

**Doorway.** With the door closed, the three chandelier lights alone accounted for 661,007 pixels gaining more than 0.001 in any channel, compared with 661,138 with all five sources. Counts overlap across lamps. The entrance lamp alone reached 370 pixels with the door shut and 140,980 after opening it. This includes reflected light. At this camera its hard and soft direct controls matched. Skipping the light based on its closed-door contribution would lose real illumination.

**Recheck the game build.** Run this from the path-tracing worktree. Compare `lamp_pixels` and `peak_channel_gain` between the two runs. To isolate the chandelier use `--pt-light-only chandlir`. Remove the light filter for all sources.

```powershell
$pub = '--game ../../MASK --world Daventry --renderer vulkan --pt-bounces 1 --dynamic on --frames 85 --turbo --sound off --no-ai --pt-fog-quality off --at 196155,263105,3.14 --god --key f2,2'.Split(' ')
.\target\release\kq8r.exe @pub --pt-light-only lamp01.03 | Select-String 'PT: sun frame=62'
.\target\release\kq8r.exe @pub --pt-light-only lamp01.03 --command "sendEvent 0 Pubdoor KQDoorEvent 1,4" | Select-String 'PT: sun frame=62'
```

The study ran only in a separate local build. Logs are under `kq8-artifacts/logs/disk-*.log` and `patterns-*.log`. On the test machine, while the ignored study binary remains available, run this after defining `$pub` above. It pauses briefly for the comparisons and prints `Disk live`, `Disk hard`, `Disk tri6` and their timings. The normal build does not include these variants.

```powershell
$env:KQ8_PT_PROFILE = 'lamps'
try {
    .\target\release\disk-study.exe @pub | Select-String '^Disk '
} finally {
    Remove-Item Env:KQ8_PT_PROFILE
}
```

### Frame 62 lighting diagnostics

After loading or changing the camera viewport or lighting settings, the renderer warms up for 30 frames and times the next 32 lighting passes. During ordinary play it requests just 512 bytes of GPU timestamps on frame 62 if supported. The overlay gets the median lighting time once the GPU has finished. A new sampling cycle discards a pending result from an earlier view. This avoids drawing the same view repeatedly with different lights and shadow casters disabled.

A run with `--frames` still includes full comparisons for the counters in this guide. Use `KQ8_PT_PROFILE=compare` to request them during interactive play or `KQ8_PT_PROFILE=timing` to measure the interactive path in a bounded run. The existing `1`, `indirect` and `chandelier` profiles retain their comparison draws.

Run this pair from the path-tracing worktree with the release viewer built and the profile variable initially unset.

```powershell
$pub = '--game ../../MASK --world Daventry --renderer vulkan --pt-bounces 1 --dynamic on --frames 245 --turbo --sound off --no-ai --pt-fog-quality off --at 196155,263105,3.14 --god --key f2,2 --key pt-lights,85 --key pt-lights,165'.Split(' ')
.\target\release\kq8r.exe @pub | Select-String 'draw_wall_ms='
$env:KQ8_PT_PROFILE = 'timing'
try {
    .\target\release\kq8r.exe @pub | Select-String 'draw_wall_ms='
} finally {
    Remove-Item Env:KQ8_PT_PROFILE
}
```

Check for five, zero and five lights. The second run should report `comparisons=off` and lower `draw_wall_ms` with no image counts. Look for `GPU_ms pending` on frame 62 and `GPU_ms n=32` on a later frame. The `draw_wall_ms` field measures time spent in the lighting draw call, including any wait for GPU results and report generation. It is separate from the 32-sample `GPU_ms` and whole-frame FPS. Append `--original` to either launch for the bypass check.

### Timing overlapping lamps

In Enhanced live tracing, a cheap first draw finds the nearest ground or building surface at each pixel. Only surfaces at that depth run the lighting shader. Where two triangles share the same depth, drawing them in reverse order keeps the first material on top. Hidden walls still block light and contribute reflections. The GPU timer includes the first draw and the final filter. The separate replay profilers retain their single draw.

From the path-tracing worktree, use this fixed camera to time the cottage with high fog. For the pub, replace the position with `--at 196155,263105,3.14 --god`. The log reports `GPU_ms` for lighting and `wall clock after warm-up` for 180 whole frame intervals in microseconds. The latter includes the rest of the renderer.

```powershell
cargo build --release --offline --locked -p kq8-viewer --bin kq8r
.\target\release\kq8r.exe --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --dynamic on --frames 301 --sound off --no-ai --pt-fog-quality high --at 285400,197000,0 --key f2,2
```

For the short lighting comparison replace `--frames 301` with `--frames 145 --turbo` and set `--pt-fog-quality off`. Use `--key pt-filter,9` to switch between four and eight paths. Check the active setting in the log. Append `--original` to check tracing stays disabled.

### Dim surfaces with dynamic lights

From the path-tracing worktree start inside the first Daventry house with

```powershell
.\target\release\kq8r.exe --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --dynamic on --at 285400,197000,0 --key f2,2
```

Check dark walls and the floor as the flames change brightness. Walk past
a corner to check for smearing. Ctrl+] toggles local lighting.

When a local light is active, dry terrain and buildings with weak direct
lighting use up to 37 nearby pixels for indirect light. This round area
extends three tracing pixels each way. The extra smoothing is strongest
below 0.04 linear direct brightness and fades away by 0.16. It keeps the
existing surface and signed depth checks. Brighter surfaces keep the
usual 3 by 3 or 5 by 5 area. The direct shadow filter, number of rays and
amount borrowed from previous frames stay unchanged.

### Indirect lighting study

From the path-tracing worktree, run one short muted viewer session.

```powershell
$env:KQ8_PT_PROFILE = "indirect"
try {
    cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 196155,263105,3.14 --god --key f2,2 --sound off --frames 88
} finally {
    Remove-Item Env:KQ8_PT_PROFILE
}
Select-String -Path kq8-artifacts/logs/viewer.log -Pattern "PT indirect"
```

The study pauses at trace frame 62, replays the same geometry, camera and
lights in memory, and restores eight paths before presenting. Each
path samples a direction for indirect light. The bounce depth stays
at one. Width 1 means unfiltered. Widths 3 and 5 average the indirect
light and shadow fill over a square centred on each pixel. Both keep
direct light at its original pixel. The filters reject neighbours across
a sunlight shadow boundary, a depth change over 2% or a face direction
change of more than about six degrees.

Compare linear RGB with an independently seeded 128-path image. That
reference still has noise. Lower root mean square error (RMSE) means
closer agreement. Boundary error covers pixels with at least one rejected
immediate neighbour. GPU estimates add the median surface time (16 draws)
and filter time (32 dispatches, timed separately on a fixed input).
The study includes an extra buffer for indirect light. It excludes
models, screen reconstruction, presentation and the rest of the game.
This study is independent of the [live comparison](#live-indirect-filter).

For a windowless check, set the same variable and run
`cargo test --release --offline --locked -p kq8-pt-lab --lib prop_shadows_without_window -- --ignored --nocapture`.
The direct-only control should report zero error in all twelve rows.

#### Pub results, 2026-12-29

Vulkan on RTX 4060 Ti, 960 by 720, five local sources, 691,200 lit
surface samples and 12,918 boundary samples. The normal eight-path
draw during the profiling run had a 24.122 ms median before the
frozen replay. Use the 22.751 ms replay for like-for-like comparisons.

| Paths | Filter | Surface ms including estimated filter time | RMSE | Boundary RMSE | RGB sum vs reference |
|---:|---|---:|---:|---:|---:|
| 8 | None | 22.751 | 0.008732 | 0.007177 | 1.01123 |
| 8 | 3 by 3 | 22.813 | 0.003363 | 0.003630 | 1.01124 |
| 8 | 5 by 5 | 22.906 | 0.002847 | 0.003240 | 1.01124 |
| 4 | None | 15.522 | 0.015235 | 0.012640 | 1.02782 |
| 4 | 3 by 3 | 15.584 | 0.005668 | 0.006542 | 1.02783 |
| 4 | 5 by 5 | 15.677 | 0.004719 | 0.005820 | 1.02784 |
| 2 | None | 12.501 | 0.025386 | 0.020997 | 1.05352 |
| 2 | 3 by 3 | 12.563 | 0.009396 | 0.010743 | 1.05352 |
| 2 | 5 by 5 | 12.656 | 0.007792 | 0.009541 | 1.05353 |
| 1 | None | 11.016 | 0.039711 | 0.033035 | 1.08243 |
| 1 | 3 by 3 | 11.077 | 0.014593 | 0.016706 | 1.08243 |
| 1 | 5 by 5 | 11.171 | 0.012072 | 0.014800 | 1.08243 |

The live trial uses four paths and the 5 by 5 filter. Relative
to eight unfiltered paths it saved an estimated 7.074 ms, reduced
overall error by 46% and boundary error by 19%, and raised the RGB sum
by 1.64%. Two paths with the same filter saved another 3.021 ms but
raised boundary error 33% relative to eight unfiltered paths. Reducing
path count alone increased both noise and mean light. Filtering
barely changed the mean. A live trial should check the shadow fill,
fine details, camera movement and actual frame times. A surface cost
of 15.677 ms leaves less than 1 ms for the rest of a 60 FPS frame.

### Pub chandelier investigation

The three lamps lose about 80% of their combined contribution to the
fixture in the tested view. This is a lighting finding. Disabling just
the housing shadows produced no measurable speedup.

Run the geometry check from the path-tracing worktree without a window.

```powershell
$env:KQ8_GAME_DIR = (Resolve-Path ..\..\MASK).Path
cargo test --release --offline --locked -p kq8-viewer --features path-tracing -- chandelier_visibility --ignored --nocapture
```

The test reads all 31 sequences of the stock chandelier and samples
1,024 evenly distributed downward directions per light per frame from
the light centres. The housings blocked all 93 straight-down rays and
88.15% of rays steeper than 30 degrees below horizontal. The whole
fixture blocked 93.23% of steep rays and 28.45% of shallower rays.
These geometry counts overlap and exclude the unlit flame cards.

For the GPU comparison, run the [profile command](#pub-gpu-profile)
with `$env:KQ8_PT_PROFILE = "chandelier"`, replace `--turbo` with
`--sound off` and search viewer.log for `PT fixture`. This opens one
window. The diagnostic temporarily excludes specific triangles of
`chandlir` from all rays while keeping the other fixtures and props.
It restores the full scene before presenting. Subtracting a matching
draw with the three lights off isolates their direct and reflected
contribution. The two other light sources remain active.

| Shadow triangles excluded | Mean linear light | From chandelier | Surface GPU median (ms) |
|---|---:|---:|---:|
| None | 0.031779 | 0.012929 | 23.370 |
| Wood (48) | 0.038481 | 0.019631 | 24.639 |
| Lamp housings (36) | 0.054518 | 0.035668 | 23.690 |
| Chains (12) | 0.032656 | 0.013806 | 23.598 |
| Entire fixture (96) | 0.084488 | 0.065638 | 21.771 |

Vulkan, RTX 4060 Ti, 960 by 720, one bounce, 12 timed surface draws
per variant in forward and reverse order. Means are linear luminance
before textures and display conversion. Excluding the housings alone
increased the chandelier contribution by 2.76 times and total mean
lighting by 72%. Removing the whole fixture saved only 1.60 ms in this
view. Self-shadowing can be physically appropriate. Leave it intact for
now and investigate indirect sampling for speed. If adjusting brightness,
compare a more distributed flame source while preserving fixture shadows.

### Pub GPU profile

Run from the path-tracing worktree. This opens one small viewer window,
pauses briefly at trace frame 62 and closes automatically.

```powershell
$env:KQ8_PT_PROFILE = "1"
try {
    cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 196155,263105,3.14 --god --key f2,2 --turbo --frames 88
} finally {
    Remove-Item Env:KQ8_PT_PROFILE
}
Select-String -Path kq8-artifacts/logs/viewer.log -Pattern "PT profile|PT lamp comparison"
```

**Lamp optimization, 2026-12-29.** The profiler also alternates the old
and reduced patterns in pairs on the same frame. On the RTX 4060 Ti,
16 draws each measured median surface GPU times of 30.622 and 21.877 ms,
a reduction of 8.745 ms (28.6%). A separate CPU-heavy workload was active.
These are provisional GPU timings for this view. Gameplay FPS was not measured.
The updated eight-way replay measured 22.938 ms full, 17.392 ms with
hard lamp shadows and 16.231 ms with four indirect paths.

The new direct lamp rays stop at the first opaque intersection.
Mixed lamp edges on terrain and buildings use four inner probes after
the same five initial rays. Models retain the full disk. Across 691,200
surface samples, the largest absolute RGB channel change per sample
averaged 0.001872 in linear light, with 95% at or below 0.005737 and
a peak of 0.022583. Total RGB increased 0.699%. These values precede
textures and display conversion. Check for visible steps along soft
edges in the pub. The synthetic shadow widths below stayed unchanged.

**Normal-speed follow-up, 2026-12-29.** With the other CPU-heavy job
stopped, replace `--turbo --frames 88` above with `--sound off --frames 400`.
The 960 by 720 unlimited windowed run measured 35.119 ms vs 25.655 ms
in the paired surface test (26.9% less GPU time). Total linear RGB rose
0.707%. After the replay pause, the next four roughly two-second windows
reported 76, 73, 73 and 70 frames, about 36 FPS with the camera still.
The old pattern ran only in the GPU comparison. No before-and-after
gameplay FPS comparison was made. The earlier turbo run used a smaller
window, so differences between runs cannot be attributed to CPU load alone.

**Baseline before lamp optimization, 2026-12-28.**
The profiler replays the same camera, five light sources, poses and
shadow geometry in memory. It times 16 draws per variant, rotating
their order, then restores full lighting. The GPU times below cover
terrain and buildings at 960 by 720 on an RTX 4060 Ti with Vulkan.
The 320 by 240 turbo window affects presentation. These timings exclude
the rest of the frame. Turbo's simulated frame time is unsuitable for FPS.

| Same pub view | Median ms | Middle half, ms | Saved vs full, ms |
|---|---:|---:|---:|
| Full lighting | 31.250 | 30.448 to 32.097 | 0 |
| Hard lamp shadows | 17.355 | 17.129 to 17.749 | 13.895 |
| Hard sunlight shadows | 28.275 | 27.861 to 29.161 | 2.975 |
| Four indirect rays instead of eight | 24.139 | 23.890 to 25.075 | 7.111 |
| No indirect sampling or contact occlusion | 17.947 | 17.837 to 18.176 | 13.303 |
| No lamp contribution at secondary hits | 25.246 | 24.713 to 25.607 | 6.004 |
| No lamp contribution at visible surfaces | 15.170 | 15.160 to 15.569 | 16.080 |
| All lamps off | 9.549 | 9.544 to 9.771 | 21.701 |

The usual 32-frame surface median was 31.225 ms. The separate model
lighting draw took 0.196 ms for 521 samples. Savings overlap. Even hard
lamp shadows alone exceed the entire 16.67 ms target for 60 FPS.
Investigate direct lamp visibility first. Scripted geometry darkened
679,316 of 691,200 surface samples in the existing comparison. The
[fixture comparison](#pub-chandelier-investigation) isolates the chandelier.

### Object shadows

Use this check from the path-tracing worktree without opening a window.

```powershell
cargo test --release --offline --locked -p kq8-pt-lab --lib prop_shadows_without_window -- --ignored --nocapture
```

It runs the display shader on a synthetic surface with a blocker beyond
the camera's clipping plane. The centre red channel should read
`[0.0, 1.0, 1.0, 0.0, 1.0]` for a static blocker, the same blocker
excluded from rays, moved away, a scripted blocker and all removed.
The same check measures the width of a shadow edge on a fixed plane.
Moving the blocker from 0.1 to 1.0 units above the plane widened the
partial sunlight band from 2 to 22 pixels and the lamp band from 14 to
190 pixels on Vulkan. These numbers apply to the synthetic setup only.
The viewer's `--turbo` still creates a window.

The original plain-object and character projections are disabled in
both traced views. Press **]** to return to Original and restore them.
Check `kq8-artifacts/logs/shadows.log` for changes to
`plain object projections suppressed by traced lighting`.
Check the ground at a statue's feet and farther along its shadow.
The edge should widen with separation from the blocker, even when
the camera stays still. Direct light uses a fixed disk with a sun
radius of 0.025 times distance and a lamp radius of 0.65 world units
capped at a quarter of the source distance. Five visibility rays
expand to nine at mixed lamp edges on terrain and buildings. Models
and sunlight keep seventeen at mixed edges. Secondary hits keep one ray
per source. Thin features can fall between samples.

For a manual check, use the stone girl command below or try
`--at 183161,267568,0` for the stone man. Look at the ground around
the statue, then turn until the statue is just outside the view.
Its shadow should persist wherever the ground remains visible.
In the pub, check the tableware and shadows near the moving door.
At trace frame 62, look for `props_pixels` and `scripted_pixels` in
`kq8-artifacts/logs/viewer.log`. Each counts ground and building samples
darkened by the corresponding group compared with the same frame
without it. A view with no visible shadows can report zero.

Solid placed models and pickups use the live world transforms.
Animated scenery, doors and chests use their current poses. The pub
door keeps its own measurement. Translucent, cutout and full-bright
materials are excluded from the new groups. Like character shadows,
props block rays without returning reflected colour.

### Lighting statues and props

From the path-tracing worktree, face the stone girl in first person.

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 279592,198486,0 --god --key f2,2
```

Press **]** to compare direct sun, Original and bounced light. Try
`--at 196155,263105,3.14` for the pub. In bounce mode **Ctrl+]** should
change the light on the stone people, tableware and chess set.
Append `--turbo --key pt-reconstruct,75 --frames 155` to log visible
pixels in `kq8-artifacts/logs/viewer.log`. Look for `PT: static parts`
with the names and sample ranges, `overflow=0`, and the reconstruction
counts. Scripted props include doors and chests. Animated scenery
shares the character counter.

Each visible static mesh part uses one lighting sample per distinct
position and normal. Instances share geometry but have separate light
samples, packed into rows 320 through 511 (393,216 samples). The shader
reads these directly. Doors, chests and scripted props use animated
rows 256 through 319. The renderer uses ordinary lighting for overflow,
translucent static models and missing samples. Full-bright textures
such as torch flames stay bright. See [object shadows](#object-shadows) for casting rules.

### Lighting monsters and other characters

Start with the [goblin command](#monster-and-character-shadows) below.
Watch the goblin as it moves and turns, then use **]** to compare direct
sun, original lighting and bounced light. **Ctrl+]** switches the local
lamps in bounce mode. Use Vulkan for model lighting.

Each character has a separate row in the GPU lighting texture. This lets
two copies of a creature share animation data while receiving different
light. The renderer reserves row zero for Connor and assigns the next
255 rows to characters and animated scenery in this world. It updates only active rows and
clears unused entries. Each row fits 2,048 distinct surface directions.
Excess models or unmatched entries keep ordinary lighting. Animation
set changes preserve the row. Reloading builds new rows from live poses.
A solid character can receive light even with shadow casting turned off.
Translucent models use ordinary lighting. Full-bright materials stay unlit.

Append `--turbo --key pt-reconstruct,75 --frames 155` for a brief diagnostic.
In `kq8-artifacts/logs/viewer.log`, the member list gives name, triangles
casting shadows and lighting row. At frame 62, each row reports the number
of valid samples and mean linear RGB before textures. When local lamps
are active, `lamps_off_rgb` measures the same pose without those lamps.
The reconstruction capture counts visible pixels marked by the shader
during a lookup, separately for Connor and the other characters.

Two Vulkan goblin checks found 122 of 122 samples and 1,527 and 1,578
visible character pixels with no misses. The four-character check below found
493 of 493 samples across four rows. Two spriggans using the same model
had 108 samples each with different mean colours. On DX12, the goblin
row was populated but the capture found no tagged monster pixels and
Connor's lookup still failed. Visible DX12 monster lighting is unverified.

For a pub lamp check, replace the goblin command from `--at` onward with
`--at 197470,262650,0 --god --command "move goblin22 0 197470 265650 8374 0 0 3.14,2" --turbo --no-ai --frames 105`.
The goblin's 122 samples averaged RGB (0.08030, 0.03406, 0.01473) with
lamps and (0.01727, 0.01733, 0.01726) without them in the same frame.
This measures the light supplied to the model before drawing.

### Monster and character shadows

From the path-tracing worktree, start near a goblin in Daventry:

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 284684,192527,-1.57 --god
```

Watch the ground as the goblin walks and turns. Press **]** to cycle
direct sunlight, original maps with projected shadows, and bounced light.
The optional `--god` makes Connor invulnerable during the check.

Nearby animated characters share one group of moving triangles. Each
uses its displayed pose, including animation blends. Hidden, deleted,
underground and translucent characters are excluded, as are those
disabled by the world shadow settings. The existing projection returns
when tracing is off. See [character lighting](#lighting-monsters-and-other-characters) for the receiving side.
A corpse spawned as a separate prop does not inherit the animated shadow.

For repeatable checks replace `--at 284684,192527,-1.57 --god` with the
location below followed by `--turbo --no-ai --frames 105`. The renderer
logs the names and triangle counts in `kq8-artifacts/logs/viewer.log`.
At trace frame 62, `characters_pixels` counts samples darkened by more
than 0.001 in any channel compared with the same frame without this group.
The door and Connor remain in both measurements.

| Location | Characters | Triangles | Darker samples (Vulkan / DX12) | Mean CPU pose time (Vulkan / DX12) |
| --- | ---: | ---: | ---: | ---: |
| `--at 289284,187727,0` | 1 | 224 | 108,833 / 108,826 | 0.020 / 0.030 ms |
| `--at 143575,244900,0` | 4 | 906 | 6,282 / 6,301 | 0.066 / 0.080 ms |

Timings cover gathering the character poses over the first 62 frames.
GPU upload, building the ray scene and tracing are separate costs.
The normal-speed command above measured 35,077 darker samples on Vulkan.
With `--pt-sun` alone and `--turbo --frames 100`, it measured 2,795.

### Connor model lighting

Use third person in the Daventry pub. From the path-tracing worktree:

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 197470,262650,3.14
```

Press **Ctrl+]** to switch the local lights off and back on. Look for
the warm colour on Connor to fade and return. **]** cycles through direct
sun, original lighting and bounce mode. For a walk in daylight, replace
`--at 197470,262650,3.14` with `--at 277800,193000,4.92 --hold 1,0,0,75`.

The renderer takes surface positions and directions from the same blended
pose as the shadow. It traces illumination for each distinct normal and
stores the results in Connor's own row on the GPU. The model shader looks up
each corner by its normal index. Smooth triangles blend the results.
Flat materials keep the first corner's grey light. The original texture,
opacity, fog and brightness still apply. This adds light received by
Connor, without adding coloured reflections from his clothing to the scene.

The row holds 2,048 samples. Unmatched corners, first-person arms and
translucent Connor use the ordinary model lighting. Full-bright materials
remain unlit. Props retain their existing lighting. The pass
timer covers terrain and buildings only.

Append `--turbo --key pt-lights,85 --key pt-lights,165 --frames 245` to
the pub command to log the lamp comparison. Check `model_valid` and
`model_rgb` in `kq8-artifacts/logs/viewer.log` for the number of matching
finite samples and their mean red, green and blue light before textures.
For a separate check, append `--turbo --key pt-reconstruct,75 --frames 155`
instead. The brief diagnostic counts visible pixels whose model shader
found traced light. It does not write an image.

In the Vulkan pub test all 194 lighting samples matched. With the lamps
on, the mean linear RGB was (0.08033, 0.03431, 0.01460). Switching them
off gave (0.01756, 0.01756, 0.01756). Switching them back on gave
(0.08183, 0.03489, 0.01474). The flicker continues during the test.
The walking check kept all 194 samples. Loading a save rebuilt the table
for a different pose in the opening sequence with 216 of 216 valid samples.

**DX12 issue.** At the outdoor start, both APIs computed 194 valid
samples with the same average RGB. The Vulkan model shader matched
2,132 visible pixels in the 320?240 diagnostic, with zero unmatched.
DX12 reported 0 matched and 34,558 unmatched. Unmatched points keep
the usual lighting. See the [Session B handoff](../STATUS.md) for the
reproduction steps and failed checks. Use Vulkan for this experiment.

### Connor shadows

Run from the path-tracing worktree. Watch the ground near Connor's feet
during the first five seconds of walking. After he stops, try turning,
then press F2 twice. First person disables his shadow, including the
arms. Press **]** to compare bounce, direct sun and original lighting.

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 277800,193000,4.92 --hold 1,0,0,75
```

Connor blocks light reaching ground and buildings and receives
[traced lighting](#connor-model-lighting) in third person. Original lighting still uses his projected shadow. Tracing
replaces that projection and follows the displayed parts, lean, movement
blends, visibility, translucency and world shadow settings. Nearby [characters](#monster-and-character-shadows) also cast traced shadows. The GPU reuses each moving group's storage
until its triangle count changes.

Append `--frames 700` for a logged run. In `kq8-artifacts/logs/viewer.log`,
`PT: Connor` gives the triangle count and bounds in metres. At trace frame
62, `connor_pixels` counts samples darkened by more than 0.001 in any
channel compared with the same instant with only Connor excluded.
The comparison includes surfaces hidden behind his visible model.
The two normal-speed runs reached slightly different points in the walk.

| One bounce, 384 triangles | Vulkan | DX12 |
| --- | ---: | ---: |
| Darkened samples | 45,775 | 45,783 |
| Mean CPU pose time over 600 frames | 0.034 ms | 0.032 ms |
| Mean CPU time submitting moving geometry through frame 62 | 0.640 ms | 0.741 ms |
| Median GPU lighting pass, frames 31?62 | 1.959 ms | 1.568 ms |

Submission includes queue waits and initial setup. The lighting timer
excludes building the GPU search structures. These figures do not measure
total frame rate or the incremental GPU cost of Connor alone.

For a direct sunlight comparison replace the options after `--renderer vulkan`
with `--pt-sun --turbo --hold 1,0,0,75 --key f2,80 --key f2,160 --key pt,240 --key pt,320 --frames 410`.
The starting route meets a wall at update 15. There were 17,666 darkened
samples at frame 62, then the model count went from 384 to zero and back
to 384 across F2. The lighting comparison returned to traced sunlight.

### Moving door shadows

The Daventry pub door is the first moving shadow caster. In the path-tracing
worktree, isolate the entrance lamp and watch the surfaces near the doorway.

```powershell
cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --pt-light-only lamp01.03 --at 197470,262650,3.14 --key f2,2 --command "sendEvent 0 Pubdoor KQDoorEvent 1,60" --command "sendEvent 0 Pubdoor KQDoorEvent 2,135"
```

The door should open after four seconds and close after nine. The lamp
should reach farther into the room while the door is open. Remove
`--pt-light-only lamp01.03` for normal lighting. The door also receives
traced lighting on Vulkan. It blocks rays and does not yet reflect colour.

For repeatable measurements replace both commands with `--turbo --frames 95`.
Repeat with `--command "sendEvent 0 Pubdoor KQDoorEvent 1,4"` appended.
Check `kq8-artifacts/logs/viewer.log` after each run. At trace frame 62,
`caster_pixels` counts lighting samples darkened by the door by more than
0.001 in any channel compared with the same frame without the door.
`lamp_pixels` measures the lamp's contribution with the door in place.
These counts include surfaces behind the model and are not screen pixels.

| Vulkan, entrance lamp only, one bounce | Closed | Open |
| --- | ---: | ---: |
| Samples darkened by the door | 46,709 | 569 |
| Samples lit by the lamp | 937 | 21,303 |

With all lights the fixed view measured 47,099 and 34,586 darkened samples.
Direct sunlight alone measured zero in both poses. Set the door in motion
with a scripted event to keep the camera fixed. Clicking can turn Connor.
With `--click Pubdoor,4` instead of the event, Vulkan and DX12 measured
34,013 and 34,014 darkened samples respectively with all lights on.

The viewer reconstructs 12 triangles from the animation data in memory.
It sends a changed pose to the GPU as a separate group, leaving terrain
and buildings intact. The lighting pass timer excludes geometry updates.
This small prototype still computes the corners each frame on the CPU.
See [Connor shadows](#connor-shadows) for the first character timings.

### Fullscreen lighting reconstruction

The traced lighting stays at 960×720. Ground and building shaders
predict where the current surface should be at each nearby lighting
sample. They compare the GPU's projected depth, which changes linearly
across a projected triangle, and the direction the surface faces. The
four nearest samples can contribute when they match the surface and
the closest compatible sample's sunlight shadow state. At a silhouette,
a one-texel search can find a matching surface beyond those four.
When none matches, the material uses its existing light map. This
covers unsupported geometry and surfaces that the trace grid misses,
such as some features narrower than a texel.

From the path-tracing worktree, start inside the pub with:

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --pt-ambient ao --pt-fill 0.04 --at 200395,263466,1.57 --key f2,2
```

Use **Options → Graphics → Display Mode** to switch between Windowed,
Borderless and Fullscreen. Returning from Fullscreen to Windowed also
passed the logged check on both APIs. Maximize and restore the window
from its title bar in Windowed mode. Look along the ramp, floor and wall,
and check the shadow edges at their junctions. For the grazing terrain
stress view, use `--at 277800,193000,4.92`. Repeat with `--renderer dx12`.

Append `--key pt-reconstruct,16 --frames 160` for numerical checks.
The diagnostic briefly marks pixels in memory before restoring traced
lighting. Keep normal light strength enabled. Search
`kq8-artifacts/logs/viewer.log` for `PT: viewport`, `PT: reconstruction`
and `GPU_ms`. Grazing counts cover surfaces seen within eight degrees
of edge-on. `old_rejected_same_plane` counts rejected nearest samples
that the new depth and direction check identifies as compatible.
`brighter_map_same_plane` counts those cases where the old fallback
exceeds the reconstructed linear luminance by more than both 0.005
and 20% of the reconstructed luminance, measured before fog and brightness.
`fallback` counts use of the original map after the search.

#### Instrumented checks on the RTX 4060 Ti

Both APIs ran the pub and outdoor views at 960×720 and 2560×1440.
Maximizing and restoring a live window exercised 2560×1369 and a custom
1264×781 client area. The trace stayed at 691,200 samples at each size.

| Vulkan capture | Old map fallback | New map fallback |
| --- | ---: | ---: |
| Pub, 960×720 | 4 / 542,716 | 0 |
| Pub, 2560×1440 | 335 / 2,834,224 | 1 |
| Pub, maximized 2560×1369 | 912 / 2,673,048 | 0 |
| Pub, resized 1264×781 | 114 / 761,706 | 0 |
| Daventry countryside, 2560×1440, grazing terrain | 56 / 19,539 | 0 |
| Terrain stress view, 960×720, grazing terrain | 22 / 28,119 | 14 |
| Terrain stress view, 2560×1440, grazing terrain | 43,782 / 157,917 | 10 |

Counts cover tagged, visible pixels. The final two Vulkan rows use the
same camera. The old fullscreen test rejected 43,180 nearest samples
on the correct plane. The original map was measurably brighter at ten
of those pixels. In the maximized pub, 756 of the 912 rejected samples
were on the correct wall plane.

The first implementation matched reciprocal clip W, the inverse of
camera depth. DX12's fullscreen terrain stress view still fell back at
3,559 grazing pixels. Matching the GPU's projected depth reduced that
to 13, out of 157,739 tagged pixels. With the final shader, the DX12
terrain stress view measured 27 → 18 map fallbacks at 960×720 and
11 → 13 at 2560×1440. The stricter filter still uses the map for a few
pixels where it finds no compatible sample.

Median GPU time for the pub **trace pass** at 2560×1440 was
9.24 → 9.19 ms on Vulkan and 7.72 → 7.69 ms on DX12. At 960×720
it was 9.25 → 9.16 ms and 7.74 → 7.71 ms respectively.
Those timings exclude the display shader. Final appearance and sustained
play performance are **not tested**.

### Shadow detail under the balcony

Start near the dartboards facing the ramp. Use the path-tracing worktree.

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-material corrected --dynamic on --at 200395,263466,1.57 --key f2,2
```

- **Backslash** cycles AO (default), Off, Flat and back to AO.
  Launch with `--pt-ambient ao`, `off` or `flat` alongside bounce mode.
- **Shift+Backslash** cycles 0.005, 0.01, 0.02 (default) and 0.04.
  Starting from Off also restores AO. `--pt-fill N` accepts 0.001 to 0.1.
- Compare the wall and floor junctions. Off restores the previous
  calculation. Flat sets the same minimum everywhere. AO (ambient
  occlusion) keeps creases darker by reducing the added light near
  geometry. These controls affect traced terrain and buildings only.

The shader measures obstruction from the first hit of each existing
diffuse path. The effect fades smoothly to zero by 12 renderer metres.
At zero bounces AO needs additional short rays below the horizon.
Obstruction reduces the selected minimum by up to 70%. For a resulting
minimum F and incoming luminance L, the shader adds neutral light
`F * max(0, 1 - L/(2*F))^2` when F is positive. The lift is zero above
twice the minimum. It occurs after tracing, before texture and fog.
It never enters the next reflection. The calculation uses no original
lightmap samples. Existing comparison and fallback paths are unchanged.

For a fixed view append `--turbo --key pt-ambient,85 --key pt-ambient,165 --frames 245`.
The frame 62 diagnostic uses the same ramp and under-balcony box as
the offline study. Read `pub_ramp` in `kq8-artifacts/logs/viewer.log`.
Each pair compares incoming light before and after fill in one frame.
At AO 0.02 both APIs measured a mean of 0.0027719 rising to 0.0185670.
Vulkan counted 579,977 of 691,197 samples below 0.005 before fill
and zero after. DX12 differed by one sample before fill. These are
lighting values, independent of texture colour and monitor brightness.

The measurements in the earlier light, material and bounce experiments
below predate this change. Append `--pt-ambient off` to reproduce them.

### Inferring lights from the pub map

**2026-12-28, offline test only.** The map gives a useful clue to the
main chandelier's neighbourhood. Evidence for another fixture under
the balcony is weak. No lights or lightmap blending were added to play.

Run from the path-tracing worktree. The test reads stock Daventry
`resource.vol` in memory and prints measurements.

```powershell
$env:KQ8_GAME_DIR = (Resolve-Path ..\..\MASK).Path
cargo test --offline --locked --release -p kq8-viewer --features path-tracing path_tracing::pub_probe::pub_probe -- --ignored --nocapture
```

- Sample PUB.DIL at the original texture coordinates on PUB.DIG
  triangles, bilinearly interpolating RGB. Keep 2,347 area-weighted
  samples on 76 surfaces visible from five selected viewpoints around
  the dartboards, ramp and lower deck. Split by surface number modulo
  five. Fit four sets at a time and score the fifth. Adjacent surfaces
  can still share the same broad lighting pattern.
- Try 1,472 positions, then 1,252 on a half-cell shifted grid. Search
  spacing is 6 by 6 by 5 in renderer units. Use three fade scales,
  angle and two-sided visibility through the pub geometry. Fit
  nonnegative brightness coefficients. The blind search excludes the
  three reference nodes. A separate model uses the logged chandelier
  positions as one fixture with a shared intensity. Fit its spread
  first, then keep that spread when adding a candidate light.
- A simulated, 4-bit, on-grid light under the balcony at (21,10,16)
  relative to game (200000,262700,8185) was recovered in all five
  splits. This checks the search under its own assumptions.
- On the real map the blind fit consistently placed a broad source
  toward the main room near the chandelier. The second source moved
  between the ramp and locations above the deck. Its best strength
  and spread varied widely. An initial search capped at height 26
  pushed the estimate to that limit, so both final grids extend above it.

Root mean squared prediction error on held-back surfaces in linear
light after sRGB conversion. Lower is closer to the original map.
The background term is one fitted constant, independent of location.

| Model | Whole area | Under balcony | Ramp side |
| --- | ---: | ---: | ---: |
| Chandelier only | 0.04351 | 0.03621 | 0.05968 |
| Chandelier + background | 0.02902 | 0.02762 | 0.03269 |
| Same + inferred light | 0.02797 | 0.02702 | 0.03053 |
| Same + inferred light, shifted grid | 0.02882 | 0.02781 | 0.03152 |

Holding the chandelier spread at the viewer setting also favoured
background over a second point alone (0.03018 versus 0.03218 or
0.03563). Fitting the stored channel values before linear conversion
favoured an extra ramp light more strongly (9-13% lower overall error).
That sensitivity is a reason to avoid treating the estimate as a
recovered original source.

This is a direct-light approximation. It omits bounced light, sun,
other objects, the final texture and exposure. A fitted background
can absorb several effects. The test cannot establish artistic intent,
identify a unique lamp, or predict final image quality. Try a small
independent shadow lift in the renderer before automating placement.

### Dynamic point lights

Launch the pub view with the existing game lights enabled.

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 2 --pt-material corrected --dynamic on --at 197470,262650,3.14 --key f2,2 --click Pubdoor,4
```

Press **Ctrl+]** to switch the traced point lights off and on while
watching the floor beneath the chandelier and the walls away from the
door. The overlay reports the switch. The game setting `--dynamic off`
takes priority. Nearby solid characters and third-person Connor follow the switch. Solid props also follow the switch.

The renderer follows the live list of surface lights. Each animation
frame can change the colour, position or number of sources. Up to 128
active points light the static terrain and buildings directly and at
each bounce. The shader checks distance and angle before tracing a
shadow ray to each source. The pub door, Connor and nearby characters can block these rays.

- `--pt-light-range 1` uses the original full-strength radius and linear
  fade length. Values above one extend the combined radius up to 65 m
  without shortening longer lights. The pub chandelier has a wider
  outer fade, reaching 96 m at the default setting of 8. Extended lights use
  a smooth cutoff and an inverse-square fade outside the bright core.
- `--pt-light-power 1` is the default. Try 2 to double local illumination.
  The lamp01 family keeps the cottage tint. Other lights use twice
  their source RGB before the power multiplier.
- `--pt-light-only chandlir` isolates the three chandelier nodes.
  `--pt-light-only lamp01.03` isolates the entrance lamp.
  These filters only affect the traced surfaces.

To repeat the switch test append
`--turbo --key pt-lights,85 --key pt-lights,165 --frames 245`.
Check `PT: local frame=62` and `PT: sun frame=62` in
`kq8-artifacts/logs/viewer.log`. The diagnostic renders a second pass at
the same animation time with all points disabled. `lamp_pixels` counts
samples gaining over 0.001 in any linear colour channel before texture
and fog. Reading the results can briefly stall rendering.

#### Pub chandelier flicker

The three nodes of `chandlir` can hit their dimmest animation frame
together. For traced light only, each position now determines its own
random brightness targets, phase and rate (three to five targets per
second). Smooth interpolation uses game time and limits each flame to
8% either side of 0.70 peak channel intensity before the power control.
The current frame still supplies hue, location and whether the flame
is lit. The wider outer fade keeps the same central falloff scale.
Other chandeliers and the cottage lantern retain their animation.

The log's `pub_far` group covers visible pub surfaces more than 64 m
from every active pub chandelier node. To check direct reach, use
`--pt-bounces 0 --pt-light-only chandlir` in the pub command. Repeat
with `--pt-light-range 1` for the original short range.

The sum of the three peak channels ranged from 1.99 to 2.20 over
20 logged samples, previously 1.20 to 2.25 over 13 samples. With the
chandelier alone and zero bounces, 11,770 distant pub samples averaged
0.0049104 incoming light versus zero at the original short range.
At two bounces with all points Vulkan and DX12 measured 0.0096363
and 0.0096364 on the same distant surfaces. Normal-speed Vulkan lighting
pass medians were 11.5 ms at one bounce and 26.3 ms at two.

#### Initial pub point light measurements, before flicker adjustment, 2026-12-28

Corrected materials, two bounces, fixed camera, first scripted sample.
The numbers are incoming linear light averaged by surface orientation.
Animation changes brightness from frame to frame.

| Vulkan source selection | Up | Walls | Down |
| --- | ---: | ---: | ---: |
| Points off | 0.0004973 | 0.0007087 | 0.0002696 |
| Original range, all | 0.0006888 | 0.0008470 | 0.0003239 |
| Extended, entrance lamp only | 0.0011274 | 0.0012532 | 0.0004330 |
| Extended, chandelier only | 0.0638028 | 0.0339600 | 0.0044419 |
| Extended, all | 0.0644331 | 0.0345046 | 0.0046054 |

Vulkan and DX12 both measured 681,920 affected samples out of 691,200.
On the RTX 4060 Ti, separate normal-speed Vulkan runs measured 9.9 ms
at one bounce and 25.7 ms at two for the lighting pass alone. Use
`--pt-bounces 1` in the command above for the cheaper comparison.

### Compare bounce materials

Start inside the pub with two reflections and the experimental correction.
Local lights are disabled to reproduce the original comparison.

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 2 --pt-material corrected --dynamic off --at 197470,262650,3.14 --key f2,2 --click Pubdoor,4
```

Press **Shift+]** to cycle Original, Corrected and Neutral. The overlay
shows the current choice and restarts the timing sample. **]** alone
still compares lighting methods. The choice lasts for this launch.
Use `--pt-material` with any of these values to start bounce mode.

- `original` (default) keeps the previous texture estimate with each
  linear colour channel limited to 4% through 85%.
- `corrected` takes the average texture colour before those limits.
  It scales all channels together so the strongest reaches 35% plus
  65% of its previous value, capped at 85%. Below a 1% peak the lift
  fades toward black. This experimental curve preserves tint.
- `neutral` reflects 50% in every channel to help isolate lighting
  problems from texture colour.

The choice affects light reflected from terrain and building triangles.
Visible textures, sky and direct sources stay the same. These estimates
come from texture groups across Daventry, without special pub overrides.

In the fixed pub view at two bounces, Vulkan and DX12 agreed on the
mean incoming light before texture, brightness and fog (2026-12-28).

| Mode | Up | Walls | Down | Wall reflectance |
| --- | ---: | ---: | ---: | ---: |
| Original | 0.0002360 | 0.0001229 | 0.0000526 | 4.03% |
| Corrected | 0.0004973 | 0.0007087 | 0.0002696 | 33.38% |
| Neutral | 0.0012189 | 0.0014909 | 0.0005590 | 50.00% |

At zero bounces all three gave identical incoming light on Vulkan.
To repeat the scripted cycle append
`--turbo --key pt-material,85 --key pt-material,165 --key pt-material,245 --frames 325`.
Check `PT: sun frame=62` in `kq8-artifacts/logs/viewer.log`. Use normal
speed to judge play performance.

### Compare bounce counts in the pub

From the path-tracing worktree, start inside the pub in first person
and open the door automatically.

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --dynamic off --at 197470,262650,3.14 --key f2,2 --click Pubdoor,4
```

- **[** cycles 0, 1, 2, 3, 4, 8 and wraps. **Shift+[** goes backwards.
  The count limits reflections along each path, independently of the filter.
  A path can reach the sky sooner. Each hit tints and weakens the light
  using average texture colour. Zero retains direct sun, visible sky
  and direct point lights where enabled. `--pt-bounce` defaults to one.
- **]** compares direct sun with flat ambient, original maps and the
  selected bounce setting. **[** resumes tracing at the next count.
- **Ctrl+[** toggles the display. FPS updates about twice a second.
  Lighting GPU shows the median lighting time for frames 31 through 62
  after a switch. It stays fixed until the next measurement. Switch away
  and back after moving. Reading the sample can briefly stall a frame.
  Without GPU timing support the display shows n/a.

The moving door can now shadow the floor. Keep the camera
still and compare the walls facing the sunlit floor.

#### Pub measurements, 2026-12-28

The same view on Vulkan and DX12 gave matching average incoming light
before surface colour and fog. The groups use visible Pub mesh normals
(up above 0.8, down below -0.8, remaining faces grouped as walls).
They approximate floors, walls and ceilings. Sample counts were
341,668 up, 336,099 walls and 13,433 down. The last column combines
separate normal-speed runs on an RTX 4060 Ti at 960 x 720 lighting
resolution. It measures only the lighting pass.

| Bounces | Up | Walls | Down | Lighting GPU (ms) |
| ---: | ---: | ---: | ---: | ---: |
| 0 | 0.0002182 | 0.0000018 | 0.0000000 | 3.009 |
| 1 | 0.0002255 | 0.0001176 | 0.0000509 | 5.416 |
| 2 | 0.0002360 | 0.0001229 | 0.0000526 | 12.087 |
| 3 | 0.0002363 | 0.0001232 | 0.0000529 | 15.693 |
| 4 | 0.0002363 | 0.0001232 | 0.0000529 | 20.906 |
| 8 | 0.0002363 | 0.0001232 | 0.0000529 | 39.369 |

Estimated average reflectance was 7.26% up, 4.03% walls and 4.07% down.
Very little light survives repeated reflections with these textures.
Three through eight match at the precision shown. Exposure and material
settings stayed unchanged.

To repeat the light measurements replace `--pt-bounces 1` above with
`--pt-bounces 0 --turbo --key pt-depth,85 --key pt-depth,165 --key pt-depth,245 --key pt-depth,325 --key pt-depth,405 --frames 485`.
Run `Select-String -Path kq8-artifacts\logs\viewer.log -Pattern 'PT: sun frame=62'`.
Leave off turbo for performance comparisons.

### Cottage lantern

From the path-tracing worktree, run

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounce --dynamic on --pt-light-only lamp01.13 --pt-light-range 1
```

The cottage lantern is `lamp01.13`. Its animated model carries a light
in all 16 frames of its one-second loop. Bounce mode uses the current
frame, with experimental RGB multipliers of 4, 1.25 and 0.45 for a
warm flame. Its light stays at full strength to 10 metres and fades
over the next 15. The shader checks the angle and traces from the
surface to the flame for direct light and each diffuse bounce.
Terrain, buildings, Connor, nearby characters and the pub door block the ray.
The lantern mesh and other moving doors are outside the ray scene.

Use `--dynamic off` for the same sky and sun without the lantern.
This switch also affects the existing game lighting. **]** still
cycles direct sunlight, original maps and bounce. The original maps
retain the existing dynamic lighting behaviour.

In the original cottage test, frame 62 rendered an additional image without the lamp at
the same camera and animation time when the source was present.
`lamp_pixels` counted static samples gaining more than 0.001 linear
red. This precedes texture, haze, characters and UI. No image is saved.
The same-frame comparison can briefly stall rendering.

The RTX 4060 Ti registered 183,528 affected samples on Vulkan and
186,435 on DX12 at different flame intensities. The Vulkan scripted
comparison below measured 45,354 screen pixels brighter by at least
eight levels in bounce versus direct mode with dynamic lights on,
and 990 with them off. Animation and UI can affect this comparison.

### Try one real-time bounce

From the path-tracing worktree in PowerShell, run

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounce
```

Start with traced skylight and reflected light. Press **]** once for
direct sunlight with constant ambient, again for the original maps and
once more to restore skylight. Compare ground under a roof with nearby
ground exposed to the sky. The sun, fog and exposure stay the same.
The original maps still cover pixels without a matching receiver.

Every frame, each surface samples eight directions. Unblocked upward
rays receive sky light. The horizon uses Daventry's ambient colour in
linear units, rising to twice that strength overhead. This gradient is
an experimental choice. A downward ray missing the map receives nothing.
When a ray hits a triangle, test the sun and sample sky visibility there.
The returning light picks up the average triangle texture colour.
This replaces the constant ambient in bounce mode. With shadow fill
off, enclosed spaces can go black outside the reach of local lights. Sampling stays fixed at
rest but can produce grain or shimmer in motion. This mode shares
the direct pass's geometry and limits.

For a scripted comparison append
`--skip-menu --key pt,24 --key pt,45 --key pt,60 --frames 1200`.
Look for `PT: sun frame=62` in `kq8-artifacts/logs/viewer.log`.
After 30 warmup frames the GPU times 32 lighting passes if supported.
The last sample counts pixels in direct shadow above and below the
constant ambient reference. The signed mean change uses linear red over
all blocked samples. Differences within 0.1% count as zero for rounding.
The timer excludes diagnostic readback and the rest of the frame.
Scripted direct-to-bounce comparisons also count screen pixels where
the RGB average changes by at least eight levels out of 255. Keep the
camera still. Animation, moving objects and UI can affect these counts.
Only brightness sums are kept in memory between samples.

Before adding the lantern, both APIs measured 188,494 samples blocked
from direct sun at spawn. Use `--dynamic off` to isolate skylight.
With sky visibility, 177,781 fell below the direct mode's ambient level
and 10,710 rose above it. Average linear red changed by -0.0233713.
The final screen comparison remained subtle. In the scripted runs,
5,217 Vulkan pixels and 3,365 DX12 pixels out of 691,200 changed by
at least eight levels. Try adding `--at 286169,190211,0.291` for a
second comparison. Vulkan measured 7,899 such pixels there and the
average change in blocked red switched to +0.0169224.

| Lighting pass at 960 by 720 | Vulkan median | DX12 median |
| --- | ---: | ---: |
| Direct and constant ambient | 0.233 ms | 0.195 ms |
| Traced sky and one bounce | 2.326 ms | 2.364 ms |
| Traced sky after cycling | 2.347 ms | 2.230 ms |

These are stationary RTX 4060 Ti measurements. Sustained performance
and appearance in motion are **not tested**.

### Try real-time sunlight

From the main folder in PowerShell, enter the branch worktree once.

```powershell
Set-Location .worktrees\path-tracing
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer vulkan --pt-sun
```

Try **]** outside next to a building to switch between the original maps
and direct sunlight. Use normal light strength. Try `dx12` for the other
API. Original mode bypasses the enhancement. If combined with the other
experiments, surface diagnostics take priority and the old bake stays off.

Each frame the GPU draws the static terrain and building triangles from
the active camera into a 960 by 720 lighting image. A surface facing the
sun sends a ray from 5 mm above the triangle towards the sun. A blocker
leaves ambient illumination. Other front-lit surfaces get the sun colour
scaled by the angle. The direction, ambient and sun colours come from
Daventry. The ambient conversion (power 2.2) and fourfold direct strength
are experimental. This mode leaves the bounce disabled.

Ground and building materials use [surface-aware reconstruction](#fullscreen-lighting-reconstruction)
before fog and brightness. Connor, the pub door and nearby characters can block rays.
Direct-only mode excludes local lights and authored map switches
where the new sun replaces the map. Bounce mode includes active point lights. Switch back to check
those effects. No new assets or lighting data are saved.

For a log check append `--skip-menu --key pt,15 --key pt,30 --frames 900`.
Search `kq8-artifacts/logs/viewer.log` for `PT:`. Frame 62 counts static
receivers, rays hitting blockers and samples above ambient. A surface
facing away from the sun receives ambient without sending a ray. The
counts precede characters, fog and UI. Scripted comparisons also log
whole-window average RGB after switching. No screenshot files are saved.
Reading the diagnostic values can stall a frame.

At spawn on the RTX 4060 Ti, Vulkan and DX12 both logged 691,200
receivers, 188,494 blocked rays and 500,112 pixels above ambient.
The 900-frame scripted runs averaged 5.95 ms and 6.11 ms per frame
respectively. They include both modes, startup stalls and diagnostic
transfers. These are not isolated GPU timings or sustained play results.
Vulkan restored the existing Daventry test save and rebuilt the pass.
Visual quality and physical keyboard input are **not tested**.

### Check the display GPU

From the path-tracing worktree, run in PowerShell.

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --pt-rays --renderer vulkan --frames 120
Select-String -Path kq8-artifacts\logs\viewer.log -Pattern '^PT:'
```

Use `dx12` for the other API. The game keeps its normal lighting.
The viewer builds a triangle search structure in display metres on
Bevy's device. It sends 64 rays towards ground triangles and 64 towards
buildings from ten centimetres away. The log counts distances within two
millimetres of that value. Require at least 60 matches in each group,
allowing for overlapping geometry. This checks intersections within the
ray scene. Matching the screen pixel to its shadow is the next step.

The tree stays in memory until world teardown. The check runs once per
Daventry load. It skips the old bake even if both flags are passed.
The opt-in DX12 path uses automatic shader compiler selection unless the
player explicitly sets a compiler. If the device lacks queries, the
viewer logs this and keeps normal rendering. No compiler is distributed.

On the RTX 4060 Ti both APIs returned 64/64 matches per group for
32,768 terrain and 39,284 building triangles. The final runs took
12 ms for Vulkan setup, 8 ms on Vulkan reload and 90 ms for DX12 setup.
These include preparation, shader compilation and reading the test
results. They do not measure frame cost. With an existing Daventry
`test` save, replace `--frames 120` with `--console "load test,15" --frames 1150`
to check for two successful probes.

### Check the surface inputs

Run inside `.worktrees/path-tracing` in PowerShell.

```powershell
cargo run --release --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --pt-surfaces
```

Start with unlit texture colours. Press **]** for face directions,
then world position, then ordinary lighting, then unlit colours again.
Red, green and blue encode X, Y and Z, with Y pointing up. Position
colours repeat every ten metres. The shaders retain full coordinates
in metres. The three diagnostics keep opacity and distance cuts but
skip fog colour and brightness. Characters and props keep their lighting.
The inputs are available inside the ground and building shaders.
No rays are traced and no separate screen buffers are needed yet.
`--pt-surfaces` wins over the old `--path-tracing` bake.

Append `--skip-menu --key pt,15 --key pt,30 --key pt,45 --key pt,60 --frames 1200`
for a scripted check. Look for `PT:` in `kq8-artifacts/logs/viewer.log`.
Both Vulkan and DX12 logged all four switches on the RTX 4060 Ti with
133 ground and 176 building materials. Physical key and appearance
**not tested**. Add `--original` to check the bypass.

## Earlier terrain bake in Daventry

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
