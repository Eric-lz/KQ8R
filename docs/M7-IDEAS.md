# M7 Ideas — Improvements Over the Original

Early design notes and ideas for **M7** (optional improvements over the original 1998 game). Nothing here is finalized or built yet — this is a reference for when M7 begins.

Already-built M7 previews (opt-in today):
- Smooth animation interpolation (`--smooth`)
- Widescreen corner HUD panels (`F6` / `--corners`)

---

## 1. Classic (1998) vs. Enhanced (KQ8R) Menu & Settings

### The goal
Let players cleanly choose between experiencing the game **as it was in 1998** or with **KQ8R's modern improvements**, without:
- cluttering or altering the authentic 1998 Options menu layouts, or
- adding a jarring, out-of-place developer overlay (such as a generic ImGui window).

### Recommended design: KQ8-styled "Enhancements" screen
Build a dedicated in-game **Enhancements** (or **KQ8R**) screen drawn using the game's own assets so it looks like Sierra could have shipped it:

- **Keep the original Options menu 100% authentic:** Graphics, Sound, Controls, and other original pages stay untouched.
- **Single clean entry point:** One button tucked neatly on the Main Menu or Options screen, a dedicated hotkey (for example `F10`), or both. Opening it pauses the game cleanly like `Esc`.
- **Native KQ8 styling:**
  - Stone/parchment panel textures from `MASK/` (such as `stontran.pbm` and menu frame graphics).
  - KQ8's own bitmap fonts (`console.pft`, `14shdw.pft`) with the same gold-on-black / shadowed look.
  - KQ8's own slider/button graphics and menu click sounds.
- **Top-level Preset switcher:**
  - **Classic (1998):** Turns off all modern enhancements in one click (original 4:3 HUD, 15 FPS animations, classic lighting, classic controls).
  - **Enhanced (KQ8R):** Turns on the curated modern defaults.
  - **Custom:** Automatically selected when the player toggles individual features below (smooth animations, widescreen corner HUD, modern controls, enhanced lighting / ray tracing, etc.).
- **Optional first-launch prompt:** On the very first launch (before a KQ8R config file exists), show a small KQ8-styled stone dialog asking *"Classic 1998 or Enhanced?"*, noting that it can be changed or customized anytime in Enhancements. After the first choice, it does not appear again.
- **Separate config file:** Store all M7 settings in KQ8R's own config file (e.g., `kq8r.toml` in the `kq8r/` data directory) so the original `Options.cs` format stays clean and untouched.

### Alternative considered: Pre-game launcher
A small launcher window before the game starts (like *OpenMW* or *GZDoom*).
- **Pros:** Zero changes to in-game menus; convenient for heavy engine switches (such as picking between the Classic renderer and a Ray-Traced renderer before the GPU initializes).
- **Cons:** Outside the game's atmosphere; requires restarting the game to toggle smaller enhancements like smooth animations or corner HUD.

---

## 2. Ray Tracing & Path Tracing (Optional Modern Renderer)

### Why it is feasible in KQ8R
- **Clean architecture:** `kq8-data` (asset loading) and `kq8-core` (game rules) have zero dependency on Bevy or how things are drawn. The renderer in `kq8-viewer` can gain an alternate modern mode — or be paired with a dedicated renderer crate — without touching game logic.
- **Lightweight 1998 geometry:** KQ8's low triangle counts are very fast for modern ray-tracing GPUs to trace (similar to *Quake II RTX* or *Half-Life RTX*).

### Three levels of effort to choose from
1. **Bevy built-in / experimental ray-traced lighting (easiest to investigate first):**
   Check the state of Bevy's experimental hardware ray-traced global illumination (*Solari*) in our Bevy version (`0.20.0` or newer at the time M7 starts). Would run as an optional PBR (**Physically Based Rendering**) path alongside our classic 1998 shaders (`ground_haze`, `building_light`, `object_light`).
2. **Hybrid ray tracing (medium effort):**
   Keep standard rasterized rendering for the base scene, and use custom `wgpu` ray-query / compute shaders for specific effects: real-time soft shadows, accurate water/metal reflections, and ambient occlusion.
3. **Full custom path tracer (large project, *Quake II RTX* style):**
   Simulate light bouncing realistically off the sky, torches, fire, walls, and water via `wgpu` ray queries or a separate Vulkan/DX12 renderer crate fed directly by `kq8-data` and `kq8-core`.

