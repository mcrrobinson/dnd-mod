//! Dragonborn Breath Weapon (Java `Race/BreathWeapon`): the racial key breathes the ancestry's element
//! in a 6-block, 60-degree cone. 6 + half the class level damage, 60 s cooldown.
//!
//! - Ember: fire damage and 5 s of burning.
//! - Frost: freezing damage, puts out fire, 3 s of Freeze on a failed save.
//! - Storm: lightning damage, Glowing for 2 s, and an arc to the nearest other target within 4 blocks
//!   of the first for half damage.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BlockFace, BlockState, BlockUpdateFlags,
    ClientHost, ClipBlock, ClipFluid, Compound, DrawContext, GameRuleValue, Holder, LevelRef,
    LivingRef, PayloadCodec, PlayerRef, ServerHost, Tag, Text,
};

use super::{DragonAncestry, ancestry_of, data, get_long, now, remaining, save_data};
use crate::classes::common;
use crate::classes::fx;
use crate::classes::particles;
use crate::classes::skills;
use crate::core::Ability;
use crate::core::DndRace;
use crate::d20;

pub const RANGE: f64 = 6.0;
pub const HALF_ANGLE_DEG: f64 = 30.0;
pub const BASE_DAMAGE: f32 = 6.0;
pub const COOLDOWN_TICKS: i64 = 60 * 20;
pub const BURN_TICKS: i32 = 5 * 20;
pub const FREEZE_TICKS: i32 = 3 * 20;
pub const ARC_RANGE: f64 = 4.0;
/// Ember's chance per ray to light a flammable block it hits.
pub const IGNITE_CHANCE: f32 = 0.15;
pub const GLOW_TICKS: i32 = 2 * 20;
pub const READY_AT_KEY: &str = "breathReadyAt";
pub const TOTAL_KEY: &str = "breathCooldown";
/// The racial key's id under this mod on Options > Controls.
/// Registered by the shared key list (`client::keys::RACIAL`).
pub const KEY_ID: &str = crate::client::keys::RACIAL;
pub const KEY_LABEL: &str = "key.dnd-classes.racial";
pub const PAYLOAD: &str = "dndclasses:racial_power";

/// Client to server: the racial key was pressed.
#[derive(Clone, Debug, Default, PartialEq, PayloadCodec)]
pub struct RacialPowerRequest {}

/// 6 + floor(class level / 2).
pub fn base_damage(class_level: u8) -> f32 {
    BASE_DAMAGE + f32::from(class_level / 2)
}

/// Whether `point` is within the cone's half-angle of `look` from `eye`.
pub fn within_angle(eye: [f64; 3], look: [f64; 3], point: [f64; 3]) -> bool {
    let to = [point[0] - eye[0], point[1] - eye[1], point[2] - eye[2]];
    let length = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
    length < 1.0e-4
        || (to[0] * look[0] + to[1] * look[1] + to[2] * look[2]) / length
            >= HALF_ANGLE_DEG.to_radians().cos()
}

fn damage_type(ancestry: DragonAncestry) -> &'static str {
    match ancestry {
        DragonAncestry::Frost => "dndclasses:frost_breath",
        DragonAncestry::Storm => "dndclasses:dragonborn_lightning",
        _ => "dndclasses:dragonborn_fire",
    }
}

/// The racial key (`useRacialPower`).
pub fn use_racial_power(host: &mut dyn ServerHost, player: u128) {
    let Some(p) = host.player(player) else {
        return;
    };
    let Some(living) = host.living(p.entity()) else {
        return;
    };
    if !common::is_alive(host, living) || p.is_spectator(host).unwrap_or(false) {
        return;
    }
    if !d20::conditions::can_act(d20::Creature::player(p)) {
        return;
    }
    let ancestry = ancestry_of(host, player);
    if common::race_of(host, player) != DndRace::Dragonborn || ancestry == DragonAncestry::None {
        common::action_bar(
            host,
            p,
            common::msg("racial.none", "Your race has no racial power", "gray"),
        );
        return;
    }
    let left = remaining(
        get_long(&data(host, p), READY_AT_KEY),
        now(host, p),
        COOLDOWN_TICKS,
    );
    if left > 0 && !p.is_creative(host).unwrap_or(false) {
        let text = common::msg_args(
            "breath.cooldown",
            "Breath Weapon recharges in %s s",
            "red",
            vec![Text::literal(((left + 19) / 20).to_string())],
        );
        common::action_bar(host, p, text);
        return;
    }
    breathe(host, p, ancestry);
}

