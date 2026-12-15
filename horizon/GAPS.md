# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## classes

| Gap | Java | Port meanwhile |
|-|-|-|
| No potion source on effects (`mob_effect_added_detail` is command/plugin/unknown) | `PotionImmunity` (Fighter beneficial, Paladin/Artificer all from splash, lingering, tipped arrows) | Drinking is refused (`living_entity_use_item_start`); thrown potions still apply |
| No way to stop natural regeneration or set exhaustion for one player | `HungerManagerMixin` (Rogue) | Food decreases are cancelled (`food_level_changed`); Rogues still regenerate naturally |
| Damage hook host can't query tags | `DamageTypeTags.IS_FIRE` etc. in damage mixins | Tag members read from the registry on the server tick and cached (`common::load_damage_tags`) |
| Damage/heal hooks can't read player attachments or items | Class checks in `LivingEntityMixin`, `StatusEffectMixin` | Per-player `Snapshot` written each player tick; heals and Hellish Rebuke deferred to the next tick |
| No tameable `setOwner`, fox trust, golem `setPlayerCreated`, hoglin zombification immunity | `BardCompanions` | Companions tagged `dnd_bard_companion:<uuid>`, tamed flag set |
| No follow-player / target-any-Monster goal specs | `FollowSummonerGoal`, `ActiveTargetGoal(... Monster)` (Bard companions, Necromancer summons) | Necromancer summons steered every 10 ticks (`set_target`, `move_to`, teleport); Bard companions only fight |
| No scoreboard teams | Necromancer ally team named after the UUID | Owner command tag `dndclasses.summoner:<uuid>` |
| No `setEquipmentDropChance` | `equipRaised` | `living_drops` clears a summon's drops |
| No player morphs (Identity mod) | Druid Wild Shape, Blood Hunter Blood Control | Both refuse with a message and keep the mana, as Java does without Identity |
| No SmallFireball spawn (only thrown item projectiles) | `WarlockRules.throwFireball` | Asks `spawn_projectile_from_rotation` for `minecraft:small_fireball`; nothing happens if refused |
| `item_crafted` is listen-only, no random enchantment roll | `ArtificerCrafting` (25% auto-enchant) | Not done |
| `menu_slot_pickup` is a per-menu-part query, not global | `SlotMixin`, `SmithingScreenHandlerMixin` (Paladin crafting ban) | `container_click` on the output slot is cancelled (client prediction corrected by the server) |
| `brewing_complete` fires after the brew and has no level | `BrewingStandBlockEntityMixin` (explodes before finishing) | Explodes on completion in the level of a watching/nearby player; the brew isn't lost |
| `enchant_item` is listen-only | `EnchantingTableMixin` (Alchemist button click refused) | `enchantment_level_set` zeroes the offers while an Alchemist has the table open |
| Client can't set its own motion | `DoubleJumpMixin` (`player.jump()`) | Client sends `dndclasses:double_jump`; server validates and sets the velocity |
| No lightmap hook | `DarkvisionLightmapMixin` (night vision at 0.15) | Darkvision not done |
| `minecraft:scale` is uniform | `PlayerDimensionsMixin`, `PlayerEntityRendererMixin` (Dwarf/Dragonborn full-width hitbox, Half-Orc wider model) | Race scale via `minecraft:scale` only |
| Particles can't skip one player | Warlock fire breath (own client draws its flames) | Flames sent to everyone |
| Bow FOV event already includes the vanilla bow change | `RangerBowZoomMixin` (drops it during Arrow Storm) | Ranger zoom off during Arrow Storm; vanilla bow FOV stays |
