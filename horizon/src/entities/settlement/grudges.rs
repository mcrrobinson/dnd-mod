//! Settlements that defend their things (Java `SettlementGrudges`, `GuardRules`, the laws, `DwarfGrudges` and
//! `FortressForgiveness`). Each law says what a settlement protects and whose folk witness it: meddle with a
//! protected block where one can see you and its guards turn on you (the rest frown), and the faction loses
//! standing (`faction::theft_witnessed`). Some laws let the home race off with one warning a day.
//!
//! Also here: the guards' registry ([`register_guard`]; dwarves, orcs, the settlement folk's guards and, once
//! ported, the Clockwork Sentinel), [`forgive`] (a goblin raid driven off, a Dwarven Ruin reclaimed) and the
//! forgiveness a fortress owes dwarves that weren't loaded when it was earned.

use std::sync::RwLock;

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, EntityRef, Holder, ItemStack, LevelRef, PlayerRef,
    ServerHost, Tag, Text,
};

use super::dwarves::{self, Verdict};
use super::folk::{self, Race};
use super::{duergar, orcs};
use crate::entities::common::{self as c};
use crate::entities::goblins;
use crate::faction::effects as tiers;
use crate::faction::model::ids;

/// The Clockwork Sentinel (`entities::sentinel`), Cogsdeep's guard: `TinkersLaw` and [`forgive`] reach it here.
pub const SENTINEL: &str = crate::entities::sentinel::ID;

/// What a player did to a protected block (Java `SettlementGrudges.Offence`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offence {
    Open,
    Break,
    /// Killing a creature the settlement protects (an enclave's animals).
    Harm,
    /// Fire, lava or lit TNT.
    Fire,
}

// ---- Guards ----

/// A settlement guard type's hooks (Java `SettlementGuard`): turn on a player, drop a grudge against one.
#[derive(Clone, Copy)]
pub struct GuardHooks {
    pub kinds: &'static [&'static str],
    pub provoke: fn(&mut dyn ServerHost, EntityRef, PlayerRef),
    /// Drops the guard's grudge against the player; true if it held one.
    pub forgive: fn(&mut dyn ServerHost, EntityRef, PlayerRef) -> bool,
}

static EXTRA_GUARDS: RwLock<Vec<GuardHooks>> = RwLock::new(Vec::new());

/// Registers another package's settlement guard (the Clockwork Sentinel), so the laws, [`forgive`] and its
/// settlement's struck folk reach it.
pub fn register_guard(hooks: GuardHooks) {
    EXTRA_GUARDS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(hooks);
}

const FOLK_GUARDS: &[&str] = &[
    super::elves::WARDEN,
    super::tieflings::EXILE,
    super::dragonborn::TEMPLAR,
    duergar::SOLDIER,
    duergar::ARBALESTER,
    duergar::FACTOR,
    duergar::TASKMASTER,
];

fn guard_hooks(kind: &str) -> Option<GuardHooks> {
    if kind == dwarves::ID {
        return Some(GuardHooks {
            kinds: &[dwarves::ID],
            provoke: dwarves::provoke,
            forgive: dwarves::forgive,
        });
    }
    if orcs::Kind::of(kind).is_some() {
        return Some(GuardHooks {
            kinds: &[],
            provoke: orcs::provoke,
            forgive: |host, orc, player| orcs::forgive(host, orc, player.uuid()),
        });
    }
    if kind == SENTINEL {
        return Some(GuardHooks {
            kinds: &[SENTINEL],
            provoke: crate::entities::sentinel::provoke,
            forgive: crate::entities::sentinel::forgive,
        });
    }
    if FOLK_GUARDS.contains(&kind) {
        return Some(GuardHooks {
            kinds: FOLK_GUARDS,
            provoke: folk::provoke,
            forgive: folk::forgive,
        });
    }
    EXTRA_GUARDS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|h| h.kinds.contains(&kind))
        .copied()
}

fn kind_of(host: &mut dyn ServerHost, e: EntityRef) -> String {
    e.kind(host).map(|k| k.id(host)).unwrap_or_default()
}

/// `SettlementGuard.provoke` on any registered guard type; false if `kind` isn't one.
pub fn provoke_guard(
    host: &mut dyn ServerHost,
    guard: EntityRef,
    kind: &str,
    player: PlayerRef,
) -> bool {
    match guard_hooks(kind) {
        Some(h) => {
            (h.provoke)(host, guard, player);
            true
        }
        None => false,
    }
}

