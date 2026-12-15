# Porting dnd-mod to Horizon

The Fabric 1.19.4 Java mod under `src/` is the spec. This folder is the same mod as a Horizon native mod
(Minecraft 26.3, Rust, `horizon-mod-api`). The Java stays in the branch as the reference until the port is done.

## Layout

| Path | What |
|-|-|
| `horizon-mod.toml` | manifest: id `dndclasses`, `side = "both"`, `[native]` pins the Horizon build |
| `src/lib.rs` | the one `#[mod_api::horizon_mod] impl Hooks`; each hook only calls into modules |
| `src/core/` | character state (class, race, level, XP, mana, ranks, subclass, feats, scores) as attachments; class/race data; payloads; shared helpers |
| `src/classes/` | per-class traits and specials (one file per class) |
| `src/races/` | race traits, breath weapon, racial homes hooks |
| `src/systems/` | d20 systems: saves, conditions, skill checks, stealth, feats, rests, downed, party, progression |
| `src/items/`, `src/enchantments/` | items, armor, magic items, staffs, instruments, potions, enchantments |
| `src/blocks/` | block parts (behaviour), block entities |
| `src/entities/` | mobs, bosses, AI, renderers |
| `src/world/` | worldgen: structures, Underdark dimension, features |
| `src/quest/`, `src/faction/`, `src/dialogue/`, `src/dm/`, `src/dungeon/`, `src/tavern/` | campaign systems |
| `src/client/` | shared client plumbing (key mappings, HUD layer registry); feature UIs live with their feature |
| `assets/dndclasses/`, `data/dndclasses/` | resources converted to 26.3 formats |
| `tools/` | Python converters (1.19.4 → 26.3 JSON, geckolib → Horizon models) |

## Java → Horizon map

| Java / Fabric | Horizon |
|-|-|
| `Registry.register(Registries.ITEM/BLOCK, ...)` | `data/dndclasses/horizon/{item,block}/*.json` (template + overrides) or `ItemsEvent`/`BlocksEvent` in code |
| `Item`/`Block` subclasses with behaviour | `ItemPart` / `BlockPart` / `BlockEntityPart` attached in `Hooks::register` |
| `EntityType` + `MobEntity` subclass | `data/dndclasses/horizon/entity_type/*.json` + `EntityPart` + server hooks |
| Fabric events / mixins | the matching hook in `crates/horizon-mod-vocab/src/hooks/` (NeoForge-shaped names); `[[native.mixin]]` only when no hook exists |
| Cardinal components / player NBT | `AttachmentType<T>` with codec, `sync: true` for client-visible data, `copy_on_death` where the Java kept it |
| `ServerPlayNetworking` / `ClientPlayNetworking` packets | payloads (`docs/modding/src/how-to/client/networking.md`) |
| `KeyBindingHelper` | `register_key_mapping` |
| `HudRenderCallback` | `register_gui_layers` + `gui_layer_draw` |
| `Screen` subclasses | mod screens (`how-to/client/screens.md`) |
| `CommandRegistrationCallback` | `register_commands` |
| `GameRules.register` | game rule registration (see `how-to/world/game-rule-categories.md`) |
| geckolib models/animations | `entities::geo`: the `.geo.json`/`.animation.json` files are embedded (`entities/geo/res`) and baked to `ModelPart`s and animated at runtime (no converter) |
| 1.19.4 JSON (recipes, loot, tags, advancements, worldgen, item models) | 26.3 formats: `data/*/recipe/` (singular folders), `items/` item model definitions, components instead of NBT |

## Rules

- Port behaviour and numbers exactly from the Java; cite the Java class in a `//` comment only where the mapping is not obvious.
- Use the Horizon modding book in the horizon repo (`docs/modding/src/`) and the API crate in `.horizon/sdk/` as the source of truth. When no API exists for something, add a `TODO(horizon-api): <what is missing>` and record it in `GAPS.md` instead of hacking around it.
- Each work package owns its folders. Touch `src/lib.rs` and `src/core/` only to add a hook delegation or a field you need; keep those edits small so merges stay trivial.
- Build with `PATH="/opt/homebrew/opt/rustup/bin:$HOME/.cargo/bin:$PATH"`. `cargo horizon-mod check` and `cargo clippy --all-targets -- -D warnings` must pass before a package is merged.
- Unit-test pure logic (dice, DCs, XP curves, structure layouts) with plain `#[test]`s.

