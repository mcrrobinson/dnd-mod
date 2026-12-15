//! Right-clicking obstacles (Java `ObstacleInteractions`), following the lockpicking pattern:
//! - Empty main hand (or what the type accepts). A class that can't attempt it gets a hint on the action bar.
//! - The roll is a skill check (tagged [`CHECK_TAG`]) against the tier's DC. On a success the group opens
//!   [`OPEN_DELAY_TICKS`] later, once the HUD has shown the die, and the solver earns class XP. On a failure the
//!   type's sting fires and they wait [`FAIL_COOLDOWN_TICKS`] (natural 1: [`FUMBLE_COOLDOWN_TICKS`], the fumble
//!   sting and an alarm).
//! - Take your time: sneak + right-click with no hostile mob within [`HOSTILE_RADIUS`] starts a
//!   [`TAKE_YOUR_TIME_TICKS`] focus. Moving or taking damage breaks it; it resolves as a taken 20.
//! - Protected volume: in survival nobody can place blocks in, or break non-obstacle blocks in, the 1-block
//!   shell round a sealed obstacle.
//!
//! Creative players open obstacles by right-clicking and ignore the protection.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use mod_api::{ItemStack, PlayerRef, ServerHost};

use crate::d20::checks::Eligibility;
use crate::d20::dice::{Outcome, Roll, RollBuilder};
use crate::d20::label::Label;
use crate::d20::scores::Skill;
use crate::d20::{Creature, checks, hud, log, sheet, traps};

use super::text;
use super::{
    At, ObstacleState, ObstacleType, Tier, groups, is_sealed, state_at, translation_key, type_at,
};

pub const FAIL_COOLDOWN_TICKS: i64 = 30;
pub const FUMBLE_COOLDOWN_TICKS: i64 = 100;
/// Long enough for the HUD's die to land and the result to be read.
pub const OPEN_DELAY_TICKS: i64 = 26;
pub const TAKE_YOUR_TIME_TICKS: i64 = 160;
pub const TAKE_YOUR_TIME_NATURAL: i32 = 20;
pub const HOSTILE_RADIUS: f64 = 16.0;
/// Blocks round a sealed obstacle that can't be built in or dug out.
pub const PROTECTION_SHELL: i32 = 1;
/// Roll tag, so sheet advantage filters can pick out obstacle checks.
pub const CHECK_TAG: &str = "obstacle";
/// Radius, in blocks, that a fumble's alarm reaches.
pub const ALARM_RADIUS: i32 = 16;

/// `solver` got past the group at `at` by its class route and earned XP (Java `ObstacleEvents.SOLVED`).
pub type SolvedListener = fn(&mut dyn ServerHost, PlayerRef, &dyn ObstacleType, Tier, At);
/// Something loud happened at `at`: dormant mobs within `radius` should wake (Java `ObstacleEvents.ALARM`).
pub type AlarmListener = fn(&mut dyn ServerHost, At, i32, Option<PlayerRef>);
/// Party synergies on an obstacle roll (Inspire advantage, +2 Assist) and who assisted (half XP).
pub type PartyRoll =
    fn(&mut dyn ServerHost, RollBuilder, PlayerRef, &dyn ObstacleType) -> RollBuilder;
pub type PartyAssisters = fn(&mut dyn ServerHost, PlayerRef, &dyn ObstacleType) -> Vec<u128>;

static SOLVED: RwLock<Vec<SolvedListener>> = RwLock::new(Vec::new());
static ALARM: RwLock<Vec<AlarmListener>> = RwLock::new(Vec::new());
static PARTY: RwLock<Option<(PartyRoll, PartyAssisters)>> = RwLock::new(None);

pub fn on_solved(f: SolvedListener) {
    if let Ok(mut v) = SOLVED.write() {
        v.push(f);
    }
}

pub fn on_alarm(f: AlarmListener) {
    if let Ok(mut v) = ALARM.write() {
        v.push(f);
    }
}

pub fn set_party(roll: PartyRoll, assisters: PartyAssisters) {
    if let Ok(mut p) = PARTY.write() {
        *p = Some((roll, assisters));
    }
}

/// Hooks party synergies into obstacle rolls (Java `PartySynergies.obstacleRoll` and `assisters`).
pub fn connect_party() {
    set_party(party_roll, party_assisters);
}

