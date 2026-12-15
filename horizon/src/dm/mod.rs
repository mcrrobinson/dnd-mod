//! Dungeon Master mode (Java `dm/`): who is running the session, and the toolkit they use.
//!
//! - DMs (`/dm on`) sit outside the game: no party XP or HUD slot, no raid or boss-fight participation,
//!   no bounty credit or reputation, quests ignore them, and mobs never target them.
//! - Granted players (`/dm grant`) may use the safe `/dm` subset without being ops.
//! - Veiled DMs (`/dm veil`) are hidden from non-DM players, untargetable and invulnerable.
//! - Live encounters spawned with `/dm encounter spawn`, by number.
//!
//! The Java keeps all of this in one world SavedData (`dndclasses_dm`). Here the three player flags are
//! player attachments (kept on death; DM mode and veil synced so the client can draw the DM HUD), and the
//! encounter records live in an overworld Level attachment, like the quest state.

pub mod command;
pub mod encounter;
pub mod freeze;
pub mod guard;
pub mod loot;
pub mod narration;
pub mod panel;
pub mod panel_client;
pub mod rollcall;
pub mod snbt;
pub mod wand;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, Holder, ServerHost, Tag,
};

use crate::core::nbt;
use crate::quest::util::{self, PlayerId};

fn encode(on: &bool) -> Result<Compound, AttachmentError> {
    let mut c = Compound::new();
    nbt::put_int(&mut c, "on", i32::from(*on));
    Ok(c)
}

fn decode(c: &Compound) -> Result<bool, AttachmentError> {
    Ok(nbt::int_or(c, "on", 0) != 0)
}