/// `SettlementGrudges.forgive`: every settlement guard within `range` of `pos` drops its grudge against `player`.
/// Returns how many did.
pub fn forgive(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    range: f64,
) -> usize {
    let min = [
        pos[0] as f64 - range,
        pos[1] as f64 - range,
        pos[2] as f64 - range,
    ];
    let max = [
        pos[0] as f64 + 1.0 + range,
        pos[1] as f64 + 1.0 + range,
        pos[2] as f64 + 1.0 + range,
    ];
    forgive_in(host, player, level, min, max)
}

fn forgive_in(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    min: [f64; 3],
    max: [f64; 3],
) -> usize {
    let mut forgiven = 0;
    for e in level.entities_in(host, min, max).unwrap_or_default() {
        if !c::is_alive(host, e) {
            continue;
        }
        let kind = kind_of(host, e);
        if let Some(h) = guard_hooks(&kind)
            && (h.forgive)(host, e, player)
        {
            forgiven += 1;
        }
    }
    forgiven
}

// ---- The laws ----

/// One settlement's law (Java `SettlementGrudges.Rules` on `GuardRules`).
struct Law {
    /// The faction (the kin-trust bookkeeping and the witness range's standing).
    faction: &'static str,
    protects: fn(&mut dyn ServerHost, LevelRef, [i32; 3], &str, Offence) -> bool,
    /// Whether an entity of this kind is one of the folk who witness it.
    folk: fn(u32, &str) -> bool,
    /// Kin trust: the home race's first offence a day is a warning (with this action-bar key).
    kin_warning: Option<(&'static str, &'static str)>,
    /// Only a broken block earns the kin's warning (Sylvan Law).
    kin_warning_breaks_only: bool,
    warn_pitch: f32,
}

fn block_id(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}

fn is_container(block: &str) -> bool {
    matches!(
        block,
        "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:barrel"
    )
}

fn in_structure(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    structure: &str,
    piece: bool,
) -> bool {
    level
        .structures_at(host, pos)
        .unwrap_or_default()
        .iter()
        .any(|s| {
            s.structure == structure
                && if piece {
                    s.in_piece
                } else {
                    s.in_box || s.in_piece
                }
        })
}

fn home_is(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], structure: &str) -> bool {
    crate::world::homes::home_at(host, level, pos).is_some_and(|h| h.structure == structure)
}

/// `SylvanLaw`: inside an enclave, a tree's log or leaves broken, an animal killed, fire set or lava poured, or the
/// Heart Tree chest opened.
static SYLVAN_LAW: Law = Law {
    faction: ids::SYLVAN_COURT,
    protects: |host, level, pos, block, offence| match offence {
        // TODO(horizon-api): `inTree` needs the piece kind at a position (the Heart Tree and talan pieces); any
        // enclave piece's box stands in.
        Offence::Break => {
            (block.ends_with("_log") || block.ends_with("_wood") || block.ends_with("_leaves"))
                && in_structure(host, level, pos, "dndclasses:elven_enclave", true)
        }
        // TODO(horizon-api): `Visit.inHearth` (the Speaker's Hall's chest) needs the piece kind at a position.
        Offence::Open => false,
        Offence::Harm | Offence::Fire => home_is(host, level, pos, "elven_enclave"),
    },
    folk: |id, _| folk::race_of(id) == Some(Race::Elf),
    kin_warning: Some(("elf", "message.dndclasses.home.elf_warning")),
    kin_warning_breaks_only: true,
    warn_pitch: 0.9,
};

/// `SanctumLaw`: a chest or barrel opened or broken inside a Brimstone Sanctum.
static SANCTUM_LAW: Law = Law {
    faction: ids::BRIMSTONE_COVENANT,
    protects: |host, level, pos, block, offence| {
        matches!(offence, Offence::Open | Offence::Break)
            && is_container(block)
            && home_is(host, level, pos, "brimstone_sanctum")
    },
    folk: |id, _| folk::race_of(id) == Some(Race::Tiefling),
    kin_warning: Some(("tiefling", "message.dndclasses.home.sanctum_warning")),
    kin_warning_breaks_only: false,
    warn_pitch: 1.0,
};