fn can_assist(kind: &dyn ObstacleType) -> impl Fn(crate::core::DndClass) -> bool + '_ {
    move |class| {
        matches!(
            kind.eligibility(class),
            Eligibility::Primary | Eligibility::Secondary
        )
    }
}

/// Adds Inspire's advantage and the assist bonus to an obstacle roll.
fn party_roll(
    host: &mut dyn ServerHost,
    builder: RollBuilder,
    player: PlayerRef,
    kind: &dyn ObstacleType,
) -> RollBuilder {
    use crate::systems::party::synergies;
    let mut builder = builder;
    if let Some(inspirer) = synergies::inspirer(host, player) {
        builder = builder.advantage();
        log(format!(
            "[Party] Inspire: {} rolls {} with advantage ({})",
            Creature::player(player).name(host),
            kind.id(),
            inspirer.name
        ));
    }
    let helpers = synergies::assisters(host, player, can_assist(kind));
    if !helpers.is_empty() {
        let bonus = synergies::assist_bonus(helpers.len());
        builder = builder.bonus(Label::tr(synergies::ASSIST_LABEL), bonus);
        let names: Vec<String> = helpers
            .iter()
            .map(|h| Creature::player(*h).name(host))
            .collect();
        log(format!(
            "[Party] Assist: {} gets +{bonus} on {} from {names:?}",
            Creature::player(player).name(host),
            kind.id()
        ));
    }
    builder
}

fn party_assisters(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: &dyn ObstacleType,
) -> Vec<u128> {
    crate::systems::party::synergies::assisters(host, player, can_assist(kind))
        .into_iter()
        .map(|p| p.uuid())
        .collect()
}

/// Tells the SOLVED listeners that `solver` got past the group at `at` by its class route (for routes that open
/// without [`solve`], such as finding a hidden door).
pub fn notify_solved(
    host: &mut dyn ServerHost,
    solver: PlayerRef,
    kind: &dyn ObstacleType,
    tier: Tier,
    at: At,
) {
    let listeners = SOLVED.read().map(|v| v.clone()).unwrap_or_default();
    for f in listeners {
        f(host, solver, kind, tier, at);
    }
}

/// Raises the alarm at `at` for every listener.
pub fn alarm(host: &mut dyn ServerHost, at: At, radius: i32, cause: Option<PlayerRef>) {
    let listeners = ALARM.read().map(|v| v.clone()).unwrap_or_default();
    for f in listeners {
        f(host, at, radius, cause);
    }
}

struct PendingOpen {
    player: u128,
    at: At,
    kind: Arc<dyn ObstacleType>,
    tier: Tier,
    open_at: i64,
    assisters: Vec<u128>,
}

#[derive(Clone)]
struct Channel {
    at: At,
    kind: Arc<dyn ObstacleType>,
    tier: Tier,
    skill: Skill,
    start: [f64; 3],
    health: f32,
    started_at: i64,
}

#[derive(Default)]
struct State {
    pending: Vec<PendingOpen>,
    channels: HashMap<u128, Channel>,
    /// Player uuid to the game time they may try again.
    retry_at: HashMap<u128, i64>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(State::default))
}

/// Called on disconnect: drops the player's focus and pending opens.
pub fn forget(player: u128) {
    with(|s| {
        s.channels.remove(&player);
        s.pending.retain(|p| p.player != player);
        s.retry_at.remove(&player);
    });
}

pub(crate) fn server_stopped() {
    if let Ok(mut g) = STATE.lock() {
        *g = None;
    }
}

fn now(host: &dyn mod_api::Host, at: At) -> i64 {
    at.level.game_time(host).unwrap_or(0)
}

fn bar(host: &mut dyn ServerHost, player: PlayerRef, line: Label) {
    let _ = player.action_bar(host, line.to_text());
}

// ---------------------------------------------------------------- right-click

/// A right click on an obstacle block. True cancels the vanilla use.
pub fn on_use(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    at: At,
    main_hand: bool,
    held: Option<&ItemStack>,
) -> bool {
    let Some(kind) = type_at(host, at) else {
        return false;
    };
    if !kind.interactive()
        || state_at(host, at) != Some(ObstacleState::Sealed)
        || !main_hand
        || player.is_spectator(host).unwrap_or(false)
    {
        return false;
    }
    if kind.hidden_from(host, at, player) {
        // Just a wall, as far as this player knows
        return false;
    }
    if !kind.accepts(host, held) {
        return false;
    }
    use_obstacle(host, at, kind, player);
    true
}