/// Whether the player is in DM mode (`/dm on`); saved with the player, kept on death and synced
/// so the client can draw the DM HUD.
pub static DM_MODE: AttachmentType<bool> = AttachmentType {
    namespace: "dndclasses",
    name: "dm_mode",
    default: || false,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

/// Whether the player is veiled (`/dm veil`).
pub static VEILED: AttachmentType<bool> = AttachmentType {
    namespace: "dndclasses",
    name: "dm_veiled",
    default: || false,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: true,
};

/// Whether a non-op may use the safe `/dm` subset (`/dm grant`).
pub static GRANTED: AttachmentType<bool> = AttachmentType {
    namespace: "dndclasses",
    name: "dm_granted",
    default: || false,
    codec: Some(AttachmentCodec { encode, decode }),
    copy_on_death: true,
    sync: false,
};

fn flag(host: &mut dyn ServerHost, kind: &'static AttachmentType<bool>, player: PlayerId) -> bool {
    kind.get_existing(host, Holder::Player(player))
        .ok()
        .flatten()
        .unwrap_or(false)
}

fn set_flag(
    host: &mut dyn ServerHost,
    kind: &'static AttachmentType<bool>,
    player: PlayerId,
    on: bool,
) -> bool {
    let was = flag(host, kind, player);
    let _ = kind.set(host, Holder::Player(player), on);
    was != on
}

/// Java `DungeonMaster.isDm`.
pub fn is_dm(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    flag(host, &DM_MODE, player)
}

/// Java `DungeonMaster.isVeiled`: a veiled DM is hidden from other players, untargetable and invulnerable.
pub fn is_veiled(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    flag(host, &VEILED, player)
}

/// Java `DungeonMaster.isGranted`.
pub fn is_granted(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    flag(host, &GRANTED, player)
}

/// Turns DM mode on or off. Turning it off also lifts the veil.
pub fn set_dm(host: &mut dyn ServerHost, player: PlayerId, on: bool) -> bool {
    let mut changed = set_flag(host, &DM_MODE, player, on);
    if !on {
        changed |= set_flag(host, &VEILED, player, false);
    }
    changed
}

/// Veils or unveils a player; veiling also turns DM mode on.
pub fn set_veiled(host: &mut dyn ServerHost, player: PlayerId, on: bool) -> bool {
    let changed = set_flag(host, &VEILED, player, on);
    if on {
        set_flag(host, &DM_MODE, player, true);
    }
    changed
}

pub fn set_granted(host: &mut dyn ServerHost, player: PlayerId, on: bool) -> bool {
    set_flag(host, &GRANTED, player, on)
}

/// Contract for whoever owns `living_incoming_damage`: frozen creatures and veiled DMs take no damage.
pub fn blocks_damage(host: &mut dyn ServerHost, entity: mod_api::EntityRef) -> bool {
    if freeze::is_frozen(host, entity) {
        return true;
    }
    entity
        .known_uuid(host)
        .filter(|u| host.player(*u).is_some())
        .is_some_and(|u| is_veiled(host, u))
}

/// Contract for whoever owns attack / use / break hooks: a frozen player's swings and clicks are cancelled.
pub fn blocks_interaction(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    host.player(player)
        .is_some_and(|p| freeze::is_frozen(host, p.entity()))
}

/// `living_change_target` (Java `ActiveTargetGoalMixin`): mobs never target a DM.
pub fn untargetable_entity(host: &dyn mod_api::Host, entity: mod_api::EntityRef) -> bool {
    crate::classes::common::player_uuid_of(host, entity).is_some_and(guard::is_dm)
}

/// Contract for mob targeting (Java `ActiveTargetGoalMixin`): mobs never target a DM.
pub fn untargetable(host: &mut dyn ServerHost, player: PlayerId) -> bool {
    is_dm(host, player)
}

// ------------------------------------------------------------------ veil

/// Java `DmVeil.apply`: a veiled DM may fly, takes no damage and makes no sound; unveiled, the
/// abilities go back to what the game mode gives (creative keeps flight, survival loses it).
/// TODO(horizon-api): hiding the veiled player from non-DM clients needs an entity-tracking filter
/// (Java `DmEntityTrackerMixin`).
pub fn apply_veil(host: &mut dyn ServerHost, player: PlayerId) {
    let veiled = is_veiled(host, player);
    let Some(p) = host.player(player) else { return };
    if let Some(mut abilities) = p.abilities(host) {
        let (creative, spectator) = match p.game_mode(host) {
            Some(mod_api::GameMode::Creative) => (true, false),
            Some(mod_api::GameMode::Spectator) => (false, true),
            _ => (false, false),
        };
        let wanted_fly = veiled || creative || spectator;
        let wanted_invulnerable = veiled || creative || spectator;
        if abilities.may_fly != wanted_fly || abilities.invulnerable != wanted_invulnerable {
            abilities.may_fly = wanted_fly;
            abilities.invulnerable = wanted_invulnerable;
            if !wanted_fly {
                abilities.flying = false;
            }
            p.set_abilities(host, abilities);
        }
    }
    let entity = p.entity();
    if entity.is_silent(host) != Some(veiled) {
        entity.set_silent(host, veiled);
    }
    // Falling while veiled (invulnerable) mustn't land as fall damage once the veil lifts.
    entity.set_fall_distance(host, 0.0);
}

/// DM mode is kept, so a DM who logs back in is reminded they're still in it.
pub fn on_login(host: &mut dyn ServerHost, player: PlayerId) {
    apply_veil(host, player);
    if is_dm(host, player) {
        use crate::quest::util::{Color, TextExt, lit};
        let line = if is_veiled(host, player) {
            "You are still the Dungeon Master (veiled): mobs ignore you. /dm off to play."
        } else {
            "You are still the Dungeon Master: mobs ignore you. /dm off to play."
        };
        crate::quest::host::tell(host, player, lit(line).color(Color::Gold));
    }
}

// ------------------------------------------------------------------ live encounters

/// One spawned encounter: which file it came from and where, for `/dm encounter list`.
#[derive(Clone, Debug, PartialEq)]
pub struct EncounterRecord {
    pub number: i32,
    pub encounter: String,
    pub name: String,
    pub dimension: String,
    pub pos: [i32; 3],
    pub entities: Vec<PlayerId>,
}

#[derive(Debug, Default, PartialEq)]
pub struct DmState {
    pub encounters: Vec<EncounterRecord>,
    next_encounter: i32,
    dirty: bool,
}

impl DmState {
    pub fn next_encounter_number(&mut self) -> i32 {
        let n = self.next_encounter.max(1);
        self.next_encounter = n + 1;
        self.dirty = true;
        n
    }

    pub fn add(&mut self, record: EncounterRecord) {
        self.encounters.retain(|r| r.number != record.number);
        self.encounters.push(record);
        self.dirty = true;
    }

    pub fn remove(&mut self, number: i32) -> Option<EncounterRecord> {
        let i = self.encounters.iter().position(|r| r.number == number)?;
        self.dirty = true;
        Some(self.encounters.remove(i))
    }

    pub fn clear(&mut self) {
        self.encounters.clear();
        self.dirty = true;
    }

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        nbt::put_int(&mut c, "NextEncounter", self.next_encounter.max(1));
        let list = self
            .encounters
            .iter()
            .map(|r| {
                let mut t = Compound::new();
                nbt::put_int(&mut t, "Number", r.number);
                nbt::put_string(&mut t, "Encounter", &r.encounter);
                nbt::put_string(&mut t, "Name", &r.name);
                nbt::put_string(&mut t, "Dimension", &r.dimension);
                t.insert("Pos".into(), Tag::IntArray(r.pos.to_vec()));
                let uuids = r
                    .entities
                    .iter()
                    .map(|u| Tag::String(util::uuid_string(*u).as_str().into()))
                    .collect();
                t.insert("Entities".into(), Tag::List(uuids));
                Tag::Compound(t)
            })
            .collect();
        c.insert("Encounters".into(), Tag::List(list));
        c
    }

    pub fn from_nbt(c: &Compound) -> Self {
        let mut state = Self {
            next_encounter: nbt::int_or(c, "NextEncounter", 1).max(1),
            ..Self::default()
        };
        if let Some(Tag::List(list)) = c.get(&"Encounters".into()) {
            for t in list {
                let Tag::Compound(t) = t else { continue };
                let (Some(encounter), Some(dimension)) =
                    (nbt::string(t, "Encounter"), nbt::string(t, "Dimension"))
                else {
                    continue;
                };
                let pos = match t.get(&"Pos".into()) {
                    Some(Tag::IntArray(p)) if p.len() == 3 => [p[0], p[1], p[2]],
                    _ => [0, 0, 0],
                };
                let entities = match t.get(&"Entities".into()) {
                    Some(Tag::List(l)) => l
                        .iter()
                        .filter_map(|e| match e {
                            Tag::String(s) => util::parse_uuid(&s.to_string_lossy()),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                state.encounters.push(EncounterRecord {
                    number: nbt::int_or(t, "Number", 0),
                    encounter,
                    name: nbt::string(t, "Name").unwrap_or_default(),
                    dimension,
                    pos,
                    entities,
                });
            }
        }
        state
    }
}

static STATE: Mutex<Option<DmState>> = Mutex::new(None);
static LOADED: AtomicBool = AtomicBool::new(false);

pub fn with_state<R>(f: impl FnOnce(&mut DmState) -> R) -> R {
    let mut guard = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(DmState::default))
}

fn encode_c(c: &Compound) -> Result<Compound, AttachmentError> {
    Ok(c.clone())
}

fn decode_c(c: &Compound) -> Result<Compound, AttachmentError> {
    Ok(c.clone())
}

// TODO(horizon-api): no world SavedData; saved as an overworld Level attachment (see quest::SAVED).
pub static SAVED: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "dm",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: encode_c,
        decode: decode_c,
    }),
    copy_on_death: false,
    sync: false,
};

