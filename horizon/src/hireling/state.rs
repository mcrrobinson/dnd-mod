//! What a hireling knows about itself (Java `HirelingEntity` tracked data and NBT), saved as an entity
//! attachment; the server-wide list of hired hirelings (Java `HirelingRegistry`), saved with the overworld; and
//! gold in a player's inventory (Java `HirelingWages.count/take/giveNuggets`).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, Compound, GameMode, Holder, Identifier,
    ItemStack, PlayerRef, ServerHost, Tag,
};

use super::model::{Race, Role, value_of};
use crate::core::nbt;
use crate::dungeon::ward::{tag_uuid, uuid_tag};

pub const START_LOYALTY: i32 = 50;
pub const TORCH_STOCK: i32 = 16;

/// One hireling (Java `HirelingEntity` fields; NBT keys as the Java's).
#[derive(Clone, Debug, PartialEq)]
pub struct Hireling {
    pub role: Role,
    pub race: Race,
    pub variant: i32,
    pub name: String,
    pub for_hire: bool,
    pub waiting: bool,
    pub knocked_out: bool,
    pub departing: bool,
    pub owner: Option<u128>,
    pub purse: i32,
    pub loyalty: i32,
    pub paid_through: i64,
    pub unpaid_streak: i32,
    pub sworn: bool,
    pub post: Option<[i32; 3]>,
    pub knocked_out_ticks: i32,
    pub owner_away_all_knockout: bool,
    pub kill_loyalty: i32,
    pub kill_loyalty_day: i64,
    pub roster_inn: Option<u128>,
    pub roster_day: i64,
    pub roster_spot: Option<[i32; 3]>,
    pub depart_ticks: i32,
    pub depart_to: Option<[f64; 3]>,
    pub generation: i32,
    pub leave_when_up: bool,
    pub ability_cooldown: i32,
    pub torches: i32,
}

impl Default for Hireling {
    fn default() -> Self {
        Self {
            role: Role::Tank,
            race: Race::Human,
            variant: 0,
            name: String::new(),
            for_hire: true,
            waiting: false,
            knocked_out: false,
            departing: false,
            owner: None,
            purse: 0,
            loyalty: START_LOYALTY,
            paid_through: 0,
            unpaid_streak: 0,
            sworn: false,
            post: None,
            knocked_out_ticks: 0,
            owner_away_all_knockout: false,
            kill_loyalty: 0,
            kill_loyalty_day: -1,
            roster_inn: None,
            roster_day: -1,
            roster_spot: None,
            depart_ticks: 0,
            depart_to: None,
            generation: 0,
            leave_when_up: false,
            ability_cooldown: 0,
            torches: TORCH_STOCK,
        }
    }
}

impl Hireling {
    pub fn is_set_up(&self) -> bool {
        !self.name.is_empty()
    }

    pub fn is_hired(&self) -> bool {
        self.owner.is_some() && !self.for_hire && !self.departing
    }

    /// Hired, conscious and not leaving: fights, follows and uses its ability.
    pub fn is_active(&self) -> bool {
        self.is_hired() && !self.knocked_out
    }

    pub fn is_devoted(&self) -> bool {
        self.loyalty >= DEVOTED_LOYALTY
    }

    pub fn devoted_bonus(&self) -> f32 {
        if self.is_devoted() {
            DEVOTED_BONUS
        } else {
            1.0
        }
    }

    pub fn first_name(&self) -> &str {
        super::model::first_name(&self.name)
    }

    pub fn display_name(&self) -> mod_api::Text {
        crate::quest::util::lit(format!("{}, ", self.name))
            .append(crate::quest::util::tr(self.role.title_key(), vec![]))
    }
}

pub const DEVOTED_LOYALTY: i32 = 80;
pub const DEVOTED_BONUS: f32 = 1.10;

fn put_pos(c: &mut Compound, key: &str, p: Option<[i32; 3]>) {
    if let Some(p) = p {
        c.insert(key.into(), Tag::IntArray(p.to_vec()));
    }
}

