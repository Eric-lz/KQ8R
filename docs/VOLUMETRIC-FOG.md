# Volumetric fog for the path-tracing branch

## Try step 7c in IceWorld

From the path-tracing worktree, enable Enhanced Atmospheric Fog and Height Fog. Start at 100% density. The command places Connor beyond the elevator.

```powershell
cargo build --release --offline --locked -p kq8-viewer --bin kq8r
.\target\release\kq8r.exe --game ..\..\MASK --world IceWorld --renderer vulkan --pt-bounces 1 --dynamic on --pt-fog-quality high --at 308500,310700,1.5708 --camera modern --god
```

Walk across snow and look for pale blue patches drifting past Connor's boots. The cooler tint applies to the low mist over both snow and water. Use F2 to compare the view near Connor's feet with the view at eye level. Switch Ground Mist off and on in Options > Graphics > Volumetric Fog. Falling snow should continue independently. To start at the elevator, omit `--at 308500,310700,1.5708`. For the existing haze with tracing, use `--pt-fog-quality off`. Append `--original` to bypass tracing and volumetric fog.

IceWorld starts at 38% of Daventry's base ground density and 42% of its thin air density. Nearby dry ground gets 3.5 times the initial IceWorld mist density. This extra density fades between 5,500 and 8,500 game units from the eye and blends away across shorelines. The broad patches drift about 238 game units per second. Hollows add at most 15%. Roof cover still clears mist. These values leave room for the stock snow that follows Connor. The original sky, distance haze and snow particles are unchanged. The 272 hazardous water squares get no extra pooling or traced reflections. Snowexit remains outside the live profile list.

The High chase-camera test averaged 5.78% opacity toward the boots across six wind times on flat snow, up from 2.02% in the original IceWorld profile. Open water kept the 2.02% result. Head opacity stayed at 0.20%. A separate horizontal test measured 78.54% transmission over snow and 82.64% over water at 18,000 game units, compared with 67.46% in Daventry. These horizontal rays start 100 game units above the ground and measure only the volume. At the review position 32 High fog passes took 0.408 ms median and 0.448 ms at the 95th percentile on Vulkan. Append `--turbo --sound off --no-ai --pt-fog-profile --frames 105` to log timings.

## Try step 7b in CastleD

From the path-tracing worktree, enable Enhanced Atmospheric Fog, Height Fog and Fog Sunlight. Try High at 100% density.

```powershell
cargo build --release --offline --locked -p kq8-viewer --bin kq8r
.\target\release\kq8r.exe --game ..\..\MASK --world CastleD --renderer vulkan --pt-bounces 1 --dynamic on --pt-fog-quality high --at 32500,102500,0 --camera modern --god
```

Press F2 for a view down the hall. Turn Fog Sunlight off and back on in Options > Graphics > Volumetric Fog. Look for cool diagonal shafts under the vaults. Check that the stonework keeps its original lighting detail. Omit `--at 32500,102500,0` to start in the dim passage, where only a thin veil should be visible. Add `--original` for the complete bypass.

CastleD has no direct path to the stock sun in 18,273 samples above covered low floors. The building is solid along those rays. Five virtual sources at height 4,000 inside the two high halls follow the stock sun angle. Each casts a soft shaft through thin indoor air. A ray stops at the source so pillars and walls in front block it. These sources illuminate the air alone. They add no window geometry, surface spotlight or gameplay state. Ground Mist and Interactive Mist still respect roofs. The stock world disables character shadows and starts with no active point lights.

Traced castle walls retain 75% of their original lighting and use 25% traced lighting to preserve illumination painted into the castle. This applies whenever live tracing is active, including with volumetric quality Off. Other worlds retain their existing lighting mix. The castle profile keeps the black distance haze. High at the review position took 0.168 ms median and 0.399 ms at the 95th percentile over 32 fog passes on Vulkan.

## Try step 7a in the Swamp

For a second test position near the swamp bubbles, append `--at 178103,66000,0 --camera modern --god` to the launch command. Press F2 to switch cameras.

From the path-tracing worktree, use Enhanced Atmospheric Fog and enable Height Fog. Start with density at 100%.

```powershell
cargo build --release --offline --locked -p kq8-viewer --bin kq8r
.\target\release\kq8r.exe --game ..\..\MASK --world Swamp --renderer vulkan --pt-bounces 1 --dynamic on --pt-fog-quality high
```

Look for slowly drifting olive patches that thicken over water and in hollows. Check Connor's feet and face with F2 and compare Ground Mist on and off in Options > Graphics > Volumetric Fog. Try the same command with Daventry for the existing blue-gray mist, or DeadCity for ordinary lighting. Append `--original` to bypass both effects. Use `--pt-fog-quality off` to keep tracing with the existing distance and height haze.

