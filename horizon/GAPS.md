# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## items

- **Damage hooks can't read the victim or attacker.** `living_incoming_damage`/`living_damage_post` get a `LevelRandomHost` (no equipment, effects, attachments by entity id, tags or entity writes). The port keeps a per-player gear cache filled by `player_tick_post` (`items/gear.rs`), works out a player's melee multiplier in `attack_entity`, and queues Vampiric heals to the end of the server tick (`items/combat.rs`). Consequences: Featherfall's damage cut and Draconic Scale's immunity only apply to players (Java: any wearer); state can be one tick stale.
- **No damage-type tag query.** Draconic Scale's element immunity mirrors `#minecraft:is_fire`/`is_freezing`/`is_lightning` (plus the mod's additions) as constant lists in `items/armor.rs`.
- **No fall-distance read.** Featherfall's slow-fall threshold tracks downward movement since leaving the ground itself (`enchantments/featherfall.rs`) instead of vanilla's `fallDistance`.
- **No enchanting-table offer filter by player.** Java's `EnchantingTableMixin` makes the mod's enchantments roll only for Artificers. `prepare_item_enchant` only exposes costs. Until a hook exists, leave the mod's enchantments out of `#minecraft:in_enchanting_table` (anvil, loot and commands still work); adding them there would let every class roll them.
- **Sling throw inaccuracy / sound pitch.** `SlingItems.sling` used `setVelocity(..., 1.0)` divergence and a random pitch; the use hook has no level random, so the stone flies true and the sound has a fixed pitch.