/// Works the sealed obstacle at `at` for `player`, as a right-click would (after the hand check). Also for
/// obstacles worked through something else, such as right-clicking a Guardian Beast.
pub fn use_obstacle(
    host: &mut dyn ServerHost,
    at: At,
    kind: Arc<dyn ObstacleType>,
    player: PlayerRef,
) {
    if kind.intercept(host, at, player) {
        return;
    }
    if player.is_creative(host).unwrap_or(false) {
        kind.solve(host, at, player);
        return;
    }
    attempt(host, player, at, kind);
}

fn attempt(host: &mut dyn ServerHost, player: PlayerRef, at: At, kind: Arc<dyn ObstacleType>) {
    let tier = groups::fields(host, at).map_or(Tier::Medium, |f| f.tier());
    let eligibility = kind.eligibility(sheet::class_of(host, player.uuid()));
    let skill = kind.skill_for(host, player);
    let Some(skill) = skill.filter(|_| eligibility.can_try()) else {
        if eligibility.can_try() {
            // Nothing to roll (a bridge winch): whoever got here just works it
            solve(host, at, kind, tier, player, Vec::new());
        } else {
            bar(host, player, text::cannot(&*kind, tier));
            at.sound(host, "minecraft:block.amethyst_block.hit", 0.8, 0.6);
        }
        return;
    };
    let id = player.uuid();
    if with(|s| s.channels.contains_key(&id) || s.pending.iter().any(|p| p.player == id)) {
        return;
    }
    let t = now(host, at);
    if with(|s| s.retry_at.get(&id).is_some_and(|r| t < *r)) {
        bar(host, player, Label::tr("obstacle.dndclasses.steady"));
        return;
    }
    if kind.blocked(host, player) {
        return;
    }
    if player.entity().is_crouching(host) == Some(true) {
        if !kind.allows_take_your_time(tier) {
            bar(
                host,
                player,
                Label::tr("obstacle.dndclasses.focus.too_hard"),
            );
        } else if hostile_nearby(host, player) {
            bar(
                host,
                player,
                Label::tr("obstacle.dndclasses.focus.not_safe"),
            );
        } else if kind.pay_for_attempt(host, at, player) {
            let start = player.entity().position(host).unwrap_or([0.0; 3]);
            let health = host
                .living(player.entity())
                .and_then(|l| l.health(host))
                .unwrap_or(0.0);
            with(|s| {
                s.channels.insert(
                    id,
                    Channel {
                        at,
                        kind: kind.clone(),
                        tier,
                        skill,
                        start,
                        health,
                        started_at: t,
                    },
                )
            });
            bar(
                host,
                player,
                Label::tr_args(
                    "obstacle.dndclasses.focus.start",
                    vec![Label::literal((TAKE_YOUR_TIME_TICKS / 20).to_string())],
                ),
            );
            at.sound(host, "minecraft:block.enchantment_table.use", 0.8, 1.0);
        }
        return;
    }
    if !kind.pay_for_attempt(host, at, player) {
        return;
    }
    let roll = builder(host, player, &*kind, skill, tier).roll(host);
    resolve(host, player, at, kind, tier, &roll);
}

/// The obstacle roll: the type's skill against the tier's DC, under the type's HUD label if it has one.
fn builder(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    kind: &dyn ObstacleType,
    skill: Skill,
    tier: Tier,
) -> RollBuilder {
    let b = checks::skill(host, player, skill, tier.dc(), &[CHECK_TAG]);
    let mut b = kind.roll_extras(host, b, player);
    if let Some((party_roll, _)) = PARTY.read().ok().and_then(|p| *p) {
        b = party_roll(host, b, player, kind);
    }
    match kind.roll_label() {
        Some(l) => b.label(Label::tr(l)),
        None => b,
    }
}

fn hostile_nearby(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let me = player.entity();
    let Some(level) = me.level(host) else {
        return false;
    };
    let Some([x, y, z]) = me.position(host) else {
        return false;
    };
    let r = HOSTILE_RADIUS;
    let Some(entities) = level.entities_in(host, [x - r, y - r, z - r], [x + r, y + r, z + r])
    else {
        return false;
    };
    entities.into_iter().any(|e| {
        host.mob(e).is_some()
            && Creature::of(host, e).alive(host)
            && e.kind(host)
                .is_some_and(|k| host.entity_type_is_enemy(&k.id(host)))
    })
}