### KQ8-specific challenges to plan for
- **Missing modern material data:** 1998 `.bmp`/`.dib` textures only store flat colour. Realistic lighting needs *roughness* (matte stone vs. shiny water), *metalness* (armour/weapons vs. wood/cloth), and *emissiveness* (glowing torches, flames, lava, magic). Without material rules or per-texture overrides, surfaces can look uniformly matte or plastic.
- **Per-world lighting balance:** KQ8's worlds rely on pre-baked lightmaps and distance haze tuned for 1998. Converting torches, flames, skies, and spells into real light emitters will need per-world tuning so dark worlds (Dead City, Swamp) stay atmospheric instead of turning pitch black or washed out.
- **Moving geometry (BVH updates):** Hardware ray tracing relies on a GPU spatial index of triangles (**BVH**, *Bounding Volume Hierarchy*). Moving characters, doors, and animated objects need their BVH updated each frame — very manageable given KQ8's low triangle count, but requires dedicated plumbing.
- **Denoising (hardest part of real-time path tracing):** Shooting only a few rays per pixel each frame produces grainy noise; turning that into a smooth 60+ FPS image requires a real-time denoiser (such as SVGF or NVIDIA NRD).
- **Hardware compatibility:** Real-time hardware ray/path tracing requires an RT-capable GPU (RTX / RX 6000+ / Intel Arc), so it must always remain an optional mode alongside the classic 1998 renderer.

---

## 3. Modern Cameras & Controls (Rebuilt From Scratch)

### The goal
When Enhanced Controls/Camera are enabled (while keeping the original 1998 controls/camera intact for Classic mode), replace KQ8's 1998 movement and camera behaviour with modern third-person and first-person controls built from scratch.

### Planned behaviour
- **Movement (`W A S D` + `Space`):**
  - Move Connor with `W`, `A`, `S`, `D` and jump with `Space` (plus a modern walk/run toggle or hold key like `Shift`).
  - Keep KQ8's underlying collision, step-up, and jump distances compatible with the world's puzzles, traps, and platforming so nothing breaks.
- **Modern Third-Person Camera:**
  - **Free orbit around Connor:** Mouse controls camera yaw (left/right) and pitch (up/down) smoothly around Connor, eliminating the original's awkward side-to-side swing.
  - **Camera-relative movement:** Pressing `W`/`A`/`S`/`D` moves Connor relative to where the camera is facing, and Connor turns smoothly into his movement direction (so his existing `walk`/`run` animations look natural without needing new strafe animations).
  - **Proper wall collision (spring-arm / sphere-cast):** Instead of the original camera snagging on walls and getting stuck, pull the camera smoothly inward along a sphere-cast toward Connor whenever geometry is in the way, and ease it back out when clear.
- **Modern First-Person Camera (FPS style):**
  - Full mouse look (yaw + pitch).
  - `W`/`A`/`S`/`D` with true side-strafing (`A`/`D` strafe left/right rather than turning) and `Space` to jump.
  - Since Connor's body isn't drawn in first-person (only weapon arms), true strafing works cleanly with the existing assets.
  - **Fixed centered crosshair for interaction:** Instead of a free mouse cursor, keep a fixed centered crosshair — aim Connor's view at an item or object and click to interact/pick it up (or `Ctrl + Click` when in combat mode).

### KQ8-specific design decisions to settle before building
- **Mouse look vs. HUD/inventory access:** With the fixed centered crosshair in first-person (and modern orbit in third-person), decide how to temporarily free the cursor for inventory slots/menus (e.g., holding/toggling a key like `Tab` or `Alt`, or opening an inventory overlay).
- **Hand-offs with scripted game states:** Cutscenes (`handsOff`, `flyToCamLoc`), climbing ropes, pushing blocks, swimming/paddling, and ranged weapon aiming should smoothly hand control to/from the modern camera without snapping or fighting the player.
- **HUD toggle key:** Since `Space` becomes Jump in modern controls, the original `Space` HUD hide/show shortcut will need a new keybinding (e.g. `H` or `Tab`) in modern mode.

---

## 4. Visuals & Atmosphere (Classic-Friendly, Non-RT)

- **Reworked fog & moderately extended draw distance:** Rework how fog and distance fade-out work so models fade smoothly with distance instead of popping abruptly, and extend the draw distance moderately — *not* too far, so worlds keep their atmosphere and sense of scale rather than feeling smaller.
- **Better lighting & real shadows:** Replace the original's broken doubled-up ground shadows with proper real-time shadows and improved lighting (also works on non-RT GPUs).
- **Stylized water & lava upgrades:** Enhance water and lava (e.g., gentle ripples/movement) carefully so they blend naturally with the original 1998 art style rather than looking overly realistic or out of place.

---

## 5. Smooth Motion & Gameplay Feel

- **High-FPS animations for everything:** Extend smooth frame interpolation (`--smooth`) beyond Connor/characters to everything that moves (doors, moving platforms, all monster transitions, projectiles, animated scenery, camera) so the entire world runs smoothly at modern refresh rates while keeping the 15 Hz simulation rules intact underneath.
- **Platforming forgiveness:** Subtle modern helpers such as **coyote time** (brief grace window to jump right after stepping off a ledge) and **jump buffering** (pressing jump slightly before landing still triggers the jump) to reduce 1998 platforming frustration without altering puzzle jump distances.


