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
- **Stubs to replace on merge** (`entities/stubs.rs`, `TODO(merge)`): `d20::roll_save`, `apply_condition`/`remove_condition`, `grapple_hold`/`grapple_release`; `systems::party_members`, `is_downed`, `is_dm`; `faction::goblin_may_target`. The d20 grapple calls back `entities::grapple_broken(holder, victim)` and `entities::grapple_holding(holder, victim)`.
- **Still to port**: Troll, Basilisk, Gelatinous Cube, Mimic, River Pikehorn, Magmamunchers (+ Alpha), Mind Flayer, kobolds, Clockwork Sentinel, wyverns/drakes, the humanoid NPC races (dwarves, duergar, elves, hobbits, tieflings, gnomes, dragonborn, orcs, drow), bosses Lich (+ phylactery), Orc War Chief, Beholder, Matron Mother, Medusa, Ancient Red Dragon, and multipart dragons (`DragonPart`/layouts).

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
