//! Short rests at a campfire (Java `RestSession` and `CampfireRest`): sneak + right-click a lit
//! campfire with an empty hand, then sit still for 30 s. Moving, getting hurt, using or
//! attacking anything, the fire going out or monsters coming near interrupt it.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, RwLock};

use mod_api::{
    EntityRef, Hand, HostSide, Identifier, InteractionResult, MobCategory, ParticleKey,
    ParticleOptions, PlayerRef, Registrar, RightClickBlockEvent, ServerHost, Text,
};

use super::{
    RestKind, RestSource, camp, can_short_rest, clear_session, complete_with, day, extra_danger,
    refusal, set_session,
};
use crate::systems::{log, party, util};

/// 30 s.
pub const SHORT_REST_TICKS: i32 = 30 * 20;
/// Blocks the player may drift from where they sat down.
pub const MAX_DRIFT: f64 = 1.5;
/// Any monster this close stops a rest.
pub const HOSTILE_NEAR: f64 = 6.0;
/// A monster this close targeting the player (or a party member) stops a rest.
pub const HOSTILE_TARGETING: f64 = 12.0;
/// Party members resting at campfires this close rest together.
pub const PARTY_RADIUS: f64 = 8.0;
const CHECK_EVERY: i32 = 10;
const HUD_EVERY: i32 = 5;

#[derive(Clone, Debug)]
struct Session {
    dimension: Option<Identifier>,
    campfire: [i32; 3],
    seat: [f64; 3],
    ticks: i32,
    finished_at: u64,
}

#[derive(Default)]
struct Sessions {
    active: HashMap<u128, Session>,
    /// Just finished, so a companion finishing a moment later still counts them.
    recent: HashMap<u128, Session>,
}

static SESSIONS: Mutex<Option<Sessions>> = Mutex::new(None);
static HAPPY_VILLAGER: OnceLock<ParticleKey> = OnceLock::new();

fn with<R>(f: impl FnOnce(&mut Sessions) -> R) -> R {
    f(SESSIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_or_insert_with(Sessions::default))
}

/// Seats the player by the fire (Java `RestSeatEntity.sit`) and stands them up again.
pub type SitHook = fn(&mut dyn ServerHost, PlayerRef, [i32; 3]);
pub type StandHook = fn(&mut dyn ServerHost, PlayerRef);

static SEAT: RwLock<Option<(SitHook, StandHook)>> = RwLock::new(None);

/// The entities package's rest seat (Java `RestSeatEntity`).
pub fn set_seat(sit: SitHook, stand: StandHook) {
    *SEAT.write().unwrap_or_else(|e| e.into_inner()) = Some((sit, stand));
}

fn sit(host: &mut dyn ServerHost, player: PlayerRef, campfire: [i32; 3]) {
    // TODO(merge): entities — `RestSeatEntity` (an invisible seat the player rides).
    if let Some((sit, _)) = *SEAT.read().unwrap_or_else(|e| e.into_inner()) {
        sit(host, player, campfire);
    }
}

fn stand_up(host: &mut dyn ServerHost, player: PlayerRef) {
    if let Some((_, stand)) = *SEAT.read().unwrap_or_else(|e| e.into_inner()) {
        stand(host, player);
    }
}

pub fn register(r: &mut dyn Registrar) {
    let _ = HAPPY_VILLAGER.set(r.particle_key("minecraft:happy_villager"));
    camp::register(r);
}

pub fn is_resting(player: u128) -> bool {
    with(|s| s.active.contains_key(&player))
}

/// Whether the block is a lit campfire (Java `CampfireRest.isLitCampfire`).
pub fn is_lit_campfire(host: &dyn ServerHost, player: PlayerRef, pos: [i32; 3]) -> bool {
    let Some(level) = player.level(host) else {
        return false;
    };
    let Some(state) = level.block_state(host, pos) else {
        return false;
    };
    host.block_in_tag(state.block(), "minecraft:campfires")
        .unwrap_or(false)
        && level.block_property(host, pos, "lit").as_deref() == Some("true")
}

fn position(host: &dyn ServerHost, player: PlayerRef) -> Option<[f64; 3]> {
    player.entity().position(host)
}

fn dist_sq(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum()
}

fn block_dist_sq(a: [i32; 3], b: [i32; 3]) -> f64 {
    (0..3).map(|i| f64::from(a[i] - b[i]).powi(2)).sum()
}

/// Starts a short rest; false (and tells them why) if refused (Java `RestSession.start`).
pub fn start(host: &mut dyn ServerHost, player: PlayerRef, campfire: [i32; 3]) -> bool {
    let mut refused = can_short_rest(host, player);
    if refused.is_none()
        && let Some(d) = danger(host, player)
    {
        refused = Some(Text::literal("You can't rest now: ").append(d));
    }
    if let Some(reason) = refused {
        log::info!(
            "[Rest] {} short rest refused: {}",
            util::name(host, player),
            reason.plain()
        );
        util::action_bar(
            host,
            player,
            util::style(reason, |s| s.color = Some("red".into())),
        );
        return false;
    }
    let session = Session {
        dimension: player.dimension(host),
        campfire,
        seat: position(host, player).unwrap_or_default(),
        ticks: 0,
        finished_at: 0,
    };
    with(|s| s.active.insert(player.uuid(), session));
    log::info!(
        "[Rest] {} started a short rest at {:?}",
        util::name(host, player),
        campfire
    );
    util::action_bar(host, player, util::colored("Short rest 0 / 30 s", "gold"));
    set_session(host, player, RestKind::Short, 0, SHORT_REST_TICKS);
    sit(host, player, campfire);
    true
}