## Status

See `STATUS.md` (one row per work package).

## Shared core API

- `core::CHARACTER` (attachment): `Character { class: DndClass, race: DndRace }`, saved, synced, kept on death.
- `core::mana`: `MANA_ICONS`, `get`, `set`, `has_full`, `try_spend`, `regenerate` (player ids are `u128`, `core::mana::PlayerId`).
- `core::nbt`: compound helpers for attachment codecs.
- New per-system state goes in that system's own `AttachmentType`s, namespace `dndclasses`.

## Entities API (`src/entities/`)

- **A mob** = data `entity_type` declaration (template, box, sounds, loot table; assets package) + a `common::spec::MobSpec` in `entities::SPECS` (attributes, xp, the Java vanilla goals swapped in on join, hook callbacks) + an `EntityPart` (mod goals, per-tick logic) + a `geo::renderer::GeoVisual`. Runtime state lives in `common::Brains<T>` tables keyed by entity id; saved state in an attachment named after the mob.
- **Geo animation sync**: `geo::sync::set_flag(host, e, FLAG, on)` (looping state) and `geo::sync::trigger(host, e, "anim")` (one-shot), read by the client renderer.
- **Bosses**: `entities::boss::BossFight` (a `static` per boss: colour, overlay, `range`, `music`, `phases: &[Phase { below, color, on_enter }]`, `advancement`, `active_when`, `title`). Call `FIGHT.tick(host, boss)` each server tick and `FIGHT.on_death(host, boss)`; the bar goes when the boss leaves its level. Queries for other packages: `boss::phase(id)`, `boss::fight_near(host, player) -> Option<EntityRef>`, `boss::in_any_fight(host, player)` (rests, death saves), `boss::is_party_wiped(host, boss)`, `boss::register_death_listener(fn(host, boss, &[PlayerRef]))`, `boss::grant_advancement`.
- **Minions**: `boss::minions::mark(host, e)`; `gives_nothing(host, e)` (minion or `dndclasses.no_loot` encounter mob): progression, quests, bounties and factions should skip rewards for these. Their drops and xp are already removed.
- **Legendary Resistance**: `boss::legendary::LegendaryResistance { max, left }`; the d20 save roll should call `boss::legendary::overrule(host, creature, Some(&mut res), fresh, succeeded, halves_damage)`.
- **Structure bosses** (`boss::structures`, for world/campaign): `place(host, dimension, kind, pos, yaw, extra)` (spawns now, or pending on Peaceful), `place_ancient(host, dimension, kind, perch, yaw, lair)` (always pending), `spawn_boss(host, level, pos, yaw, BossType::{Lich, GoblinWarlord, Beholder}, health_mult, phylactery_spot) -> Option<EntityRef>` (dungeon boss rooms; None on Peaceful), `scale_health(host, mob, mult)`, `spawn_at(...)`. Kind constants: `LICH`, `GOBLIN_WARLORD`, `BEHOLDER`, `MEDUSA`, `MATRON`, `ANCIENT_RED_DRAGON`. A boss reads its spot back with `structures::home` / `extra_spot`.
- **Goblins** (for world/campaign/faction): `goblins::set_camp_center(host, goblin, fire)`, `camp_center(id)`, `provoke_by_theft(host, goblin, player)`, `provoked_by(host, goblin, uuid)`.
- **Other packages** (`entities/interop.rs`): the mobs call d20 saves, conditions, grapple and perception, systems party/downed, `dm::is_dm` and the faction tier through thin adapters there. `d20::grapple` holds go through one `Holder` per mob that asks `entities::grapple_holding(holder, victim)` and lets go via `entities::grapple_broken(holder, victim)`. `interop::register()` registers the Study weaknesses, `immunities::set_boss_check` and `feats::set_boss_fight_near`.
- **Shared mob helpers** (`entities::common`): `melee::MeleeGoal` (a `MeleeAttackGoal` whose blow the part lands via `melee::take_strike`), `placed` (the world package's `home`/`camp_center`/`guard_pos` attachments: `home`, `set_home`, `restrict`), `blink`, `standing_room`, `summon_hurting_projectile`, `dust`, `particles`, `effect`, `log_action`. `settlement::anger` is the settlement guards' grudge (`GuardAnger`: `Anger`, `tick`, `provoke`, `stop`). Structure mobs arrive from chunk NBT, so first-join setup runs off an `Init` flag in the mob's own attachment.
- **APIs for other packages**: `beasts::mimic::place_disguised(host, level, pos, yaw, table)`; `kobolds::is_kobold`, `is_sunlit`; `lich::{soul_fled, is_reforming, defies_necromancers}`; `settlement::orcs::{tolerated, attacks_on_sight, may_fight, provoke, forgive, interact}`; `beholder::anti_magic_blocks` (set into `obstacles::arcane_seal`); `underdark::drow::{is_drow_kind, is_ally, afflict (Drow Poison), faerie_fire, cast_darkness, in_darkness, magic_missiles, answer_call}`; `settlement::dwarves::{witness (a break seen by dwarves), offence, provoke, forgive, should_anger_at}`. Settlement folk (`settlement::folk`: one `Npc` brain and `FolkPart` for every elf, hobbit, Tiefling, Gnome Tinker, Dragonborn and duergar kind; races in `elves`, `hobbits`, `tieflings`, `dragonborn`, `duergar`): `folk::{kind_of, race_of, is_npc, should_anger_at, provoke, forgive, call_guards}`, `duergar::{FACTION, KINDS, mark_natural_at}`. Settlement laws (`settlement::grudges`): `offence(host, player, pos, block, Offence::{Open, Break, Harm, Fire})` (every law, the dwarves' too), `forgive(host, player, level, pos, range)`, `raid_won`, `on_dungeon_cleared`, `forgiven_since` (fortress forgiveness for loading dwarves), and `register_guard(GuardHooks { kinds, provoke, forgive })` for guards ported elsewhere (the Clockwork Sentinel, kind `grudges::SENTINEL`, which Tinkers' Law and struck gnomes already call). `rest_seat` is the campfire short rest's seat (`rest::session::set_seat`).
- **Ported**: Owlbear, Rust Monster, Goblin Warrior + Warlord, Troll, Basilisk, Gelatinous Cube, Mimic, Magmamunchers (+ Alpha), Mind Flayer, kobolds (4 kinds), Lich (+ phylactery), the Bloodtusk orcs (+ War Chief), Beholder, Medusa, the drow (4 kinds + Matron Mother), Mountain Dwarf, elves (Wood Elf, Fletcher, Speaker, Warden), hobbits, Tieflings (Exile, Pactbroker), Gnome Tinker, Dragonborn (Elder, Templar), duergar (Soldier, Arbalester, Factor, Taskmaster), `SettlementGrudges` (but Temple/Orc laws), rest seat.
- **Still to port**: River Pikehorn, Clockwork Sentinel, wyverns/drakes, the Ancient Red Dragon and multipart dragons (`DragonPart`/layouts), the Deck Avatar; the settlement merchants' trades (`NpcMerchant`, `KinStock`, `KinPrices` and `ElfTrades`/`TieflingTrades`/`TinkerTrades`/`DragonbornTrades`/`DuergarTrades`: the merchants' clicks are consumed until then).
- **APIs for other packages**: `beasts::mimic::place_disguised(host, level, pos, yaw, table)`; `kobolds::is_kobold`, `is_sunlit`; `lich::{soul_fled, is_reforming, defies_necromancers}`; `settlement::orcs::{tolerated, attacks_on_sight, may_fight, provoke, forgive, interact}`; `beholder::anti_magic_blocks` (set into `obstacles::arcane_seal`); `underdark::drow::{is_drow_kind, is_ally, afflict (Drow Poison), faerie_fire, cast_darkness, in_darkness, magic_missiles, answer_call}`; `settlement::dwarves::{witness (a break seen by dwarves), offence, provoke, forgive, should_anger_at}`; `dragons::{lair (a dragon's lair spot), owner_of, is_ally, lair_waiting_near (world spawns), lair_can_respawn, ancient_lair_slain, LAIR (the world package's lair attachment)}`, `dragons::ancient::{wake_for_hoard, nearest}`, `dragons::pikehorn::owner`; `sentinel::{defend (a struck gnome calls the Sentinels), provoke, forgive, should_anger_at, is_sentinel}` for the npcs package's gnomes and `TinkersLaw`; `deck_avatar::rise(host, player, None)` (the deck's Skull).
- **Ported**: Owlbear, Rust Monster, Goblin Warrior + Warlord, Troll, Basilisk, Gelatinous Cube, Mimic, Magmamunchers (+ Alpha), Mind Flayer, kobolds (4 kinds), Lich (+ phylactery), the Bloodtusk orcs (+ War Chief), Beholder, Medusa, the drow (4 kinds + Matron Mother), Mountain Dwarf, wyverns (Wyvern, Ember, Bone), Lightning Chaser, Frost Drake, River Pikehorn, Ancient Red Dragon (+ lair actions), Clockwork Sentinel, Deck Avatar.
- **Still to port**: the other humanoid NPC races (duergar, elves, hobbits, innkeeper, tieflings, gnomes, dragonborn, hirelings) with the rest of `SettlementGrudges`, the rest seat, and the multipart dragons' hit shapes (`DragonPart`/layouts; no API, GAPS.md).

