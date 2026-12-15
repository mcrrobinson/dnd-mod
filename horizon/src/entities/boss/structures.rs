//! Bosses that live in generated structures (Java `StructureBosses`): the stronghold library's
//! Lich, the Nether Fortress Warlord, the Gorgon's Temple Medusa, the Drow Spire's Matron Mother
//! and the Ancient dragons on their perches.
//!
//! A boss can't exist on Peaceful, so a structure generated on Peaceful leaves a pending boss
//! instead (Java: an invisible marker entity; here an entry in a level attachment). Once the
//! difficulty is above Peaceful and its block is loaded, a pending boss is raised (checked once a
//! second from `server_tick`), so switching back from Peaceful doesn't leave the structure empty
//! for good. Ancient dragons always go down pending first, so a lair whose dragon is already dead
//! never raises another ([`set_slain_check`]).
//!
//! Dungeon boss rooms instead call [`spawn_boss`] when the party arrives, with the boss's health
//! scaled to the party.
//!
//! Every boss spawned here remembers its spot ([`home`]: the guard post, perch or sanctum) and the
//! structure's extra spot ([`extra_spot`]: the Lich's phylactery spot, the Ancient's lair centre);
//! the boss modules read them on their first tick.

use mod_api::{
    AttachmentCodec, AttachmentType, AttributeModifier, AttributeOperation, Compound, EntityRef,
    Holder, LevelRef, LivingRef, MobRef, ModifierLifetime, ServerHost, SpawnReason,
};

use crate::core::nbt;
use crate::entities::common::placed;

/// Raise pending bosses once a second (Java `CHECK_INTERVAL`).
const CHECK_INTERVAL: u64 = 20;

/// The persistent max-health modifier [`spawn_boss`] gives a scaled boss (and its phylactery).
pub const HEALTH_SCALE_ID: &str = "dndclasses:boss_health_scale";

/// Bosses a structure can place (entity type ids).
pub const LICH: &str = "dndclasses:lich";
pub const GOBLIN_WARLORD: &str = "dndclasses:goblin_warlord";
pub const BEHOLDER: &str = "dndclasses:beholder";
pub const MEDUSA: &str = "dndclasses:medusa";
pub const MATRON: &str = "dndclasses:drow_matron";
pub const ANCIENT_RED_DRAGON: &str = "dndclasses:ancient_red_dragon";

/// Bosses a dungeon's boss room can call up on demand (Java `StructureBosses.BossType`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BossType {
    Lich,
    GoblinWarlord,
    /// The Dwarven Ruin's boss; the dungeon gives it its dome as home.
    Beholder,
}

impl BossType {
    /// By name, case-insensitively; anything else is the Lich (as the Java).
    pub fn by_name(name: &str) -> Self {
        match name.to_ascii_lowercase().as_str() {
            "goblin_warlord" => Self::GoblinWarlord,
            "beholder" => Self::Beholder,
            _ => Self::Lich,
        }
    }

    pub fn entity(self) -> &'static str {
        match self {
            Self::Lich => LICH,
            Self::GoblinWarlord => GOBLIN_WARLORD,
            Self::Beholder => BEHOLDER,
        }
    }
}

/// A boss waiting for its structure to be loaded off Peaceful.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// Entity type id.
    pub kind: String,
    /// Dimension id of its level.
    pub dimension: String,
    pub pos: [i32; 3],
    pub yaw: f32,
    pub extra: Option<[i32; 3]>,
}

impl Pending {
    fn encode(&self) -> String {
        let extra = self
            .extra
            .map(|e| format!("{},{},{}", e[0], e[1], e[2]))
            .unwrap_or_default();
        format!(
            "{}|{}|{},{},{}|{}|{}",
            self.kind, self.dimension, self.pos[0], self.pos[1], self.pos[2], self.yaw, extra
        )
    }

    fn decode(s: &str) -> Option<Self> {
        let mut parts = s.split('|');
        let kind = parts.next()?.to_owned();
        let dimension = parts.next()?.to_owned();
        let pos = parse_pos(parts.next()?)?;
        let yaw = parts.next()?.parse().ok()?;
        let extra = parts.next().and_then(parse_pos);
        Some(Self {
            kind,
            dimension,
            pos,
            yaw,
            extra,
        })
    }
}

/// "x,y,z" (Java `spotTag`).
fn parse_pos(s: &str) -> Option<[i32; 3]> {
    let mut it = s.split(',').map(|p| p.trim().parse::<i32>());
    let pos = [it.next()?.ok()?, it.next()?.ok()?, it.next()?.ok()?];
    it.next().is_none().then_some(pos)
}

fn encode_all(list: &[Pending]) -> String {
    list.iter()
        .map(Pending::encode)
        .collect::<Vec<_>>()
        .join(";")
}