### How worlds are selected

The live renderer selects a profile in `path_tracing/fog.rs` by the loaded world name, including on return and reload. The list is separate from the existing distance haze presets, which have a fallback even for unknown worlds. A world without a live profile gets no display rays. The old terrain bake and surface-only comparison still target Daventry.

Daventry and Swamp share the same grid, vertical reach, wake, user settings and shadow rays. At 100% the Swamp has 5% more thin air and 25% more ground mist before pooling. Water adds up to 95% and hollows up to 60% of that ground density. Wind speed is 65% of Daventry's. These are artistic choices. The stock palette still sets the horizon. The kettle changes 153 swamp squares to clean water. Both count as wet throughout for the static mist map and optional reflections. No save fields change.

The renderer uses the first sun and the world's ambient light. It builds shadows from terrain and opaque buildings plus the existing moving casters. Cutout surfaces can leave holes in shadows. Roof suppression can also hide indoor shafts, so interiors need separate checks before enabling them.

### Survey for later reviews

Stock startup logs report one sun in each world. Colours below are the actual palette matches. Review each new world before enabling the next.

| World | Haze RGB | Ambient RGB (0–1) | What to check |
| --- | --- | --- | --- |
| Swamp | 40,48,24 | .30,.30,.30 | 676 water and 153 swamp squares, green portal light at spawn |
| CastleD | black by default | .50,.50,.50 | Keep the existing shafts for now despite the sealed ceiling |
| DeadCity | 0,0,0 | .37,.35,.355 | Keep the dry atmosphere and existing haze starting at 9,000. No volumetric fog planned |
| Barren | 30,0,0 | .50,.50,.50 | All 603 liquid squares are fast poison or lava. Consider heat shimmer or airborne ash. Avoid cold ground mist |
| IceWorld | 72,128,160 | .40,.40,.40 | Light, drifting mist approved. Hazard flags overlap water |
| Snowexit | 32,88,112 | .30,.30,.30 | Leave the green meadow and flowers clear for now. Decide separately from IceWorld |
| Gnome | 0,0,0 | .24,.20,.14 | Keep the underground cave free of mist |
| temple1–4 | 16,16,16 | .28,.27,.29 in 1–3 and .30,.30,.30 in 4 | Keep all four indoor maps free of mist |

## Try step 6

From this worktree in PowerShell with Atmospheric Fog set to Enhanced, Height Fog on and Local Lights on, run

```powershell
cargo build --release --offline --locked -p kq8-viewer
.\target\release\kq8r.exe --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-fog --dynamic on
```

Open Options > Graphics > Volumetric Fog, directly below Ray Tracing. Quality cycles through Off, Medium, High and Ultra. Density changes in 25% steps from 25% to 200%. Ground Mist, Fog Sunlight and Fog Local Lights can be switched independently. Local glow requires Bounce and Local Lights. Ground Mist off leaves a thin layer of illuminated air. Density affects the volume alone. Distance haze and the sky stay unchanged.

Quality starts Off on a fresh configuration. `--pt-fog` uses your enabled quality or High when Off. Expect `PT: fog active grid=240x135x96` on High. Use `--pt-fog-quality off` for the existing haze even with a saved quality. The same flag accepts `medium`, `high`, `ultra` and `experimental`. Append `--original` to check the tracing bypass. Look for low patches moving slowly along banks and slopes. Switch between first and third person with F2. Check the view from inside the Pub and through its doorway. Look toward the sun through gaps in trees. Use Ctrl+] to compare local lighting on both the surfaces and the surrounding mist.

The new files `crates/kq8-viewer/src/path_tracing/fog.rs` and `fog.wesl` create and fill the grid. The shared `surface_fog` shader samples it. The viewer creates the grid on first use and releases it when disabled. A roughly 16 MiB terrain and cover map stays available until world teardown once used. Original never creates that pass.

## How the ground mist works

`crates/kq8-viewer/src/path_tracing/fog_map.rs` divides each terrain square into eight intervals per side. It samples the drawn ground or water surface and smooths the water flags across banks. Nearby heights distinguish hollows from slopes and exposed ridges. Opaque building triangles at least 1,200 game units above the surface mark covered areas. This estimate can include porches and miss small roof edges or low ceilings. It follows static geometry only.

The shader combines three sizes of drifting patches. Wind follows the saved world clock, and the landscape stays fixed as the camera turns. The low mist has a brighter blue-gray tint than the thin air above. Dense patches rise to chest height and fade completely by 1,180 game units above the surface. The wind moves the largest patches about 145 game units per second. As a view crosses many patches, each additional patch obscures less of the view. This keeps long views over water readable. The grid and wind need no new save fields.

## Interactive Mist

