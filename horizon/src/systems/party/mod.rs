//! Parties (Java `classes/Party/`): `/party`, no friendly fire, shared XP, role synergies and
//! the party HUD.
//!
//! The registry ([`Manager`], Java `PartyManager`) lives in memory and is saved with the world in
//! the level attachment [`PARTIES`]; invites only live in memory and expire.

pub mod command;
pub mod events;
pub mod synergies;

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, PlayerRef, Registrar,
    ServerHost, Tag,
};

use crate::core::nbt;

use super::util;

/// `PartyManager.MAX_PARTY_SIZE`.
pub const MAX_PARTY_SIZE: usize = 8;
/// `PartyManager.INVITE_TIMEOUT_TICKS`.
pub const INVITE_TIMEOUT_TICKS: u64 = 20 * 60;
/// `PartyManager.SHARE_RADIUS`: XP sharing and synergy range, in blocks.
pub const SHARE_RADIUS: f64 = 48.0;

// ---- Registry ----

/// A group of players. The first member is the leader; if the leader leaves, the next member in
/// join order takes over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Party {
    members: Vec<u128>,
}

impl Party {
    pub fn leader(&self) -> u128 {
        self.members[0]
    }
    pub fn is_leader(&self, player: u128) -> bool {
        self.members.first() == Some(&player)
    }
    pub fn members(&self) -> &[u128] {
        &self.members
    }
    pub fn contains(&self, player: u128) -> bool {
        self.members.contains(&player)
    }
    pub fn size(&self) -> usize {
        self.members.len()
    }
}

/// The server's parties, names and invites (Java `PartyManager`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Manager {
    parties: Vec<Party>,
    names: HashMap<u128, String>,
    /// invitee -> (inviter, expiry tick), oldest first.
    invites: HashMap<u128, Vec<(u128, u64)>>,
    dirty: bool,
}

/// The first eight hex digits of a UUID, Java's `uuid.toString().substring(0, 8)`.
pub fn short_uuid(uuid: u128) -> String {
    format!("{uuid:032x}")[..8].to_owned()
}

impl Manager {
    pub fn party(&self, player: u128) -> Option<&Party> {
        self.parties.iter().find(|p| p.contains(player))
    }

    fn party_index(&self, player: u128) -> Option<usize> {
        self.parties.iter().position(|p| p.contains(player))
    }

    pub fn name(&self, player: u128) -> String {
        self.names
            .get(&player)
            .cloned()
            .unwrap_or_else(|| short_uuid(player))
    }

    pub fn remember_name(&mut self, player: u128, name: &str) {
        if self.party(player).is_some() && self.names.get(&player).map(String::as_str) != Some(name)
        {
            self.names.insert(player, name.to_owned());
            self.dirty = true;
        }
    }

    pub fn create(&mut self, leader: u128, name: &str) -> &Party {
        self.parties.push(Party {
            members: vec![leader],
        });
        self.names.insert(leader, name.to_owned());
        self.invites.remove(&leader);
        self.dirty = true;
        self.parties.last().expect("just pushed")
    }

    /// Adds the player to the party led by (or containing) `member`.
    pub fn join(&mut self, member: u128, player: u128, name: &str) {
        let Some(i) = self.party_index(member) else {
            return;
        };
        if !self.parties[i].contains(player) {
            self.parties[i].members.push(player);
        }
        self.names.insert(player, name.to_owned());
        self.invites.remove(&player);
        self.dirty = true;
    }

    /// Removes the player from their party; empty parties are disbanded. Returns the old party as
    /// it is after the leave.
    pub fn leave(&mut self, player: u128) -> Option<Party> {
        let i = self.party_index(player)?;
        self.parties[i].members.retain(|m| *m != player);
        let left = self.parties[i].clone();
        if left.members.is_empty() {
            self.parties.remove(i);
        }
        self.names.remove(&player);
        self.dirty = true;
        Some(left)
    }

