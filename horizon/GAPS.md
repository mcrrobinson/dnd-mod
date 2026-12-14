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