/// Breathes now and starts the cooldown.
pub fn breathe(host: &mut dyn ServerHost, p: PlayerRef, ancestry: DragonAncestry) {
    let me = p.entity();
    let (Some(eye), Some(look), Some(level)) =
        (me.eye_position(host), me.view_vector(host), p.level(host))
    else {
        return;
    };
    // `BreathWeapon.MODIFY`: the Dragon Temple shrine's Blessing of the Ancestors is the only modifier.
    let base = base_damage(common::class_level(host, p.uuid()));
    let (damage, cooldown) =
        crate::world::layout::temple::shrine::modify_breath(host, p, base, COOLDOWN_TICKS as i32);
    let mut d = data(host, p);
    d.insert(
        READY_AT_KEY.into(),
        Tag::Long(now(host, p) + i64::from(cooldown)),
    );
    d.insert(TOTAL_KEY.into(), Tag::Int(cooldown));
    save_data(host, p, d);
    let dc = save_dc(host, p);

    let r = RANGE + 1.0;
    let mut targets: Vec<(f64, LivingRef)> = common::living_in_box(
        host,
        me,
        [eye[0] - r, eye[1] - r, eye[2] - r],
        [eye[0] + r, eye[1] + r, eye[2] + r],
    )
    .into_iter()
    .filter(|l| l.entity() != me && common::is_alive(host, *l) && !is_friendly(host, p.uuid(), *l))
    .collect::<Vec<_>>()
    .into_iter()
    .filter_map(|l| {
        let e = l.entity();
        let target_eye = e.eye_position(host)?;
        let pos = e.position(host)?;
        let h = e.dimensions(host).map_or(1.8, |d| d[1]);
        let middle = [pos[0], pos[1] + h / 2.0, pos[2]];
        let d2 = (middle[0] - eye[0]).powi(2)
            + (middle[1] - eye[1]).powi(2)
            + (middle[2] - eye[2]).powi(2);
        let in_cone = d2 <= (RANGE + h / 2.0).powi(2)
            && (within_angle(eye, look, target_eye) || within_angle(eye, look, middle));
        (in_cone && level.line_of_sight(host, eye, target_eye).unwrap_or(false)).then_some((d2, l))
    })
    .collect();
    targets.sort_by(|a, b| a.0.total_cmp(&b.0));
    let hit_list: Vec<LivingRef> = targets.iter().map(|t| t.1).collect();
    for target in &hit_list {
        hit(host, p, ancestry, *target, damage, dc);
    }
    if ancestry == DragonAncestry::Storm
        && let Some(first) = hit_list.first().copied()
        && let Some(arc) = arc_target(host, p, first, &hit_list)
    {
        hit(host, p, ancestry, arc, damage / 2.0, dc);
        arc_particles(host, first, arc);
    }
    affect_blocks(host, p, ancestry, eye, look);
    cone_particles(host, p, ancestry, eye, look);
    match ancestry {
        DragonAncestry::Frost => {
            fx::sound_pitched(host, me, "minecraft:entity.player.hurt_freeze", 1.0, 0.6)
        }
        DragonAncestry::Storm => {
            fx::sound_pitched(host, me, "minecraft:entity.lightning_bolt.impact", 0.8, 1.4)
        }
        _ => fx::sound_pitched(host, me, "minecraft:entity.blaze.shoot", 1.0, 0.7),
    }
}

// ---- The cooldown icon (client) ----

/// The owner's Breath Weapon HUD state (Java `S2C_COOLDOWN`): synced, refreshed every second.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BreathView {
    pub usable: bool,
    pub ancestry: DragonAncestry,
    /// Game time the breath is ready again.
    pub ready_at: i64,
    /// Length of the cooldown in ticks.
    pub total: i32,
}

