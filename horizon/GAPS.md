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
| No collision-shape, full-cube, opacity or `#logs` read in `PieceContext` | enclave/temple/dungeon ground tests (`isOpaque`, `isFullCube`, `getCollisionShape`, `canPlaceAt`) | id and name lists (`layout/enclave/base.rs`, `layout/temple/slope.rs`, `layout/dungeon/entrance.rs`, `layout/warren/bolt_hole.rs`) |
| `PieceContext` can't read a waterlogged block's fluid type | Duergar Hold springs: lava becomes basalt, water cobbled deepslate | only blocks named lava count as lava (`underdark/duergar/grounds.rs`) |
| `PieceContext` can't schedule fluid ticks | enclave pools tick placed water | water settles when next updated |
| `GenerationContext` can't test another structure's biomes, or its own biome by key | `StructureProximity.nearGenerating` builds a `Context` with the other structure's biomes; the beholder lair refuses the deep dark | the other structure's check runs with any biome allowed (`layout/site.rs`, `underdark/drow/common.rs`); deep-dark test dropped |
| `GenerationContext` can't tell `/place` from world generation | `DungeonStructure.placedByCommand` (void biome passes the predicate) lets `/place` skip dry-land and clearance checks | placed dungeons need dry ground like natural ones (`layout/dungeon/mod.rs`) |
| `noise_biome` gives opaque ids | rift and landing site checks read biome keys | biome rules restated by position (`underdark/rift/mod.rs`) |
| No entity-type tag read during worldgen | `#dndclasses:underdark/pen_beasts`, colony thralls | tag contents restated (`underdark/drow/pen.rs`, `underdark/lair/colony.rs`) |
| No placement-modifier route | `dndclasses:away_from_duergar_holds` keeps Grey Reaches dripstone out of holds | not ported: the placed features need the modifier dropped from their JSON |
| No hook into vanilla structure pieces | `DesertTempleGenerator` mixin runs the gorgon decoration | gorgon decoration only in the mod's own temple (`layout/temple/gorgon.rs`) |
| `structures_at` reports no start box, start chunk or pieces | `RacialHomes.homeAt` headroom, `Visit.id`, `inHearth`/`pieceAt`; `KoboldWarren.contains`/`refuge` | `homes::home_at` asks once per block of headroom; hearth and piece lookups unanswered (`world/homes.rs`, `layout/warren/mod.rs`) |
