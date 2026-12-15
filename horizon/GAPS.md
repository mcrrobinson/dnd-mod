# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## entities

- **`Entity.horizontalCollision`** (Java `OwlbearChargeGoal`: a charge into a wall stuns the owlbear). No read; the port
  treats a rush that made under a quarter of its speed in headway since the last tick as a collision.
- **`Entity.isTeammate`** (scoreboard teams; Java `OwlbearChargeGoal` spares teammates). No read; only other owlbears
  are spared.
- **`ActiveTargetGoal<AnimalEntity>` with a predicate** (Java owlbear prey: any animal up to 1.5 blocks wide).
  `GoalSpec::NearestTarget` takes species ids only; the port lists the vanilla animals that fit.
- **GeckoLib glow layers** (`AutoGlowingGeoLayer`, eyes render type): the geo renderer draws the glow mask a second
  time at full brightness with the cutout entity material; there is no additive/eyes material for `model_part`.
- **Hurt overlay**: `model_part` takes a tint but no overlay texture coordinate; a hurt geo mob is tinted pink instead of
  vanilla's red overlay.
- **Advancement grant** (Java `BossFight.grantAdvancement`): no call to grant criteria; the port runs
  `advancement grant <player> only <id>` through `host.commands()`.
- **`TextStyle` not re-exported** from `mod_api`: the Legendary Resistance line can't be coloured gold.
- **Boss music packet** (Java `dndclasses:boss_music`): no custom S2C payload; the port syncs the track id as an
  attachment on the player entity (`dndclasses:boss_music`) and assumes a player's own client receives its synced
  attachments; the client picks it in the `music` hook.
- **Vanilla marker entities** for pending structure bosses: kept as a level attachment (`dndclasses:pending_bosses`)
  instead, raised once a second when the block is loaded off Peaceful.
- **Entity custom name / team as `Text`**: the boss bar name is built from `EntityRef::name` (plain string), so a
  team colour or styled custom name is lost on the bar.
- **`RevengeGoal(mob, excluded...)`** (goblins ignore zombified piglins): `GoalSpec::HurtByTarget` takes no exclusions.
- **Attacker kind in `living_incoming_damage`**: `LevelRandomHost` can't look an entity up, so goblins keep a table of
  loaded orc ids (from `entity_join_level`) to refuse the horde's friendly fire.
- **`MoveTowardsRestrictionGoal`** (Java `GoToWalkTargetGoal`) has no `GoalSpec`; goblins use a small mod goal.
- **`Mob.setTarget` override** (goblins refuse orcs and players their faction standing protects): no target-change hook;
  the part's tick drops a refused target the next tick.
