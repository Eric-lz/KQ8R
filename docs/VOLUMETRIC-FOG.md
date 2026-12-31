# Volumetric fog for the path-tracing branch

## Try step 1 (implemented)

From this worktree in PowerShell with Atmospheric Fog set to Enhanced and Height Fog on, run

```powershell
cargo build --release --offline --locked -p kq8-viewer
.\target\release\kq8r.exe --game ..\..\MASK --world Daventry --renderer vulkan --pt-bounces 1 --pt-fog
```

Expect `PT: fog active grid=240x135x96 ambient` in the viewer log. Omit `--pt-fog` for existing haze. Append `--original` to check the tracing bypass. The prototype adds static, gently varying ambient mist. It can extend indoors. Terrain, drift, light shafts, lanterns and interaction come later.

The new files `crates/kq8-viewer/src/path_tracing/fog.rs` and `fog.wesl` create and fill the grid. The shared `surface_fog` shader samples it. With the switch present, a supported Daventry lighting pass reserves about 24 MiB even when tracing is toggled off, so it can resume immediately. Original never creates that pass.

## Direction

Keep the dark Daventry skyline and let Connor walk through cold, irregular mist. Preserve the palette haze and sky (#04080C), the current distance curve, scripts, zones, gameplay ranges and saves. Default Enhanced Daventry starts distance haze at 18,000 game units, obscures scenery by 33,750 and stops drawing it at 35,100. The old height effect depends on camera height. Replace its early ground mist when the new volume is active so density does not double up.

Use a froxel grid, a set of small cells spanning the camera view in width, height and depth. Accumulate scattered light and remaining visibility from the eye outwards. Sample up to each visible surface, in linear light before the existing distance blend and brightness. This shares work across pixels and leaves room for shadow rays. Transparent particles alone would miss continuous depth, and full path tracing through the air would require many more samples.

## Independently reversible steps

1. **Foundation in Daventry.** Opt in with --pt-fog alongside live Enhanced ray tracing. Compute a 240 × 135 × 96 grid of gently varying density with subdued blue-gray ambient scattering. Apply to terrain, buildings and opaque models. Keep the existing transparent fade, particle rules, sky and distance limits. Bypass with fog disabled, tracing off, unsupported hardware, other worlds and --original. No new saved state.
2. **Terrain and movement.** Upload ground and water heights. Layer broad, medium and fine 3D noise with slow wind in world space. Pool mist in hollows, thin it on high ground, exclude interiors, and keep most wisps below the waist. Check both cameras.
3. **Sunlight.** Trace visibility toward the sun through existing scene geometry for subdued shafts and shadows behind trees, buildings and characters.
4. **Local lights.** Add warm lantern and fire scattering, shadows through moving doors and brief spell lighting where supported. Test the village, forest, graveyard and Pub entrance.
5. **Quality and performance.** Compare Medium 160 × 90 × 64, High 240 × 135 × 96, Ultra 320 × 180 × 128 and experimental 480 × 270 × 160 at 1080p. Measure GPU cost and slower frames. Try reusing past samples, rejecting them on cuts, loads and rapid light changes to avoid trails. Consider Off/Medium/High/Ultra, density 25–200% (100% baseline), ground mist, volumetric sunlight and local lights. Start with High for development.
6. **Interaction.** Optional, initially off. Displace mist near moving legs, let wakes dissipate, then consider enemies.
7. **World profiles.** Castle gets cold window shafts, Swamp green water mist, Dead City sparse near-black haze, Barren reddish dust, Ice World windblown snow, Gnome localized underground haze and temples selective shafts.

## Checks and tuning targets

Aim for 0–3% extra opacity toward Connor's upper body, 3–10% near his feet, 3–8% toward nearby enemies, 8–18% in the middle distance and occasional 15–30% ground pockets. These are proposals. Use logs for density, transmission, light contribution, frame times, transitions, scripted setHaze and save/reload. Check Enhanced with and without the feature and force the flags in --original. Original must never allocate or dispatch the fog grid. Keep all effects disabled for that session.

Reference for grid sampling and temporal trails is [Epic's volumetric fog documentation](https://dev.epicgames.com/documentation/en-us/unreal-engine/volumetric-fog-in-unreal-engine).