### d20 (`src/d20/`, package d20)

Rolls, sheets, saves and conditions. Everything takes the server host; creatures are `d20::Creature`
(`Creature::player(PlayerRef)`, `Creature::of(host, EntityRef)`, `Creature::by_id(host, id)`), players keyed by UUID.

- Sheet (`d20::sheet`, Java `AbilityScores`): `sheet(host, player) -> Arc<CharacterSheet>`, `score`, `modifier`,
  `check_bonus`, `save_bonus`, `passive`, `proficiency`, `peek(uuid)`, `invalidate(host, player)`,
  `register(id, dynamic, |host, player, c: &mut Contribution| ...)`. `Contribution` has the Java builder methods
  (`base`, `add`, `set_at_least`, `shift`, `override_score`, `save_bonus`, `skill_bonus`, `check_bonus`, `proficiency`,
  `save_proficiency`, `check_proficiency_floor`, `advantage`/`disadvantage(RollFilter, ...)`, `reroll_natural_ones`,
  `feature`, `crit_range`). Pure rules in `d20::scores` (`modifier(score)`, `proficiency_bonus(level)`, `Skill`,
  `Proficiency`, `RollQuery`, `RollFilter`, `ClassAbilities`). Client copy: `sheet::client_sheet()`.
  - Hooks for other packages: `sheet::set_level_source(fn(host, uuid) -> i32)` (systems: class level; default 1 when
    classed), re-register `sheet::ASI` (systems: ability score improvements), `class_features::set_rage_source`,
    `class_features::set_aura_source` (classes: Rage, Aura of Protection).