In Options > Graphics > Volumetric Fog, enable Ground Mist and then Interactive Mist. The latter starts off. Try third person in a dense patch. Walk forward, run and then stop. Look near Connor's boots for a clearer path between two low banks of mist that spread sideways as Connor moves. Start with 100% density. The wake is easier to see from behind. The first-person camera already suppresses fog near the eye.

The viewer tracks the distance Connor actually travels on the ground. The faster he moves, the more the mist parts. The renderer keeps up to 18 short paths in world space, fading each over 1.2 seconds of game time. Overlapping steps use the strongest disturbance so a tight turn cannot clear the whole area. The banks have a shorter camera fade than the surrounding mist. Their strength follows the local mist with a small minimum so even thin patches react. The effect fades out by 800 game units above his feet. Thin air, distance haze, enemies and gameplay stay unchanged.

Pausing freezes the wake. Airborne movement adds no new path. Teleports, world loads and disabling the effect discard the trail. The Interactive Mist preference is stored in `kq8r.cfg`. The temporary trail is discarded on load, just like the fog grid.

## Sunlight through the mist

Each sample with fog traces a ray toward Daventry's sun. A hit keeps the current blue-gray mist in shadow. Clear rays add cool sunlight, stronger when looking toward the source. The amount of background light that passes through the mist stays the same. The lighting uses the same terrain, buildings and moving shadow geometry as the surface pass, after that frame's positions are updated. A single ray represents the sun at each sample. Fine edges may show steps, and geometry already excluded from surface shadows cannot block these rays.

To compare areas of light and shade, add `--at 268436,216017,-0.192 --god` to the launch command for a pine or `--at 196155,263105,3.14 --god --key f2,2` for the Pub. Both direct sunlight and bounce modes include this effect with `--pt-fog`.

## Local light through the mist

In Bounce mode the fog follows the same live point lights as the ground. A point light is a source with a position, colour and limited reach. The renderer skips lights too far from the camera to reach the volume. For each mist sample within reach, a ray stops just short of the source so walls, doors and characters can block its glow. The colour fades with distance and bright overlapping lights are softened together. The amount of fog stays unchanged.

Dynamic lighting and Local Lights must both be enabled. Direct Sun keeps sunlight alone. Only effects that already supply a point light can illuminate the mist. Particles without one have no glow. The roof mask continues to clear the indoor air.

To try the Pub doorway, add `--at 197470,262650,3.14 --god --key f2,2 --click Pubdoor,4` to the command above. Look for warm mist outside as the door opens. The nearby lamp is `lamp01.03`. Add `--pt-light-only lamp01.03` to isolate it.

## Quality and GPU cost

At the Pub door, High keeps the step 4 grid and 100% keeps its density. Start there. Medium saves about 0.42 ms per pass in this view. Ultra gives finer sampling if you notice steps around shafts or silhouettes. Experimental is available by flag or configuration only.

| Quality | Grid | Grid storage | Median | 95th percentile |
| --- | --- | ---: | ---: | ---: |
| Medium | 160 × 90 × 64 | 7.0 MiB | 0.248 ms | 0.406 ms |
| High | 240 × 135 × 96 | 23.7 MiB | 0.669 ms | 0.949 ms |
| Ultra | 320 × 180 × 128 | 56.3 MiB | 1.654 ms | 2.200 ms |
| Experimental | 480 × 270 × 160 | 158.2 MiB | 4.193 ms | 4.869 ms |

Vulkan on an RTX 4060 Ti, 1920 × 1080 display, 960 × 720 surface tracing, one bounce, four nearby lights at frame 62. The profiler measures just the GPU work to fill the fog grid after 30 warmup passes. It skips reuse and samples 32 passes. The last column shows the slow end of that sample. These numbers exclude setup, surface shading and display. Off dispatched no fog work.

Run in a fresh settings directory for default density and all three effects. From the worktree use

```powershell
$exe = (Resolve-Path .\target\release\kq8r.exe).Path
$game = (Resolve-Path ..\..\MASK).Path
Push-Location (New-Item -ItemType Directory -Force target/fog-profile).FullName
try {
    foreach ($quality in 'off','medium','high','ultra','experimental') {
        & $exe --game $game --world Daventry --renderer vulkan --turbo --sound off --no-ai --pt-bounces 1 --dynamic on --god --frames 100 --at 197470,262650,3.14 --key f2,2 --click Pubdoor,4 --pt-fog-profile --pt-fog-quality $quality
    }
} finally { Pop-Location }
```

Check `PT: viewport` and `PT: fog GPU_ms`. Normal play reuses a full grid only while the view, wind clock, light inputs and shadow geometry are unchanged. This saved 49 of 62 passes in a paused menu test and zero of 62 during the moving simulation. Changes trigger fresh samples without blending older frames.

