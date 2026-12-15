//! The d20 rules engine (Java `classes/Abilities/`, `classes/SkillChecks/`, `classes/Conditions/`,
//! `classes/Feats/`): ability scores and the character sheet, d20 rolls, saving throws, conditions and
//! skill checks. Other packages code against the API re-exported here; see PORTING.md "Shared core API".

pub mod attacks;
pub mod checks;
pub mod class_features;
pub mod command;
pub mod conditions;
pub mod dice;
pub mod dm_rolls;
pub mod feats;
pub mod grapple;
pub mod hud;
pub mod json;
pub mod label;
pub mod lockpicking;
pub mod nbt;
pub mod perception;
pub mod persuasion;
pub mod save_rules;
pub mod saves;
pub mod scores;
pub mod sheet;
pub mod stealth;
pub mod study;
pub mod traps;

use std::collections::VecDeque;
use std::sync::Mutex;

use mod_api::{ClientHost, EntityRef, Holder, Host, PlayerRef, Registrar, ServerHost};

pub use checks::roll_d20;
pub use dice::{Advantage, Display, Outcome, Roll, RollBuilder, RollKind};
pub use label::Label;
pub use saves::{SaveBuilder, SaveResult, roll_save};
pub use scores::{CharacterSheet, Contribution, Proficiency, RollFilter, RollQuery, Skill};

/// A creature a roll, save or condition is about: any entity, with the player's UUID when it is one.
/// Players are keyed by UUID in attachments (`Holder::Player`), everything else by entity id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Creature {
    pub entity: EntityRef,
    pub player: Option<u128>,
}

impl Creature {
    pub fn player(p: PlayerRef) -> Creature {
        Creature {
            entity: p.entity(),
            player: Some(p.uuid()),
        }
    }

    /// Any entity; finds out whether it is a player.
    pub fn of(host: &mut dyn ServerHost, entity: EntityRef) -> Creature {
        let is_player = entity
            .kind(host)
            .is_some_and(|k| k.id(host) == "minecraft:player");
        let player = if is_player { entity.uuid(host) } else { None };
        Creature { entity, player }
    }

    /// From an event's entity id.
    pub fn by_id(host: &mut dyn ServerHost, id: u32) -> Option<Creature> {
        let e = host.entity(id)?;
        Some(Creature::of(host, e))
    }

    pub fn is_player(self) -> bool {
        self.player.is_some()
    }

    pub fn holder(self) -> Holder {
        match self.player {
            Some(u) => Holder::Player(u),
            None => Holder::Entity(self.entity.id()),
        }
    }

    pub fn uuid(self, host: &mut dyn ServerHost) -> Option<u128> {
        self.player.or_else(|| self.entity.uuid(host))
    }

    pub fn player_ref(self, host: &mut dyn ServerHost) -> Option<PlayerRef> {
        host.player(self.player?)
    }

    /// The level's game time (Java `world.getTime()`), 0 when the entity is gone.
    pub fn game_time(self, host: &dyn Host) -> i64 {
        self.entity
            .level(host)
            .and_then(|l| l.game_time(host))
            .unwrap_or(0)
    }

    pub fn name(self, host: &dyn Host) -> String {
        self.entity.name(host).unwrap_or_else(|| "?".into())
    }

    pub fn alive(self, host: &dyn Host) -> bool {
        host.living(self.entity)
            .and_then(|l| l.alive(host))
            .unwrap_or(false)
    }
}

/// Whether an item stack's item is in an item tag ("minecraft:pickaxes").
pub fn item_in_tag(host: &dyn Host, stack: &mod_api::ItemStack, tag: &str) -> bool {
    let id = stack.item().id(host);
    let (Ok(id), Ok(reg)) = (
        mod_api::Identifier::parse(&id),
        mod_api::Identifier::parse("minecraft:item"),
    ) else {
        return false;
    };
    host.registry_entry_in_tag(&mod_api::RegistryEntry::new(reg, id), tag)
        .unwrap_or(false)
}

// ---------------------------------------------------------------- logs

/// The last `[D20]` / `[Conditions]` lines, newest last.
// TODO(horizon-api): no logging facade in mod_api without adding the `log` crate (needs a registry lock);
// lines are kept here for `/dndclass d20log` and tests.
static LOG: Mutex<VecDeque<String>> = Mutex::new(VecDeque::new());
const LOG_LINES: usize = 200;

pub fn log(line: String) {
    if let Ok(mut l) = LOG.lock() {
        if l.len() >= LOG_LINES {
            l.pop_front();
        }
        l.push_back(line);
    }
}

pub fn recent_log(n: usize) -> Vec<String> {
    LOG.lock()
        .map(|l| l.iter().rev().take(n).rev().cloned().collect())
        .unwrap_or_default()
}

// ---------------------------------------------------------------- hook entry points (called from lib.rs)

