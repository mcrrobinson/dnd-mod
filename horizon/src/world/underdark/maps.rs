//! Underdark maps (Java `UnderdarkMaps`, `UnderdarkMapColors` and `mixin/FilledMapMixin`).
//!
//! **Drawing.** Vanilla draws a map of a level with a ceiling as stone-and-dirt noise. The Java redirects that so
//! Underdark maps draw the cave floor at the holder's level instead ([`surface_y`]). Horizon has no hook into
//! `MapItem.update`, so this module draws them itself ([`server_tick`]). An unlocked Underdark map someone holds
//! in the Underdark is locked, so vanilla's noise stops, and marked as ours. From then on, the same column strip
//! vanilla would update each tick is drawn from the blocks ([`paint_strip`], a port of `updateColors` with the
//! Java's redirects). A map someone locked at a cartography table has no mark and is left alone.
//!
//! **Explorer maps.** `/underdark map <kind>` and [`rift_map`] give a map of the target's level centred on the
//! nearest destination of a kind (the `#dndclasses:underdark_maps/<kind>` structure tags).

use mod_api::{
    Compound, Hand, HostBlockStates, ItemStack, LevelRef, PlayerRef, ServerHost, StructureSearch,
    Tag, Text,
};

use crate::world::layout::canvas::Pos;

pub const SCAN_ABOVE_FEET: i32 = 2;
pub const SCAN_TOP: i32 = -70;
/// The depth explorer maps sample biomes at (`EXPLORER_BIOME_Y`).
pub const EXPLORER_BIOME_Y: i32 = -180;
/// How far explorer maps look for a destination (placement cells, `/locate`'s 100).
pub const SEARCH_RADIUS: i32 = 100;
/// The item data key saying which kind of Underdark map a stack is.
pub const KIND_KEY: &str = "UnderdarkMap";
/// The item data key a Rift Map keeps its target under.
pub const RIFT_TARGET: &str = "dndclassesRiftTarget";
/// The item data key marking a map this module locked to draw it.
pub const PAINTED: &str = "dndclassesUnderdarkPainted";

/// `MapColor.WATER`.
const WATER: u8 = 12;
/// `MapColor.CLEAR`.
const CLEAR: u8 = 0;

/// The kinds of Underdark explorer map.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    DrowOutpost,
    DuergarHold,
    Rift,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::DrowOutpost, Kind::DuergarHold, Kind::Rift];

    pub fn id(self) -> &'static str {
        match self {
            Kind::DrowOutpost => "drow_outpost",
            Kind::DuergarHold => "duergar_hold",
            Kind::Rift => "rift",
        }
    }

    pub fn by_id(id: &str) -> Option<Kind> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// The structure tag of its destinations.
    pub fn destinations(self) -> String {
        format!("#dndclasses:underdark_maps/{}", self.id())
    }

    pub fn title(self) -> Text {
        Text::translate(
            format!("item.dndclasses.underdark_map.{}", self.id()),
            vec![],
        )
    }
}

// ---- drawing -------------------------------------------------------------------------------

/// Where a column's top is on an Underdark map: the first block from two over the holder's feet (no higher than
/// [`SCAN_TOP`]) down that has a map colour (`UnderdarkMapColors.surfaceY`).
pub fn surface_y(feet_y: i32, bottom: i32, mut has_color: impl FnMut(i32) -> bool) -> i32 {
    let start = (feet_y + SCAN_ABOVE_FEET).clamp(bottom + 1, SCAN_TOP);
    (bottom + 1..=start)
        .rev()
        .find(|&y| has_color(y))
        .unwrap_or(bottom)
}

/// One block column as the map sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sample {
    /// Its map colour (`MapColor.id`).
    pub color: u8,
    /// The height `updateColors` adds up (the top block's y).
    pub height: i32,
    /// How deep the fluid at its top is, in blocks.
    pub depth: i32,
}

/// `MapColor.Brightness` of a pixel: 0 low, 1 normal, 2 high.
pub fn brightness(
    color: u8,
    depth: i32,
    height: f64,
    previous: f64,
    o: i32,
    p: i32,
    scale_blocks: i32,
) -> u8 {
    let odd = f64::from((o + p) & 1);
    if color == WATER {
        let f = f64::from(depth) * 0.1 + odd * 0.2;
        if f < 0.5 {
            2
        } else if f > 0.9 {
            0
        } else {
            1
        }
    } else {
        let f = (height - previous) * 4.0 / f64::from(scale_blocks + 4) + (odd - 0.5) * 0.4;
        if f > 0.6 {
            2
        } else if f < -0.6 {
            0
        } else {
            1
        }
    }
}

