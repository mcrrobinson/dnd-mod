//! Party gameplay (Java `PartyEvents`): no friendly fire, shared XP and the party HUD sync.

use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, LivingIncomingDamageEvent,
    PickupXpEvent, PlayerRef, ServerHost, Tag,
};

use super::synergies::{self, RoleHolder};
use super::{SHARE_RADIUS, distance_sq, nearby_members, player_by_entity, with, with_loaded};
use crate::core::{CHARACTER, nbt};
use crate::systems::{downed, log, util};

/// How often the HUD data is checked, in ticks.
const HUD_SYNC_INTERVAL_TICKS: u64 = 10;
/// XP channel for vanilla experience orbs.
pub const XP_VANILLA: &str = "vanilla";
/// XP channel for class progression XP from kills.
pub const XP_PROGRESSION: &str = "progression";

/// Fractional XP left over from splitting, per channel and player, so small orbs aren't lost.
static XP_REMAINDER: Mutex<Option<HashMap<(String, u128), f64>>> = Mutex::new(None);

// ---- No friendly fire ----

/// `living_incoming_damage`: party members can't hurt each other, including with projectiles
/// (the causing entity is the shooter). Also applies Opportunist and records Bodyguard hits.
pub fn incoming_damage(event: &mut LivingIncomingDamageEvent<'_>) -> bool {
    let victim = event.entity as u32;
    let causing = event.source.causing;
    if causing <= 0 {
        return false;
    }
    let causing = causing as u32;
    if let (Some(v), Some(a)) = (player_by_entity(victim), player_by_entity(causing)) {
        // TODO(horizon-api): pets — the damage hook gets no host to read a tamed mob's owner, so a
        // party member's wolf can still hurt another member (Java `responsiblePlayer`).
        let same = v.uuid != a.uuid
            && with_loaded(|m| m.party(v.uuid).is_some_and(|p| p.contains(a.uuid)))
                .unwrap_or(false);
        if same {
            return true;
        }
    }
    let multiplier = synergies::opportunist_multiplier(causing, victim);
    if multiplier != 1.0 {
        let damage = event.container.new_damage();
        event.container.set_new_damage(damage * multiplier);
    }
    false
}

/// `living_damage_post`: a mob hurt a player, so Bodyguard may retarget it next tick.
pub fn damage_post(victim: i32, causing: i32) {
    if causing <= 0 {
        return;
    }
    if let Some(v) = player_by_entity(victim as u32)
        && player_by_entity(causing as u32).is_none()
    {
        // The entity handle is resolved on the server tick.
        PENDING_HITS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push((v.uuid, causing as u32));
    }
}

static PENDING_HITS: Mutex<Vec<(u128, u32)>> = Mutex::new(Vec::new());

// ---- Shared XP ----

/// Splits `amount` XP evenly between the collector and their party members within 48 blocks.
/// With no party (or nobody nearby) the collector gets it all. Class XP ([`XP_PROGRESSION`])
/// first grows with the Balanced party bonus. Other XP systems call this with their own channel.
pub fn share_xp(
    host: &mut dyn ServerHost,
    collector: PlayerRef,
    amount: i32,
    channel: &str,
    grant: &mut dyn FnMut(&mut dyn ServerHost, PlayerRef, i32),
) {
    let mut nearby: Vec<PlayerRef> = nearby_members(host, collector, SHARE_RADIUS);
    // A Dungeon Master takes no share of the party's XP.
    nearby.retain(|m| !synergies::is_excluded(host, m.uuid()));
    let hirelings: Vec<RoleHolder> = if channel == XP_PROGRESSION && amount > 0 {
        synergies::sharing_hirelings(host, collector, SHARE_RADIUS)
    } else {
        Vec::new()
    };
    if (nearby.is_empty() && hirelings.is_empty()) || amount <= 0 {
        grant(host, collector, amount);
        return;
    }
    nearby.insert(0, collector);
    let mut pool = f64::from(amount);
    if channel == XP_PROGRESSION {
        let roles = synergies::distinct_roles(host, &nearby, &hirelings);
        let multiplier = synergies::balanced_multiplier(roles);
        pool = f64::from(amount) * multiplier;
        log::info!(
            "[Party] Balanced party: {amount} class XP shared by {} with {roles} role(s): x{multiplier} = {pool}",
            nearby.len()
        );
    }
    let share = pool / nearby.len() as f64;
    let wholes: Vec<(PlayerRef, i32)> = {
        let mut rem = XP_REMAINDER.lock().unwrap_or_else(|e| e.into_inner());
        let rem = rem.get_or_insert_with(HashMap::new);
        nearby
            .iter()
            .map(|m| {
                let key = (channel.to_owned(), m.uuid());
                let (whole, left) = split(share + rem.get(&key).copied().unwrap_or(0.0));
                rem.insert(key, left);
                (*m, whole)
            })
            .collect()
    };
    for (member, whole) in wholes {
        if whole > 0 {
            grant(host, member, whole);
        }
    }
}