fn get_pos(c: &Compound, key: &str) -> Option<[i32; 3]> {
    match c.get(&key.into()) {
        Some(Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
        _ => None,
    }
}

fn long(c: &Compound, key: &str, default: i64) -> i64 {
    crate::dungeon::state::long(c, key, default)
}

fn flag(c: &Compound, key: &str, default: bool) -> bool {
    nbt::int(c, key).map_or(default, |v| v != 0)
}

pub fn encode(h: &Hireling) -> Compound {
    let mut c = Compound::new();
    nbt::put_int(&mut c, "Role", h.role.ordinal() as i32);
    nbt::put_int(&mut c, "Race", h.race.ordinal() as i32);
    nbt::put_int(&mut c, "Variant", h.variant);
    nbt::put_string(&mut c, "HirelingName", &h.name);
    for (k, v) in [
        ("ForHire", h.for_hire),
        ("Waiting", h.waiting),
        ("KnockedOut", h.knocked_out),
        ("Departing", h.departing),
        ("Sworn", h.sworn),
        ("OwnerAway", h.owner_away_all_knockout),
        ("LeaveWhenUp", h.leave_when_up),
    ] {
        c.insert(k.into(), Tag::Byte(i8::from(v)));
    }
    if let Some(o) = h.owner {
        c.insert("Owner".into(), uuid_tag(o));
    }
    if let Some(o) = h.roster_inn {
        c.insert("RosterInn".into(), uuid_tag(o));
    }
    for (k, v) in [
        ("Purse", h.purse),
        ("Loyalty", h.loyalty),
        ("UnpaidStreak", h.unpaid_streak),
        ("KnockedOutTicks", h.knocked_out_ticks),
        ("KillLoyalty", h.kill_loyalty),
        ("DepartTicks", h.depart_ticks),
        ("Generation", h.generation),
        ("AbilityCooldown", h.ability_cooldown),
        ("Torches", h.torches),
    ] {
        nbt::put_int(&mut c, k, v);
    }
    for (k, v) in [
        ("PaidThrough", h.paid_through),
        ("KillLoyaltyDay", h.kill_loyalty_day),
        ("RosterDay", h.roster_day),
    ] {
        c.insert(k.into(), Tag::Long(v));
    }
    put_pos(&mut c, "Post", h.post);
    put_pos(&mut c, "RosterSpot", h.roster_spot);
    if let Some(d) = h.depart_to {
        c.insert(
            "DepartTo".into(),
            Tag::List(d.iter().map(|v| Tag::Double(v.to_bits())).collect()),
        );
    }
    c
}

pub fn decode(c: &Compound) -> Hireling {
    let d = Hireling::default();
    Hireling {
        role: Role::by_ordinal(nbt::int_or(c, "Role", 0)),
        race: Race::by_ordinal(nbt::int_or(c, "Race", 0)),
        variant: nbt::int_or(c, "Variant", 0),
        name: nbt::string(c, "HirelingName").unwrap_or_default(),
        for_hire: flag(c, "ForHire", true),
        waiting: flag(c, "Waiting", false),
        knocked_out: flag(c, "KnockedOut", false),
        departing: flag(c, "Departing", false),
        owner: c.get(&"Owner".into()).and_then(tag_uuid),
        purse: nbt::int_or(c, "Purse", 0),
        loyalty: nbt::int_or(c, "Loyalty", d.loyalty),
        paid_through: long(c, "PaidThrough", 0),
        unpaid_streak: nbt::int_or(c, "UnpaidStreak", 0),
        sworn: flag(c, "Sworn", false),
        post: get_pos(c, "Post"),
        knocked_out_ticks: nbt::int_or(c, "KnockedOutTicks", 0),
        owner_away_all_knockout: flag(c, "OwnerAway", false),
        kill_loyalty: nbt::int_or(c, "KillLoyalty", 0),
        kill_loyalty_day: long(c, "KillLoyaltyDay", -1),
        roster_inn: c.get(&"RosterInn".into()).and_then(tag_uuid),
        roster_day: long(c, "RosterDay", -1),
        roster_spot: get_pos(c, "RosterSpot"),
        depart_ticks: nbt::int_or(c, "DepartTicks", 0),
        depart_to: match c.get(&"DepartTo".into()) {
            Some(Tag::List(l)) if l.len() == 3 => {
                let v: Vec<f64> = l
                    .iter()
                    .map(|t| {
                        if let Tag::Double(b) = t {
                            f64::from_bits(*b)
                        } else {
                            0.0
                        }
                    })
                    .collect();
                Some([v[0], v[1], v[2]])
            }
            _ => None,
        },
        generation: nbt::int_or(c, "Generation", 0),
        leave_when_up: flag(c, "LeaveWhenUp", false),
        ability_cooldown: nbt::int_or(c, "AbilityCooldown", 0),
        torches: nbt::int_or(c, "Torches", TORCH_STOCK),
    }
}

/// The hireling's state on the entity, synced so the renderer and HUD can read role, race, skin and flags.
pub static HIRELING: AttachmentType<Hireling> = AttachmentType {
    namespace: "dndclasses",
    name: "hireling",
    default: Hireling::default,
    codec: Some(AttachmentCodec {
        encode: |h| Ok(encode(h)),
        decode: |c| Ok(decode(c)),
    }),
    copy_on_death: false,
    sync: true,
};

// ---- The registry ----

/// One hired hireling in its owner's list (Java `HirelingRegistry.Record`).
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub uuid: u128,
    pub dimension: String,
    pub pos: [i32; 3],
    pub waiting: bool,
    pub generation: i32,
    /// Display name, kept for the list while it isn't loaded.
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registry {
    pub by_owner: BTreeMap<u128, Vec<Record>>,
    /// The day each owner last joined: days before it were offline days, which cost no wages.
    pub join_day: BTreeMap<u128, i64>,
    dirty: bool,
}

impl Registry {
    pub fn of(&self, owner: u128) -> &[Record] {
        self.by_owner.get(&owner).map_or(&[], |v| v.as_slice())
    }

    pub fn find(&self, owner: u128, hireling: u128) -> Option<&Record> {
        self.of(owner).iter().find(|r| r.uuid == hireling)
    }

    pub fn add(&mut self, owner: u128, record: Record) {
        self.by_owner.entry(owner).or_default().push(record);
        self.dirty = true;
    }

    pub fn remove(&mut self, owner: u128, hireling: u128) {
        if let Some(list) = self.by_owner.get_mut(&owner) {
            let before = list.len();
            list.retain(|r| r.uuid != hireling);
            if list.is_empty() {
                self.by_owner.remove(&owner);
            }
            self.dirty |= before != self.of(owner).len();
        }
    }

    pub fn update(&mut self, owner: u128, record: Record) {
        if let Some(r) = self
            .by_owner
            .get_mut(&owner)
            .and_then(|l| l.iter_mut().find(|r| r.uuid == record.uuid))
            && *r != record
        {
            *r = record;
            self.dirty = true;
        }
    }

    pub fn owner_of(&self, hireling: u128) -> Option<u128> {
        self.by_owner
            .iter()
            .find(|(_, l)| l.iter().any(|r| r.uuid == hireling))
            .map(|(o, _)| *o)
    }

    pub fn join_day(&self, owner: u128) -> i64 {
        self.join_day.get(&owner).copied().unwrap_or(i64::MIN)
    }

    pub fn set_join_day(&mut self, owner: u128, day: i64) {
        self.join_day.insert(owner, day);
        self.dirty = true;
    }

    pub fn to_nbt(&self) -> Compound {
        let mut c = Compound::new();
        let owners = self
            .by_owner
            .iter()
            .map(|(owner, list)| {
                let mut o = Compound::new();
                o.insert("owner".into(), uuid_tag(*owner));
                let records = list
                    .iter()
                    .map(|r| {
                        let mut n = Compound::new();
                        n.insert("uuid".into(), uuid_tag(r.uuid));
                        nbt::put_string(&mut n, "dimension", &r.dimension);
                        n.insert("pos".into(), Tag::IntArray(r.pos.to_vec()));
                        n.insert("waiting".into(), Tag::Byte(i8::from(r.waiting)));
                        nbt::put_int(&mut n, "generation", r.generation);
                        nbt::put_string(&mut n, "name", &r.name);
                        Tag::Compound(n)
                    })
                    .collect();
                o.insert("hirelings".into(), Tag::List(records));
                Tag::Compound(o)
            })
            .collect();
        c.insert("owners".into(), Tag::List(owners));
        let days = self
            .join_day
            .iter()
            .map(|(owner, day)| {
                let mut d = Compound::new();
                d.insert("owner".into(), uuid_tag(*owner));
                d.insert("day".into(), Tag::Long(*day));
                Tag::Compound(d)
            })
            .collect();
        c.insert("joinDays".into(), Tag::List(days));
        c
    }

    pub fn from_nbt(c: &Compound) -> Registry {
        let mut r = Registry::default();
        if let Some(Tag::List(owners)) = c.get(&"owners".into()) {
            for o in owners {
                let Tag::Compound(o) = o else { continue };
                let Some(owner) = o.get(&"owner".into()).and_then(tag_uuid) else {
                    continue;
                };
                let mut list = Vec::new();
                if let Some(Tag::List(records)) = o.get(&"hirelings".into()) {
                    for n in records {
                        let Tag::Compound(n) = n else { continue };
                        let Some(uuid) = n.get(&"uuid".into()).and_then(tag_uuid) else {
                            continue;
                        };
                        list.push(Record {
                            uuid,
                            dimension: nbt::string(n, "dimension")
                                .unwrap_or_else(|| "minecraft:overworld".into()),
                            pos: get_pos(n, "pos").unwrap_or([0; 3]),
                            waiting: flag(n, "waiting", false),
                            generation: nbt::int_or(n, "generation", 0),
                            name: nbt::string(n, "name").unwrap_or_default(),
                        });
                    }
                }
                if !list.is_empty() {
                    r.by_owner.insert(owner, list);
                }
            }
        }
        if let Some(Tag::List(days)) = c.get(&"joinDays".into()) {
            for d in days {
                if let Tag::Compound(d) = d
                    && let Some(owner) = d.get(&"owner".into()).and_then(tag_uuid)
                {
                    r.join_day.insert(owner, long(d, "day", 0));
                }
            }
        }
        r
    }
}

/// Saved with the overworld (Java `PersistentState` `dndclasses_hirelings`).
pub static SAVED: AttachmentType<Compound> = AttachmentType {
    namespace: "dndclasses",
    name: "hirelings",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok::<_, AttachmentError>(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);
static LOADED: AtomicBool = AtomicBool::new(false);

pub fn with_registry<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    let mut guard = REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(Registry::default))
}