/// `TinkersLaw`: inside Cogsdeep, a chest or barrel opened or broken, or a contraption broken.
static TINKERS_LAW: Law = Law {
    faction: ids::TINKERS_GUILD,
    protects: |host, level, pos, block, offence| {
        let container = matches!(offence, Offence::Open | Offence::Break) && is_container(block);
        let contraption = offence == Offence::Break && is_contraption(block);
        (container || contraption) && home_is(host, level, pos, "cogsdeep")
    },
    folk: |id, kind| folk::race_of(id) == Some(Race::Gnome) || kind == SENTINEL,
    kin_warning: Some(("gnome", "message.dndclasses.home.cogsdeep_warning")),
    kin_warning_breaks_only: false,
    warn_pitch: 1.0,
};

/// `DuergarLaw`: Greysteel broken anywhere in a hold.
static DUERGAR_LAW: Law = Law {
    faction: duergar::FACTION,
    protects: |host, level, pos, block, offence| {
        // TODO(horizon-api): the Forge Hall's, mine's and tower's chests and barrels and the forge's own things
        // (`roomAt`) need the piece kind at a position; only Greysteel, watched hold-wide, is protected.
        offence == Offence::Break
            && is_greysteel(block)
            && level
                .dimension()
                .id(host)
                .is_some_and(|d| d == crate::world::underdark::LEVEL)
            && in_structure(host, level, pos, "dndclasses:duergar_hold", false)
    },
    folk: |id, _| folk::race_of(id) == Some(Race::Duergar),
    kin_warning: None,
    kin_warning_breaks_only: false,
    warn_pitch: 1.0,
};

// TODO(horizon-api): `TempleLaw` (a statue's or breath altar's block broken, the reliquary opened) and `OrcLaw` (the
// War Chief's hoard in the Longhouse) are all piece-kind checks (`Visit.pieceAt`), which `structures_at` can't
// answer; they aren't enforced.
static LAWS: [&Law; 4] = [&SYLVAN_LAW, &SANCTUM_LAW, &TINKERS_LAW, &DUERGAR_LAW];

/// `TinkersLaw.isContraption`: the workshops' machinery and Cogsdeep's clockwork.
pub fn is_contraption(block: &str) -> bool {
    matches!(
        block,
        "minecraft:piston"
            | "minecraft:sticky_piston"
            | "minecraft:observer"
            | "minecraft:redstone_lamp"
            | "minecraft:dispenser"
            | "minecraft:dropper"
            | "minecraft:hopper"
            | "minecraft:repeater"
            | "minecraft:comparator"
            | "minecraft:note_block"
            | "minecraft:lightning_rod"
            | "dndclasses:cogwork_panel"
            | "dndclasses:gearwall"
            | "dndclasses:clockface"
            | "dndclasses:pipework"
            | "dndclasses:blueprint_table"
            | "dndclasses:telescope_lens"
    ) || block.starts_with("dndclasses:glowcrystal_")
}

/// `DuergarLaw.isGreysteel`: Greysteel Plate and its shapes.
pub fn is_greysteel(block: &str) -> bool {
    matches!(
        block,
        "dndclasses:greysteel_plate"
            | "dndclasses:greysteel_stairs"
            | "dndclasses:greysteel_slab"
            | "dndclasses:greysteel_trapdoor"
    )
}

/// `SettlementGrudges.offence`: `player` did `offence` to `block` at `pos`; every law that protects it reacts.
pub fn offence(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    block: &str,
    offence: Offence,
) {
    if player.is_creative(host).unwrap_or(false) || player.is_spectator(host).unwrap_or(false) {
        return;
    }
    let block = block_id(block);
    match offence {
        Offence::Open => dwarves::offence(host, player, pos, block, dwarves::Offence::Open),
        Offence::Break => dwarves::offence(host, player, pos, block, dwarves::Offence::Break),
        _ => {}
    }
    let Some(level) = player.entity().level(host) else {
        return;
    };
    for law in LAWS {
        if (law.protects)(host, level, pos, block, offence) {
            witness(host, law, player, level, pos, offence);
        }
    }
    if matches!(offence, Offence::Open | Offence::Break)
        && block == "minecraft:chest"
        && in_structure(host, level, pos, "dndclasses:goblin_camp", true)
    {
        goblin_camp(host, player, level, pos);
    }
}