/// The overworld's level tick: load once, then save when changed.
pub fn overworld_tick(host: &mut dyn ServerHost) {
    if !LOADED.swap(true, Ordering::Relaxed) {
        let saved = SAVED.get(host, Holder::Level).unwrap_or_default();
        *STATE.lock().unwrap_or_else(|e| e.into_inner()) = Some(DmState::from_nbt(&saved));
        return;
    }
    let snapshot = with_state(|s| {
        if !s.dirty {
            return None;
        }
        s.dirty = false;
        Some(s.to_nbt())
    });
    if let Some(snapshot) = snapshot {
        let _ = SAVED.set(host, Holder::Level, snapshot);
    }
}

pub fn server_stopped() {
    guard::clear();
    rollcall::server_stopped();
    LOADED.store(false, Ordering::Relaxed);
    *STATE.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    guard::refresh(host);
    freeze::tick(host, tick);
    rollcall::tick(host, tick);
    if tick.is_multiple_of(20) {
        // Game mode changes reset abilities and silence; put the veil's back.
        for p in host.players().server_players() {
            if is_veiled(host, p.uuid()) {
                apply_veil(host, p.uuid());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_round_trips() {
        let mut s = DmState::default();
        assert_eq!(s.next_encounter_number(), 1);
        assert_eq!(s.next_encounter_number(), 2);
        s.add(EncounterRecord {
            number: 2,
            encounter: "dndclasses:owlbear_den".into(),
            name: "Owlbear Den".into(),
            dimension: "minecraft:overworld".into(),
            pos: [1, 64, -3],
            entities: vec![0x1234_5678_9abc_def0_1234_5678_9abc_def0],
        });
        let back = DmState::from_nbt(&s.to_nbt());
        assert_eq!(back.encounters, s.encounters);
        assert_eq!(back.next_encounter, 3);
        let mut back = back;
        assert!(back.remove(2).is_some());
        assert!(back.remove(2).is_none());
    }
}