fn encode_view(v: &BreathView) -> Result<Compound, AttachmentError> {
    let mut d = Compound::new();
    d.insert("usable".into(), Tag::Byte(i8::from(v.usable)));
    d.insert("ancestry".into(), Tag::Int(v.ancestry.value()));
    d.insert("readyAt".into(), Tag::Long(v.ready_at));
    d.insert("total".into(), Tag::Int(v.total));
    Ok(d)
}

fn decode_view(d: &Compound) -> Result<BreathView, AttachmentError> {
    Ok(BreathView {
        usable: matches!(d.get(&"usable".into()), Some(Tag::Byte(b)) if *b != 0),
        ancestry: match d.get(&"ancestry".into()) {
            Some(Tag::Int(i)) => DragonAncestry::from_value(*i).unwrap_or_default(),
            _ => DragonAncestry::None,
        },
        ready_at: get_long(d, "readyAt"),
        total: match d.get(&"total".into()) {
            Some(Tag::Int(i)) => *i,
            _ => COOLDOWN_TICKS as i32,
        },
    })
}

pub static BREATH_VIEW: AttachmentType<BreathView> = AttachmentType {
    namespace: "dndclasses",
    name: "breath_view",
    default: BreathView::default,
    codec: Some(AttachmentCodec {
        encode: encode_view,
        decode: decode_view,
    }),
    copy_on_death: false,
    sync: true,
};

/// From the race player tick, once a second: the HUD state, written only when it changes.
pub fn sync_view(host: &mut dyn ServerHost, p: PlayerRef, race: DndRace) {
    let ancestry = ancestry_of(host, p.uuid());
    let d = data(host, p);
    let view = BreathView {
        usable: race == DndRace::Dragonborn && ancestry != DragonAncestry::None,
        ancestry,
        ready_at: get_long(&d, READY_AT_KEY),
        total: match d.get(&TOTAL_KEY.into()) {
            Some(Tag::Int(i)) if *i > 0 => *i,
            _ => COOLDOWN_TICKS as i32,
        },
    };
    let holder = Holder::Player(p.uuid());
    if BREATH_VIEW.get(host, holder).ok() != Some(view) {
        let _ = BREATH_VIEW.set(host, holder, view);
    }
}

fn client_view() -> &'static std::sync::Mutex<BreathView> {
    static V: std::sync::OnceLock<std::sync::Mutex<BreathView>> = std::sync::OnceLock::new();
    V.get_or_init(Default::default)
}

/// `client_tick_post`: copies the local player's synced state for the HUD draw.
pub fn client_tick(host: &mut dyn ClientHost) {
    let view = host
        .local_player()
        .and_then(|p| {
            BREATH_VIEW
                .get_existing(host, Holder::Player(p.uuid()))
                .ok()
                .flatten()
        })
        .unwrap_or_default();
    if let Ok(mut v) = client_view().lock() {
        *v = view;
    }
}

/// The cooldown icon right of the mana bar (Java `BreathWeaponClient.renderIcon`): the ancestry's
/// glyph, greyed from the top while recharging. `now` is the level's game time.
pub fn draw_icon(draw: &mut dyn DrawContext, x: f32, y: f32, now: i64) {
    let Some(v) = client_view().lock().ok().map(|v| *v) else {
        return;
    };
    let sprite = match v.ancestry {
        DragonAncestry::Ember => "dndclasses:power/breath_ember",
        DragonAncestry::Frost => "dndclasses:power/breath_frost",
        DragonAncestry::Storm => "dndclasses:power/breath_storm",
        _ => return,
    };
    if !v.usable {
        return;
    }
    draw.sprite(sprite, [0.0, 0.0, 9.0, 9.0], [x, y, 9.0, 9.0], None);
    let covered = covered_rows(v.ready_at - now, v.total);
    if covered > 0 {
        draw.fill([x, y, 9.0, covered as f32], 0xB000_0000);
    }
}

/// Rows of the 9-pixel icon greyed out with `left` ticks of `total` to go.
pub fn covered_rows(left: i64, total: i32) -> i32 {
    if left <= 0 {
        return 0;
    }
    let total = i64::from(total.max(1));
    ((9 * left.min(total)) as f64 / total as f64).ceil() as i32
}

