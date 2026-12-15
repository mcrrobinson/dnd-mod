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
| Damage hooks get no server host | `PartyEvents` friendly fire (`responsiblePlayer` pet owners), `PartySynergies.opportunist` | players/roles/targets are cached each tick; a member's pet can still hurt another member |
| `pickup_xp` fires before Mending and can't zero the orb | `ExperienceOrbEntityMixin` | others get their share directly; the collector keeps at least 1 XP and Mending only sees the collector's share |
| No world saved-data API | `PartyManager` (`PersistentState`) | saved in a `Holder::Level` attachment (`dndclasses:parties`) |
| No forced pose / jump and sprint lock / stop elytra or item use | `Downed` (DataTracker bits + mixins) | Downed players get the speed penalty only; screens are closed client and server side |
| No `die(source)` or totem check | `Downed.bleedOut` | bleeds out by hurting for f32::MAX/4 with the stored damage type (the game's hurt path pops totems); `generic_kill` if that hit is refused |
| `living_heal` carries no cause | `Revives` / `DownedHealMixin` (Instant Health, Regeneration from others revive) | only heals inside `downed::as_healer` / `heal_from` revive; effect heals on a Downed player are blocked |
| Brain `ATTACK_TARGET` memory not reachable | `DownedCombat.dropTargets` | goal targets are dropped via `living_change_target` and a 10-tick sweep; brain mobs may keep attacking |
| No hurt-time read / use-action query | `Stabilise` interruptions, empty-hand check | a health drop interrupts; only an empty main hand may help |
| Client vignette blend, heartbeat sound, outline / stranger particles | `DownedHud`, `DownedOutlineMixin` | red edge fills on the HUD; no sound, outline or particles |
| Singleplayer host leaving can't be told from a normal logout | `DownedEvents.onLeave` | only `server_stopping` keeps the Downed state; a host leaving otherwise bleeds out |
| No sleep start/stop hooks for players | `BedRest` (`EntitySleepEvents`) | sleep is polled every server tick; `sleep_finished_time` finishes rests when the night is skipped |
| No client movement lock | `RestMovementLockMixin` (no moving while a rest is in progress) | moving more than 1.5 blocks interrupts the short rest instead |
| Damage hooks get no server host (class damage modifiers) | `ProgressionEvents.modifyDamage` (`ClassSkills.modifyDealtDamage/modifyTakenDamage`, magic, feats, racial gear) | `ClassSpecial::modify_dealt_damage/modify_taken_damage` are declared but not called |
| No vanilla book screen with custom contents | `ClassGuidebookScreen` (`BookScreen.Contents`) | drawn as a mod screen with vanilla's book texture and page buttons |
| No confirm screen | `SkillTreeScreen.confirmSubclass` (`ConfirmScreen`) | a subclass banner needs a second click; the footer says what it will do |
| No server boss-fight query | `RestSession.inBossFight`, `DownedCombat` boss check | `rest::add_danger` lets the entities package add it |