- Rolls (`d20::dice`, `d20::checks`): `RollBuilder` (Java `D20.Builder`), `checks::skill / ability_check / save / flat`,
  `d20::roll_d20(host, player, Advantage) -> Roll`, `dice::force` / `clear_forced` (forceroll), `dice::register_reroll`,
  `dice::register_fumble_range`, `dice::wish_next`. Show with `d20::hud::show(host, player, &roll, Label)`.
- Saves (`d20::saves`, Java `SavingThrow`): `saves::of(target, Ability, dc)` builder (`.label`, `.exposure_entity`,
  `.exposure`, `.halves_damage`, `.tags`, `.advantage`, `.bonus`, `.on_success`, `.on_failure`, `.silent`, `.secret`,
  `.main_panel`) then `.roll(host) -> SaveResult` (`succeeded`, `failed`, `damage(full)`, `duration(ticks)`,
  `with_damage_multipliers`, `overruled`); shortcut `d20::roll_save(host, target, ability, dc, tags)`. Hooks:
  `register_pre_roll`, `register_result_hook`, `register_reroll`; creature listings `register_mob_save`, `mob_saves`,
  `of_entry`; `saved_this_tick`.
- Text that crosses to the HUD is a `d20::Label` (translation key + args; `&str` converts as a key).
- Conditions (`d20::conditions`, Java `Conditions`): `of(target, Condition)` builder (`.source(host, entity)`, `.source_name(_key)`,
  `.key`, `.ticks`, `.save(ability, dc)`, `.transient_instance`) then `.apply(host)`; `has`, `mask`, `all`, `get`, `can_act`,
  `can_move`, `remove`, `remove_from`, `remove_key`, `end_matching`; host-less `mask_by_entity_id`, `creature_cached`,
  `player_uuid_cached`. Effects in `conditions::effects` (`register_mob_attack_mode`, `register_no_blind_spots`,
  `blocked(host, player, what)`). Class hooks in `conditions::class_features` (`set_courage_source`, `set_berserker_check`,
  `register_poison_immunity`). `/dndcondition` usages exported (`command::usages(prefix)`) so `/dm` can mount them.
