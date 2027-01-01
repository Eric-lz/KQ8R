# World profiles for volumetric fog

Session B, 2027-01-01. The Swamp profile in `kq8-viewer/src/path_tracing/fog.rs` and `fog.wesl` is an Enhanced artistic choice. Daventry values come from the existing shader at 899068e6. The viewer logged the stock palette, haze, sun, ambient and terrain flags from the retail data through the existing loaders. See the [world survey](../VOLUMETRIC-FOG.md).

The water classification in `path_tracing.rs` and `fog_map.rs` uses [water.md](../behaviour/water.md) for the material flags and the existing kettle restoration in `world_build.rs`. Treating both swamp and clean water as wet for rendering is specific to the enhancement. The existing [object lighting and haze rules](../behaviour/object-lighting.md) still control the distance haze, including scripted changes. World selection uses the viewer's existing world load and teardown. No new original-game rules or save fields were added.