/// Interrupts the player's short rest, if any; `reason` is shown (Java `RestSession.cancel`).
pub fn cancel(host: &mut dyn ServerHost, player: PlayerRef, reason: Option<&str>) {
    if with(|s| s.active.remove(&player.uuid())).is_none() {
        return;
    }
    clear_session(host, player);
    stand_up(host, player);
    log::info!(
        "[Rest] {} short rest interrupted: {:?}",
        util::name(host, player),
        reason
    );
    if let Some(reason) = reason {
        util::action_bar(
            host,
            player,
            util::colored(format!("Short rest interrupted: {reason}"), "red"),
        );
    }
}

pub fn forget(player: u128) {
    with(|s| {
        s.active.remove(&player);
        s.recent.remove(&player);
    });
}

pub fn reset() {
    with(|s| *s = Sessions::default());
}

pub fn tick(host: &mut dyn ServerHost, tick: u64) {
    with(|s| {
        s.recent
            .retain(|_, r| tick.saturating_sub(r.finished_at) <= SHORT_REST_TICKS as u64)
    });
    let active: Vec<(u128, Session)> =
        with(|s| s.active.iter().map(|(k, v)| (*k, v.clone())).collect());
    if active.is_empty() {
        return;
    }
    let mut finished = Vec::new();
    for (uuid, session) in active {
        let alive = host
            .player(uuid)
            .and_then(|p| util::living(host, p))
            .and_then(|l| l.alive(host))
            .unwrap_or(false);
        let Some(player) = host.player(uuid).filter(|_| alive) else {
            with(|s| s.active.remove(&uuid));
            continue;
        };
        if let Some(reason) = check(host, player, &session) {
            cancel(host, player, Some(&reason));
            continue;
        }
        let ticks = session.ticks + 1;
        with(|s| {
            if let Some(a) = s.active.get_mut(&uuid) {
                a.ticks = ticks;
            }
        });
        if ticks >= SHORT_REST_TICKS {
            finished.push(player);
            continue;
        }
        if ticks % HUD_EVERY == 0 {
            set_session(host, player, RestKind::Short, ticks, SHORT_REST_TICKS);
        }
        if ticks % 20 == 0 {
            let line = format!("Short rest {} / {} s", ticks / 20, SHORT_REST_TICKS / 20);
            util::action_bar(host, player, util::colored(line, "gold"));
            if let (Some(level), Some(pos), Some(key)) = (
                player.level(host),
                position(host, player),
                HAPPY_VILLAGER.get(),
            ) {
                let options = ParticleOptions::simple(*key);
                level.send_particles(
                    host,
                    &options,
                    None,
                    [pos[0], pos[1] + 0.2, pos[2]],
                    [0.6, 0.1, 0.6],
                    0.0,
                    2,
                );
            }
        }
    }
    // Companions are worked out before anyone's session ends, so two rests finishing on the same
    // tick still see each other.
    let companions: Vec<Vec<PlayerRef>> = finished.iter().map(|p| companions(host, *p)).collect();
    for (player, resting) in finished.into_iter().zip(companions) {
        if let Some(mut session) = with(|s| s.active.remove(&player.uuid())) {
            session.finished_at = tick;
            with(|s| s.recent.insert(player.uuid(), session));
        }
        clear_session(host, player);
        stand_up(host, player);
        let names: Vec<String> = resting.iter().map(|p| util::name(host, *p)).collect();
        log::info!(
            "[Rest] {} finished a short rest with {:?}",
            util::name(host, player),
            names
        );
        let today = day(host);
        complete_with(
            host,
            player,
            RestKind::Short,
            RestSource::Campfire,
            &resting,
            today,
        );
        util::action_bar(host, player, util::colored("Short rest complete", "gold"));
        // TODO(merge): classes — `BardSkills.songOfRest(player, resting)`; a Bard's
        // `ClassSpecial::on_short_rest` gets the same companions.
    }
}

/// Everyone resting with the player at nearby campfires, the player first (Java
/// `RestSession.companions`).
pub fn companions(host: &mut dyn ServerHost, player: PlayerRef) -> Vec<PlayerRef> {
    let mut result = vec![player];
    let Some(own) = with(|s| s.active.get(&player.uuid()).cloned()) else {
        return result;
    };
    let radius_sq = PARTY_RADIUS * PARTY_RADIUS;
    for member in party::nearby_members(host, player, 64.0) {
        let other = with(|s| {
            s.active
                .get(&member.uuid())
                .or_else(|| s.recent.get(&member.uuid()))
                .cloned()
        });
        if let Some(other) = other
            && other.dimension == own.dimension
            && block_dist_sq(other.campfire, own.campfire) <= radius_sq
        {
            result.push(member);
        }
    }
    result
}