// ---- Block effects ----

/// Ember lights flammable blocks it hits (15% each, with fire spread and mob griefing on); Frost
/// freezes water sources in the cone.
fn affect_blocks(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    ancestry: DragonAncestry,
    eye: [f64; 3],
    look: [f64; 3],
) {
    let Some(level) = p.level(host) else {
        return;
    };
    match ancestry {
        DragonAncestry::Frost => freeze_water(host, level, eye, look),
        DragonAncestry::Ember
            if rule_on(host, level, FIRE_RULES) && rule_on(host, level, GRIEFING_RULES) =>
        {
            ignite_blocks(host, p, level, eye)
        }
        _ => {}
    }
}

/// Fire spread's rule (`doFireTick` before the snake-case ids), first id the server knows.
const FIRE_RULES: &[&str] = &[
    "fire_spread_radius_around_player",
    "spread_fire",
    "do_fire_tick",
];
const GRIEFING_RULES: &[&str] = &["mob_griefing"];

/// Whether the first known rule of `ids` is on (a whole-number rule counts when it isn't 0); on
/// when none is known.
fn rule_on(host: &mut dyn ServerHost, level: LevelRef, ids: &[&str]) -> bool {
    ids.iter()
        .find_map(|id| level.game_rule(host, id).ok().flatten())
        .is_none_or(|v| match v {
            GameRuleValue::Bool(b) => b,
            GameRuleValue::Int(i) => i != 0,
            _ => true,
        })
}

/// A unit look vector from pitch and yaw in degrees (`Vec3d.fromPolar`).
pub fn from_polar(pitch: f32, yaw: f32) -> [f64; 3] {
    let (pitch, yaw) = (f64::from(pitch).to_radians(), f64::from(yaw).to_radians());
    [
        -yaw.sin() * pitch.cos(),
        -pitch.sin(),
        yaw.cos() * pitch.cos(),
    ]
}

fn face_offset(face: BlockFace) -> [i32; 3] {
    match face {
        BlockFace::Down => [0, -1, 0],
        BlockFace::Up => [0, 1, 0],
        BlockFace::North => [0, 0, -1],
        BlockFace::South => [0, 0, 1],
        BlockFace::West => [-1, 0, 0],
        _ => [1, 0, 0],
    }
}

/// Blocks fire can catch on: Java's burnable materials (wood, leaves, wool, carpet, plants, TNT).
// TODO(horizon-api): no flammability query (`FireBlock` ignite odds); these tags stand in.
const BURNABLE_TAGS: &[&str] = &[
    "minecraft:logs_that_burn",
    "minecraft:planks",
    "minecraft:wooden_slabs",
    "minecraft:wooden_stairs",
    "minecraft:wooden_fences",
    "minecraft:fence_gates",
    "minecraft:wooden_doors",
    "minecraft:wooden_trapdoors",
    "minecraft:leaves",
    "minecraft:wool",
    "minecraft:wool_carpets",
    "minecraft:bamboo_blocks",
    "minecraft:saplings",
    "minecraft:flowers",
];
const BURNABLE_BLOCKS: &[&str] = &[
    "minecraft:tnt",
    "minecraft:bookshelf",
    "minecraft:chiseled_bookshelf",
    "minecraft:hay_block",
    "minecraft:short_grass",
    "minecraft:tall_grass",
    "minecraft:fern",
    "minecraft:large_fern",
    "minecraft:dead_bush",
    "minecraft:vine",
    "minecraft:bamboo",
    "minecraft:scaffolding",
    "minecraft:dried_kelp_block",
    "minecraft:target",
];

fn burnable(host: &mut dyn ServerHost, state: BlockState) -> bool {
    skills::block_id(host, state).is_some_and(|id| BURNABLE_BLOCKS.contains(&id.as_str()))
        || BURNABLE_TAGS
            .iter()
            .any(|tag| skills::block_in_tag(host, state, tag))
}

fn is_air(host: &mut dyn ServerHost, state: BlockState) -> bool {
    skills::block_id(host, state).is_some_and(|id| id.ends_with(":air") || id.ends_with("_air"))
}

