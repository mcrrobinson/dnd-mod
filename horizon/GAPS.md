# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## items

- **Damage hooks can't read the victim or attacker.** `living_incoming_damage`/`living_damage_post` get a `LevelRandomHost` (no equipment, effects, attachments by entity id, tags or entity writes). The port keeps a per-player gear cache filled by `player_tick_post` (`items/gear.rs`), works out a player's melee multiplier in `attack_entity`, and queues Vampiric heals to the end of the server tick (`items/combat.rs`). Consequences: Featherfall's damage cut and Draconic Scale's immunity only apply to players (Java: any wearer); state can be one tick stale.
- **No damage-type tag query.** Draconic Scale's element immunity mirrors `#minecraft:is_fire`/`is_freezing`/`is_lightning` (plus the mod's additions) as constant lists in `items/armor.rs`.
- **No fall-distance read.** Featherfall's slow-fall threshold tracks downward movement since leaving the ground itself (`enchantments/featherfall.rs`) instead of vanilla's `fallDistance`.
- **No enchanting-table offer filter by player.** Java's `EnchantingTableMixin` makes the mod's enchantments roll only for Artificers. `prepare_item_enchant` only exposes costs. Until a hook exists, leave the mod's enchantments out of `#minecraft:in_enchanting_table` (anvil, loot and commands still work); adding them there would let every class roll them.
- **Sling throw inaccuracy / sound pitch.** `SlingItems.sling` used `setVelocity(..., 1.0)` divergence and a random pitch; the use hook has no level random, so the stone flies true and the sound has a fixed pitch.
- **No stack-name hook.** Java decorates `ItemStack#getName` (tier colour, "+N ", "Unidentified <type>", "Potion of Greater Healing"). The SDK's `ItemPart` has no `item_name`; the port tints registered items' default `minecraft:item_name` (`modify_default_components`) and rewrites the tooltip's name line (`magic/names.rs`). Hotbar, chat and container names of unidentified or +N stacks show the plain name.
- **`item_attribute_modifier` has no host.** The +N bonus can't read the item id, so the gear kind comes from the stack's own modifiers: main-hand attack damage means melee (so a pickaxe given a +N via `/dndmagic` would also get it; Java limits it to swords, axes and tridents), a body-slot armor modifier means armor.
- **No exhaustion hook.** Gluttony (exhaustion x1.5) adds half of the exhaustion gained over the last second instead of scaling each `addExhaustion`.
- **No follow-range read.** Beacon assumes a 16-block follow range when doubling it; Java read each mob's attribute and also doubled the range of mobs already chasing (a mixin).
- **No random/UUID source outside level randoms.** Bond ids, curse rolls, loot curse rolls and stand-in d20 rolls use a std-hasher random (`magic::fresh_uuid`).
- **Loot tables: no datapack-origin flag.** `loot_table_load` can't tell a datapack-replaced vanilla table from the built-in one, so magic pools are added to replacements too (Java skipped them).
- **No naturalRegeneration game rule read.** The Periapt of Wound Closure heals regardless of the rule.
- **Structure search radius capped at 100 chunks.** Red Dragon Scale Mail's Dragon Sense searches 1600 blocks, not 3000.
- **No block-state particles** in `ParticleOptions::simple`: the Vorpal Sword's redstone burst is skipped.
- **Decanter pours without the bucket logic.** No bucket-emptying call: it places a water source on a replaceable spot (no waterlogging, no Nether evaporation).
- **Container and screen items.** Bag of Holding, Portable Hole (with its pocket dimension and passages), the Larder Shelf and the Attunement Table's Items tab need menu/screen APIs the port doesn't use yet; Deck of Many Things needs its avatar entity (entities package). Not ported.