### Testing the grid

```powershell
$env:KQ8_GAME_DIR = (Resolve-Path ..\..\MASK).Path
cargo test --release --offline --locked -p kq8-viewer --bin kq8r -- path_tracing::fog castle_probe --include-ignored --nocapture
```

The nine GPU tests require Vulkan ray queries. The interactive test holds wind still and checks the path, the denser edge and recovery after stopping. The chase test looks down from 2,000 game units above the ground, 5,000 behind Connor, ending on the ground 500 units behind him. It averages six wind times at High and 100% density. Compared with still mist, the path centre transmitted 0.63 percentage points more light when walking and 1.94 more when running. At the displaced bank, 650 units to the side, transmission fell by 1.53 and 5.78 points respectively. With wind fixed, the samples matched the initial state again after stopping. The local-light test checks an amber light, its shadows, movement, range, colour and removal. The sunlight test places a canopy over half the rays and compares the results with open sky and ambient mist. The four map tests cover the ground mesh, water boundaries, hills and roofs. The GPU test in `crates/kq8-viewer/src/path_tracing/fog/tests.rs` samples 32 rays through synthetic maps. It reports transmission at 50 and 180 renderer units (5,000 and 18,000 game units). Water should obscure more than dry land, a ridge less than a hollow, and a roof should keep the air below clear. Repeating a timestamp should give the same result. Advancing the clock should change the mist.

The chase camera test looks down from 2,700 game units above flat ground toward feet and head 5,000 units ahead. It samples every ten seconds over 50 seconds. Mean foot opacity should exceed 3% and head opacity should stay below 3%. These measurements cover the volume alone, before distance haze.

## Direction

Keep the dark Daventry skyline and let Connor walk through cold, irregular mist. Preserve the palette haze and sky (#04080C), the current distance curve, scripts, zones, gameplay ranges and saves. Default Enhanced Daventry starts distance haze at 18,000 game units, obscures scenery by 33,750 and stops drawing it at 35,100. The old height effect depends on camera height. Replace its early ground mist when the new volume is active so density does not double up.

Use a froxel grid, a set of small cells spanning the camera view in width, height and depth. Accumulate scattered light and remaining visibility from the eye outwards. Sample up to each visible surface, in linear light before the existing distance blend and brightness. This shares work across pixels and leaves room for shadow rays. Transparent particles alone would miss continuous depth, and full path tracing through the air would require many more samples.

## Independently reversible steps

1. **Foundation in Daventry (implemented).** Opt in with --pt-fog alongside live Enhanced ray tracing. Compute a 240 × 135 × 96 grid of gently varying density with subdued blue-gray ambient scattering. Apply to terrain, buildings and opaque models. Keep the existing transparent fade, particle rules, sky and distance limits. Bypass with fog disabled, tracing off, unsupported hardware, other worlds and --original. No new saved state.
2. **Terrain and movement (implemented).** Upload ground and water heights. Layer broad, medium and fine 3D noise with slow wind in world space. Pool mist in hollows, thin it on high ground, exclude interiors, and keep most wisps below the waist. Check both cameras.
3. **Sunlight (implemented).** Trace visibility toward the sun through existing scene geometry for subdued shafts and shadows behind trees, buildings and characters.
4. **Local lights (implemented).** Add warm lantern and fire scattering, shadows through moving doors and brief spell lighting where supported. Test the village, forest, graveyard and Pub entrance.
5. **Quality and performance (implemented).** Compare Medium 160 × 90 × 64, High 240 × 135 × 96, Ultra 320 × 180 × 128 and experimental 480 × 270 × 160 at 1080p. Measure GPU cost and slower frames. Try reusing past samples, rejecting them on cuts, loads and rapid light changes to avoid trails. Consider Off/Medium/High/Ultra, density 25–200% (100% baseline), ground mist, volumetric sunlight and local lights. Start with High for development.
6. **Interaction (implemented for Connor).** Optional, initially off. Displace mist near moving legs and let wakes dissipate. Enemy interaction remains an option for later.
7. **World profiles.** Swamp, CastleD and IceWorld implemented. See the world survey above for the current direction on remaining maps.

## Checks and tuning targets

Aim for 0–3% extra opacity toward Connor's upper body, 3–10% near his feet, 3–8% toward nearby enemies, 8–18% in the middle distance and occasional 15–30% ground pockets. These are proposals. Use logs for density, transmission, light contribution, frame times, transitions, scripted setHaze and save/reload. Check Enhanced with and without the feature and force the flags in --original. Original must never allocate or dispatch the fog grid. Keep all effects disabled for that session.

Reference for grid sampling and temporal trails is [Epic's volumetric fog documentation](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine).