/// The map's geometry and its holder, as `updateColors` takes them.
pub struct Strip {
    pub center: [i32; 2],
    pub scale: u8,
    /// The holder's block x and z.
    pub holder: [i32; 2],
    /// The holder's update step (`holder.step`); the strip drawn is the columns with `o & 15 == step & 15`.
    pub step: i32,
    /// Whether the level has a ceiling (the explore radius halves).
    pub ceiling: bool,
}

/// `MapItem.updateColors` for one tick: draws into `colors` (128 x 128, `x + z * 128`) the strip of columns the
/// step picks (and the next ones while they keep changing), sampling each block column with `sample` (None for an
/// unloaded chunk). Returns whether anything changed.
pub fn paint_strip(
    colors: &mut [u8],
    strip: &Strip,
    mut sample: impl FnMut(i32, i32) -> Option<Sample>,
) -> bool {
    let i = 1i32 << strip.scale;
    let [j, k] = strip.center;
    let l = (strip.holder[0] - j).div_euclid(i) + 64;
    let m = (strip.holder[1] - k).div_euclid(i) + 64;
    let mut n = 128 / i;
    if strip.ceiling {
        n /= 2;
    }
    let mut changed = false;
    let mut carry = false;
    for o in l - n + 1..l + n {
        if (o & 15) != (strip.step & 15) && !carry {
            continue;
        }
        carry = false;
        let mut previous = 0.0;
        for p in m - n - 1..m + n {
            if o < 0 || p < -1 || o >= 128 || p >= 128 {
                continue;
            }
            let q = (o - l).pow(2) + (p - m).pow(2);
            let edge = q > (n - 2) * (n - 2);
            let r = (j.div_euclid(i) + o - 64) * i;
            let s = (k.div_euclid(i) + p - 64) * i;
            let mut counts: Vec<(u8, u32)> = Vec::new();
            let mut depth = 0;
            let mut height = 0.0;
            let mut loaded = true;
            for u in 0..i {
                for v in 0..i {
                    let Some(b) = sample(r + u, s + v) else {
                        loaded = false;
                        break;
                    };
                    depth += b.depth;
                    height += f64::from(b.height) / f64::from(i * i);
                    match counts.iter_mut().find(|(c, _)| *c == b.color) {
                        Some((_, n)) => *n += 1,
                        None => counts.push((b.color, 1)),
                    }
                }
                if !loaded {
                    break;
                }
            }
            if !loaded {
                continue;
            }
            depth /= i * i;
            // `Multisets.copyHighestCountFirst`: the most common colour, the first seen on a tie.
            let mut color = CLEAR;
            let mut best = 0;
            for (c, n) in &counts {
                if *n > best {
                    best = *n;
                    color = *c;
                }
            }
            let shade = brightness(color, depth, height, previous, o, p, i);
            previous = height;
            if p < 0 || q >= n * n || (edge && (o + p) & 1 == 0) {
                continue;
            }
            let byte = if color == CLEAR { 0 } else { color * 4 + shade };
            let at = (o + p * 128) as usize;
            if colors[at] != byte {
                colors[at] = byte;
                carry = true;
                changed = true;
            }
        }
    }
    changed
}

/// The column (x, z) of `level` as an Underdark map draws it for a holder with feet at `feet_y`.
fn sample(
    host: &dyn ServerHost,
    level: LevelRef,
    bottom: i32,
    feet_y: i32,
    x: i32,
    z: i32,
) -> Option<Sample> {
    if !level.is_loaded(host, [x, feet_y, z]) {
        return None;
    }
    let color_at = |y: i32| -> u8 {
        level
            .block_state(host, [x, y, z])
            .and_then(|s| host.block_states().map_color(s))
            .unwrap_or(CLEAR)
    };
    let top = surface_y(feet_y, bottom, |y| color_at(y) != CLEAR);
    if top <= bottom {
        // `updateColors` shows bedrock under a column with nothing in it.
        let bedrock = host
            .block_state_id("minecraft:bedrock")
            .and_then(|s| host.block_states().map_color(s));
        return Some(Sample {
            color: bedrock.unwrap_or(CLEAR),
            height: top,
            depth: 0,
        });
    }
    let fluid = level
        .fluid_state(host, [x, top, z])
        .filter(|f| !f.is_empty());
    let Some(fluid) = fluid else {
        return Some(Sample {
            color: color_at(top),
            height: top,
            depth: 0,
        });
    };
    let mut depth = 0;
    let mut y = top - 1;
    loop {
        depth += 1;
        let wet = level
            .fluid_state(host, [x, y, z])
            .is_some_and(|f| !f.is_empty());
        y -= 1;
        if y <= bottom || !wet {
            break;
        }
    }
    // `getFluidStateIfVisible`: the fluid's colour (a waterlogged block shows its water).
    let name = if fluid.fluid.id(host).contains("lava") {
        "minecraft:lava"
    } else {
        "minecraft:water"
    };
    let color = host
        .block_state_id(name)
        .and_then(|s| host.block_states().map_color(s))
        .unwrap_or(WATER);
    Some(Sample {
        color,
        height: top,
        depth,
    })
}