/// A share plus carried remainder, as whole XP and what is carried on.
fn split(total: f64) -> (i32, f64) {
    let whole = total.floor();
    (whole as i32, total - whole)
}

/// `pickup_xp`: an orb's XP is shared with the collector's nearby party.
///
/// TODO(horizon-api): Java shares what is left after Mending (`ExperienceOrb.onPlayerCollision`);
/// this hook fires before Mending and can't make the collector's part 0, so the collector keeps at
/// least 1 XP of each orb and Mending only sees the collector's share.
pub fn pickup_xp(host: &mut dyn ServerHost, event: &mut PickupXpEvent<'_>) {
    let Some(collector) = host.player(event.player) else {
        return;
    };
    let amount = event.value.saturating_mul(event.count.max(1) as i32);
    let mut own = 0;
    share_xp(
        host,
        collector,
        amount,
        XP_VANILLA,
        &mut |host, member, xp| {
            if member.uuid() == collector.uuid() {
                own += xp;
            } else {
                let _ = member.give_experience_points(host, xp.max(0) as u32);
            }
        },
    );
    if own != amount {
        event.count = 1;
        event.value = own.max(1);
    }
}

// ---- HUD ----

/// One other member as the party HUD shows them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemberView {
    pub name: String,
    pub leader: bool,
    pub online: bool,
    pub health: f32,
    pub max_health: f32,
    pub absorption: f32,
    pub nearby: bool,
    /// `DndClass` value, 0 when offline or unknown.
    pub class: i32,
    pub uuid: u128,
    pub downed: bool,
    pub stable: bool,
    pub passes: i32,
    pub fails: i32,
}

fn put_float(data: &mut Compound, key: &str, v: f32) {
    data.insert(key.into(), Tag::Float(v.to_bits()));
}

fn float(data: &Compound, key: &str) -> f32 {
    match data.get(&key.into()) {
        Some(Tag::Float(bits)) => f32::from_bits(*bits),
        _ => 0.0,
    }
}

#[allow(clippy::ptr_arg)] // the codec signature is fixed
fn encode(view: &Vec<MemberView>) -> Result<Compound, AttachmentError> {
    let list = view
        .iter()
        .map(|m| {
            let mut d = Compound::new();
            nbt::put_string(&mut d, "name", &m.name);
            nbt::put_int(
                &mut d,
                "flags",
                i32::from(m.leader)
                    | i32::from(m.online) << 1
                    | i32::from(m.nearby) << 2
                    | i32::from(m.downed) << 3
                    | i32::from(m.stable) << 4,
            );
            put_float(&mut d, "health", m.health);
            put_float(&mut d, "max", m.max_health);
            put_float(&mut d, "absorption", m.absorption);
            nbt::put_int(&mut d, "class", m.class);
            nbt::put_string(&mut d, "uuid", &format!("{:032x}", m.uuid));
            nbt::put_int(&mut d, "passes", m.passes);
            nbt::put_int(&mut d, "fails", m.fails);
            Tag::Compound(d)
        })
        .collect();
    let mut data = Compound::new();
    data.insert("members".into(), Tag::List(list));
    Ok(data)
}

fn decode(data: &Compound) -> Result<Vec<MemberView>, AttachmentError> {
    let Some(Tag::List(list)) = data.get(&"members".into()) else {
        return Ok(Vec::new());
    };
    Ok(list
        .iter()
        .filter_map(|t| match t {
            Tag::Compound(d) => {
                let flags = nbt::int_or(d, "flags", 0);
                Some(MemberView {
                    name: nbt::string(d, "name").unwrap_or_default(),
                    leader: flags & 1 != 0,
                    online: flags & 2 != 0,
                    nearby: flags & 4 != 0,
                    downed: flags & 8 != 0,
                    stable: flags & 16 != 0,
                    health: float(d, "health"),
                    max_health: float(d, "max"),
                    absorption: float(d, "absorption"),
                    class: nbt::int_or(d, "class", 0),
                    uuid: nbt::string(d, "uuid")
                        .and_then(|s| u128::from_str_radix(&s, 16).ok())
                        .unwrap_or(0),
                    passes: nbt::int_or(d, "passes", 0),
                    fails: nbt::int_or(d, "fails", 0),
                })
            }
            _ => None,
        })
        .collect())
}

