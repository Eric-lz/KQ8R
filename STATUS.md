# STATUS

## Menu verification (2026-12-29)

The shared release executable includes Enhanced Controls and Graphics.
26 targeted core tests and 9 viewer tests passed. The menu-changes,
menu-normal, menu-classic, menu-classicmenu and menu-filters runs under
target cover menu selection, restart, the original launch and save/load.
Physical gamepad, visual layout, mouse drags and exclusive fullscreen
switching **not tested**. See MODLOG.md for reproduction commands.

## Modern controls verification (2026-12-29)

Local branch modern-controls includes ksavila's credited imports, camera and
controller adaptations b39fd8d1, and the Swamp preview change 4ceb7e16.
Nothing was pushed. Earlier low-memory failures cleared when Windows
allocation headroom increased. The shared release executable now builds.

- 87 targeted core and 7 viewer tests passed. The Swamp test covers both
  types of tile, two distances and an ordinary door.
- In target/verify-newhud, logs show healing and inventory highlights,
  then X Open and X Interact. In verify-hudtabs, the D-pad switched tabs.
- In verify-hudorig and verify-hudorigtabs, Original ignored Modern settings,
  simulated pad presses and the scripted tab switch.
- In verify-hudsave, X opened Sara's door at update 34. The game saved and
  loaded padtest, resumed Modern and accepted another interaction.
- In verify-hudfps, Modern rendered 180 frames during 15 simulation ticks.
- Physical controller, visual appearance and full Swamp playthrough **not tested**.

From C:\Games\KQ8R run `.\target\release\kq8r.exe --game .\MASK --world Daventry`.
Choose Modern in Options > Enhancements, try B and D-pad inventory selection,
then repeat with `--original` and expect the classic controls and menus.

## Earlier project handoff

Hand-over in case the chat is lost. Updated 2026-12-26 (M6 marked **done**).