- Data-driven saves (`d20::save_rules`, Java `SaveRules`): `data/<ns>/saving_throws/*.json`, reloaded with `/reload`; feeds
  `saves::mob_saves` for creature study.
- Checks: `checks::Eligibility {Primary, Secondary, Untrained, None}` (`can_try`).
- Perception (`d20::perception`): `Perceivable` + `register_provider`, `hide_block` / `hide_entity`, `register_target_handler`
  (V key), `set_trap_sense`. Stealth: `stealth::register_concealment`, `stealth::factor`.
- Lockpicking / traps: `lockpicking::{set_dungeon_dc, on_opened, on_spring, pick_lock}`; `traps::Trap` (world implements),
  `traps::set_xp_sink` (systems: class XP; obstacles use it too).
- Attacks: `attacks::{register_auto_crit, register_mode, register_damage_bonus, on_after_attack, set_weapon_bonus}`.
  Persuasion: `persuasion::set_dc_shift` (campaign).
- Feats (`d20::feats`): `Feat`, `has(host, uuid, feat)`; setters `set_feats_source`, `set_choose_feat`, `set_bolt`,
  `set_boss_fight_near`, `set_rests_on`; `after_long_rest`.
- Creature study (`d20::study`): `register_weakness`, `register_insight`; lore tags `dndclasses:lore/<id>`.
- Grapple (`d20::grapple`): `Holder` trait (mobs implement `is_holding`, `break_free`, `entity`), `hold`, `hold_with_key`,
  `release`, `is_held`, `escape_skill`.

### obstacles (`src/obstacles/`, package d20)

- `ObstacleType` trait (Java `ObstacleType`, same hooks; positions are `obstacles::At { level, pos }`), registered with
  `obstacles::register_type(Arc<dyn ObstacleType>)` before `Hooks::blocks` runs. Blocks are declared from the type
  (`state` = `sealed|open`, shapes/light by state, `dndclasses:obstacle` block entity).
- `obstacles::groups`: `group`, `open`, `seal`, `reset`, `open_for`, `set_tier`, `set_reseal_ticks`, `configure`,
  `claim_reward`, `data_int`, `set_data_int`, `fields` / `edit` (saved `Tier`, `Critical`, `ResealTicks`, `OpenedAt`,
  `GroupSeed`, `Data`).
- `obstacles::interactions`: `use_obstacle`, `solve`, `is_protected`, `alarm`; listeners `on_solved`, `on_alarm`;
  `set_party(roll, assisters)` (party synergies). `obstacles::text` builds hint lines.
- `obstacles::arcane_seal::set_anti_magic` (mobs: Beholder).
- Kinds: `physical` (Collapsed Passage, Heavy Boulder, Portcullis + winch, Chasm + bridge winch, Crumbling Ledge),
  `divine` (Holy Ward, Desecrated Altar, Dread Ward, Ossuary Gate, Blood Seal), `hidden` (Hidden Doors, Locked
  Door, search), `nature` (Thornwall, Singing Door, Guardian Beast), `craft` (Clockwork Door, Alchemical Seal,
  Miasma Vent, Fire Curtain + brazier). Each module's `*_ID` constants are the world-placed block ids
  (`tools/gen_registry.py` skips them).
- Structure placement (`obstacles::placer`, Java `ObstaclePlacer` / `StructureObstacles`): `place`, `cuboid`,
  `doorway`, `chasm`, `winch`, `guardian_post` write the block and its block entity into a `Canvas`; `seed_at`,
  `tier_for_depth`, `mix_seed`, `rewrite` (the `obstacle_tier` processor). `world::layout::obstacles` re-exports them.
- `obstacles::sleepers` (`is_sleeper`, `sleep`, `wake`, tag `dndclasses.sleeper`), `obstacles::traps` (vanilla temple
  traps, `TRAPS` level attachment), `obstacles::index::within(host, level, centre, radius)`, `obstacles::codex`.
- Hooks it needs from `lib.rs`: `player_break_speed`, `entity_place`, `finalize_spawn`, `chunk_load`,
  `left_click_block`, plus calls in `right_click_block`, `right_click_item`, `projectile_impact`, `entity_interact`,
  `living_death` and `living_change_target`.
