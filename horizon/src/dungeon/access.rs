//! Small world helpers the dungeon systems share: blocks by their state string, players inside a box,
//! titles, sounds and particles.

use mod_api::{
    EntityRef, EntityUuid, GameMode, LevelRef, ParticleKey, ParticleOptions, PlayerRef, ServerHost,
    SoundSource, Text,
};

use super::state::BlockBox;
use crate::quest::util::PlayerId;

/// The block's state as `namespace:id[a=b,...]`.
pub fn state_string(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    let state = level.block_state(host, pos)?;
    host.block_state_string(state)
}

/// The block's id, without properties.
pub fn block_id(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> Option<String> {
    state_string(host, level, pos).map(|s| s.split('[').next().unwrap_or_default().to_owned())
}

pub fn is_block(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], id: &str) -> bool {
    block_id(host, level, pos).as_deref() == Some(id)
}

pub fn is_air(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    matches!(
        block_id(host, level, pos).as_deref(),
        Some("minecraft:air" | "minecraft:cave_air" | "minecraft:void_air")
    )
}

/// A property of the block at `pos`.
pub fn prop(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    key: &str,
) -> Option<String> {
    crate::blocks::prop_in_string(&state_string(host, level, pos)?, key)
}

/// Sets a block from its state string (`minecraft:air`, `dndclasses:rune_block[facing=north,glyph=2]`), with
/// `Block.NOTIFY_ALL`.
pub fn set(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3], state: &str) -> bool {
    let Some(state) = host.block_state_id(state) else {
        return false;
    };
    level
        .set_block(host, pos, state, crate::blocks::notify_all())
        .unwrap_or(false)
}

/// The block at `pos` with one property changed, if it has it.
pub fn set_prop(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: [i32; 3],
    key: &str,
    value: &str,
) -> bool {
    let Some(current) = state_string(host, level, pos) else {
        return false;
    };
    let Some(old) = crate::blocks::prop_in_string(&current, key) else {
        return false;
    };
    if old == value {
        return false;
    }
    let next = current.replace(&format!("{key}={old}"), &format!("{key}={value}"));
    set(host, level, pos, &next)
}

pub fn loaded(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    level.is_loaded(host, pos)
}

/// Whether any living thing stands in the block.
pub fn occupied(host: &mut dyn ServerHost, level: LevelRef, pos: [i32; 3]) -> bool {
    let min = [f64::from(pos[0]), f64::from(pos[1]), f64::from(pos[2])];
    let max = [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .any(|e| host.living(e).is_some())
}

pub fn centre(pos: [i32; 3]) -> [f64; 3] {
    crate::blocks::centre(pos)
}

pub fn sound(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: [f64; 3],
    sound: &str,
    source: SoundSource,
    volume: f32,
    pitch: f32,
) {
    level.play_sound(host, sound, at, source, volume, pitch);
}

/// The particles the dungeon systems send, looked up at registration.
const PARTICLES: [&str; 11] = [
    "minecraft:large_smoke",
    "minecraft:enchant",
    "minecraft:reverse_portal",
    "minecraft:crit",
    "minecraft:end_rod",
    "minecraft:flame",
    "minecraft:ash",
    "minecraft:poof",
    "minecraft:totem_of_undying",
    "minecraft:wax_off",
    "minecraft:item_slime",
];

static PARTICLE_KEYS: std::sync::OnceLock<Vec<(&'static str, ParticleKey)>> =
    std::sync::OnceLock::new();

pub fn register_particles(r: &mut dyn mod_api::Registrar) {
    let _ = PARTICLE_KEYS.set(
        PARTICLES
            .iter()
            .map(|id| (*id, r.particle_key(id)))
            .collect(),
    );
}

pub fn particles(
    host: &mut dyn ServerHost,
    level: LevelRef,
    particle: &str,
    at: [f64; 3],
    spread: [f64; 3],
    speed: f64,
    count: i32,
) {
    let Some(key) = PARTICLE_KEYS
        .get()
        .and_then(|k| k.iter().find(|(id, _)| *id == particle))
        .map(|(_, k)| *k)
    else {
        return;
    };
    level.send_particles(
        host,
        &ParticleOptions::simple(key),
        None,
        at,
        spread,
        speed,
        count,
    );
}

/// Alive, and in survival or adventure (Java `!isSpectator() && !isCreative()`).
pub fn counts(host: &mut dyn ServerHost, player: PlayerRef) -> bool {
    host.living(player.entity())
        .and_then(|l| l.alive(host))
        .unwrap_or(false)
        && !matches!(
            player.game_mode(host),
            Some(GameMode::Creative | GameMode::Spectator)
        )
}

/// Survival or adventure players in this level whose block is in one of `boxes`.
pub fn players_in(
    host: &mut dyn ServerHost,
    level: LevelRef,
    boxes: &[BlockBox],
) -> Vec<PlayerRef> {
    let mut found = Vec::new();
    for player in level.online_players(host).unwrap_or_default() {
        let Some(p) = player.entity().position(host) else {
            continue;
        };
        let block = [
            p[0].floor() as i32,
            p[1].floor() as i32,
            p[2].floor() as i32,
        ];
        if boxes.iter().any(|b| b.contains(block)) && counts(host, player) {
            found.push(player);
        }
    }
    found
}

pub fn uuids(host: &dyn ServerHost, players: &[PlayerRef]) -> Vec<PlayerId> {
    players
        .iter()
        .map(|p| p.uuid())
        .filter(|u| host.player(*u).is_some())
        .collect()
}

/// Living entities whose position is in `bbox` grown by `grow` blocks.
pub fn living_in(
    host: &mut dyn ServerHost,
    level: LevelRef,
    bbox: &BlockBox,
    grow: f64,
) -> Vec<EntityRef> {
    let min = [
        f64::from(bbox.min[0]) - grow,
        f64::from(bbox.min[1]) - grow,
        f64::from(bbox.min[2]) - grow,
    ];
    let max = [
        f64::from(bbox.max[0]) + 1.0 + grow,
        f64::from(bbox.max[1]) + 1.0 + grow,
        f64::from(bbox.max[2]) + 1.0 + grow,
    ];
    level
        .entities_in(host, min, max)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| host.living(*e).and_then(|l| l.alive(host)).unwrap_or(false))
        .collect()
}

pub fn by_uuid(host: &dyn ServerHost, uuid: u128) -> Option<EntityRef> {
    host.entity_by_uuid(EntityUuid(uuid))
}

pub fn has_tag(host: &dyn ServerHost, entity: EntityRef, tag: &str) -> bool {
    entity
        .tags(host)
        .is_some_and(|t| t.iter().any(|x| x == tag))
}

/// A title and subtitle with the given fade times.
// TODO(horizon-api): no title packet call on a player; sent through `/title` (as `/dm title` does).
pub fn title(
    host: &mut dyn ServerHost,
    player: PlayerId,
    title: &Text,
    subtitle: &Text,
    times: (i32, i32, i32),
) {
    let uuid = crate::quest::util::uuid_string(player);
    let title = crate::quest::sync::text_to_json(title).to_string();
    let subtitle = crate::quest::sync::text_to_json(subtitle).to_string();
    let commands = host.commands();
    commands.run_command(&format!(
        "title {uuid} times {} {} {}",
        times.0, times.1, times.2
    ));
    commands.run_command(&format!("title {uuid} subtitle {subtitle}"));
    commands.run_command(&format!("title {uuid} title {title}"));
}

pub fn dist_sq(a: [i32; 3], b: [i32; 3]) -> i64 {
    let d = [
        i64::from(a[0] - b[0]),
        i64::from(a[1] - b[1]),
        i64::from(a[2] - b[2]),
    ];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2]
}