fn ignite_blocks(host: &mut dyn ServerHost, p: PlayerRef, level: LevelRef, eye: [f64; 3]) {
    let Some([yaw, pitch]) = p.entity().rotation(host) else {
        return;
    };
    let Some(fire) = host.block_state_id("minecraft:fire") else {
        return;
    };
    for d_pitch in (-20..=20).step_by(10) {
        for d_yaw in (-30..=30).step_by(10) {
            let dir = from_polar(pitch + d_pitch as f32, yaw + d_yaw as f32);
            let to = [
                eye[0] + dir[0] * RANGE,
                eye[1] + dir[1] * RANGE,
                eye[2] + dir[2] * RANGE,
            ];
            // TODO(horizon-api): Java's ray stops at fluids too (`FluidHandling.ANY`); only `None` exists.
            let Some(hit) = level.clip(host, eye, to, ClipBlock::Collider, ClipFluid::None) else {
                continue;
            };
            if hit.miss || !skills::chance(IGNITE_CHANCE) {
                continue;
            }
            let Some(state) = level.block_state(host, hit.block) else {
                continue;
            };
            if !burnable(host, state) {
                continue;
            }
            let o = face_offset(hit.face);
            let fire_pos = [
                hit.block[0] + o[0],
                hit.block[1] + o[1],
                hit.block[2] + o[2],
            ];
            if level
                .block_state(host, fire_pos)
                .is_some_and(|s| is_air(host, s))
            {
                let _ = level.set_block(
                    host,
                    fire_pos,
                    fire,
                    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                );
            }
        }
    }
}

/// Water sources with air above, in range and in the cone, turn to frosted ice (a bridge).
fn freeze_water(host: &mut dyn ServerHost, level: LevelRef, eye: [f64; 3], look: [f64; 3]) {
    let (Some(water), Some(ice)) = (
        host.block_state_id("minecraft:water"),
        host.block_state_id("minecraft:frosted_ice"),
    ) else {
        return;
    };
    let r = RANGE.ceil() as i32;
    let center = eye.map(|c| c.floor() as i32);
    for x in -r..=r {
        for y in -r..=r {
            for z in -r..=r {
                let pos = [center[0] + x, center[1] + y, center[2] + z];
                let top = [
                    f64::from(pos[0]) + 0.5,
                    f64::from(pos[1]) + 1.0,
                    f64::from(pos[2]) + 0.5,
                ];
                let d2 = (top[0] - eye[0]).powi(2)
                    + (top[1] - eye[1]).powi(2)
                    + (top[2] - eye[2]).powi(2);
                if d2 > RANGE * RANGE || !within_angle(eye, look, top) {
                    continue;
                }
                if level.block_state(host, pos) != Some(water) {
                    continue;
                }
                let above = [pos[0], pos[1] + 1, pos[2]];
                if !level
                    .block_state(host, above)
                    .is_some_and(|s| is_air(host, s))
                {
                    continue;
                }
                // `World.canPlace`: no entity stands in the block.
                let min = pos.map(f64::from);
                let blocked = level
                    .entities_in(host, min, [min[0] + 1.0, min[1] + 1.0, min[2] + 1.0])
                    .is_some_and(|v| !v.is_empty());
                if blocked {
                    continue;
                }
                // TODO(horizon-api): Java schedules the ice's melt tick (60-120 ticks); with no
                // block-tick scheduling here, the ice melts on its random ticks.
                let _ = level.set_block(
                    host,
                    pos,
                    ice,
                    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                );
            }
        }
    }
}

pub const SAVE_TAG: &str = "racial_breath";
pub const SAVE_LABEL: &str = "save.dndclasses.dragonborn_breath";
pub const SAVE_EFFECT: &str = "save.dndclasses.effect.dragonborn_breath";

/// 8 + CON modifier + proficiency bonus.
pub fn save_dc(host: &mut dyn ServerHost, p: PlayerRef) -> i32 {
    let sheet = d20::sheet::sheet(host, p);
    8 + sheet.modifier(Ability::Con) + sheet.proficiency_bonus
}

fn is_friendly(host: &mut dyn ServerHost, player: u128, target: LivingRef) -> bool {
    common::same_party(host, player, target.entity()) || common::is_pet_of(host, target, player)
}