/// `GuardRules.witnesses` + `SettlementGrudges.witness`.
fn witness(
    host: &mut dyn ServerHost,
    law: &Law,
    player: PlayerRef,
    level: LevelRef,
    pos: [i32; 3],
    offence: Offence,
) {
    let range = tiers::witness_range(tiers::tier_with_id(host, player.uuid(), law.faction));
    let min = [
        pos[0] as f64 - range,
        pos[1] as f64 - range,
        pos[2] as f64 - range,
    ];
    let max = [
        pos[0] as f64 + 1.0 + range,
        pos[1] as f64 + 1.0 + range,
        pos[2] as f64 + 1.0 + range,
    ];
    let seen: Vec<(EntityRef, String)> = level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|e| {
            let kind = kind_of(host, e);
            ((law.folk)(e.id(), &kind)
                && c::is_alive(host, e)
                && mod_api::LivingRef::new(e)
                    .has_line_of_sight(host, player.entity())
                    .unwrap_or(false))
            .then_some((e, kind))
        })
        .collect();
    if seen.is_empty() {
        return;
    }
    let name = player.entity().name(host).unwrap_or_default();
    if crate::dm::is_dm(host, player.uuid()) {
        log::info!(
            "[Grudges] {} {offence:?} at {pos:?} by {name}: DM mode, ignored",
            law.faction
        );
        return;
    }
    let verdict = judge(host, law, player, offence);
    log::info!(
        "[Grudges] {} {offence:?} at {pos:?} by {name}: {} witness(es), {verdict:?}",
        law.faction,
        seen.len()
    );
    match verdict {
        Verdict::Trusted => {}
        Verdict::Warning => {
            for (npc, _) in &seen {
                frown(host, *npc, player, law.warn_pitch);
            }
        }
        Verdict::Grudge => {
            for (npc, kind) in &seen {
                if !provoke_guard(host, *npc, kind, player) {
                    frown(host, *npc, player, 1.0);
                }
            }
            crate::faction::theft_witnessed(
                host,
                player.uuid(),
                seen[0].0,
                crate::classes::server_tick_count(),
            );
        }
    }
}

/// `GuardRules.frown`: looks at the player and says no.
fn frown(host: &mut dyn ServerHost, npc: EntityRef, player: PlayerRef, pitch: f32) {
    if let (Some(mob), Some(eye)) = (host.mob(npc), player.entity().eye_position(host)) {
        mob.look_at(host, eye);
    }
    let base = folk::race_of(npc.id()).map_or(1.0, folk::pitch);
    c::sound(host, npc, "minecraft:entity.villager.no", 1.0, base * pitch);
}

/// `GuardRules.kinWarning` (and Sylvan Law's break-only one).
fn judge(host: &mut dyn ServerHost, law: &Law, player: PlayerRef, offence: Offence) -> Verdict {
    let Some((race, key)) = law.kin_warning else {
        return Verdict::Grudge;
    };
    if law.kin_warning_breaks_only && offence != Offence::Break {
        return Verdict::Grudge;
    }
    if crate::systems::lifecycle::active_race_of(host, player).id() != race {
        return Verdict::Grudge;
    }
    let verdict =
        dwarves::daily_warning(player.uuid(), law.faction, crate::systems::rest::day(host));
    // `kinWarning`'s message (Sylvan Law's `warn` sends the same).
    if verdict == Verdict::Warning {
        let _ = player.action_bar(
            host,
            crate::items::colored(Text::translate(key, vec![]), "gold"),
        );
    }
    verdict
}

/// `GoblinCampLaw`: the chief's chest opened or smashed: every goblin warrior within 24 blocks comes, seen or not,
/// whatever the player's standing.
fn goblin_camp(host: &mut dyn ServerHost, player: PlayerRef, level: LevelRef, pos: [i32; 3]) {
    const RANGE: f64 = 24.0;
    if crate::dm::is_dm(host, player.uuid()) {
        return;
    }
    let min = [
        pos[0] as f64 - RANGE,
        pos[1] as f64 - RANGE,
        pos[2] as f64 - RANGE,
    ];
    let max = [
        pos[0] as f64 + 1.0 + RANGE,
        pos[1] as f64 + 1.0 + RANGE,
        pos[2] as f64 + 1.0 + RANGE,
    ];
    let goblins: Vec<EntityRef> = level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| kind_of(host, *e) == goblins::WARRIOR && c::is_alive(host, *e))
        .collect();
    log::info!(
        "[Grudges] {} chief's chest at {pos:?}: {} goblin(s)",
        ids::GOBLINS,
        goblins.len()
    );
    for &g in &goblins {
        goblins::provoke_by_theft(host, g, player);
    }
    if let Some(&first) = goblins.first() {
        crate::faction::theft_witnessed(
            host,
            player.uuid(),
            first,
            crate::classes::server_tick_count(),
        );
    }
}