fn resolve(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    at: At,
    kind: Arc<dyn ObstacleType>,
    tier: Tier,
    roll: &Roll,
) {
    let key = translation_key(&*kind);
    let t = now(host, at);
    log(format!(
        "[Obstacle] {} rolled {} + {} = {} vs DC {} on {} at {:?} -> {:?}",
        Creature::player(player).name(host),
        roll.natural,
        roll.modifier,
        roll.total(),
        roll.dc,
        kind.id(),
        at.pos,
        roll.outcome
    ));
    kind.on_rolled(host, at, player, roll);
    let id = player.uuid();
    if roll.succeeded() {
        with(|s| s.retry_at.remove(&id));
        let line = if roll.outcome == Outcome::Critical {
            ".critical"
        } else {
            ".success"
        };
        hud::show(host, player, roll, Label::tr(format!("{key}{line}")));
        at.sound(host, "minecraft:block.amethyst_block.chime", 1.0, 1.2);
        let assisters = PARTY
            .read()
            .ok()
            .and_then(|p| *p)
            .map(|(_, a)| a(host, player, &*kind))
            .unwrap_or_default();
        with(|s| {
            s.pending.push(PendingOpen {
                player: id,
                at,
                kind: kind.clone(),
                tier,
                open_at: t + OPEN_DELAY_TICKS,
                assisters,
            })
        });
        return;
    }
    let fumble = roll.outcome == Outcome::Fumble;
    with(|s| {
        s.retry_at.insert(
            id,
            t + if fumble {
                FUMBLE_COOLDOWN_TICKS
            } else {
                FAIL_COOLDOWN_TICKS
            },
        )
    });
    hud::show(
        host,
        player,
        roll,
        Label::tr(format!(
            "{key}{}",
            if fumble { ".fumble" } else { ".failure" }
        )),
    );
    if fumble {
        kind.on_fumble(host, at, player);
        if kind.alarms_on_fumble() {
            alarm(host, at, ALARM_RADIUS, Some(player));
        }
    } else {
        kind.on_failure(host, at, player);
    }
}

/// Opens the group for its solver and rewards them: the tier's class XP, once per group until it's reset.
/// Assisters get half.
pub fn solve(
    host: &mut dyn ServerHost,
    at: At,
    kind: Arc<dyn ObstacleType>,
    tier: Tier,
    solver: PlayerRef,
    assisters: Vec<u128>,
) {
    let creative = solver.is_creative(host).unwrap_or(false);
    let rewarded = kind.solve(host, at, solver) && !creative && groups::claim_reward(host, at);
    let xp = if rewarded { kind.xp(tier) } else { 0 };
    log(format!(
        "[Obstacle] {} solved {} at {:?}: +{xp} class XP",
        Creature::player(solver).name(host),
        kind.id(),
        at.pos
    ));
    if xp > 0 {
        traps::add_xp(host, solver, xp);
        for helper in assisters {
            if let Some(h) = host.player(helper)
                && xp / 2 > 0
            {
                log(format!(
                    "[Party] Assist: {} helped {} with {}: +{} class XP",
                    Creature::player(h).name(host),
                    Creature::player(solver).name(host),
                    kind.id(),
                    xp / 2
                ));
                traps::add_xp(host, h, xp / 2);
            }
        }
    }
    kind.on_solved(host, at, solver);
    if rewarded {
        notify_solved(host, solver, &*kind, tier, at);
    }
}

// ---------------------------------------------------------------- ticking: pending opens and focus channels

pub(crate) fn tick(host: &mut dyn ServerHost) {
    let pending: Vec<PendingOpen> = with(|s| std::mem::take(&mut s.pending));
    let mut keep = Vec::new();
    for p in pending {
        let Some(player) = host.player(p.player) else {
            continue;
        };
        if now(host, p.at) < p.open_at {
            keep.push(p);
            continue;
        }
        if is_sealed(host, p.at) {
            solve(host, p.at, p.kind, p.tier, player, p.assisters);
        }
    }
    with(|s| s.pending.extend(keep));
    let channels: Vec<(u128, Channel)> =
        with(|s| s.channels.iter().map(|(k, v)| (*k, v.clone())).collect());
    for (id, c) in channels {
        if tick_channel(host, id, &c) {
            with(|s| s.channels.remove(&id));
        }
    }
}

