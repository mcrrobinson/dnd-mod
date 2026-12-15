# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## d20 (horizon/d20)

| Gap | Java | Port meanwhile |
|-|-|-|
| No host in `living_incoming_damage` | `ConditionEffects` damage, `SaveRules` damage saves, Sentinel/Savage crits | in-memory mirrors (condition masks, player ids, entity types, cached sheets); damage-save lane shown next tick; Frightened "source in sight" skipped; repeat hits in a save window take full damage |
| `mob_effect_added_detail` names no source | `SaveRules` effect saves | nearest hostile mob targeting the player within 24 blocks; halving re-adds the effect |
| No vanilla jump-key press read | `GrappleClient`, `ConditionClient.onJumpPressed` | edge-detects `key.keyboard.space`; a rebound jump key does nothing |
| No villager gossip / reputation | `Persuasion`, `CreatureStudy` mood line | roll, sounds and particles only; mood line left out |
| No attack-strength set / reset | Cleave, fumbled swing (`resetLastAttackedTicks`) | charge bar not touched |
| No crit particles, no coloured `dust` | `AttackRolls`, Sentinel marks | sound only; marks tracked without particles |
| No item attribute reads | `Feats.isHeavy`, "has attack damage" | `dndclasses:heavy_weapons` tag and vanilla weapon tags |
| No `stopUsingItem`, sprint/jump block, `setPersistent` | `ConditionsTrackerMixin`, statues | shields stay up; Restrained players can sprint/jump; statues may despawn |
| No block-state particle | Prone mob dust | none |
| `Commands::feedback` has no error variant | `/dndcondition`, `/dndclass lore` | failures sent as red feedback text |
| No "player has a menu open" read | `Lockpicking` pending open | opens anyway |
| Vanilla chests drop unknown NBT | `DndLockDc` | override only read if present |
| `give_stack` refuses when full | `TrapDisarm` parts | rest not dropped |
| No client config file | HUD `saveRolls` (compact/full/off) | compact always |
| No logging facade | `DnDClasses.LOGGER` | `d20::log` ring buffer (`recent_log`) |

## obstacles (horizon/d20)

| Gap | Java | Port meanwhile |
|-|-|-|
| No live per-entity collision predicate | `ObstacleType.collides` (Fire Curtain lets fire-proof players through) | collision by `state` only |
| No camera-collision shape, same-state side culling, AO override | `ObstacleBlock` render overrides | template defaults |
| No `instanceof BlockItem` / placement-context position | protected-shell placement refusal | item id naming a block counts; placed cell = clicked cell + face |
| Reseal timers in memory | `ObstacleBlockEntity.tick` | a group open across a restart stays open until worked again (a `BlockEntityPart` tick would fix it) |