fn map_id(stack: &ItemStack) -> Option<i32> {
    match stack.components()?.as_nbt().get(&"minecraft:map_id".into()) {
        Some(Tag::Int(id)) => Some(*id),
        _ => None,
    }
}

/// Draws the Underdark maps players in the Underdark hold (call each server tick).
pub fn server_tick(host: &mut dyn ServerHost, tick: u64) {
    let Some(level) = host.level(super::LEVEL) else {
        return;
    };
    let Some(players) = level.online_players(host) else {
        return;
    };
    let (bottom, _) = level
        .height(host)
        .unwrap_or((super::BOTTOM_Y, super::TOP_Y));
    for player in players {
        for hand in Hand::BOTH {
            paint_held(host, level, player, hand, bottom, tick);
        }
    }
}

fn paint_held(
    host: &mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    hand: Hand,
    bottom: i32,
    tick: u64,
) {
    let Some(living) = host.living(player.entity()) else {
        return;
    };
    let Some(mut stack) = living.hand_item(host, hand) else {
        return;
    };
    let Some(id) = map_id(&stack) else { return };
    let Some(state) = level.map_data(host, id) else {
        return;
    };
    if state.dimension != super::LEVEL {
        return;
    }
    let mut data = crate::tavern::item_data(&stack);
    let ours = data.contains_key(&PAINTED.into());
    if state.locked && !ours {
        return; // locked by a player at a cartography table
    }
    if !ours {
        data.insert(PAINTED.into(), Tag::Byte(1));
        crate::tavern::set_item_data(&mut stack, data);
        let _ = living.set_hand_item(host, hand, Some(stack));
    }
    if !state.locked {
        let _ = level.set_map_locked(host, id, true);
    }
    let Some(at) = player.entity().position(host) else {
        return;
    };
    let feet = at.map(|v| v.floor() as i32);
    let strip = Strip {
        center: state.center,
        scale: state.scale,
        holder: [feet[0], feet[2]],
        step: tick as i32,
        ceiling: true,
    };
    let mut colors = state.colors;
    if colors.len() != 128 * 128 {
        return;
    }
    if paint_strip(&mut colors, &strip, |x, z| {
        sample(host, level, bottom, feet[1], x, z)
    }) {
        let _ = level.set_map_data(host, id, &colors);
    }
}

// ---- explorer maps -------------------------------------------------------------------------

/// A map to the nearest destination of `kind` from `from` in `level` (Java `UnderdarkMaps.create`), or None.
// TODO(horizon-api): no server-side map decoration, so there's no red X or target marker on it, and no
// `fillExplorationMap` (the biome sketch); the map fills in as it is carried.
pub fn create(
    host: &mut dyn ServerHost,
    level: LevelRef,
    from: Pos,
    kind: Kind,
) -> Option<ItemStack> {
    let Some(found) = level.find_nearest_structure(
        host,
        &kind.destinations(),
        StructureSearch::new(from, SEARCH_RADIUS),
    ) else {
        log::info!("[Underdark] no {} for a map near {from:?}", kind.id());
        return None;
    };
    let [x, _, z] = found.position;
    log::info!("[Underdark] map to {} at {x} {z}", kind.id());
    let id = level.new_map(host, [x, z], 2, &[])?;
    let snbt =
        format!("{{id:\"minecraft:filled_map\",count:1,components:{{\"minecraft:map_id\":{id}}}}}");
    let mut stack = host.item_from_snbt(&snbt)?;
    let mut data = crate::tavern::item_data(&stack);
    data.insert(KIND_KEY.into(), Tag::String(kind.id().into()));
    crate::tavern::set_item_data(&mut stack, data);
    let _ = stack.set_display(host, Some(&not_italic(kind.title())), &[]);
    Some(stack)
}

fn not_italic(mut text: Text) -> Text {
    text.style.italic = Some(false);
    text
}