/// True when the channel is over (finished or broken).
fn tick_channel(host: &mut dyn ServerHost, id: u128, c: &Channel) -> bool {
    let Some(player) = host.player(id) else {
        return true;
    };
    if !Creature::player(player).alive(host) || !is_sealed(host, c.at) {
        return true;
    }
    let pos = player.entity().position(host).unwrap_or(c.start);
    let moved = (0..3).map(|i| (pos[i] - c.start[i]).powi(2)).sum::<f64>() > 0.25;
    let health = host
        .living(player.entity())
        .and_then(|l| l.health(host))
        .unwrap_or(c.health);
    if moved || health < c.health {
        bar(host, player, Label::tr("obstacle.dndclasses.focus.broken"));
        log(format!(
            "[Obstacle] {} lost focus",
            Creature::player(player).name(host)
        ));
        return true;
    }
    let elapsed = now(host, c.at) - c.started_at;
    if elapsed < TAKE_YOUR_TIME_TICKS {
        if elapsed > 0 && elapsed % 20 == 0 {
            bar(
                host,
                player,
                Label::tr_args(
                    "obstacle.dndclasses.focus.progress",
                    vec![Label::literal(
                        ((TAKE_YOUR_TIME_TICKS - elapsed) / 20).to_string(),
                    )],
                ),
            );
        }
        return false;
    }
    // Take 20: no crit, no fumble, no sting
    let roll = builder(host, player, &*c.kind, c.skill, c.tier)
        .take(TAKE_YOUR_TIME_NATURAL)
        .roll(host);
    if roll.succeeded() {
        resolve(host, player, c.at, c.kind.clone(), c.tier, &roll);
    } else {
        hud::show(
            host,
            player,
            &roll,
            Label::tr("obstacle.dndclasses.focus.beyond"),
        );
        let t = now(host, c.at);
        with(|s| s.retry_at.insert(id, t + FAIL_COOLDOWN_TICKS));
    }
    true
}

// ---------------------------------------------------------------- protected volume

/// Whether `at` is inside, or in the shell round, a sealed obstacle that protects its shell.
pub fn is_protected(host: &mut dyn ServerHost, at: At) -> bool {
    let r = PROTECTION_SHELL;
    for dx in -r..=r {
        for dy in -r..=r {
            for dz in -r..=r {
                let near = At {
                    level: at.level,
                    pos: [at.pos[0] + dx, at.pos[1] + dy, at.pos[2] + dz],
                };
                if let Some(t) = type_at(host, near)
                    && t.protects_shell()
                    && state_at(host, near) == Some(ObstacleState::Sealed)
                {
                    return true;
                }
            }
        }
    }
    false
}

/// A player placing a block at `at` (from `entity_place`, which reports the placed cell). True refuses it.
pub fn refuse_placement(host: &mut dyn ServerHost, player: PlayerRef, at: At) -> bool {
    if player.is_creative(host).unwrap_or(false) || player.is_spectator(host).unwrap_or(false) {
        return false;
    }
    if !is_protected(host, at) {
        return false;
    }
    bar(
        host,
        player,
        Label::tr("obstacle.dndclasses.protected.place"),
    );
    true
}

/// Breaking a block: the protected shell, and obstacle blocks broken by hand. True cancels the break.
pub fn on_break(host: &mut dyn ServerHost, player: PlayerRef, at: At) -> bool {
    if player.is_creative(host).unwrap_or(false) {
        return false;
    }
    if let Some(kind) = type_at(host, at) {
        if state_at(host, at) != Some(ObstacleState::Sealed) {
            return false;
        }
        if kind.opens_when_broken() {
            // Opens the group in place, so a reset puts it back whole
            kind.on_broken_by_hand(host, at, player);
            return true;
        }
        kind.on_broken_by_hand(host, at, player);
        return false;
    }
    if !is_protected(host, at) {
        return false;
    }
    bar(
        host,
        player,
        Label::tr("obstacle.dndclasses.protected.break"),
    );
    true
}
