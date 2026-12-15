# Horizon API gaps

Things the Java mod does that `horizon-mod-api` (SDK 7ec3f5b) has no route for. Each entry: what, where in the Java,
and what the port does meanwhile. Code marks them `TODO(horizon-api)`.

## systems

| What | Java | Meanwhile |
|-|-|-|
| No logger in the mod API | everywhere (`LOGGER`) | `systems::log` macros print to stderr |
| No server-side title/subtitle | `DnDClasses` respawn hints (`TitleS2CPacket`) | sent as a chat line (`lifecycle::send_respawn_hint`) |
| No game-rule change notification | `dndRaces` rule callback in `DnDClasses` | `lifecycle::on_races_rule_changed` exists but nothing calls it; race reads check the rule each time |
| Game-rule ids are namespaced | `dndRaces` | renamed `dndclasses:dnd_races` |
