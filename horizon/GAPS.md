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