fn hit(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    ancestry: DragonAncestry,
    target: LivingRef,
    damage: f32,
    dc: i32,
) {
    let me = p.entity();
    let e = target.entity();
    // A DEX save for half damage and a lighter rider (Java `DragonSaves.save`), one per breath.
    let save = d20::saves::of(d20::Creature::of(host, e), Ability::Dex, dc)
        .label(SAVE_LABEL)
        .exposure_entity(Some(me), SAVE_TAG, 20)
        .tags(&[SAVE_TAG, "dragon"])
        .halves_damage()
        .on_success(SAVE_EFFECT)
        .roll(host);
    if e.hurt(
        host,
        damage_type(ancestry),
        save.damage(damage),
        Some(me),
        Some(me),
    ) != Some(true)
    {
        return;
    }
    match ancestry {
        DragonAncestry::Ember => {
            let current = e.fire_ticks(host).unwrap_or(0);
            e.set_remaining_fire_ticks(host, current.max(save.duration(BURN_TICKS)));
        }
        DragonAncestry::Frost => {
            e.extinguish_fire(host);
            if save.failed() {
                common::add_effect(host, target, "dndclasses:freeze", FREEZE_TICKS, 0);
            }
        }
        DragonAncestry::Storm => {
            common::add_effect_flags(
                host,
                target,
                "minecraft:glowing",
                GLOW_TICKS,
                0,
                false,
                false,
                true,
            );
        }
        DragonAncestry::None => {}
    }
}

fn arc_target(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    first: LivingRef,
    hit: &[LivingRef],
) -> Option<LivingRef> {
    let from = first.entity().position(host)?;
    let level = first.entity().level(host)?;
    let from_eye = first.entity().eye_position(host)?;
    common::living_within(host, first.entity(), from, ARC_RANGE)
        .into_iter()
        .filter(|l| {
            l.entity() != p.entity()
                && *l != first
                && !hit.contains(l)
                && common::is_alive(host, *l)
                && !is_friendly(host, p.uuid(), *l)
                && l.entity()
                    .eye_position(host)
                    .is_some_and(|to| level.line_of_sight(host, from_eye, to).unwrap_or(false))
        })
        .collect::<Vec<_>>()
        .into_iter()
        .min_by(|a, b| {
            let da = a.entity().distance_to_sqr(host, from).unwrap_or(f64::MAX);
            let db = b.entity().distance_to_sqr(host, from).unwrap_or(f64::MAX);
            da.total_cmp(&db)
        })
}

fn arc_particles(host: &mut dyn ServerHost, from: LivingRef, to: LivingRef) {
    let (Some(a), Some(b)) = (from.entity().position(host), to.entity().position(host)) else {
        return;
    };
    let distance = ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
    let steps = ((distance * 4.0) as i32).max(4);
    for i in 0..=steps {
        let t = f64::from(i) / f64::from(steps);
        let at = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + 1.0 + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        fx::particles_at(
            host,
            from.entity(),
            "minecraft:electric_spark",
            at,
            2,
            [0.05; 3],
            0.0,
        );
    }
}

/// Ticks a breath keeps puffing particles (Java `BreathWeaponClient.PUFF_TICKS`).
pub const PUFF_TICKS: i32 = 8;
/// Puffs thrown along the cone each tick.
const PUFFS_PER_TICK: usize = 18;

/// A breath still puffing: Java draws it on each client from `S2C_BREATH`; here the server sends
/// the same particles, a tick at a time, to everyone near.
#[derive(Clone, Copy, Debug)]
struct Puff {
    level: LevelRef,
    origin: [f64; 3],
    aim: [f64; 3],
    ancestry: DragonAncestry,
    ticks_left: i32,
    rng: u64,
}

fn puffs() -> &'static Mutex<HashMap<u128, Puff>> {
    static P: OnceLock<Mutex<HashMap<u128, Puff>>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Starts the cone's particles: a little in front of the mouth, as Java's.