pub fn register(r: &mut dyn Registrar) {
    sheet::bootstrap();
    class_features::register();
    conditions::register();
    conditions::effects::register_keys(r);
    conditions::command::register_arguments(r);
    hud::register(r);
    perception::register(r);
    stealth::register();
    attacks::register();
    feats::register(r);
    study::register();
    save_rules::register();
    grapple::register(r);
    connect_packages();
}

/// The other packages' answers d20 asks for (weapon bonus, faction DC shift, bosses).
fn connect_packages() {
    attacks::set_weapon_bonus(|host, stack| crate::magic::gear::attack_bonus(host, stack));
    persuasion::set_dc_shift(|host, player, npc| {
        let faction = crate::quest::host::LiveEntity::of(host, npc)
            .and_then(|facts| crate::faction::faction_of(&facts));
        faction.map_or(0, |f| {
            crate::faction::effects::dc_shift(crate::faction::tier(host, player.uuid(), &f))
        })
    });
    conditions::immunities::set_boss_check(|_, c| crate::entities::boss::is_boss(c.entity.id()));
    feats::set_boss_fight_near(|host, player| {
        crate::entities::boss::fight_near(host, player).is_some()
    });
}

pub fn register_commands(out: &mut Vec<mod_api::Command>) {
    conditions::command::commands(out);
    study::commands(out);
    command::commands(out);
    crate::obstacles::command::commands(out);
}

/// True when a d20 command handled it.
pub fn run_command(host: &mut dyn ServerHost, cmd: &mod_api::CommandInvocation) -> bool {
    conditions::command::run_root(host, cmd)
        || study::run(host, cmd)
        || command::run(host, cmd)
        || crate::obstacles::command::run(host, cmd)
}

pub fn register_gui_layers(layers: &mut Vec<mod_api::GuiLayer>) {
    hud::register_layers(layers);
    crate::obstacles::hint::register_gui_layers(layers);
}

/// Data-driven saving throws reload with the server's data packs.
pub fn add_server_reload_listeners(event: &mut mod_api::AddServerReloadListenersEvent<'_>) {
    save_rules::add_reload_listener(event);
}

/// A status effect landed: data-driven effect saves.
pub fn mob_effect_added(host: &mut dyn ServerHost, event: &mod_api::MobEffectAddedDetailEvent<'_>) {
    save_rules::on_effect_added(
        host,
        event.entity,
        event.effect,
        event.duration,
        event.amplifier,
        event.new,
    );
}

pub fn server_tick(host: &mut dyn ServerHost) {
    sheet::tick();
    saves::tick(host);
    conditions::ticker::tick(host);
    perception::tick(host);
    lockpicking::tick(host);
    attacks::tick(host);
    feats::tick(host);
    save_rules::tick(host);
    grapple::tick(host);
}

pub fn server_stopped() {
    class_features::server_stopped();
    conditions::class_features::server_stopped();
    conditions::reset();
    perception::server_stopped();
    lockpicking::server_stopped();
    feats::server_stopped();
    save_rules::server_stopped();
    grapple::server_stopped();
}

pub fn player_logged_in(host: &mut dyn ServerHost, player: u128) {
    if let Some(p) = host.player(player) {
        sheet::invalidate(host, p);
        conditions::load(host, Creature::player(p));
    }
}

pub fn player_logged_out(player: u128) {
    sheet::forget(player);
    saves::forget(player);
    conditions::unload_player(player);
    perception::forget(player);
    feats::forget(player);
    study::forget(player);
    grapple::forget(player);
}

pub fn player_respawned(host: &mut dyn ServerHost, player: u128) {
    if let Some(p) = host.player(player) {
        sheet::invalidate(host, p);
        conditions::load(host, Creature::player(p));
    }
}

/// A non-player entity joined a level: its saved conditions go live.
pub fn entity_join_level(host: &mut dyn ServerHost, entity: u32, kind: &str) {
    save_rules::entity_joined(entity, kind);
    save_rules::note_enemy(host, kind);
    if kind == "minecraft:player" {
        return;
    }
    if let Some(e) = host.entity(entity)
        && host.living(e).is_some()
    {
        conditions::load(
            host,
            Creature {
                entity: e,
                player: None,
            },
        );
    }
}

pub fn entity_leave_level(entity: u32, kind: &str) {
    save_rules::entity_left(entity);
    if kind != "minecraft:player" {
        conditions::unload_entity(entity);
    }
}

pub fn living_death(host: &mut dyn ServerHost, entity: u32) {
    if let Some(c) = Creature::by_id(host, entity) {
        conditions::end_matching(host, c, |_| true, conditions::EndReason::Death, None);
    }
}

/// The acting player's attack on an entity; true cancels it.
pub fn attack_entity(host: &mut dyn ServerHost, target: u32) -> bool {
    let Some(p) = host.players().acting_player() else {
        return false;
    };
    let me = Creature::player(p);
    if conditions::effects::blocked(host, me, "attack") {
        return true;
    }
    let Some(t) = Creature::by_id(host, target) else {
        return false;
    };
    if conditions::effects::charm_refuses(host, me, t) {
        return true;
    }
    let pickaxe = host
        .living(p.entity())
        .and_then(|l| l.hand_item(host, mod_api::Hand::Main))
        .is_some_and(|s| item_in_tag(host, &s, "minecraft:pickaxes"));
    if conditions::effects::statue_refuses(t, pickaxe) {
        return true;
    }
    conditions::effects::break_charm_on_hit(host, me, t);
    attacks::on_attack(host, p, t.entity)
}