/// The Underdark map kind of a stack, if it is one.
pub fn kind_of(stack: &ItemStack) -> Option<Kind> {
    match crate::tavern::item_data(stack).get(&KIND_KEY.into()) {
        Some(Tag::String(s)) => Kind::by_id(&s.to_string_lossy()),
        _ => None,
    }
}

/// A Rift Map: a map to the nearest rift from `from`, naming what lies below it (`target`, at `below`)
/// (Java `UnderdarkMaps.riftMap`, given when a quest's target is in the Underdark).
pub fn rift_map(
    host: &mut dyn ServerHost,
    level: LevelRef,
    from: Pos,
    target: Text,
    below: Pos,
) -> Option<ItemStack> {
    let mut stack = create(host, level, from, Kind::Rift)?;
    let mut data = crate::tavern::item_data(&stack);
    let mut rift = Compound::new();
    // TODO(horizon-api): no Text JSON serializer, so the target's name is kept as plain text.
    rift.insert("Name".into(), Tag::String(target.plain().as_str().into()));
    rift.insert("X".into(), Tag::Int(below[0]));
    rift.insert("Z".into(), Tag::Int(below[2]));
    data.insert(RIFT_TARGET.into(), Tag::Compound(rift));
    crate::tavern::set_item_data(&mut stack, data);
    let name = not_italic(Text::translate(
        "item.dndclasses.underdark_map.rift_map",
        vec![],
    ));
    let mut lore_below = Text::translate(
        "item.dndclasses.underdark_map.rift_map.below",
        vec![
            target,
            Text::literal(below[0].to_string()),
            Text::literal(below[2].to_string()),
        ],
    );
    lore_below.style.italic = Some(true);
    lore_below.style.color = Some("gray".into());
    let mut hint = Text::translate("item.dndclasses.underdark_map.rift_map.hint", vec![]);
    hint.style.italic = Some(true);
    hint.style.color = Some("dark_gray".into());
    let _ = stack.set_display(host, Some(&name), &[lore_below, hint]);
    Some(stack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn surface_scan_starts_over_the_feet_and_under_the_roof() {
        // Floor at y -100: from feet at -99 the scan starts at -97 and finds it.
        assert_eq!(surface_y(-99, -256, |y| y <= -100), -100);
        // Feet high up: the scan starts no higher than SCAN_TOP, under the roof.
        assert_eq!(surface_y(-20, -256, |y| y <= -60 || y <= -100), SCAN_TOP);
        assert_eq!(surface_y(-99, -256, |_| false), -256);
    }

    #[test]
    fn water_gets_lighter_when_shallow() {
        assert_eq!(brightness(WATER, 1, 0.0, 0.0, 0, 0, 1), 2);
        assert_eq!(brightness(WATER, 10, 0.0, 0.0, 0, 0, 1), 0);
        assert_eq!(brightness(WATER, 5, 0.0, 0.0, 0, 1, 1), 1);
    }

    #[test]
    fn slopes_shade_like_vanilla() {
        assert_eq!(
            brightness(1, 0, 70.0, 69.0, 0, 1, 1),
            2,
            "a step up is bright"
        );
        assert_eq!(
            brightness(1, 0, 68.0, 69.0, 0, 0, 1),
            0,
            "a step down is dark"
        );
        assert_eq!(brightness(1, 0, 69.0, 69.0, 0, 0, 1), 1);
    }

    #[test]
    fn strip_draws_only_its_columns_inside_the_circle() {
        let mut colors = vec![0u8; 128 * 128];
        let strip = Strip {
            center: [0, 0],
            scale: 0,
            holder: [0, 0],
            step: 3,
            ceiling: true,
        };
        let changed = paint_strip(&mut colors, &strip, |_, _| {
            Some(Sample {
                color: 11,
                height: -100,
                depth: 0,
            })
        });
        assert!(changed);
        for (at, c) in colors.iter().enumerate() {
            if *c != 0 {
                let (o, p) = ((at % 128) as i32, (at / 128) as i32);
                assert!(
                    (o - 64).pow(2) + (p - 64).pow(2) < 64 * 64,
                    "{o} {p} is outside the explore circle"
                );
                assert_eq!(*c, 11 * 4 + 1);
            }
        }
        // Column 67 is the step's; the cascade carries on to its neighbours while they change.
        assert_ne!(colors[67 + 64 * 128], 0);
        // Unloaded columns are left alone.
        let mut blank = vec![0u8; 128 * 128];
        assert!(!paint_strip(&mut blank, &strip, |_, _| None));
    }

    #[test]
    fn kinds_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::by_id(kind.id()), Some(kind));
        }
        assert_eq!(Kind::Rift.destinations(), "#dndclasses:underdark_maps/rift");
    }
}
