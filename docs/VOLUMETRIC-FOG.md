# Volumetric fog for the path-tracing branch

## Try step 3

From this worktree in PowerShell with Atmospheric Fog set to Enhanced and Height Fog on, run

```powershell
cargo build --release --offline --locked -p kq8-viewer
.\target\release\kq8r.exe --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-fog
```

Expect `PT: fog active grid=240x135x96 terrain sunlight=traced` in the viewer log. Omit `--pt-fog` for existing haze. Append `--original` to check the tracing bypass. Look for low patches moving slowly along banks and slopes. Switch between first and third person with F2. Check the view from inside the Pub and through its doorway. Look toward the sun through gaps in trees. Local lantern light and interactive wakes come later.

The new files `crates/kq8-viewer/src/path_tracing/fog.rs` and `fog.wesl` create and fill the grid. The shared `surface_fog` shader samples it. With the switch present, a supported Daventry lighting pass reserves about 40 MiB even when tracing is toggled off, so it can resume immediately. Original never creates that pass.

## How the ground mist works

`crates/kq8-viewer/src/path_tracing/fog_map.rs` divides each terrain square into eight intervals per side. It samples the drawn ground or water surface and smooths the water flags across banks. Nearby heights distinguish hollows from slopes and exposed ridges. Opaque building triangles at least 1,200 game units above the surface mark covered areas. This estimate can include porches and miss small roof edges or low ceilings. It follows static geometry only.

The shader combines three sizes of drifting patches. Wind follows the saved world clock, and the landscape stays fixed as the camera turns. The low mist has a brighter blue-gray tint than the thin air above. Dense patches rise to chest height and fade completely by 1,180 game units above the surface. The wind moves the largest patches about 145 game units per second. As a view crosses many patches, each additional patch obscures less of the view. This keeps long views over water readable. The grid and wind need no new save fields.

## Sunlight through the mist

Each sample with fog traces a ray toward Daventry's sun. A hit keeps the current blue-gray mist in shadow. Clear rays add cool sunlight, stronger when looking toward the source. The amount of background light that passes through the mist stays the same. The lighting uses the same terrain, buildings and moving shadow geometry as the surface pass, after that frame's positions are updated. A single ray represents the sun at each sample. Fine edges may show steps, and geometry already excluded from surface shadows cannot block these rays.

To compare areas of light and shade, add `--at 268436,216017,-0.192 --god` to the launch command for a pine or `--at 196155,263105,3.14 --god --key f2,2` for the Pub. Both direct sunlight and bounce modes include this effect with `--pt-fog`.

### Testing the grid

```powershell
cargo test --release --offline --locked -p kq8-viewer --bin kq8r -- path_tracing::fog --include-ignored --nocapture
```

The two GPU tests require Vulkan ray queries. The sunlight test places a canopy over half the rays and compares the results with open sky and ambient mist. The three map tests cover the ground mesh, water boundaries, hills and roofs. The GPU test in `crates/kq8-viewer/src/path_tracing/fog/tests.rs` samples 32 rays through synthetic maps. It reports transmission at 50 and 180 renderer units (5,000 and 18,000 game units). Water should obscure more than dry land, a ridge less than a hollow, and a roof should keep the air below clear. Repeating a timestamp should give the same result. Advancing the clock should change the mist.

The chase camera test looks down from 2,700 game units above flat ground toward feet and head 5,000 units ahead. It samples every ten seconds over 50 seconds. Mean foot opacity should exceed 3% and head opacity should stay below 3%. These measurements cover the volume alone, before distance haze.

## Direction

Keep the dark Daventry skyline and let Connor walk through cold, irregular mist. Preserve the palette haze and sky (#04080C), the current distance curve, scripts, zones, gameplay ranges and saves. Default Enhanced Daventry starts distance haze at 18,000 game units, obscures scenery by 33,750 and stops drawing it at 35,100. The old height effect depends on camera height. Replace its early ground mist when the new volume is active so density does not double up.

Use a froxel grid, a set of small cells spanning the camera view in width, height and depth. Accumulate scattered light and remaining visibility from the eye outwards. Sample up to each visible surface, in linear light before the existing distance blend and brightness. This shares work across pixels and leaves room for shadow rays. Transparent particles alone would miss continuous depth, and full path tracing through the air would require many more samples.

## Independently reversible steps

1. **Foundation in Daventry (implemented).** Opt in with --pt-fog alongside live Enhanced ray tracing. Compute a 240 Ãƒâ€” 135 Ãƒâ€” 96 grid of gently varying density with subdued blue-gray ambient scattering. Apply to terrain, buildings and opaque models. Keep the existing transparent fade, particle rules, sky and distance limits. Bypass with fog disabled, tracing off, unsupported hardware, other worlds and --original. No new saved state.
2. **Terrain and movement (implemented).** Upload ground and water heights. Layer broad, medium and fine 3D noise with slow wind in world space. Pool mist in hollows, thin it on high ground, exclude interiors, and keep most wisps below the waist. Check both cameras.
3. **Sunlight (implemented).** Trace visibility toward the sun through existing scene geometry for subdued shafts and shadows behind trees, buildings and characters.
4. **Local lights.** Add warm lantern and fire scattering, shadows through moving doors and brief spell lighting where supported. Test the village, forest, graveyard and Pub entrance.
5. **Quality and performance.** Compare Medium 160 Ãƒâ€” 90 Ãƒâ€” 64, High 240 Ãƒâ€” 135 Ãƒâ€” 96, Ultra 320 Ãƒâ€” 180 Ãƒâ€” 128 and experimental 480 Ãƒâ€” 270 Ãƒâ€” 160 at 1080p. Measure GPU cost and slower frames. Try reusing past samples, rejecting them on cuts, loads and rapid light changes to avoid trails. Consider Off/Medium/High/Ultra, density 25Ã¢â‚¬â€œ200% (100% baseline), ground mist, volumetric sunlight and local lights. Start with High for development.
6. **Interaction.** Optional, initially off. Displace mist near moving legs, let wakes dissipate, then consider enemies.
7. **World profiles.** Castle gets cold window shafts, Swamp green water mist, Dead City sparse near-black haze, Barren reddish dust, Ice World windblown snow, Gnome localized underground haze and temples selective shafts.

## Checks and tuning targets

Aim for 0Ã¢â‚¬â€œ3% extra opacity toward Connor's upper body, 3Ã¢â‚¬â€œ10% near his feet, 3Ã¢â‚¬â€œ8% toward nearby enemies, 8Ã¢â‚¬â€œ18% in the middle distance and occasional 15Ã¢â‚¬â€œ30% ground pockets. These are proposals. Use logs for density, transmission, light contribution, frame times, transitions, scripted setHaze and save/reload. Check Enhanced with and without the feature and force the flags in --original. Original must never allocate or dispatch the fog grid. Keep all effects disabled for that session.

Reference for grid sampling and temporal trails is [Epic's volumetric fog documentation](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine).