### systems (`src/systems/`)

Other packages extend the systems through registries; call the `add_*`/`register` functions from your own
`register` path (they're plain statics, so registering before the first tick is enough).

| Contract | Use |
|-|-|
| `specials::ClassSpecial` + `specials::register(&'static dyn ClassSpecial)` | One per class (classes package). Required: `class()`, `root_special()`. Optional: `nodes()`/`subclass_ids()`/`ranks()` (skill tree; registering also indexes it in `progression::tree`), `activate` (power key, default `root_special`), `mana_cost`, `after_activate`, `power_key_override` (Druid), `kill_xp`/`on_kill`, `modify_dealt_damage`/`modify_taken_damage`, `second_tick`, `forget`, `on_class_reset`, `after_stats_applied`, bestiary (`uses_bestiary`, `learns_from`, `bestiary_rank`), rests (`recharge_group`, `short_rest_charges`, `on_short_rest`), `attribute_bonuses` (skill attribute modifiers, applied by `attribute_rules`). |
| `specials::add_gate` / `add_late_gate(fn(host, PlayerRef) -> bool)` | Return `true` to swallow a power-key press (before / after the mana check). |
| `specials::power_up(host, player)` | What the Z key does on the server; `payloads::POWER_UP` calls it. |
| `progression::add_xp(host, player, amount)` / `add_xp_modifier` | XP sources and multipliers (party share, feats). `progression::get/current/save` read and write `PROGRESSION` (per class, synced). `progression::tree::*` reads skill trees. |
| `progression::actions::{unlock, equip, rank_up, set_rank, learn, unlock_bestiary, choose_subclass, clear_subclass, open_attunement, at_attunement_table}` | Spending progress; the blocks package's Attunement Table calls `open_attunement(host, player, pos)` (block id `dndclasses:attunement_table`). |
| `progression::actions::{choose_feat(host, player, Feat, Option<Ability>, force), increase_ability(host, player, Ability, force), remove_feats(host, player, Option<Feat>, Option<Ability>) -> usize}` | Feats and ability score improvements (Java `Progression.chooseFeat/increaseAbility/removeFeats`); `dndclasses:ability_increase` C2S String (ability short key) calls `increase_ability`; `/dndclass feat <player> list|toggle on|off|add <feat> [ability]|remove <feat|all> [ability]` (`progression::feat_command`). `progression::save` rebuilds the d20 sheet when level, improvements or feats change. |
| `systems::integration` | Systems' providers for the d20, obstacles and entities setters (level source, ASI contributor, XP sink, feats, rests rule, Downed, boss check, party obstacle rolls, boss danger, minion no-XP). The power key fires `classes::special_for` when no `ClassSpecial` is registered. |
| `progression::events::{add_kill_listener, add_second_listener, add_no_xp}` | Kill and per-second hooks (magic items, feats); `add_no_xp` for boss minions. |
| `lifecycle::add_class_change_listener` / `add_race_listener` / `add_forget_listener` | React to `/dndclass set`, a picker choice, race change, logout. |
| `lifecycle::change_class` / `change_race` / `class_of` / `race_of` / `active_race_of` (honours the `dnd_races` rule) / `ancestry_of` (`ANCESTRY` attachment) | Character reads and writes. |
| `lifecycle::set_respawn_hint(uuid, text)` | Shown after the next respawn (Java `DnDClasses.respawnMessage`). |
| `attribute_rules::add(fn(host, PlayerRef))` / `add_every_tick(rule, filter)` | Attribute rules re-run every second, on respawn and class change (Java `ClassAttributeRules`). |
| `class_stats::apply/max_health/pick_health` | Per-class base attributes (Java `ClassStats`). |
| `class_info::class/race/subclass` | `class_info.json` / `race_info.json` (Java `ClassInfo`). |
| `commands::add(usage, op_level, fn(host, source, invocation))` | Add a sub-command; `run_mod_command` routes by literals. Custom argument kinds `dndclasses:class`, `dndclasses:race`, `dndclasses:ancestry`. |
| `class_events::add_bow(item_id)` | Modded bows Fighters can't draw. |
| `party::{members, leader, same_party, online_members, nearby_members, broadcast, player_by_entity}` | Party reads (Java `PartyManager`). `party::command::add_leave_listener(fn(host, uuid))` (quests), `party::synergies::{add_side_roles, add_excluded}` (hirelings count as roles, DMs never count), `party::events::share_xp` (shared XP channels). |
| `downed::{is_downed, is_downed_now, is_stable, saves, snapshot, tally, down, stabilise, revive, bleed_out, as_healer, add_after_downed}` | Downed state (Java `Downed`). `downed::saves::add_modifier(&'static DeathSaveModifier)` (bonus/advantage/reroll: feats, Halfling, party wipe), `downed::events::add_extra_ally` (hirelings keep a solo player Downed instead of Last Stand). |
| `rest::{add_after_rest, add_refusal, add_danger}` | Java `RestEvents.AFTER_REST` / `ALLOW_REST`; `add_danger` is for boss fights (stops short rests and camps starting). |
| `rest::{complete, complete_with, can_short_rest, can_long_rest, try_long_rest, forget_long_rest, is_resting, cancel_session, view}` | Rest actions and reads (tavern rooms call `can_long_rest`/`try_long_rest`). |
| `rest::charges::{can_afford, spend, restore, set, add_temp, override_cost, cost, max}` / `rest::hit_dice::{set_remaining, set_con_modifier}` | Charges (Well Rested: `add_temp`) and Hit Dice; abilities sets the CON modifier. |
| `rest::bed::add_rule(fn(host, player, bed_pos) -> Option<Rule>)` | Special beds (tavern rooms: `Rule { source: Tavern, asleep_ticks }`). |
| `rest::camp::{use_campfire, is_bedroll, add_bedroll, set_perception}` | The Bedroll item's `use_on_block` on a lit campfire calls `use_campfire`; abilities sets the watch's Perception bonus. |
| `rest::session::set_seat(sit, stand)` | The entities package's rest seat (Java `RestSeatEntity`). |
| Payloads | `dndclasses:power_up` C2S bool, `dndclasses:powerup_effects` S2C bool, `dndclasses:character_pick` C2S, `dndclasses:character_state` S2C, `dndclasses:downed_give_up` C2S bool, `dndclasses:downed_help_hold` C2S VarInt, `dndclasses:open_attunement` S2C, `dndclasses:{unlock_skill, equip_skill, rank_up_skill, bestiary_unlock, choose_subclass}` C2S String (`payloads.rs`). Party, Downed and rest HUD state are synced attachments (`party_view`, `downed`, `helping`, `rest_view`). |
| Game rules | Category `dndclasses:dnd`: `dnd_races` (was `dndRaces`), `dnd_rests`, `dnd_charge_trickle_minutes`, `dnd_death_saves`, `dnd_last_stand`, `dnd_pvp_downed`. |

### client (`src/client/`)

| Contract | Use |
|-|-|
| `client::keys::on_press(id, fn(&mut dyn ClientHost))` | The key mappings in `keys::KEYS` (Z power-up, O skill tree, N feat toggle, K DM panel, V study, J journal, G instrument, B racial, Y roll) are registered here; packages attach the press. |
| `client::hud::add_layer(name, placement, fn(&dyn ClientHost, &mut dyn DrawContext))` | HUD layers; register from `register`. |
| `client::screens::ModScreen` + `screens::open(Box<dyn ModScreen>)` | One mod screen slot driven by the screen hooks. |
| `client::state::get()` | Snapshot of the local player's synced attachments (character, ancestry, mana, progression), refreshed every client tick, for draw hooks that only get `&dyn ClientHost`. |
| `client::outbox::queue(FnOnce(&mut dyn ClientHost))` | Defer work that needs `&mut ClientHost` (sending payloads, opening screens) from a `&dyn` hook. |
| `client::events::on_special_fired(fn())` | Runs when the server confirms a special. |
| `client::state::get().{party, downed, helping, rest}` | Party, Downed and rest views for HUDs. |
| `client::guidebook::{set_feat_entries, set_codex}` | Feats (set by `client::character_tab`) and Obstacle Codex (obstacles) pages of the class guidebook. The item `dndclasses:class_guidebook` (items package) opens the book on use. |
| `client::skill_tree::add_tab(ExtraTab { label, at_table_only, render, click, scroll })` | Extra tabs of the skill tree / Attunement Table screen. The Character tab (`client::character_tab`, with the feat picker `client::feat_picker`) is systems'; the Magic Items tab is magic's. `SkillTree::on_tab(attuning, label)` reopens on a tab. |