/// `SylvanLaw`'s kill hook: a player (or their arrow) killed an animal.
pub fn on_kill(host: &mut dyn ServerHost, killed: EntityRef, killer: u32) {
    let Some(player) = host.entity(killer).and_then(|k| c::as_player(host, k)) else {
        return;
    };
    let kind = kind_of(host, killed);
    if !host.entity_type_is_animal(&kind) {
        return;
    }
    if let Some(pos) = killed.block_position(host) {
        offence(host, player, pos, "", Offence::Harm);
    }
}

/// `SylvanLaw`'s use hooks: flint and steel or a fire charge on a block, a lava bucket emptied.
pub fn on_use(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pos: [i32; 3],
    held: Option<&ItemStack>,
) {
    let Some(held) = held else {
        return;
    };
    let id = crate::items::stack::item_id(host, held);
    if matches!(
        id.as_str(),
        "minecraft:flint_and_steel" | "minecraft:fire_charge" | "minecraft:lava_bucket"
    ) {
        offence(host, player, pos, "", Offence::Fire);
    }
}

// ---- A goblin raid driven off; a Dwarven Ruin reclaimed (`DwarfGrudges`, `FortressForgiveness`) ----

/// `GoblinRaid` won at a fortress, enclave or temple: the settlement's guards within 96 blocks of the rally
/// forgive each defender.
pub fn raid_won(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    rally: [i32; 3],
    radius: f64,
) {
    let n = forgive(host, player, level, rally, radius);
    log::info!(
        "[GoblinRaid] {} forgiven by {n} guard(s)",
        player.entity().name(host).unwrap_or_default()
    );
}

/// `DwarfGrudges.FORTRESS_RANGE`: a fortress this far (blocks, horizontally) from the Ruin hears of it.
pub const FORTRESS_RANGE: i32 = 512;
/// Dwarves this far (horizontally) from the fortress's start are its dwarves.
pub const FORTRESS_RADIUS: i32 = 128;
/// The least standing a clear gives with the Mountain Dwarves.
pub const REPUTATION: i32 = 60;

/// One entry per fortress and player: the game time the fortress forgave them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forgiveness(pub Vec<([i32; 3], u128, i64)>);

static FORTRESS_FORGIVENESS: AttachmentType<Forgiveness> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "fortress_forgiveness",
    default: Forgiveness::default,
    codec: Some(AttachmentCodec {
        encode: |f| {
            let mut c = Compound::new();
            let list =
                f.0.iter()
                    .map(|(pos, player, time)| {
                        let mut e = Compound::new();
                        crate::entities::common::placed::put_pos(&mut e, "Fortress", *pos);
                        e.insert(
                            "Player".into(),
                            Tag::IntArray(super::anger::uuid_ints(*player).to_vec()),
                        );
                        e.insert("Time".into(), Tag::Long(*time));
                        Tag::Compound(e)
                    })
                    .collect();
            c.insert("Entries".into(), Tag::List(list));
            Ok(c)
        },
        decode: |c| {
            let mut out = Vec::new();
            if let Some(Tag::List(list)) = c.get(&"Entries".into()) {
                for t in list {
                    let Tag::Compound(e) = t else { continue };
                    let pos = crate::entities::common::placed::get_pos(e, "Fortress");
                    let player = match e.get(&"Player".into()) {
                        Some(Tag::IntArray(v)) if v.len() == 4 => {
                            Some(super::anger::ints_uuid([v[0], v[1], v[2], v[3]]))
                        }
                        _ => None,
                    };
                    let time = match e.get(&"Time".into()) {
                        Some(Tag::Long(t)) => *t,
                        _ => 0,
                    };
                    if let (Some(pos), Some(player)) = (pos, player) {
                        out.push((pos, player, time));
                    }
                }
            }
            Ok(Forgiveness(out))
        },
    }),
    copy_on_death: false,
    sync: false,
};

impl Forgiveness {
    /// `record`: a later clear only moves the time forward.
    pub fn record(&mut self, fortress: [i32; 3], player: u128, time: i64) {
        self.0.retain(|(f, p, _)| !(*f == fortress && *p == player));
        self.0.push((fortress, player, time));
    }

    /// `forgivenSince`: forgiven by the fortress `pos` belongs to (within [`FORTRESS_RADIUS`] horizontally of its
    /// start) at or after `since`.
    pub fn forgiven_since(&self, pos: [i32; 3], player: u128, since: i64) -> bool {
        self.0.iter().any(|(f, p, t)| {
            *p == player
                && *t >= since
                && (pos[0] - f[0]).abs() <= FORTRESS_RADIUS
                && (pos[2] - f[2]).abs() <= FORTRESS_RADIUS
        })
    }
}