pub fn block_of(p: [f64; 3]) -> [i32; 3] {
    [
        p[0].floor() as i32,
        p[1].floor() as i32,
        p[2].floor() as i32,
    ]
}

/// A trap or puzzle saving throw (Java `SavingThrow.of(victim, ability, dc).label("save.dndclasses.trap.<kind>")
/// .exposure(exposure, kind, 40).tags("trap")`).
pub struct TrapSave<'a> {
    pub ability: crate::core::Ability,
    pub dc: i32,
    /// `dart`, `flame`, `pit`, `rockfall`, `spikes`, `needle`.
    pub kind: &'a str,
    /// `trap@<pos long>` or `puzzle:<ward pos long>`.
    pub exposure: &'a str,
    pub halves_damage: bool,
    /// Shows `save.dndclasses.trap.<kind>.success|failure` with the roll.
    pub messages: bool,
    /// Also tagged `poison` (the needle).
    pub poison: bool,
}

/// Rolls a [`TrapSave`] with the d20 saves.
pub fn save(
    host: &mut dyn ServerHost,
    target: EntityRef,
    s: TrapSave<'_>,
) -> crate::d20::SaveResult {
    let creature = crate::d20::Creature::of(host, target);
    let mut b = crate::d20::saves::of(creature, s.ability, s.dc)
        .label(format!("save.dndclasses.trap.{}", s.kind).as_str())
        .exposure(s.exposure, s.kind, 40)
        .tags(if s.poison {
            &["trap", "poison"]
        } else {
            &["trap"]
        });
    if s.halves_damage {
        b = b.halves_damage();
    }
    if s.messages {
        b = b
            .on_success(format!("save.dndclasses.trap.{}.success", s.kind).as_str())
            .on_failure(format!("save.dndclasses.trap.{}.failure", s.kind).as_str());
    }
    b.roll(host)
}

/// Java `TrapTriggerBlockEntity.exposureKey`.
pub fn trap_exposure(pos: [i32; 3]) -> String {
    format!("trap@{}", super::ward::pos_as_long(pos))
}

/// Trap damage (`dndclasses:trap`).
pub fn trap_damage(host: &mut dyn ServerHost, victim: EntityRef, amount: f32) {
    victim.hurt(host, "dndclasses:trap", amount, None, None);
}

/// Not a creative or spectator player.
pub fn affected(host: &mut dyn ServerHost, e: EntityRef) -> bool {
    match e.uuid(host).and_then(|u| host.player(u)) {
        Some(p) => !matches!(
            p.game_mode(host),
            Some(GameMode::Creative | GameMode::Spectator)
        ),
        None => true,
    }
}

/// The trap DC for a challenge tier: 12 / 13 / 15 / 17 (as for locks).
pub fn trap_dc(tier: i32) -> i32 {
    [12, 13, 15, 17][(tier.clamp(1, 4) - 1) as usize]
}