/// The other members of the player's party for the HUD (replaces Java's `party_hud` packet).
/// Synced to the owner; not saved state anyone relies on.
pub static PARTY_VIEW: AttachmentType<Vec<MemberView>> = AttachmentType {
    namespace: "dndclasses",
    name: "party_view",
    default: Vec::new,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

/// Builds every online member's HUD rows and stores those that changed.
pub fn sync_hud(host: &mut dyn ServerHost) {
    for player in util::players(host) {
        let (members, names) = with(host, |m| {
            let members = m
                .party(player.uuid())
                .map(|p| p.members().to_vec())
                .unwrap_or_default();
            let names: Vec<String> = members.iter().map(|u| m.name(*u)).collect();
            (members, names)
        });
        let mut view = Vec::new();
        for (i, uuid) in members.iter().enumerate() {
            if *uuid == player.uuid() || synergies::is_excluded(host, *uuid) {
                continue;
            }
            let member = host.player(*uuid);
            let living = member.and_then(|m| util::living(host, m));
            let downed_now = member.is_some() && downed::is_downed(host, *uuid);
            let (passes, fails) = if downed_now {
                downed::saves(host, *uuid)
            } else {
                (0, 0)
            };
            view.push(MemberView {
                name: names[i].clone(),
                leader: i == 0,
                online: member.is_some(),
                health: living.and_then(|l| l.health(host)).unwrap_or(0.0),
                max_health: living.and_then(|l| l.max_health(host)).unwrap_or(20.0),
                absorption: living.and_then(|l| l.absorption(host)).unwrap_or(0.0),
                nearby: member
                    .and_then(|m| distance_sq(host, m, player))
                    .is_some_and(|d| d <= SHARE_RADIUS * SHARE_RADIUS),
                class: member
                    .map(|_| {
                        CHARACTER
                            .get(host, Holder::Player(*uuid))
                            .unwrap_or_default()
                            .class
                            .value()
                    })
                    .unwrap_or(0),
                uuid: *uuid,
                downed: downed_now,
                stable: downed_now && downed::is_stable(host, *uuid),
                passes,
                fails,
            });
        }
        let last = PARTY_VIEW
            .get(host, Holder::Player(player.uuid()))
            .unwrap_or_default();
        if last != view {
            let _ = PARTY_VIEW.set(host, Holder::Player(player.uuid()), view);
        }
    }
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let hits = std::mem::take(&mut *PENDING_HITS.lock().unwrap_or_else(|e| e.into_inner()));
    for (victim, mob) in hits {
        if let Some(mob) = host.entity(mob) {
            synergies::record_hit(victim, mob);
        }
    }
    synergies::server_tick(host);
    if tick.is_multiple_of(20) {
        synergies::refresh_tank_hirelings(host);
    }
    if tick.is_multiple_of(HUD_SYNC_INTERVAL_TICKS) {
        sync_hud(host);
    }
}

/// Disconnect: drop the player's XP remainders.
pub fn forget(player: u128) {
    if let Some(rem) = XP_REMAINDER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_mut()
    {
        rem.retain(|(_, p), _| *p != player);
    }
}

pub fn reset() {
    *XP_REMAINDER.lock().unwrap_or_else(|e| e.into_inner()) = None;
    PENDING_HITS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clear();
    synergies::reset();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remainders_carry() {
        assert_eq!(split(3.4), (3, 3.4 - 3.0));
        let (w, l) = split(0.5);
        assert_eq!(w, 0);
        assert_eq!(split(l + 0.5).0, 1);
    }

    #[test]
    fn view_round_trips() {
        let view = vec![MemberView {
            name: "Bob".into(),
            leader: true,
            online: true,
            health: 12.5,
            max_health: 20.0,
            absorption: 4.0,
            nearby: true,
            class: 3,
            uuid: 0xABCDEF,
            downed: true,
            stable: false,
            passes: 2,
            fails: 1,
        }];
        assert_eq!(decode(&encode(&view).unwrap()).unwrap(), view);
    }
}