/// For a dwarf loading with a grudge it held since `since`: whether its fortress has forgiven `player` since.
/// TODO(horizon-api): kept as one server-wide attachment (`Holder::Level` is the overworld's), not per level.
pub fn forgiven_since(host: &mut dyn ServerHost, pos: [i32; 3], player: u128, since: i64) -> bool {
    FORTRESS_FORGIVENESS
        .get(host, Holder::Level)
        .unwrap_or_default()
        .forgiven_since(pos, player, since)
}

/// `DwarfGrudges.onDungeonCleared`: a reclaimed Dwarven Ruin lifts each participant's standing with the Mountain
/// Dwarves to at least +60 over a negative one, and the nearest fortress within 512 blocks forgives them (loaded
/// dwarves at once, the rest when they load).
pub fn on_dungeon_cleared(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dwarven_ruin: bool,
    centre: [i32; 3],
    participants: &[PlayerRef],
) {
    if !dwarven_ruin || participants.is_empty() {
        return;
    }
    let fortress = nearest_fortress(host, level, centre);
    let time = level.game_time(host).unwrap_or(0);
    for &player in participants {
        let standing = crate::faction::get(ids::MOUNTAIN_DWARVES)
            .map(|f| crate::faction::value(host, player.uuid(), &f));
        if let Some(standing) = standing {
            crate::faction::add(
                host,
                player.uuid(),
                ids::MOUNTAIN_DWARVES,
                REPUTATION.max(-standing),
                crate::faction::Source::Quest,
            );
        }
        let mut calmed = 0;
        if let Some(f) = fortress {
            let r = FORTRESS_RADIUS as f64;
            let min = [f[0] as f64 - r, -2048.0, f[2] as f64 - r];
            let max = [f[0] as f64 + r, 4096.0, f[2] as f64 + r];
            calmed = forgive_in(host, player, level, min, max);
            let mut state = FORTRESS_FORGIVENESS
                .get(host, Holder::Level)
                .unwrap_or_default();
            state.record(f, player.uuid(), time);
            let _ = FORTRESS_FORGIVENESS.set(host, Holder::Level, state);
        }
        let key = if fortress.is_some() {
            "dungeon.dndclasses.dwarven_ruin.forgiven"
        } else {
            "dungeon.dndclasses.dwarven_ruin.reclaimed"
        };
        crate::quest::host::tell(
            host,
            player.uuid(),
            crate::items::colored(Text::translate(key, vec![]), "gold"),
        );
        log::info!(
            "[Dungeon] {} helped reclaim a dwarven ruin: fortress {fortress:?}, {calmed} loaded dwarf grudge(s) dropped",
            player.entity().name(host).unwrap_or_default()
        );
    }
}

/// `DwarfGrudges.nearestFortress`: the nearest dwarven fortress's start within [`FORTRESS_RANGE`] blocks.
fn nearest_fortress(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<[i32; 3]> {
    let radius = (FORTRESS_RANGE / 16).min(mod_api::StructureSearch::MAX_RADIUS);
    let found = level
        .find_nearest_structure(
            host,
            "dndclasses:dwarven_fortress",
            mod_api::StructureSearch::new(pos, radius),
        )?
        .position;
    let (dx, dz) = ((found[0] - pos[0]) as f64, (found[2] - pos[2]) as f64);
    (dx * dx + dz * dz <= (FORTRESS_RANGE as f64).powi(2)).then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn protected_blocks() {
        assert!(is_contraption("minecraft:observer"));
        assert!(is_contraption("dndclasses:glowcrystal_blue"));
        assert!(!is_contraption("minecraft:stone"));
        assert!(is_greysteel("dndclasses:greysteel_slab"));
        assert!(!is_greysteel("dndclasses:basalt_forge_bricks"));
        assert_eq!(block_id("minecraft:chest[facing=north]"), "minecraft:chest");
    }

    #[test]
    fn fortress_forgiveness() {
        let mut f = Forgiveness::default();
        f.record([0, 64, 0], 7, 100);
        assert!(f.forgiven_since([100, 70, -100], 7, 50));
        assert!(!f.forgiven_since([100, 70, -100], 7, 150));
        assert!(!f.forgiven_since([200, 70, 0], 7, 50));
        assert!(!f.forgiven_since([0, 70, 0], 8, 50));
        f.record([0, 64, 0], 7, 200);
        assert_eq!(f.0.len(), 1);
        assert!(f.forgiven_since([0, 70, 0], 7, 150));
    }
}