    pub fn invite(&mut self, inviter: u128, invitee: u128, now: u64) {
        let pending = self.invites.entry(invitee).or_default();
        pending.retain(|(i, _)| *i != inviter);
        pending.push((inviter, now + INVITE_TIMEOUT_TICKS));
    }

    /// Inviters with a live invite for this player, oldest first. Drops expired invites and those
    /// whose inviter has since left their party.
    pub fn pending_invites(&mut self, invitee: u128, now: u64) -> Vec<u128> {
        let Some(mut pending) = self.invites.remove(&invitee) else {
            return Vec::new();
        };
        pending.retain(|(inviter, until)| *until >= now && self.party(*inviter).is_some());
        let result = pending.iter().map(|(i, _)| *i).collect();
        if !pending.is_empty() {
            self.invites.insert(invitee, pending);
        }
        result
    }

    pub fn remove_invite(&mut self, invitee: u128, inviter: u128) {
        if let Some(pending) = self.invites.get_mut(&invitee) {
            pending.retain(|(i, _)| *i != inviter);
        }
    }

    /// On disconnect: drops the player's own invites and every expired one.
    pub fn forget_invites(&mut self, player: u128, now: u64) {
        self.invites.remove(&player);
        for pending in self.invites.values_mut() {
            pending.retain(|(_, until)| *until >= now);
        }
        self.invites.retain(|_, p| !p.is_empty());
    }

    fn to_nbt(&self) -> Compound {
        let parties = self
            .parties
            .iter()
            .map(|party| {
                let members = party
                    .members
                    .iter()
                    .map(|uuid| {
                        let mut member = Compound::new();
                        member.insert("Id".into(), Tag::IntArray(uuid_ints(*uuid).to_vec()));
                        nbt::put_string(&mut member, "Name", &self.name(*uuid));
                        Tag::Compound(member)
                    })
                    .collect();
                let mut data = Compound::new();
                data.insert("Members".into(), Tag::List(members));
                Tag::Compound(data)
            })
            .collect();
        let mut data = Compound::new();
        data.insert("Parties".into(), Tag::List(parties));
        data
    }

    fn from_nbt(data: &Compound) -> Self {
        let mut manager = Manager::default();
        let Some(Tag::List(parties)) = data.get(&"Parties".into()) else {
            return manager;
        };
        for party in parties {
            let Tag::Compound(party) = party else {
                continue;
            };
            let Some(Tag::List(members)) = party.get(&"Members".into()) else {
                continue;
            };
            let mut built = Party::default();
            for member in members {
                let Tag::Compound(member) = member else {
                    continue;
                };
                let Some(Tag::IntArray(ints)) = member.get(&"Id".into()) else {
                    continue;
                };
                let Some(uuid) = uuid_from_ints(ints) else {
                    continue;
                };
                if manager.party(uuid).is_some() || built.contains(uuid) {
                    continue;
                }
                built.members.push(uuid);
                manager
                    .names
                    .insert(uuid, nbt::string(member, "Name").unwrap_or_default());
            }
            if !built.members.is_empty() {
                manager.parties.push(built);
            }
        }
        manager
    }
}

/// Java `NbtHelper.fromUuid`: most significant int first.
fn uuid_ints(uuid: u128) -> [i32; 4] {
    [
        (uuid >> 96) as i32,
        (uuid >> 64) as i32,
        (uuid >> 32) as i32,
        uuid as i32,
    ]
}

fn uuid_from_ints(ints: &[i32]) -> Option<u128> {
    let [a, b, c, d] = ints else { return None };
    Some(
        ((*a as u32 as u128) << 96)
            | ((*b as u32 as u128) << 64)
            | ((*c as u32 as u128) << 32)
            | (*d as u32 as u128),
    )
}

// ---- Saved state ----

fn encode(m: &Manager) -> Result<Compound, AttachmentError> {
    Ok(m.to_nbt())
}