fn cone_particles(
    host: &mut dyn ServerHost,
    p: PlayerRef,
    ancestry: DragonAncestry,
    eye: [f64; 3],
    look: [f64; 3],
) {
    let Some(level) = p.entity().level(host) else {
        return;
    };
    let origin = [
        eye[0] + look[0] * 0.6,
        eye[1] + look[1] * 0.6 - 0.15,
        eye[2] + look[2] * 0.6,
    ];
    let rng = (p.uuid() as u64) ^ (now(host, p) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    let puff = Puff {
        level,
        origin,
        aim: look,
        ancestry,
        ticks_left: PUFF_TICKS,
        rng,
    };
    puffs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(p.uuid(), puff);
}

/// Every server tick for each player: one tick of their breath's particles, if it is puffing.
pub fn puff_tick(host: &mut dyn ServerHost, p: PlayerRef) {
    let puff = {
        let mut map = puffs().lock().unwrap_or_else(|e| e.into_inner());
        let Some(puff) = map.get_mut(&p.uuid()) else {
            return;
        };
        puff.ticks_left -= 1;
        let copy = *puff;
        if puff.ticks_left <= 0 {
            map.remove(&p.uuid());
        }
        copy
    };
    if p.entity().level(host) != Some(puff.level) {
        return;
    }
    let mut puff = puff;
    spawn_puff(host, &mut puff);
    if let Some(stored) = puffs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&p.uuid())
    {
        stored.rng = puff.rng;
    }
}

fn next_unit(rng: &mut u64) -> f64 {
    *rng ^= *rng << 13;
    *rng ^= *rng >> 7;
    *rng ^= *rng << 17;
    (*rng >> 11) as f64 / (1u64 << 53) as f64
}

fn next_gaussian(rng: &mut u64) -> f64 {
    let u = next_unit(rng).max(1e-12);
    let v = next_unit(rng);
    (-2.0 * u.ln()).sqrt() * (std::f64::consts::TAU * v).cos()
}

