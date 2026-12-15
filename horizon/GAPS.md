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