fn decode(data: &Compound) -> Result<Manager, AttachmentError> {
    Ok(Manager::from_nbt(data))
}

/// The parties, saved with the world (Java `dndclasses_parties` persistent state).
pub static PARTIES: AttachmentType<Manager> = AttachmentType {
    namespace: "dndclasses",
    name: "parties",
    default: Manager::default,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: false,
    sync: false,
};

static STATE: Mutex<Option<Manager>> = Mutex::new(None);
static NOW: AtomicU64 = AtomicU64::new(0);

/// An online player as the damage hooks see them: they get only entity ids and no server host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlayerInfo {
    pub uuid: u128,
    /// Primary role, `None` with no class.
    pub role: Option<crate::systems::class_info::PartyRole>,
    /// Can give and take synergies: not a DM, not Downed.
    pub active: bool,
}

/// Player entity id -> [`PlayerInfo`], refreshed every tick.
static PLAYER_IDS: Mutex<Option<HashMap<u32, PlayerInfo>>> = Mutex::new(None);

/// The current server tick, as the party code last saw it.
pub fn now() -> u64 {
    NOW.load(Ordering::Relaxed)
}

/// Runs `f` on the loaded registry (loading it from the world on first use).
pub fn with<R>(host: &mut dyn ServerHost, f: impl FnOnce(&mut Manager) -> R) -> R {
    let loaded = STATE.lock().unwrap_or_else(|e| e.into_inner()).is_some();
    if !loaded {
        let saved = PARTIES.get(host, Holder::Level).unwrap_or_default();
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if state.is_none() {
            *state = Some(saved);
        }
    }
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(state.as_mut().expect("loaded above"))
}

/// The registry without a host, when it has been loaded (damage hooks). `None` before the
/// first tick of a world.
pub fn with_loaded<R>(f: impl FnOnce(&Manager) -> R) -> Option<R> {
    STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .map(f)
}

/// The online player with this entity id, as of this tick.
pub fn player_by_entity(id: u32) -> Option<PlayerInfo> {
    PLAYER_IDS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
        .and_then(|m| m.get(&id).copied())
}

// ---- Contract ----

/// Every member of the player's party, the leader first; empty with no party (Java
/// `PartyManager.getParty(...).getMembers()`).
pub fn members(host: &mut dyn ServerHost, player: u128) -> Vec<u128> {
    with(host, |m| {
        m.party(player)
            .map(|p| p.members.clone())
            .unwrap_or_default()
    })
}

/// [`members`] without a host (for callers holding only `&dyn Host`); empty before the world's
/// parties are loaded.
pub fn members_loaded(player: u128) -> Vec<u128> {
    with_loaded(|m| {
        m.party(player)
            .map(|p| p.members.clone())
            .unwrap_or_default()
    })
    .unwrap_or_default()
}

/// The party's leader, if the player is in one.
pub fn leader(host: &mut dyn ServerHost, player: u128) -> Option<u128> {
    members(host, player).first().copied()
}

/// Whether both players are in the same party (and not the same player) (Java
/// `PartyManager.areInSameParty`).
pub fn same_party(host: &mut dyn ServerHost, a: u128, b: u128) -> bool {
    a != b && members(host, a).contains(&b)
}

/// The online members of the player's party, leader first.
pub fn online_members(host: &mut dyn ServerHost, player: u128) -> Vec<PlayerRef> {
    members(host, player)
        .into_iter()
        .filter_map(|m| host.player(m))
        .collect()
}

/// Squared distance between two players in the same dimension, or `None` across dimensions.
pub fn distance_sq(host: &dyn ServerHost, a: PlayerRef, b: PlayerRef) -> Option<f64> {
    if a.dimension(host)? != b.dimension(host)? {
        return None;
    }
    let pa = a.entity().position(host)?;
    let pb = b.entity().position(host)?;
    Some((0..3).map(|i| (pa[i] - pb[i]).powi(2)).sum())
}

