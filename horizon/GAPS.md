# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## campaign

- **World SavedData** (Java `QuestManager extends PersistentState`, `dndclasses_quests`): no world-wide saved data.
  The quest manager lives in memory and is saved as a `Holder::Level` attachment on the overworld from
  `level_tick_post` when the overworld is the level in place (`quest::overworld_tick`).
- **Host-free logging**: the SDK keeps `log` private, and `console_log` needs a host. Reload listeners and pure
  code log with `eprintln!` (`quest::util::log_info`/`log_warn`).
- **Explorer maps** (Java `DungeonMaps.explorerMap`, `FilledMapItem.create` + `MapState.addDecorationsNbt` with
  a `TARGET_X` icon): no map decoration API. `reveal` gives a filled map from `LevelRef::new_map` named
  "Map to ..." and tells the coordinates in chat.
- **Structure search radius**: `find_nearest_structure` caps one search at 100 rings; the Java searched up to 150
  (The Eye Below) and 250 (Drow Spire) chunks.
- **Hit reputation** (Java `ServerLivingEntityEvents.ALLOW_DAMAGE` → `FactionEvents.onHit`): the damage hooks
  get a level host without attachment access, so `hit_member` penalties aren't applied yet (`faction::on_hit`
  is ready for a server-host damage hook).
- **SNBT to Compound** (Java `StringNbtReader.parse`, used by encounter `nbt`): no public parser (only
  `item_from_snbt`); the campaign carries a small one (`dm::snbt`).
- **Summon with spawn setup** (Java `MobEntity.initialize` after loading NBT): `summon` takes NBT the way
  `/summon` does, which skips spawn setup. Encounters with `"initialize": true` summon with an empty compound
  and merge the NBT afterwards; unverified that this runs `finalizeSpawn`.
- **Block entity placement**: no call to place a block with block-entity data; encounter chests use
  `/setblock ... minecraft:chest{LootTable:...}`. Particles (`/dm encounter clear` poof) likewise go through
  `/particle`.
- **DM veil tracking** (Java `DmEntityTrackerMixin`, `DmTracked`): no way to hide one player from chosen
  clients. Veiled DMs fly, are invulnerable and silent, but other players can still see them.
- **DM state for offline players**: DM / veil / grant flags are player attachments, so `/dm status` lists online
  players only, and `/dm grant` can't target offline players. Resending the command tree after a grant
  (Java `sendCommandTree`) has no API.
- **DM damage / interaction gates**: freeze and veil need `living_incoming_damage`, attack, use and break hooks
  that other packages also implement; exposed as `dm::blocks_damage`, `dm::blocks_interaction` and
  `dm::untargetable` for the hook owners to call.

### dialogue and journal

- **Run an entity's own interaction** (Java "Let's trade." falls through to the villager's trade screen): no
  call to run an entity's default interaction for a player; a short trade pass skips the dialogue on the next
  right-click instead.
- **Dialogue panel** (Java `DialogueScreen`): not ported yet; pages are printed to the client's chat with
  clickable options (`/dialogue choose <n>`) until the panel is.

### tavern and hirelings

- **Merchant offers on a mod mob** (innkeeper trades): no API to set a live mob's merchant offers; prices and
  reputation deltas are computed (`tavern::innkeeper`) but not applied.
- **Dynamic item tooltips** (bounty notice progress, room key "opens today"): no server-side dynamic tooltip;
  the lore is rewritten when the state changes.
- **Structure starts** (exploration bounties): `structures_at` doesn't identify a structure start, so a visit is
  keyed by the nearest start found with `find_nearest_structure`.
- **Item use-finish Part hook**: ale's "drank" effect uses the global `living_entity_use_item_finish` hook and
  filters by item.
- **Block placement source**: a block Part's `on_place` doesn't tell a player placement from worldgen, so a
  bounty board placed by a player starts bare through a separate call.

### music

- **Music tracker control** (Java `MusicTracker.stop`, `setTimeUntilNextSong`): the `music` hook only chooses the
  track and volume. Fight, low-health and dungeon-theme tracks cut in with `replace_current_music`; the quiet gaps
  after a fight (20 s), low health (5 s) and a themed dungeon (10 s) choose no music for that long, but can't stop
  a track already playing.
- **Stoppable client sting sounds** (Java `StingSoundInstance`): stings are played by the server at the player
  (`SoundSource::Music`), so the dungeon fanfare can't cut off a ringing room sting.
- **Structure bounds with a margin** (Java `StructureStart.getBoundingBox` grown by 16/32 for fortresses):
  `structures_at` answers one position, so the margins are sampled at 27 points.
- **Client mob category**: `EntityRef::classification` is documented server-side; the low-health "monster within
  12 blocks" check calls it on the client unverified.
- **Selectors in free text** (Java `/dm narrate @a[distance=..20] ...`): no selector parser for a greedy text
  argument; `/dm narrate|title to <players> <text>` takes the audience as its own argument. Titles go through
  `/title` (no title call on a player).