/// `level_tick_post` of the overworld: loads the list once, then saves it when it changed.
pub fn overworld_tick(host: &mut dyn ServerHost) {
    if !LOADED.swap(true, Ordering::Relaxed) {
        let saved = SAVED.get(host, Holder::Level).unwrap_or_default();
        let mut loaded = Registry::from_nbt(&saved);
        // Anything recorded before the load (a join on the first tick) wins.
        let early = REGISTRY.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(early) = early {
            for (o, d) in early.join_day {
                loaded.set_join_day(o, d);
            }
            for (o, list) in early.by_owner {
                for r in list {
                    loaded.add(o, r);
                }
            }
        }
        *REGISTRY.lock().unwrap_or_else(|e| e.into_inner()) = Some(loaded);
        return;
    }
    let snapshot = with_registry(|r| {
        if !r.dirty {
            return None;
        }
        r.dirty = false;
        Some(r.to_nbt())
    });
    if let Some(s) = snapshot {
        let _ = SAVED.set(host, Holder::Level, s);
    }
}

pub fn server_stopped() {
    LOADED.store(false, Ordering::Relaxed);
    *REGISTRY.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

// ---- Gold ----

pub fn is_creative(host: &dyn ServerHost, player: PlayerRef) -> bool {
    matches!(player.game_mode(host), Some(GameMode::Creative))
}

/// All the gold in the player's inventory, in nuggets (Java `HirelingWages.count`).
pub fn count_gold(host: &dyn ServerHost, player: PlayerRef) -> i32 {
    if is_creative(host, player) {
        return i32::MAX / 2;
    }
    player
        .inventory_slots(host)
        .unwrap_or_default()
        .iter()
        .map(|(_, s)| value_of(&crate::quest::host::item_id(host, s)) * s.count() as i32)
        .sum()
}

/// Takes `nuggets` worth of gold: nuggets first, then ingots, then blocks, with change given back in nuggets.
/// False (and nothing taken) if the player hasn't enough. Creative players pay nothing.
pub fn take_gold(host: &mut dyn ServerHost, player: PlayerRef, nuggets: i32) -> bool {
    if is_creative(host, player) {
        return true;
    }
    if count_gold(host, player) < nuggets {
        return false;
    }
    let mut owed = nuggets;
    for item in [
        "minecraft:gold_nugget",
        "minecraft:gold_ingot",
        "minecraft:gold_block",
    ] {
        let value = value_of(item);
        for (slot, stack) in player.inventory_slots(host).unwrap_or_default() {
            if owed <= 0 {
                break;
            }
            if crate::quest::host::item_id(host, &stack) != item {
                continue;
            }
            let needed = (owed + value - 1) / value;
            let taken = needed.min(stack.count() as i32);
            let _ = player.set_inventory_slot(host, slot, stack.shrink(taken as u32));
            owed -= taken * value;
        }
    }
    if owed < 0 {
        give_nuggets(host, player, -owed);
    }
    true
}

pub fn give_nuggets(host: &mut dyn ServerHost, player: PlayerRef, mut nuggets: i32) {
    let Some(key) = Identifier::parse("minecraft:gold_nugget")
        .ok()
        .and_then(|id| host.item_key(&id))
    else {
        return;
    };
    while nuggets > 0 {
        let count = nuggets.min(64);
        if let Some(stack) = ItemStack::new(key, count as u32) {
            crate::quest::host::give_stack(host, player.uuid(), stack);
        }
        nuggets -= count;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hireling_round_trips() {
        let h = Hireling {
            role: Role::Healer,
            race: Race::Gnome,
            variant: 3,
            name: "Nissa Folkor".into(),
            for_hire: false,
            owner: Some(42),
            purse: 54,
            post: Some([1, 2, 3]),
            depart_to: Some([1.5, 2.0, -3.25]),
            roster_inn: Some(7),
            ..Hireling::default()
        };
        assert_eq!(decode(&encode(&h)), h);
        assert!(h.is_hired() && h.is_active() && !h.is_devoted());
    }

    #[test]
    fn registry_round_trips() {
        let mut r = Registry::default();
        r.add(
            1,
            Record {
                uuid: 9,
                dimension: "minecraft:the_nether".into(),
                pos: [1, 2, 3],
                waiting: true,
                generation: 2,
                name: "A B".into(),
            },
        );
        r.set_join_day(1, 12);
        let back = Registry::from_nbt(&r.to_nbt());
        assert_eq!(back.of(1), r.of(1));
        assert_eq!(back.join_day(1), 12);
        assert_eq!(back.owner_of(9), Some(1));
        r.remove(1, 9);
        assert!(r.of(1).is_empty());
    }
}