fn normalize(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l < 1e-9 {
        return v;
    }
    [v[0] / l, v[1] / l, v[2] / l]
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The axes across the cone: Java `aim × (x or y)` and `side × aim`.
fn cone_axes(aim: [f64; 3]) -> ([f64; 3], [f64; 3]) {
    let other = if aim[1].abs() > 0.9 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let side = normalize(cross(aim, other));
    (side, cross(side, aim))
}

/// The speed that carries a breath puff `length` blocks before its drag stops it.
pub fn puff_speed(length: f64) -> f64 {
    length / particles::dragon_flame_reach()
}

/// Java `BreathWeaponClient.spawn`: a tick of a breath, styled like the dragons' breaths.
fn spawn_puff(host: &mut dyn ServerHost, puff: &mut Puff) {
    let cone_tan = HALF_ANGLE_DEG.to_radians().tan();
    let aim = puff.aim;
    let (side, up) = cone_axes(aim);
    let length = RANGE - 0.6;
    let at_along = |d: [f64; 3], k: f64| {
        [
            puff.origin[0] + d[0] * k,
            puff.origin[1] + d[1] * k,
            puff.origin[2] + d[2] * k,
        ]
    };
    for _ in 0..PUFFS_PER_TICK {
        let a = next_gaussian(&mut puff.rng) * cone_tan * 0.5;
        let b = next_gaussian(&mut puff.rng) * cone_tan * 0.5;
        let dir = normalize([
            aim[0] + side[0] * a + up[0] * b,
            aim[1] + side[1] * a + up[1] * b,
            aim[2] + side[2] * a + up[2] * b,
        ]);
        match puff.ancestry {
            DragonAncestry::Storm => {
                // Sparks hang along the cone where they appear, so draw the whole cone each tick
                let at = at_along(dir, next_unit(&mut puff.rng) * length);
                fling(host, puff.level, "minecraft:electric_spark", at, dir, 0.05);
            }
            ancestry => {
                let id = if ancestry == DragonAncestry::Frost {
                    particles::DRAGON_FROST
                } else {
                    particles::DRAGON_FLAME
                };
                let speed = puff_speed(length) * (0.75 + next_unit(&mut puff.rng) * 0.3);
                fling(host, puff.level, id, puff.origin, dir, speed);
            }
        }
    }
    // A few extras through the cone: snowflakes, end-rod glints, or loose flames
    for _ in 0..4 {
        let along = length * next_unit(&mut puff.rng);
        let radius = 0.2 + along * cone_tan * 0.6;
        let (g1, g2) = (
            next_gaussian(&mut puff.rng) * radius,
            next_gaussian(&mut puff.rng) * radius,
        );
        let at = [
            puff.origin[0] + aim[0] * along + side[0] * g1 + up[0] * g2,
            puff.origin[1] + aim[1] * along + side[1] * g1 + up[1] * g2,
            puff.origin[2] + aim[2] * along + side[2] * g1 + up[2] * g2,
        ];
        let (id, v) = match puff.ancestry {
            DragonAncestry::Frost => (
                "minecraft:snowflake",
                [aim[0] * 0.1, aim[1] * 0.1, aim[2] * 0.1],
            ),
            DragonAncestry::Storm => (
                "minecraft:end_rod",
                [aim[0] * 0.05, aim[1] * 0.05, aim[2] * 0.05],
            ),
            _ => (
                "minecraft:flame",
                [aim[0] * 0.1, aim[1] * 0.1 + 0.03, aim[2] * 0.1],
            ),
        };
        fling(host, puff.level, id, at, v, 1.0);
    }
}

/// One particle with an exact velocity `dir * speed`: `sendParticles` with a count of 0 takes its
/// spread as the direction and its speed as the scale.
fn fling(
    host: &mut dyn ServerHost,
    level: LevelRef,
    id: &str,
    at: [f64; 3],
    dir: [f64; 3],
    speed: f64,
) {
    fx::particles_in(host, level, id, at, 0, dir, speed);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puffs_reach_the_cone_end() {
        let v = puff_speed(RANGE - 0.6);
        let travelled: f64 = (0..particles::DRAGON_FLAME_AGE)
            .map(|i| v * particles::DRAGON_FLAME_DRAG.powi(i))
            .sum();
        assert!((travelled - (RANGE - 0.6)).abs() < 1e-9);
    }

    #[test]
    fn cone_axes_are_square() {
        for aim in [
            [0.0, 0.0, 1.0],
            [0.0, -1.0, 0.0],
            normalize([1.0, 0.5, -2.0]),
        ] {
            let (side, up) = cone_axes(aim);
            let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
            assert!(dot(side, aim).abs() < 1e-9 && dot(up, aim).abs() < 1e-9);
            assert!(dot(side, up).abs() < 1e-9 && (dot(up, up) - 1.0).abs() < 1e-9);
        }
    }

    #[test]
    fn puff_random_stays_in_range() {
        let mut rng = 0x1234_5678_9ABC_DEF1;
        for _ in 0..1000 {
            assert!((0.0..1.0).contains(&next_unit(&mut rng)));
        }
    }

    #[test]
    fn damage_by_level() {
        assert_eq!(base_damage(0), 6.0);
        assert_eq!(base_damage(10), 11.0);
        assert_eq!(base_damage(11), 11.0);
    }

    #[test]
    fn cone() {
        let eye = [0.0, 0.0, 0.0];
        let look = [1.0, 0.0, 0.0];
        assert!(within_angle(eye, look, [5.0, 0.0, 1.0]));
        assert!(!within_angle(eye, look, [1.0, 0.0, 1.0]));
        assert!(!within_angle(eye, look, [-3.0, 0.0, 0.0]));
    }

    #[test]
    fn icon_cover() {
        assert_eq!(covered_rows(0, 1200), 0);
        assert_eq!(covered_rows(1200, 1200), 9);
        assert_eq!(covered_rows(1, 1200), 1);
        assert_eq!(covered_rows(600, 1200), 5);
    }

    #[test]
    fn polar() {
        let south = from_polar(0.0, 0.0);
        assert!((south[2] - 1.0).abs() < 1e-9 && south[0].abs() < 1e-9);
        let west = from_polar(0.0, 90.0);
        assert!((west[0] + 1.0).abs() < 1e-9);
        let down = from_polar(90.0, 0.0);
        assert!((down[1] + 1.0).abs() < 1e-9);
        assert_eq!(face_offset(BlockFace::Up), [0, 1, 0]);
    }
}