fn check(host: &mut dyn ServerHost, player: PlayerRef, session: &Session) -> Option<String> {
    if player.dimension(host) != session.dimension {
        return Some("you left".into());
    }
    if position(host, player).is_some_and(|p| dist_sq(p, session.seat) > MAX_DRIFT * MAX_DRIFT) {
        return Some("you moved".into());
    }
    if !is_lit_campfire(host, player, session.campfire) {
        return Some("the campfire went out".into());
    }
    if (session.ticks + 1) % CHECK_EVERY == 0
        && let Some(d) = danger(host, player).or_else(|| refusal(host, player, RestKind::Short))
    {
        return Some(d.plain());
    }
    None
}

/// Why resting here is dangerous, or `None` (Java `RestSession.danger`).
pub fn danger(host: &mut dyn ServerHost, player: PlayerRef) -> Option<Text> {
    if hostile_near(host, player) {
        return Some(Text::literal("there are monsters nearby"));
    }
    // Boss fights come from the entities package through `rest::add_danger`.
    extra_danger(host, player)
}

fn hostile_near(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    let (Some(level), Some(pos)) = (player.level(host), position(host, player)) else {
        return false;
    };
    let r = HOSTILE_TARGETING;
    let min = [pos[0] - r, pos[1] - r, pos[2] - r];
    let max = [pos[0] + r, pos[1] + r + 1.8, pos[2] + r];
    let entities: Vec<EntityRef> = level.entities_in(host, min, max).unwrap_or_default();
    for e in entities {
        if e.classification(host) != Some(MobCategory::Monster) {
            continue;
        }
        let Some(living) = host.living(e) else {
            continue;
        };
        if !living.alive(host).unwrap_or(false) {
            continue;
        }
        let Some(mob_pos) = e.position(host) else {
            continue;
        };
        let d = dist_sq(mob_pos, pos);
        if d <= HOSTILE_NEAR * HOSTILE_NEAR {
            return true;
        }
        if d <= r * r
            && let Some(target) = host.mob(e).and_then(|m| m.target(host))
        {
            if target.entity() == player.entity() {
                return true;
            }
            if let Some(info) = party::player_by_entity(target.entity().id())
                && party::same_party(host, player.uuid(), info.uuid)
            {
                return true;
            }
        }
    }
    false
}

// ---- Interaction hooks (Java CampfireRest) ----

/// From `right_click_block`: sneak + empty hand on a lit campfire starts (or stops) a short
/// rest; camping players sit back down or leave; any other block use interrupts a rest.
pub fn right_click_block(host: HostSide<'_>, event: &mut RightClickBlockEvent<'_>) -> bool {
    let HostSide::Server(host) = host else {
        return false;
    };
    let click = event.click;
    if click.hand != Hand::Main {
        return false;
    }
    let Some(player) = host.player(click.player) else {
        return false;
    };
    let sneaking = player.entity().is_shift_key_down(host).unwrap_or(false);
    let empty = click.stack.is_none();
    let lit = is_lit_campfire(host, player, click.pos);
    let rest_start = sneaking && empty && lit;
    if camp::in_camp(player.uuid())
        && lit
        && sneaking
        && (empty || click.stack.is_some_and(|s| camp::is_bedroll(host, s)))
    {
        // Campers sit back down after an ambush, or get up and leave the camp.
        camp::use_campfire(host, player, click.pos);
        *event.cancellation_result = InteractionResult::Success;
        return true;
    }
    if is_resting(player.uuid()) {
        // Clicking the campfire again (or anything else) stops resting.
        cancel(
            host,
            player,
            Some(if rest_start {
                "you got up"
            } else {
                "you used a block"
            }),
        );
        if rest_start {
            *event.cancellation_result = InteractionResult::Success;
        }
        return rest_start;
    }
    if !rest_start || player.is_spectator(host).unwrap_or(false) {
        return false;
    }
    start(host, player, click.pos);
    *event.cancellation_result = InteractionResult::Success;
    true
}

/// Using an item, an entity, attacking or digging interrupts a short rest.
pub fn interrupt_acting(host: &mut dyn ServerHost, reason: &str) {
    if let Some(player) = host.players().acting_player()
        && is_resting(player.uuid())
    {
        cancel(host, player, Some(reason));
    }
}

/// [`interrupt_acting`] for an item use, which may come with a client host.
pub fn interrupt_player(host: HostSide<'_>, player: u128, reason: &str) {
    if let HostSide::Server(host) = host
        && is_resting(player)
        && let Some(p) = host.player(player)
    {
        cancel(host, p, Some(reason));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distances() {
        assert_eq!(block_dist_sq([0, 0, 0], [3, 4, 0]), 25.0);
        assert!(dist_sq([0.0, 0.0, 0.0], [1.0, 1.0, 0.0]) <= MAX_DRIFT * MAX_DRIFT);
    }
}