fn decode_all(s: &str) -> Vec<Pending> {
    s.split(';')
        .filter(|p| !p.is_empty())
        .filter_map(Pending::decode)
        .collect()
}

/// The world's pending bosses (Java: the pending-boss marker entities).
static PENDING: AttachmentType<Vec<Pending>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "pending_bosses",
    default: Vec::new,
    codec: Some(AttachmentCodec {
        encode: |list| {
            let mut c = Compound::new();
            nbt::put_string(&mut c, "Pending", &encode_all(list));
            Ok(c)
        },
        decode: |c| Ok(decode_all(&nbt::string(c, "Pending").unwrap_or_default())),
    }),
    copy_on_death: false,
    sync: false,
};

/// The structure's extra spot (the Lich's phylactery spot, an Ancient's lair centre); the boss's
/// own spot is the shared `dndclasses:home` attachment ([`placed::HOME`]).
static EXTRA: AttachmentType<Option<[i32; 3]>> = AttachmentType {
    namespace: crate::core::MOD_ID,
    name: "boss_extra",
    default: || None,
    codec: Some(AttachmentCodec {
        encode: |p| {
            let mut c = Compound::new();
            if let Some(p) = p {
                c.insert("pos".into(), mod_api::Tag::IntArray(p.to_vec()));
            }
            Ok(c)
        },
        decode: |c| {
            Ok(match c.get(&"pos".into()) {
                Some(mod_api::Tag::IntArray(v)) if v.len() == 3 => Some([v[0], v[1], v[2]]),
                _ => None,
            })
        },
    }),
    copy_on_death: false,
    sync: false,
};

/// Where a structure boss was placed (guard post, perch, sanctum, dungeon room).
pub fn home(host: &mut dyn ServerHost, boss: EntityRef) -> Option<[i32; 3]> {
    placed::home(host, boss).pos
}

/// The structure's extra spot: the Lich's phylactery spot, an Ancient's lair centre.
pub fn extra_spot(host: &mut dyn ServerHost, boss: EntityRef) -> Option<[i32; 3]> {
    EXTRA.get(host, Holder::Entity(boss.id())).ok().flatten()
}

/// Says whether a pending Ancient's lair dragon is already dead (Java `AncientLairs.isSlain`).
pub type SlainCheck = fn(&mut dyn ServerHost, &Pending) -> bool;

static SLAIN: std::sync::Mutex<Option<SlainCheck>> = std::sync::Mutex::new(None);

/// Set by the dragons module (`entities::dragons`, the Ancient lairs' slain state).
pub fn set_slain_check(check: SlainCheck) {
    if let Ok(mut s) = SLAIN.lock() {
        *s = Some(check);
    }
}

fn is_peaceful(host: &dyn mod_api::Host, level: LevelRef) -> bool {
    level.difficulty(host) == Some("peaceful")
}

/// Places a structure boss (`placeLich`, `placeWarlord`, `placeMedusa`, `placeMatron`): spawns it
/// now, or leaves it pending on Peaceful. `extra` is the phylactery spot for the Lich.
pub fn place(
    host: &mut dyn ServerHost,
    dimension: &str,
    kind: &str,
    pos: [i32; 3],
    yaw: f32,
    extra: Option<[i32; 3]>,
) {
    match host.level(dimension) {
        Some(level) if !is_peaceful(host, level) => {
            spawn_at(host, level, kind, pos, yaw, extra);
        }
        _ => add_pending(host, dimension, kind, pos, yaw, extra),
    }
}

/// Places an Ancient dragon on its lair's perch (`placeAncient`). Unlike the other bosses it
/// always goes down pending first, raised within a second of its block loading.
pub fn place_ancient(
    host: &mut dyn ServerHost,
    dimension: &str,
    kind: &str,
    perch: [i32; 3],
    yaw: f32,
    lair: [i32; 3],
) {
    add_pending(host, dimension, kind, perch, yaw, Some(lair));
}

fn add_pending(
    host: &mut dyn ServerHost,
    dimension: &str,
    kind: &str,
    pos: [i32; 3],
    yaw: f32,
    extra: Option<[i32; 3]>,
) {
    let mut list = PENDING.get(host, Holder::Level).unwrap_or_default();
    list.push(Pending {
        kind: kind.to_owned(),
        dimension: dimension.to_owned(),
        pos,
        yaw,
        extra,
    });
    let _ = PENDING.set(host, Holder::Level, list);
}