M0–M6 are **done**. All 7 script-coverage batches are complete (`136/138` distinct commands, `98.6%`, `16,006/16,008` uses = `100.0%` in `docs/SCRIPT-COVERAGE.md` — only the unused `Swamp/BOILOIL.CS` `beep` typo and Daventry's `offej.cs` easter-egg `KQObject::setGroupsAlways` remain; `10/10` Connor states; `7/7` event kinds), all 46 mandatory checkpoints in `docs/MAIN-QUEST-CHECKLIST.md` are verified (`[x]`/`[~]`), all `Q208`–`Q227` are answered and implemented (`Q227` confirmed exact original behaviour; zero open recent questions in `docs/behaviour/QUESTIONS.md`), first-person mode (`F2` / `setFirstPerson`), Save-State Audit Batches A–C + compile-time exhaustive-field save/load guards, Graphics Brightness slider (`setBrightness`), fresh-install + official 1.03 `<world>/patch/` support, standalone `no-console` packaging, and the final M6 small polish/parity items are all complete. Targeted tests pass for each modified crate/module (full workspace not re-run).

Read with `AGENTS.md`, `docs/DESIGN.md`, `docs/SESSIONS.md`, `MODLOG.md` (newest entries at the top), `README.md`, and `docs/FEATURES.md`.

## Where we are (2026-12-28)

- **Plate trial (2026-12-29).** [Compare plate-only armour](docs/PATH-TRACING.md#plate-scale-trial) with Ctrl+Shift+[. Vulkan matched 239/239 samples and both scripted switches passed. The player saw blue scales. Corrected packed blue decoding and neutralised the steel and sky estimates. Windowless decoder check passed. The player found the softer scales looked like bubbles. Restored painted shading and changed the relief to a shallow tilt. The player preferred the overlap and requested more shine. [Live settings](docs/PATH-TRACING.md#live-plate-settings) use the player-approved defaults of 200 shine, 50 roughness, 100 relief and 10 paint. Reload and invalid edits checked on Vulkan. Performance **not tested**.

- **Metal gear (2026-12-29).** [Third-person test](docs/PATH-TRACING.md#connor-metal-highlights) passed for plate and Lake Sword switching on Vulkan. The first trial was too subtle. Stronger, wider highlights passed the windowless GPU test. Review this tuning by eye. Physical shortcut, appearance, other gear, FPS and DX12 **not tested**.

- **Water reflections (2026-12-29).** [Try the Daventry bank](docs/PATH-TRACING.md#water-reflections). Windowless stock coverage and Vulkan angle, blocker and matte comparisons passed. The player confirmed the effect works but looks poor. Disabled by default. FPS and DX12 **not tested**.

- **Live indirect filter (2026-12-29).** [Daventry bounce mode](docs/PATH-TRACING.md#live-indirect-filter) now defaults to four rays and a 5 by 5 filter. Ctrl+Backslash selects the eight-ray comparison. The scripted pub check measured about 53 to 54 FPS filtered vs 40 unfiltered on Vulkan. Player confirmed similar appearance and a small FPS gain. Grain remains subtle.

- **Indirect lighting study (2026-12-29).** [Pub comparison](docs/PATH-TRACING.md#indirect-lighting-study) favours a live trial of four paths and a 5 by 5 filter. Estimated surface time 15.677 ms vs 22.751 ms, with lower overall and boundary error. Two paths increased boundary error. See the live trial above.

- **Pub chandelier (2026-12-29).** [Fixture measurements](docs/PATH-TRACING.md#pub-chandelier-investigation) confirm self-shadowing. Excluding the housings gave 2.76 times the chandelier contribution without improving GPU time. Normal lighting unchanged. See the indirect study above.

- **Direct lamp optimization (2026-12-29).** [Paired Vulkan measurements](docs/PATH-TRACING.md#pub-gpu-profile) reduced surface GPU time by 28.6% while a separate CPU-heavy task ran. After that task stopped, the paired saving was 26.9% and the fixed pub view ran at about 36 FPS in a 960 by 720 window.

- **Pub profile (before optimization).** [Same-frame Vulkan measurements](docs/PATH-TRACING.md#pub-gpu-profile) put surface lighting at 31.250 ms and model lighting at 0.196 ms. Hard lamp shadows saved 13.895 ms. Indirect sampling remains a candidate for further savings.

- **Soft shadows.** Fixed overlapping original plain-object projections and added distance-dependent direct sun and lamp shadows. [Windowless checks](docs/PATH-TRACING.md#object-shadows) passed. The player confirmed the appearance and reported good performance across Daventry except for about 30 FPS in the pub in windowed mode. See the pub profile above.

- **Object shadows.** [Windowless Vulkan check](docs/PATH-TRACING.md#object-shadows) passed for blocking, moving and removing synthetic props. Static models, scripted objects and moving scenery are connected to the viewer. Reload and DX12 **not tested** for this step. Keep automated checks windowless at the player's request. Cutout shadows remain open.

- **World model lighting.** [Statues and props](docs/PATH-TRACING.md#lighting-statues-and-props) now receive light on Vulkan. The stone girl, pub props, moving door, Original comparison and reload passed numerical checks. The player confirmed the appearance and reported that performance stayed great. DX12 prop lighting **not tested**. The existing DX12 model issue is still open.

- **Animated character lighting.** [Vulkan checks](docs/PATH-TRACING.md#lighting-monsters-and-other-characters) passed for a goblin, shared models, pub lamps and reload. The player confirmed the appearance. Sustained FPS **not tested**. DX12 generated the goblin samples but the capture showed no tagged monster pixels. Connor's known DX12 mismatch remains.

- **Animated character shadows.** [Daventry tests](docs/PATH-TRACING.md#monster-and-character-shadows) measured one goblin and a group of four on Vulkan and DX12. Vulkan removal, translucency, shadow switches, original comparison and reload checks passed. The player confirmed Vulkan Connor lighting and performance before this change. The player also confirmed the monster shadows looked good and performance held up.

### Session B handoff ? Connor model lighting on DX12

- Worktree `.worktrees/path-tracing`, branch `path-tracing`, door and Connor work committed as `ef24cb7`. The player confirmed the door and Connor shadows. Model appearance and sustained FPS **not tested**.
- Vulkan passed the [model checks](docs/PATH-TRACING.md#connor-model-lighting). DX12 calculates 194/194 matching samples on the GPU with the same mean RGB as Vulkan. In the final model shader DX12 reports 0 matched and 34,558 unmatched tagged pixels. Normal playback uses the old corner lighting for unmatched keys. The cause is unresolved.
- Reproduce from the worktree with `cargo run --release --offline --locked -p kq8-viewer --features path-tracing -- --game ..\..\MASK --world Daventry --renderer dx12 --pt-bounces 1 --pt-material corrected --dynamic on --turbo --key pt-reconstruct,75 --frames 155`. Repeat with `--renderer vulkan`. Check `model_valid` and `PT: reconstruction Connor lit pixels` in `kq8-artifacts/logs/viewer.log`. Vulkan measured 2,132 matched and 0 unmatched. First-person DX12 correctly returned zero for both. The check marks successful lookups magenta and misses cyan only during the in-memory diagnostic.
- Two fixes did not improve the DX12 result. First, reading node offsets and joins directly as integer fields in object_light.wesl gave identical counts. Second, setting NoIndirectDrawing on the traced DX12 camera did too. Both experiments were removed. Logs are `model-vkmarker.log`, `model-dxmarker.log`, `model-dxfp.log`, `model-dxints.log` and `model-dxdirect.log` under kq8-artifacts/logs.
- Next investigation should compare the live mesh tag and normal index reaching object_light.wesl with the ones in anim_gpu.rs for the same slot. The unusually large unmatched area on DX12 is unexplained. No changes to game data or save formats.

- **Connor shadows.** [Third-person tracing](docs/PATH-TRACING.md#connor-shadows) passed Vulkan and DX12 movement checks and Vulkan F2, comparison and reload checks. Appearance and sustained FPS **not tested**.

- **Path-tracing movement.** The [pub door](docs/PATH-TRACING.md#moving-door-shadows) blocks traced light. Vulkan and DX12 log checks passed. The entrance lamp is the clearest test. Appearance and sustained FPS **not tested**.

- **Path-tracing fullscreen lighting.** [Surface-aware reconstruction](docs/PATH-TRACING.md#fullscreen-lighting-reconstruction) passed logged 960×720, 2560×1440, maximize, custom resize and live fullscreen switch checks on Vulkan and DX12. In the Vulkan grazing-terrain stress view, the old test fell back to the map at 43,782 pixels at 2560×1440. The new filter fell back at 10. The final DX12 filter fell back at 13 in that view. Player confirmation of the reported shine and shadow edges is pending.

- **Path-tracing branch only.** The [dynamic hybrid plan](docs/PATH-TRACING.md#next-session-and-lighting-roadmap) replaces the atmosphere work. Daventry surface diagnostics passed scripted Vulkan and DX12 checks. The display GPU also passed 128/128 ray checks on both APIs and Vulkan reload. Static real-time sunlight (`--pt-sun`) passed both APIs, comparison, Vulkan reload and fallback. Traced skylight and one bounce (`--pt-bounce`) now replace uniform ambient. The [dynamic point lights](docs/PATH-TRACING.md#dynamic-point-lights) now include the pub chandelier and entrance lamp. The three [pub flames](docs/PATH-TRACING.md#pub-chandelier-flicker) now flicker independently with extended reach. Try one bounce for speed (11.5 ms versus 26.3 ms for two in the pub). The [pub comparison](docs/PATH-TRACING.md#compare-bounce-counts-in-the-pub) passed all six counts on Vulkan and DX12. At two bounces, [corrected materials](docs/PATH-TRACING.md#compare-bounce-materials) delivered 5.8 times the original incoming wall light. The [offline pub study](docs/PATH-TRACING.md#inferring-lights-from-the-pub-map) found weak evidence for an extra light under the balcony. No automatic placements. [Shadow fill with ambient occlusion](docs/PATH-TRACING.md#shadow-detail-under-the-balcony) defaults to 0.02. Both APIs measured zero ramp samples below 0.005 after fill in the scripted view. Await player feedback on shadow detail. Appearance and sustained performance are **not tested**.

- **Milestones:**
  - **M0–M6:** done (details in `docs/FEATURES.md` and `MODLOG.md`).
  - **M7 (in progress):** Step 1 (`--original` mode & Enhanced Options/Graphics/Enhancements menus) implemented 2026-12-26; Step 2 (Enhanced 3rd-Person orbit camera) implemented and confirmed live 2026-12-27; Step 3 (Enhanced 1st-Person FPS camera with zero-latency mouse look, responsive WASD strafing, center crosshair, and right-click cursor toggle) implemented and confirmed live 2026-12-27. Ongoing bug fixing from live playthroughs and improvements over the original (ideas in `docs/M7-IDEAS.md`).

- **Recent completed work (Nov–Dec 2026):**
  - **2026-12-27 (F5 free camera):** Connor's movement controls pause while the free camera is active. Live play **not tested**.
  - **2026-12-27 (F2 during jumps):** The camera keeps its current view until landing and plays `no.aud` when blocked. The Weirdling's script identified the sound (Q228).
  - **2026-12-27 (Third-person return after loading):** Returning from a loaded first-person save starts the follow camera behind Connor. Live play **not tested**.
  - **2026-12-27 (Enhanced first-person pushing):** Daventry barrel and Temple 3 logs show the first-person push animations. Save/load restored the first-person camera, and the Temple 3 push also worked after reload. Confirmed in live play by the user.
  - **2026-12-27 (Enhanced third-person trailing):** The orbit eases behind Connor as he moves, with priority given to manual camera controls. Live play **not tested**.
  - **2026-12-27 (Enhanced first-person terrain tilt):** Hills and ramps change eye height as Connor moves, while the look angle stays where the player aimed. Live play **not tested**.
  - **2026-12-27 (First-person input fixes):** The slider starts at 30%. Right-clicking the inventory plays the item's remark with the cursor free, and mouse look uses the center for clicks. Confirmed in live play by the user.
  - **2026-12-27 (First-person camera sensitivity):** The slider beneath **1st-Person Camera** adjusts both mouse axes and stores the preference in `kq8r.cfg`. Initial slider confirmed in live play by the user.
  - **2026-12-27 (Enhanced first-person cursor):** The aim marker uses the current gameplay pointer, and right-click releases it from the center. Confirmed in live play by the user.
  - **2026-12-27 (M7 Step 3 — Enhanced 1st-Person Camera / FPS Mode):** Enabled row 4 (`1st-Person Camera`) in **Options → Enhancements** (`kq8r.cfg`: `enhanced_1p_camera`, locked off in `--original`). In first-person mode (`F2`), locks and hides the cursor in the window center (`CursorGrabMode::Locked`) with a centered `+` crosshair (`FpsCrosshair`), runs zero-latency per-frame mouse look, moves responsively with WASD + side-strafing at authentic KQ8 speeds (`tick_with_strafe`), casts world left-clicks from center while locked, and toggles free cursor interaction with right-click (auto-unlocking for menus/map/popups/`handsOff`/F5/3P). Targeted unit tests, release build, and live playtest confirmed (2026-12-27).
  - **2026-12-27 (M7 Step 2 — Enhanced 3rd-Person Orbit Camera):** Enabled row 3 (`3rd-Person Camera`) in **Options → Enhancements** (`kq8r.cfg`: `enhanced_3p_camera`, locked off in `--original`). Right-click drag orbits yaw/pitch around Connor, mouse wheel zooms in/out, `Home` re-centers behind Connor, slight downward framing offset (`-0.2` rad) keeps Connor centered when zoomed out, and a padded 5-ray spring-arm cone handles wall avoidance (instant pull-in, smooth ease-out) plus ground clearance. Classic camera remains untouched when disabled. Verified by unit tests, headless save/reload + `--original` runs, and live playtest (confirmed by user, 2026-12-27).
  - **2026-12-26 (M7 Step 1 — `--original` mode & Enhanced Options menu):** Added `kq8r_settings.rs` (`GameMode`, `DisplayMode`, `FpsLimit`, `kq8r.cfg`, 4:3 `960×720` default), `kq8r_menu.rs` (Enhanced Options, Enhanced Graphics with `Display Mode` and `FPS Limit`, Enhancements with `Smooth Animations`, `Widescreen HUD`, and disabled `"Coming Soon"` camera rows), and `menu_enhanced.rs` (KQ8-styled renderer, live window-mode helper, and `FpsLimiter`). Original 1998 `OptionsState`/`GraphicsState` stay untouched behind `--original`, which is capped at `15 FPS` and isolated under `original/`.
  - **2026-12-26 (Save slot thumbnail capture & 8-bit world-palette decode):** Implemented live 160 × 120 gameplay screenshot capture on Main Menu open (`Screenshot::primary_window()` + `On<ScreenshotCaptured>`, `RGBA`/`BGRA` handling, Manhattan quantization against `Saveload.ppl`, hidden gameplay UI during capture, `sl_preview_rev` redraw tracking) and world-palette decoding (`GAME/Resource/*.ppl`) for original 8-bit (`pal_id != 999`) saves. Verified via `kq8-core submenus::` (`13 passed`), `kq8-viewer` (`56 passed`), release build, headless Daventry capture (`distinct_indices=44`, `non_zero_pixels=17604`, `preview_loaded=true`), and `savethumbtmp.vol` `current.bin` round-trip (`19204` bytes, `pal_id=999`); confirmed live by user (2026-12-26).
  - **2026-12-26 (M6 closing polish & parity — 7 items implemented, M6 marked Done):** Implemented unlit Magic Map "Go" button help popup `151` (`HelpState::open_immediate`), `Q170` dropped-weapon line mask (`LAID_LINE_MASK = 0x1 | 0x8`), `Q130` Connor shadow translucency check (`connor_translucency < 256.0`), `Q81 c` forward-wrap transition cue skipping (`NamedAnimPlayer::advance` & `Walker::update` `Step::transition_wrap`), `KQAudibleObject` `makeActive`/`setActiveCamera` (`Audible::update_with_ref`), projectile `emitter=` spark trails (`firebits.kq` / `icebits.kq` following `Target::Bolt`, verified in headless `IceWorld` `FlameBow` shot), and `DeadCity` skeleton `Surprise*` lines (`SKEL2`/`SKELBOW`/`SKELBS`/`SKELETON`/`SKELKING`, 20 s global cooldown). Also confirmed scenery animation sound cues were already working (moved to `kq8-core` in M3 3i-4). All targeted unit tests and release viewer build pass; confirmed live by user (2026-12-26).
  - **2026-12-26 (Session B — `Q224`, `Q225`, `Q226`, `Q227`, and ranged fleeing implemented):** Implemented `Protree` `collisionShape=2` rotated-box collision (`Q224`), `KQWorld::MaxMonsters` force-eviction (`Q225`), Swamp `swmpbub` `specialConnorReactAnim=pullunder` (`Q226`, no 2 s cooldown), and ranged fleeing / keeping distance (`fighting.md` rule 37, `slime`, persisted `kw_must_flee`). Confirmed `Q227` (`bubbles.aud` silent gap) matches original `Mask.exe` behaviour.
  - **2026-12-26 (Study Session A — `Q224` & `Q225` answered, `docs/behaviour/connor-collision.md` & `character-movement.md`):** Traced `collisionShape` (`Q224`) and `KQWorld::MaxMonsters` active-list eviction (`Q225`) in `Mask.exe` (not tested live in the original). **`Q224` (`connor-collision.md` rules 17a–17b):** `collisionShape` is `0` (none/ray-skipped), `1` (ball stack/cylinder; default for `KQMonster`/`KQGeometryTalker`/`KQProjectile`), `2` (rotated `BOUNDS.KQ` box; default for `KQObject`/`KQAnimObject`/`KQTrap`), `3` (`.dig` BSP; default for `KQInterior`); pair collision dispatches strictly on `collisionShape`, so movers/projectiles against `Protree` (`collisionShape=2`) use the swept ball-vs-rotated-box test (south face `Y = 92,892`, clear of `profinfo.kq` at `91,400`). **`Q225` (`character-movement.md` rule 20):** All near visible `KQMonster`s in Wait are eligible (`swmpbub` has no special rule), but joining passes a `forceEvict` flag — on in `KQMonster` Wait when (`doMode == 0` melee AND 3D dist `< attackDist + 500`) OR (3D dist `< 2,000`), always on for damage/team alarm, `< 1,500` for `KQTowerSkeleton`/`KQLucreto`, off in `Unborn` — which evicts the first non-team entry when the active list is full (`swmpbb1a`–`4a` evict at `< 3,500`). Ready for Session B.
  - **2026-12-26 (M6 polish — `setMonUseGravity`, Brightness slider, Linux `memory.rs`):** Executed `KQMonster::setMonUseGravity` during `newWorld.cs` startup (`DeadCity` `89/89` = `100.0%` coverage, `BowGuys1`–`3` confirmed live); implemented Graphics Brightness slider (`setBrightness` `0.3..1.7`, hue-preserving in `object_light`/`ground_haze`/`building_light` shaders + sky `ClearColor` via 48-byte `HazeBuffer`, persisted across `Options.cs`, world changes, and save/reload via `MenuView` — confirmed live); added Linux `/proc/self/status` memory stats in `memory.rs` (unit-tested on Windows; Linux runtime not tested).
  - **2026-12-25–26 (Save-state audit & world fixes):** Added `save`/`load` console commands, Save-State Audit Batches A–C + potion timer clock restore + compile-time exhaustive-field save/load guards, `Barren` arrival remark (`KQCueEvent 3456`), `Gnome` `F8` haze-off hidden-object fix, `temple1` (`hench` `goHome`, urn `tossItems`), `temple2` (`pushbk2` `changeAnmFile Connor`, `masktrap`/`gldchest` `setDoMode` vs `Special`), and `temple3` (`KQPushTile` double-slide & save/reload `tilepos`/`colliderType`).
  - **2026-12-25 (Study Session A — Barren startup & `Q223` answered, `docs/behaviour/barren-startup.md`):** Traced Barren arrival (`Teletrap.cs` `KQCueEvent 3456`) and every hardcoded cue in `KQConner` in `Mask.exe` (not tested by hand in the running original). **`Q223`:** `KQCueEvent 3456` unconditionally calls Connor's normal speak routine with `(5000, 0, 0, 45, 1, 0)`, no turn, normal fade — identical to `KQMonster::speak Connor Connor 5000 0 0 45 1 0` (`A3UW0000.191`: *"Alas! In what scorching land have I found myself?"*). Also catalogued all 18 hardcoded `KQConner` cue numbers, including previously undocumented `2301` (non-demo Daventry opening remark + `+6.0 s`/`+9.0 s` help popups `137`/`149`), `9877` (delete `orbit4`–`orbit12`), and demo cues `1111`–`1113`.
  - **2026-12-25 (Crystal Dragon `Q221` & `Q222` implemented, 28 targeted tests + headless check, live eye-check pending):** `Character::wait_due` keeps a non-`Stop` movement when entering `State::Wait` from `State::None` (`crystal-dragon.md` "Do not reproduce" option 2, keeping `Dragon` in `crysleep` at `t = 0.2 s` and after entering range), and `ObjectMaterial::specialize` sets `depth_write_enabled = Some(true)` so translucent 3D models (`translucency < 256`) keep depth writes enabled like Glide and Direct3D.
  - **2026-12-25 (Study Session A — Crystal Dragon `Q221` & `Q222` answered, `docs/behaviour/crystal-dragon.md`):** Traced IceWorld `Dragon` (`DragQeen.kq`, `KQGeometryTalker`) in `Mask.exe` (not tested live in the original). **`Q221`:** No special `KQGeometryTalker` / `flags=32` / `currAnimName != stop` rule exists; `isActive3D=1` is a typo for `active3DFlag=1` (ignored), and `Dragon` starts `~34,402` units from Connor (`>= 27,000` `visibleDistance`), so on a fresh load `sendEvent 0.2 Dragon KQAnimPlayEvent crysleep` runs start-up, queues `Wait` for `0.2 s`, and `Wait` immediately overwrites `crysleep` with `Stop` (`crystp1.kqs`) — only on a saved-game reload (`Dragon` already in `Wait`) does `crysleep` stick. **`Q222`:** Both Glide and Direct3D keep depth-buffer writes enabled for translucent (`translucency < 256`) 3D models with no sorting and no depth pre-pass (Direct3D queues translucent polygons in a separate post-opaque list in submission order).
  - **2026-12-25 (Session A answers `Q214`, `Q215`, `Q218`, `Q219`, `Q220` implemented, 12 targeted tests + headless checks, live eye-checks pending):** Non-interrupting `KQMonster::changeAnmFile` via `NamedAnimPlayer::detached_current` & `AnimListOn` fallback (`Q214`, IceWorld `iceLucTrap` verified), `KQAnimOnce` reporting loaded `.kqs`/`.dts` `DoorMovement::shape` on `Cue 300` while keeping `loadAnim` movement name `"Stop"` (`Q215`), `State::Birth` (`Unborn`) ticking animation root motion with gravity off (`Q218`, Dead City `sptrap01` `spirit4` glided south & woke verified), exact `+Y` formula for `KQCamera::setCamRelConner`/`setCamRelObj` (`Q219`, Barren `gong4` closeup verified), and per-world SplitMix64 RNG entropy for live character AI coin tosses (`Q220`, `Icelord` walk/run verified in unit test & `anim.log`).
  - **2026-12-24 (Dead City puzzle & save/load fixes `DC-1`–`DC-8`, `930` tests, all confirmed live):** Confirmed live: Hall of Respite `feather.kq` pickup (`DC-1`), Scales of Justice dish sync (`DC-2`), pressure-plate/portal save-reload (`DC-3`), scale feather `sclfthr.kq` visibility (`DC-4`) and `useGravity=1` dish riding (`DC-8`), ground flame `coaltrap.01..13` damage (`DC-5`), freeing the girl via `girltrap` `Cue 302` (`DC-6`), and `HSwitch1` initial `state=1` (`DoorState::Opened`) from `.kq` files (`DC-7`).
  - **2026-12-23 (Temple 4 ending-fight & input fixes, `916` tests, unit/log-verified only):** Disabled real world clicks and cursor (`CursorOptions::visible`) during `handsOff = 1`; cleared mouse `just_pressed`/`just_released` when closing the Esc menu so "Back to Game" does not click HUD slots/world underneath; fixed `LucEnd` sword hits wrongly triggering the 0-damage laugh taunt (`d <= 0` only, ignoring `protect >= 100`); implemented `KQCamera::follow <object> [aim_only]` (`altar` aiming during `flyToCamLoc`); fixed dormant animated object hiding/lights (`lightng.kq`) and runtime-cloned dynamic lights (`firelite.0a..3b`); added repeatable runtime `KQEmitter` `loadKQ`/`deleteObject` (`lucfire.kq` following `Lucreto`/`Box01`); switched `INVITEM_TempleArmor` third-person `TempleSword` -> `contpsd2.anm` and `IceCrossBow` -> `conicbw2.anm` (visor in gameplay); and implemented `KQMonster::changeAnmFile` preloading + immediate swap (`piece1/2/3/5.anm`, `lucendfr.anm`, `enter.anm`, stand-in pending `Q214`). Note: `temple4/conStart.cs` omits `Daventry/wizard.cs`'s `Piece1A` -> `Piece1` swap in `--world temple4` (original data quirk; use `give Piece1` in console).
  - **2026-12-23 (First-person mode `F2` / `setFirstPerson`, `915` tests + confirmed live 2026-12-23):** Implemented `docs/behaviour/first-person.md` across `kq8-core` and `kq8-viewer` — eye offset `(0, +50, +1,200)`, slope tilt with 3-update airborne grace, lazy-loaded `...FpAnimList` animations & `ConnerFpSkinList` (`armcon*.bmp`, `armconfx.bmp`) skins, shadow/mouth suppression, leaning off, FP controls & combat/aiming rules, `F2` gates & forced-3P scopes (incl. `RiverControl` dip and `KQPaddleObject`), `first_person` / `can_change_fp_mode` save persistence, and preloaded carried weapons' FP `.anm` sets so first-time equip plays immediately. Confirmed live by the user (2026-12-23), including the Swamp `Rtswdoor` `setFirstPerson` cutscene.
  - **2026-12-23 (`F5` debug key & `Q208`–`Q213`):**
    - `F5` teleports Connor to the free camera's position and horizontal facing, exiting free camera automatically (confirmed live 2026-12-23).
    - `Q208` (`DoorState` `1/2/4/5`, 32-bit `worldFlags` decode/encode preserving bit 31, `SageGnomeEarnedTeleport` sync, `required_weapon_mode=-1`), `Q209` (world-load/restore SFX & speech mute for silent `STATS.AUD`, save-reload slot blink kept off — confirmed live), `Q210` (`Class::DragonHead` defaults `monUseGravity=0`, `colliderType=0x4042`), `Q211` (3-step exact case-sensitive `BOUNDS.KQ` lookup + shapeless mover skipping sweep & terrain; `Snowexit` `archon1` confirmed live), `Q212` (`DEFAULT_ALT_HEIGHT=2800.0`, `aim_height=1400.0`, `setHeight` updates follow height only; `temple3` confirmed live), `Q213` (`KQConner::inTrap`/`removeFromTrap` + `KQTrap::trappedObject` save/rehydrate; Barren/IceWorld elevator confirmed live).
  - **2026-12-21 (1.03 patches & standalone startup):**
    - Official 1.03 `<world>/patch/` script & data overrides wired ahead of `data/<World>/*.vol` (`Barren`: `13`, `DeadCity`: `5`, `IceWorld`: `3`, `temple4`: `1`).
    - Standalone `no-console` `kq8r.exe` confirmed live on a fresh clean install; missing-game startup error (`format_missing_game_error`) fixed before `Log::create("viewer")` so no stray `kq8-artifacts/logs/` is created.
    - Local `.vscode/tasks.json` added (untracked).
  - **2026-11-29 (packaging, icons, fresh-install audit, movies):**
    - Transparent multi-size `crates/kq8-viewer/assets/kq8r.ico` embedded via `build.rs` and applied at runtime via `PostMessageW(WM_SETICON)`.
    - Standalone portable packaging: viewer binary renamed `kq8r` (package `kq8-viewer` so `cargo play` still works), `paths.rs` auto-detection with portable `kq8r/` data/logs/`ffmpeg` dir (OS user-data fallback), Windows `--features no-console` GUI build, and `.github/workflows/release.yml` for Windows/Linux `.zip` releases.
    - Fresh-install asset reading & full codebase/CLI audit: HUD/palettes/captions unpacked from `data/<World>/*.vol`, speech/audio from `data/<World>/{English,KQ,Sound}`, stock `saveload.pbm` fallback; all `16` `kq8 *-verify` commands exit `0` on a fresh `MASK/` install.
    - Cross-platform movie playback (Option B): pure-Rust RIFF/AVI demuxer (`avi.rs`) + Cinepak (`cinepak.rs`) + PCM/MS-ADPCM via `kq8-audio`, plus `ffmpeg` sidecar pipe for `IV50` (CD `.dll`) and `H264` (`w32opn_1.avi`); all Win32 MCI code removed.
  - **2026-11-25–28 (saved games, Batches 5–7, `Q202`, `Q206`):**
    - Saved games & binary `PERS` support (`4h-1`..`4h-5`, `4h-F1`..`4h-F4`): imports original `save*.vol` files; writes compact delta `save<N>.vol` archives (chests, ropes, corpses, mid-speech queues, gone objects, `KQLavaTile`/`Tile3`, `KQDragonHead` regrowth/cauterized state).
    - Batch 5 (`Barren`): `KQLavaTile` and `Tile3` state (`Barren` `81/81` commands).
    - Batch 6 (`IceWorld` & `Snowexit`): `KQDragonHead`/`Body` (with `chains.bmp` cutout), `KQPuzzleCommand`, `setGroupsActive3D[Far]`, `playAvi` (`IceWorld` `79/79`, `Snowexit` `31/31`).
    - Batch 7 (`temple1`–`temple4` & stragglers): `KQPushTile`, `KQLucreto`, `setFootStepSound`, `setHeight[2]`, `reduceHealth`, `killGame`, `doCredits`, `checkSave`, `Die Now`, `clearstateChangeNotify`.
    - `Q202` (pressure plates & trap visitor lifecycle) and `Q206` (Credits layout/score & slider drawing) implemented and confirmed live.

- **Key design & technical decisions:**
  - **Fixed 15 updates/s** game logic (`KQGame::FPSLimit 15`); ground animators run on continuous game time; animation frames live on GPU (`~787 MB` working set in Daventry vs `2.64 GB` before; `3,565` entities vs `133,200`).
  - **Allocator:** `mimalloc` with purge delay `0` (user choice 2026-10-22; override with `$env:MIMALLOC_PURGE_DELAY = "1000"`). `memory.rs` reports RAM on Windows (`K32GetProcessMemoryInfo`) and Linux (`/proc/self/status`, untested on Linux).
  - **Save compatibility (user decision 2026-11-26):** one-way only — original `Mask.exe` `save*.vol` files load in KQ8R, while KQ8R writes its own compact delta `save<N>.vol` format (full `Mask.exe`-bootable world export omitted).
  - **Fresh-install rule (`AGENTS.md` #7):** reads stock GOG 1.03 / CD install directly (`data/<World>/*.vol`, `data/<World>/{English,KQ,Sound}`, `GAME/`, root files, `<world>/patch/`) without requiring unpacked `<World>/` folders or third-party patches.
  - **Intentional non-reproductions:** `TalkComplete` cutscene freeze; save-reload inventory slot blink (`Q209`); `Swamp/BOILOIL.CS` `beep` (unused typo); `Barren/Altarboy.cs` `test $2 == INVITEM_StoneOrder` (original typo for `$4`); death-hall stones `+0.011`/cycle bob drift (`I-2`, user choice 2026-10-31).

## Setup & Code layout

- **Setup:**
  - Game install: fresh GOG.com release ("Version 1.3" in `MASK/Version.txt`; `1.0.0.3` in `MASK/readme.txt`) at `./MASK/` (read-only, never committed). `KQ8FixWin11` is only needed to run the original `Mask.exe` on Windows 11.
  - Toolchain: Rust stable (MSVC), Bevy viewer binary `kq8r` (package `kq8-viewer`, launched with `cargo play`).
  - Two-session workflow (`docs/SESSIONS.md`): **A** uses Ghidra 12.1.4 at `C:\Tools\Ghidra` (project `re/ghidra/KQ8`, `re/Mask.exe`, GhidraMCP 2.0 via `.mcp.json`, read-only memory reader `re/dbg/mem_fall.py`; x32dbg with breakpoints crashed/froze and is not used). **B** never touches Ghidra, `re/`, or `Mask.exe`.
  - Close the viewer before building. `cargo clean --profile dev` keeps `target/` small.

- **Code layout:**
  - `crates/kq8-data` (163 tests): VOL/PVOL archives, bitmaps, palettes, `.pft` fonts, `.pba`, `.gui`/tags, `.kqs` shapes, `.dig`/`.dil` buildings, terrain, lightmaps, `.kq`/`.cs`/`.anm`/`.sae`, `BOUNDS.KQ`, `Invinfo.itl`, `.msg`/lip-sync, `.aud`/SOL, RIFF/AVI + Cinepak + PCM/MS-ADPCM, binary `PERS` saves.
  - `crates/kq8-core` (699 tests): game rules without Bevy — Connor movement/physics/collision/water/rope/hammer/`Tile`/`Tile2`/`Tile3`/`Scales`/rock-throw, camera + flights + shake, script runner + events, doors/chests/items/traps/hazers/push-tiles/lava-tiles/swamp-tiles/boulder/emitters/ground-anims, sound rules, speech & conversations, HUD/panels/inventory/potions/help/main-menu/submenus/magic-map, character AI & fighting (incl. tower skeleton, mandragore, dragon, Lucreto), save import/export.
  - `crates/kq8-audio` (5 tests): mixer and `cpal` sound output.
  - `crates/kq8-cli` (1 test): `kq8` CLI (`16` `*-verify` checks, `script-coverage`, `text`, `shape-parts`).
  - `crates/kq8-viewer` / binary `kq8r` (41 tests): Bevy window, shaders (`ground_haze`, `building_light`, `object_light`, shared 32-byte `HazeBuffer`), portable `paths.rs`, optional `--features no-console` Windows GUI build + `kq8r.ico`, `ffmpeg` sidecar video, debug keys (`F`, `F3`–`F9`, `F12`, `H`, `U`), launch/test options (`docs/FEATURES.md`).
  - `.github/workflows/release.yml`: Windows & Linux `.zip` release packaging with LGPL `ffmpeg`.
  - Logs: `kq8-artifacts/logs/` in dev mode (`kq8r/` in standalone mode).

## What doesn't work yet / Untested / Known issues

- **Path-tracing branch only.** Visual verification of the fullscreen lighting fix and its shadow boundaries is **not tested**. The player likes the prototype but finds Daventry much brighter than the original. [Next session](docs/PATH-TRACING.md#next-session-and-lighting-roadmap) should tune sunlight and skylight first, then fog. Live frame rate is **not tested**.

- **Deferred / remaining minor items:**
  - **Low-priority parity details (non-blocking):** `setState Connor Wait` from jump/push/rope/talk/throw, full-armour arrival movement list (`world-change.md` 5.2), camera far plane following `setHaze`, deleted/far building walls staying solid, point lights on non-visible surfaces of a drawn building, `--smooth` shadows (whole frames) and walk↔run/some-monster smooth joins.
  - **Intentionally deferred / dropped (per user check 2026-12-26):** Barren lava `ontop` sinking (barely works in original), monster liquid/poison damage (monsters don't die in poison/lava in original), `KQCueEvent 9877` (`orbit4`–`orbit12`) and Daventry `offej.cs` `KQObject::setGroupsAlways` (easter eggs).

- **Known uninvestigated bugs / rough edges:**
  - Dead City's `rat1` walks off the world's south edge in its first second (noted 2026-10-31).
  - Walking into Daventry's waterfall leaves Connor `submerged` in its pool where turn/back keys no longer move him (noted 2026-10-31).
  - World-change scene build pauses the window ~0.5–0.9 s after reading.

- **Untested live (unit/log-verified only; needs live playthrough or eye check):**
  - `Q224`/`Q225`/`Q226` and ranged fleeing (unless covered by the 2026-12-26 check).
  - `Q208` Magic Map visited/teleport flags across a playthrough; `Q210` IceWorld dragon fight.
  - Patched worlds (`Barren`, `DeadCity`, `IceWorld`, `temple4`) live play.
  - Batch 4 (Gnome: `KQBoulder` roll direction, `useAlternateLightmap`, `conClickItem`) and Batch 7 (`temple4` `KQLucreto`, `reduceHealth`, `vortrap` `Die Now`, `W32ndg_1.avi` -> `doCredits` -> `killGame`).
  - GitHub Actions `.github/workflows/release.yml` CI run, Linux build/runtime, live eye check of `kq8r.exe` Explorer/taskbar/titlebar icon, live VS Code `Ctrl+Shift+B` task.
  - `C-1`–`C-3` live eye check (roof-kill crossbow and dead spriggan/skeleton weapons lying where death drops them; burnt bow spriggan throwing its crossbow); `B1-1` (`Scales` cuts), `B1-4` (`loadAnim`), `B3-1` (`pay`/`addImmunity`), `5g` potions by eye in Daventry.

- **Active stand-ins:**
  - `2b` loops (`walk`/`run`): steps spread evenly over loop (`Q24`); one-shots use frame steps.
  - `3m`/`3n`/`3o`: `Q113 a–c` view heading around cutscene cameras; mouse recentring near window edges omitted.
  - `4c`/`6d`: 800×600 layout scaling (`× 1.25`), rocks picture levels, `give`'s pushed-out piece at Connor's feet, pointer click point at top-left, map follow margin (`20 px`).
  - `4d` shadows: terrain search uses model points not box; `0.5` multiply for strength.
  - `5c`/`5f` combat: corpse has no draw-distance test or skin swap (`bossprig`); bolt ball radius `235` (`Q140 a`); character aim height `+975` (`Q140 b`); barrel damage stand-in (`Q139 e`).
  - `6a`/`6b` rope & hammer: rope top trap `On` fires on first move in `taway` instead of mid-climb (`ropeandhook.md` open question 7); hammer (`Q148`) turn-back distance, pointing along flight, requests waiting for catch.

- **Suggested next steps:**
  - Live playthrough bug fixing (starting with known bugs: Daventry waterfall pool, Dead City `rat1`), or starting M7 improvements (`docs/M7-IDEAS.md`).

## Open questions (`docs/behaviour/QUESTIONS.md`)

- **`Q1`–`Q227` table: `0` open recent questions.** `Q226` (`swmpbub` `specialConnorReactAnim=pullunder`, `docs/behaviour/swamp-bubble.md` & `fighting.md` rule 29b) and `Q227` (`swmpbub` post-attack `bubbles.aud` silent gap confirmed exact original behaviour, `docs/behaviour/swamp-bubble.md` & `characters.md` rule 18) were answered by Study Session A on 2026-12-26 (`Q226` implemented on 2026-12-26). `Q224` and `Q225` were answered and implemented on 2026-12-26. `Q223` (`KQCueEvent 3456` Barren arrival remark) was answered by Study Session A (`docs/behaviour/barren-startup.md`) and implemented on 2026-12-25 (`2301` is already covered by `first_kill_remark` + help popups `137`/`149`; `9877` deferred to easter eggs). `Q221` and `Q222` were answered and implemented on 2026-12-25 (pending live visual check). All five earlier answers (`Q214`, `Q215`, `Q218`, `Q219`, `Q220`) were implemented on 2026-12-25.
- **Older partial / low-priority questions (non-blocking):** `Q24` (frame-by-frame loop steps), `Q27 a` (mouse fraction signs/centring), `Q28 b/c`, `Q29 e`, `Q30 b`, `Q41 a/c/d`, `Q106` (font index 0, font flag bit 6, picture attribute bits), `Q108 a/c` (800×600 rect/font scaling), `Q109 a/b/c/e/f` (gold/rocks 0 count, rocks picture, blink order, `give` pushed-out piece, top bar in window), `Q110 c/d/e` (scroll/rock remark numbers, pointer click point, gold button while held), `Q111` (Space sounds, mask place/size, black behind bars — built from user checks, exact rules untraced), `Q113 a–c` (view heading around cutscene cameras).
- **Small per-note open questions (non-blocking):** `object-lighting.md` (Dead City flames `11,000` vs `12,100`; Direct3D renderer), `talking.md` (3, 5), `conversation.md` (3), `ropeandhook.md` (7), `characters.md` (1, 2), `character-movement.md` (1, 3), `sound.md` (5, 6), `world-change.md` (left-world vars in memory, rope/movement list after arrival, `worldState.kq` events), `interface.md` / `inventory.md` (held item on world change, applied quest items).

## Files that matter

- `docs/behaviour/*.md`: behaviour notes (session A).
- `docs/behaviour/QUESTIONS.md`: B's questions and A's answers.
- `docs/provenance/README.md`: which note each piece of code follows, and how it was checked.
- `docs/DESIGN.md`: architecture, roadmap, step plans.
- `docs/FEATURES.md`: what works, in detail, and how each was checked.
- `docs/SCRIPT-COVERAGE.md`: generated command/state/event/class coverage table.
- `MODLOG.md`: every change with how it was tested.

## Prompt for a fresh session

See [docs/SESSIONS.md](docs/SESSIONS.md).