/// Online party members (excluding the player) in the same dimension, alive, not spectating and
/// within `radius` blocks (Java `PartyManager.nearbyMembers`).
pub fn nearby_members(host: &mut dyn ServerHost, player: PlayerRef, radius: f64) -> Vec<PlayerRef> {
    let radius_sq = radius * radius;
    online_members(host, player.uuid())
        .into_iter()
        .filter(|m| {
            m.uuid() != player.uuid()
                && util::living(host, *m)
                    .and_then(|l| l.alive(host))
                    .unwrap_or(false)
                && !m.is_spectator(host).unwrap_or(false)
                && distance_sq(host, *m, player).is_some_and(|d| d <= radius_sq)
        })
        .collect()
}

/// Tells every online member of a party.
pub fn broadcast(host: &mut dyn ServerHost, party: &Party, line: mod_api::Text) {
    for m in party.members.clone() {
        if let Some(p) = host.player(m) {
            util::tell(host, p, line.clone());
        }
    }
}

// ---- Wiring ----

pub fn register(r: &mut dyn Registrar) {
    command::register();
    let _ = r;
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    NOW.store(tick, Ordering::Relaxed);
    let ids = util::players(host)
        .into_iter()
        .map(|p| {
            let info = PlayerInfo {
                uuid: p.uuid(),
                role: synergies::role_of(host, p.uuid()),
                active: synergies::active(host, p.uuid()),
            };
            (p.entity().id(), info)
        })
        .collect();
    *PLAYER_IDS.lock().unwrap_or_else(|e| e.into_inner()) = Some(ids);
    let dirty = with(host, |m| std::mem::take(&mut m.dirty).then(|| m.clone()));
    if let Some(saved) = dirty {
        let _ = PARTIES.set(host, Holder::Level, saved);
    }
    events::server_tick(host, tick);
}

pub fn on_join(host: &mut dyn ServerHost, uuid: u128) {
    let Some(player) = host.player(uuid) else {
        return;
    };
    let name = util::name(host, player);
    with(host, |m| m.remember_name(uuid, &name));
}

pub fn on_logout(host: &mut dyn ServerHost, uuid: u128) {
    let now = now();
    with(host, |m| m.forget_invites(uuid, now));
    events::forget(uuid);
}

/// The world closed: drop the in-memory registry so the next world loads its own.
pub fn on_server_stopped() {
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *PLAYER_IDS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    events::reset();
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u128 = 0x1111_2222_3333_4444_5555_6666_7777_8888;
    const B: u128 = 2;
    const C: u128 = 3;

    #[test]
    fn leader_hands_over_and_empty_parties_disband() {
        let mut m = Manager::default();
        m.create(A, "a");
        m.join(A, B, "b");
        assert!(m.party(B).unwrap().is_leader(A));
        let left = m.leave(A).unwrap();
        assert_eq!(left.leader(), B);
        assert!(m.party(A).is_none());
        m.leave(B);
        assert!(m.parties.is_empty());
    }

    #[test]
    fn invites_expire_and_need_a_party() {
        let mut m = Manager::default();
        m.create(A, "a");
        m.invite(A, B, 100);
        assert_eq!(m.pending_invites(B, 100 + INVITE_TIMEOUT_TICKS), vec![A]);
        assert!(m.pending_invites(B, 101 + INVITE_TIMEOUT_TICKS).is_empty());
        m.invite(A, C, 0);
        m.leave(A);
        assert!(m.pending_invites(C, 1).is_empty());
    }

    #[test]
    fn nbt_round_trip_and_names() {
        let mut m = Manager::default();
        m.create(A, "Alice");
        m.join(A, B, "Bob");
        m.dirty = false;
        let back = Manager::from_nbt(&m.to_nbt());
        assert_eq!(back.parties, m.parties);
        assert_eq!(back.name(B), "Bob");
        assert_eq!(short_uuid(A), "11112222");
        assert_eq!(uuid_from_ints(&uuid_ints(A)), Some(A));
    }
}