/// Spawns a boss now, for structures that decide when (dungeon boss rooms spawn theirs when the
/// party walks in). Its max health is multiplied by `health_mult` through a persistent modifier
/// ([`scale_health`]). None on Peaceful, where no boss can exist. `extra` is the phylactery spot
/// for the Lich (its own spot if None).
pub fn spawn_boss(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    yaw: f32,
    kind: BossType,
    health_mult: f64,
    extra: Option<[i32; 3]>,
) -> Option<EntityRef> {
    if is_peaceful(host, level) {
        return None;
    }
    let extra = match kind {
        BossType::Lich => Some(extra.unwrap_or(pos)),
        _ => extra,
    };
    let boss = spawn_at(host, level, kind.entity(), pos, yaw, extra)?;
    scale_health(host, boss, health_mult);
    Some(boss)
}

/// Spawns `kind` standing at the block's centre facing `yaw`, persistent, with its spots.
pub fn spawn_at(
    host: &mut dyn ServerHost,
    level: LevelRef,
    kind: &str,
    pos: [i32; 3],
    yaw: f32,
    extra: Option<[i32; 3]>,
) -> Option<EntityRef> {
    let at = [pos[0] as f64 + 0.5, pos[1] as f64, pos[2] as f64 + 0.5];
    let boss = level.spawn_mob(host, kind, at, SpawnReason::Structure)?;
    boss.set_rotation(host, yaw, 0.0);
    boss.set_head_yaw(host, yaw);
    if let Some(mob) = host.mob(boss) {
        mob.set_persistence_required(host);
    }
    placed::set_home(host, boss, pos, None);
    let _ = EXTRA.set(host, Holder::Entity(boss.id()), extra);
    log::info!(
        "[StructureBosses] {kind} takes its place at {} {} {}",
        pos[0],
        pos[1],
        pos[2]
    );
    Some(boss)
}

/// Gives the mob a persistent max-health multiplier of `mult` (1 = unchanged) and heals it to
/// full. Does nothing if it already has one, so it can be called again safely.
pub fn scale_health(host: &mut dyn ServerHost, mob: EntityRef, mult: f64) {
    let living = LivingRef::new(mob);
    let Ok(id) = mod_api::Identifier::parse(HEALTH_SCALE_ID) else {
        return;
    };
    let has = living
        .attribute_modifiers(host, "minecraft:max_health")
        .is_some_and(|mods| mods.iter().any(|m| m.id == id));
    if mult <= 1.0 || has {
        return;
    }
    let modifier = AttributeModifier::new(id, mult - 1.0, AttributeOperation::AddMultipliedBase);
    living.add_attribute_modifier(
        host,
        "minecraft:max_health",
        modifier,
        ModifierLifetime::Permanent,
    );
    if let Some(max) = living.max_health(host) {
        living.set_health(host, max);
    }
}

// ---- Vanilla marker entities (the world package's pending bosses) ----

/// Tags of a pending-boss marker (Java `StructureBosses`).
pub const PENDING_TAG: &str = "dndclasses.pending_boss";
const ANCIENT_TAG: &str = "dndclasses.pending_boss.ancient.";
const LAIR_TAG: &str = "dndclasses.lair=";
const PHYLACTERY_TAG: &str = "dndclasses.phylactery=";

/// Loaded pending-boss markers (entity ids).
static MARKERS: std::sync::Mutex<Vec<u32>> = std::sync::Mutex::new(Vec::new());

/// Forgets the loaded markers (server stopped).
pub fn clear() {
    if let Ok(mut m) = MARKERS.lock() {
        m.clear();
    }
}

/// `entity_join_level` / `entity_leave_level` of a `minecraft:marker`.
pub fn note_marker(host: &mut dyn ServerHost, id: u32, joined: bool) {
    let Ok(mut markers) = MARKERS.lock() else {
        return;
    };
    markers.retain(|m| *m != id);
    if joined
        && host
            .entity(id)
            .and_then(|e| e.tags(host))
            .is_some_and(|t| t.iter().any(|t| t == PENDING_TAG))
    {
        markers.push(id);
    }
}

/// What a marker's tags ask for: the boss kind and its extra spot (lair, phylactery).
pub fn marker_boss(tags: &[String]) -> Option<(String, Option<[i32; 3]>)> {
    let spot = |prefix: &str| {
        tags.iter()
            .find_map(|t| t.strip_prefix(prefix).and_then(parse_pos))
    };
    if let Some(color) = tags.iter().find_map(|t| t.strip_prefix(ANCIENT_TAG)) {
        return Some((format!("dndclasses:ancient_{color}_dragon"), spot(LAIR_TAG)));
    }
    let kind = tags.iter().find_map(|t| match t.as_str() {
        "dndclasses.pending_boss.lich" => Some(LICH),
        "dndclasses.pending_boss.warlord" => Some(GOBLIN_WARLORD),
        "dndclasses.pending_boss.medusa" => Some(MEDUSA),
        "dndclasses.pending_boss.matron" => Some(MATRON),
        _ => None,
    })?;
    Some((kind.to_owned(), spot(PHYLACTERY_TAG)))
}