/// The acting player using an entity (Persuasion; blocked while Incapacitated). True cancels it.
pub fn interact_entity(host: &mut dyn ServerHost, target: i32) -> bool {
    if player_action_blocked(host, None, "use entity") {
        return true;
    }
    let (Some(p), Ok(id)) = (host.players().acting_player(), u32::try_from(target)) else {
        return false;
    };
    let Some(t) = host.entity(id) else {
        return false;
    };
    persuasion::on_interact(host, p, t)
}

/// An Incapacitated player's block/item/entity use or block break; true cancels it.
pub fn player_action_blocked(host: &mut dyn ServerHost, player: Option<u128>, what: &str) -> bool {
    let p = match player {
        Some(u) => host.player(u),
        None => host.players().acting_player(),
    };
    p.is_some_and(|p| conditions::effects::blocked(host, Creature::player(p), what))
}

/// A server-side right click on a block (locked chests). True cancels it.
pub fn use_block(
    host: &mut dyn ServerHost,
    player: u128,
    pos: [i32; 3],
    main_hand: bool,
    holding: bool,
) -> bool {
    if player_action_blocked(host, Some(player), "use block") {
        return true;
    }
    let Some(p) = host.player(player) else {
        return false;
    };
    let Some(level) = p.entity().level(host) else {
        return false;
    };
    let sneaking = p.entity().is_crouching(host) == Some(true);
    lockpicking::on_use(host, p, level, pos, main_hand, sneaking && holding)
}

/// The acting player breaking a block. True cancels it.
pub fn break_block(host: &mut dyn ServerHost, pos: [i32; 3]) -> bool {
    if player_action_blocked(host, None, "break") {
        return true;
    }
    if let Some(p) = host.players().acting_player()
        && let Some(level) = p.entity().level(host)
    {
        lockpicking::on_break(host, p, level, pos);
    }
    false
}

fn is_player_id(id: u32) -> bool {
    conditions::is_player_entity(id)
}

/// Condition damage multipliers in the host-less damage hook.
pub fn living_incoming_damage(
    target: i32,
    source: &mod_api::HurtSource<'_>,
    victim: [f64; 3],
    container: &mut mod_api::DamageContainer,
) {
    crate::obstacles::sleepers::note_damage(target, source.causing);
    let (Ok(target), amount) = (u32::try_from(target), container.new_damage()) else {
        return;
    };
    let attacker = u32::try_from(source.causing).ok();
    let melee = source.direct >= 0 && source.direct == source.causing;
    let projectile = source.direct >= 0 && source.direct != source.causing;
    let distance = source.position.map(|p| {
        (0..3)
            .map(|i| (p[i] - victim[i]).powi(2))
            .sum::<f64>()
            .sqrt()
    });
    let mut changed =
        conditions::effects::modify_damage(target, attacker, melee, projectile, distance, amount);
    changed = save_rules::on_damage(
        target,
        source.damage_type,
        attacker,
        u32::try_from(source.direct).ok(),
        changed,
    );
    if let Some(a) = attacker {
        if melee {
            changed = attacks::critical_damage(a, target, changed);
        }
        if !is_player_id(a) {
            feats::hurt_by(a, target);
        }
    }
    if (changed - amount).abs() > f32::EPSILON {
        container.set_new_damage(changed);
    }
}

/// A mob picking a target; clears it when conditions forbid it.
pub fn living_change_target(
    host: &dyn Host,
    mob: EntityRef,
    new_target: &mut Option<mod_api::LivingRef>,
) {
    let Some(t) = *new_target else { return };
    let target = conditions::creature_cached(t.entity());
    let attacker = conditions::creature_cached(mob);
    let hidden = target
        .player
        .is_some_and(|u| stealth::concealed(host, mob, u, t.entity()));
    if hidden || conditions::effects::blocks_target(host, attacker, target) {
        *new_target = None;
    }
}

/// Scales how far a mob notices a sneaking player (vanilla's attack-distance scaling).
pub fn living_visibility(host: &dyn Host, entity: EntityRef, visibility: &mut f64) {
    if let Some(u) = conditions::creature_cached(entity).player {
        *visibility *= stealth::player_factor(host, u, entity);
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    sheet::client_tick(host);
    hud::client_tick(host);
    perception::client_tick(host);
    feats::client_tick(host);
    grapple::client_tick(host);
    crate::obstacles::hint::client_tick(host);
}

pub fn gui_layer_draw(host: &dyn ClientHost, layer: &str, draw: &mut dyn mod_api::DrawContext) {
    hud::draw(host, layer, draw);
    crate::obstacles::hint::draw(host, layer, draw);
}
