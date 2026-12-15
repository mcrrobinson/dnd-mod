# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## world

| Gap | Java | Port meanwhile |
|-|-|-|
| `PieceContext` has no `markBlockForPostProcessing` | `ModPiece.Builder.set` marks fences, panes, walls, stairs, chains, tavern furniture so their shapes join up once the chunk is done | blocks keep the connection properties the piece wrote (`world/glue/canvas.rs`) |
| `PieceContext` has no block-tag test | `state.isReplaceable()` in foundation/prop-up loops | a hard-coded copy of 26.3 `minecraft:replaceable` (`world/glue/canvas.rs`) |
| `PieceContext` has no level min y | `world.getBottomY()` bounds in downward loops | loops are already bounded by count; min y reported as -2048 |
| No view of other structure sets' placements from a `StructureType` | `StructureProximity` asks the registry's `StructureSet` placements | the needed `random_spread` sets are restated in `world/layout/spread.rs`; keep them in step with the JSON |
| No world random during structure placement | guardian beasts face `world.getRandom()` yaw | they face yaw 0 |
| No way to choose a fixed time of day | Underdark `dimension_type` `"fixed_time": 18000` | `has_fixed_time` with `day_cycle = "none"`; the mod's night checks must treat the Underdark as midnight themselves |
| No dimension-effects (client sky/fog/lightmap) route | `client/UnderdarkEffects`: no sky, darkened lightmap, the Darklake's close mist | `skybox = "none"`; biome fog only, no mist |
| Global fluid picker puts lava below `min(-54, sea_level)` and isn't replaceable | `mixin/NoiseChunkGeneratorFluidMixin` makes the Underdark's deep basins water | none: the Underdark's lakes below y -222 generate as lava until Horizon offers a route (`horizon_world::worldgen::aquifer::GlobalFluidPicker::compute` needs `#[replaceable]` or a noise-settings switch) |
| `FeatureContext` can't read structure references of nearby chunks | `UnderdarkSite.inSettlement` keeps giant fungi out of Underdark settlements | always false (`world/glue/features.rs`) |
| `FeatureContext` has no block-material, tag (by name) or face-shape read | `FungusShapes.canReplace` (plant materials), `isSoil` (`#minecraft:dirt`), `RipplebarkBlock.canHang` (`isSideSolidFullSquare`) | name lists in `world/underdark/fungi.rs` and `world/glue/features.rs` |