fn tick_markers(host: &mut dyn ServerHost) {
    let ids = MARKERS.lock().map(|m| m.clone()).unwrap_or_default();
    let slain = SLAIN.lock().ok().and_then(|s| *s);
    for id in ids {
        let Some(marker) = host.entity(id) else {
            continue;
        };
        let (Some(level), Some(tags), Some(pos)) = (
            marker.level(host),
            marker.tags(host),
            marker.block_position(host),
        ) else {
            continue;
        };
        let Some((kind, extra)) = marker_boss(&tags) else {
            continue;
        };
        let yaw = marker.rotation(host).map_or(0.0, |r| r[0]);
        let pending = Pending {
            kind: kind.clone(),
            dimension: String::new(),
            pos,
            yaw,
            extra,
        };
        if kind.contains("ancient_") && slain.is_some_and(|f| f(host, &pending)) {
            // Its lair's dragon is dead: it never comes back.
            log::info!("[StructureBosses] dropped the Ancient marker of a slain lair");
            marker.discard(host);
            continue;
        }
        if is_peaceful(host, level) {
            continue;
        }
        let mut extra = extra;
        if kind == LICH && extra.is_none() {
            extra = Some(pos);
        }
        if spawn_at(host, level, &kind, pos, yaw, extra).is_some() {
            log::info!(
                "[StructureBosses] raised a boss from its marker at {} {} {}",
                pos[0],
                pos[1],
                pos[2]
            );
            marker.discard(host);
        }
    }
}

static TICKS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// `server_tick`: raises the pending bosses whose block is loaded, off Peaceful.
pub fn tick(host: &mut dyn ServerHost) {
    let t = TICKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if !t.is_multiple_of(CHECK_INTERVAL) {
        return;
    }
    tick_markers(host);
    let list = PENDING.get(host, Holder::Level).unwrap_or_default();
    if list.is_empty() {
        return;
    }
    let slain = SLAIN.lock().ok().and_then(|s| *s);
    let mut keep = Vec::with_capacity(list.len());
    for pending in list.iter() {
        if slain.is_some_and(|f| f(host, pending)) {
            log::info!(
                "[StructureBosses] dropped the pending {} of a slain lair",
                pending.kind
            );
            continue;
        }
        let Some(level) = host.level(&pending.dimension) else {
            keep.push(pending.clone());
            continue;
        };
        if is_peaceful(host, level) || !level.is_loaded(host, pending.pos) {
            keep.push(pending.clone());
            continue;
        }
        if spawn_at(
            host,
            level,
            &pending.kind,
            pending.pos,
            pending.yaw,
            pending.extra,
        )
        .is_none()
        {
            keep.push(pending.clone());
            continue;
        }
        log::info!(
            "[StructureBosses] raised a pending boss at {} {} {}",
            pending.pos[0],
            pending.pos[1],
            pending.pos[2]
        );
    }
    if keep.len() != list.len() {
        let _ = PENDING.set(host, Holder::Level, keep);
    }
}

/// Unused: kept so a boss module can tell a mob was a structure boss.
pub fn is_structure_boss(host: &mut dyn ServerHost, mob: MobRef) -> bool {
    home(host, mob.entity()).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pending_round_trips() {
        let list = vec![
            Pending {
                kind: LICH.into(),
                dimension: "minecraft:overworld".into(),
                pos: [1, -20, 3],
                yaw: 90.0,
                extra: Some([4, 5, -6]),
            },
            Pending {
                kind: GOBLIN_WARLORD.into(),
                dimension: "minecraft:the_nether".into(),
                pos: [0, 64, 0],
                yaw: -45.5,
                extra: None,
            },
        ];
        assert_eq!(decode_all(&encode_all(&list)), list);
        assert!(decode_all("").is_empty());
    }

    #[test]
    fn marker_tags_name_the_boss() {
        let tags = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            marker_boss(&tags(&[
                PENDING_TAG,
                "dndclasses.pending_boss.ancient.red",
                "dndclasses.lair=1,2,3"
            ])),
            Some(("dndclasses:ancient_red_dragon".into(), Some([1, 2, 3])))
        );
        assert_eq!(
            marker_boss(&tags(&[
                PENDING_TAG,
                "dndclasses.pending_boss.lich",
                "dndclasses.phylactery=4,5,6"
            ])),
            Some((LICH.into(), Some([4, 5, 6])))
        );
        assert_eq!(marker_boss(&tags(&[PENDING_TAG])), None);
    }

    #[test]
    fn boss_type_by_name_falls_back_to_lich() {
        assert_eq!(BossType::by_name("BEHOLDER"), BossType::Beholder);
        assert_eq!(BossType::by_name("goblin_warlord"), BossType::GoblinWarlord);
        assert_eq!(BossType::by_name("nonsense"), BossType::Lich);
        assert_eq!(parse_pos("1,2"), None);
    }
}
