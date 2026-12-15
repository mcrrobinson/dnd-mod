//! Adventuring blocks (Java `Blocks/adventuring/`): bedrolls and the Adventurer's Signpost.
//!
//! The tavern furniture, tables and benches only orient themselves on placement; their facing is the
//! declarations' (`facing` from the player, as the Java `getPlacementState`).

use std::collections::BTreeMap;

use mod_api::{
    AttachmentCodec, AttachmentError, AttachmentType, BounceOnEvent, Compound, FallOnEvent, Holder,
    InteractionResult, ItemPart, LevelDimension, LevelHost, LevelRandomHost, OnBlockPlacedByEvent,
    OnDestroyedByPlayerEvent, ServerHost, StateForPlacementEvent, Tag, Text, UseWithoutItemEvent,
};

use super::{action_bar, dir_name, horizontal_facing, with};
use crate::core::nbt;
use crate::dungeon::{
    self,
    state::{self, Theme},
};
use crate::items::colored;

pub const BEDROLLS: [&str; 4] = [
    "dndclasses:bedroll",
    "dndclasses:green_bedroll",
    "dndclasses:blue_bedroll",
    "dndclasses:brown_bedroll",
];
pub const SIGNPOST: &str = "dndclasses:adventurers_signpost";

/// Vanilla's bed takes half the fall damage (`BedBlock.onLandedUpon`, 0.5); a bedroll is thin and
/// takes it all (Java `BedrollBlock.onLandedUpon`, 1.0).
pub const BED_FALL_MULTIPLIER: f32 = 0.5;
pub const BEDROLL_FALL_MULTIPLIER: f32 = 1.0;

pub fn register(r: &mut dyn mod_api::Registrar) {
    for id in BEDROLLS {
        super::on_block(r, id, Bedroll);
        super::on_item(r, id, BedrollItem);
        if id != "dndclasses:bedroll" {
            crate::systems::rest::camp::add_bedroll(id);
        }
    }
    super::on_block(r, ATTUNEMENT_TABLE, AttunementTable);
    super::on_block(r, SIGNPOST, Signpost);
    super::on_item(r, SIGNPOST, SignpostItem);
    let kind = r
        .block_entity_type("adventurers_signpost")
        .blocks(&["adventurers_signpost"])
        .build();
    if let Err(e) = r.block_entity_part(&kind, SignpostEntity) {
        log::warn!("[Blocks] signpost entity part refused: {e:?}");
    }
}

// ---- bedroll -----------------------------------------------------------------------------

/// Java `BedrollItem.useOnBlock`: a Bedroll used on a lit campfire makes or joins a party camp
/// instead of being laid down.
struct BedrollItem;

#[mod_api::horizon_part]
impl ItemPart for BedrollItem {
    fn use_on(
        &self,
        host: mod_api::HostSide,
        event: &mut mod_api::UseOnEvent<'_>,
    ) -> Option<InteractionResult> {
        let mod_api::HostSide::Server(host) = host else {
            return None;
        };
        let player = host.player(event.player)?;
        if !crate::systems::rest::session::is_lit_campfire(host, player, event.pos) {
            return None;
        }
        if player.entity().spectator(host) != Some(true) {
            crate::systems::rest::camp::use_campfire(host, player, event.pos);
        }
        Some(InteractionResult::Success)
    }
}

// ---- attunement table ---------------------------------------------------------------------

pub const ATTUNEMENT_TABLE: &str = "dndclasses:attunement_table";

/// Java `AttunementTableBlock.onUse`: opens the skill tree in attunement mode.
struct AttunementTable;

#[mod_api::horizon_part]
impl mod_api::BlockPart for AttunementTable {
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let player = host.player(event.click.player)?;
        crate::systems::progression::actions::open_attunement(host, player, event.click.pos);
        Some(InteractionResult::Success)
    }
}

/// Whether a bed works in `dimension` (`BedBlock.isBedWorking`: the dimension type's `bed_works`).
/// Vanilla's: only the Overworld. Mod dimensions are taken to allow it.
/// TODO(horizon-api): read the dimension type's `bed_works` for custom dimensions.
pub fn bed_works(dimension: LevelDimension) -> bool {
    !matches!(dimension, LevelDimension::Nether | LevelDimension::End)
}

/// Java `BedrollBlock`, declared on the bed template: sleeping is the bed's, and so is the long rest
/// (`systems::rest::bed`). TODO(horizon-api): `AdventuringBlocks` vetoes the bedroll setting the
/// sleeper's spawn point; no hook for that (GAPS.md).
struct Bedroll;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Bedroll {
    /// Where a bed would explode, a bedroll just says so (Java `onUse`).
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        if bed_works(event.click.dimension) {
            return None;
        }
        action_bar(
            host,
            event.click.player,
            Text::translate("block.dndclasses.bedroll.cant_sleep_here", vec![]),
        );
        Some(InteractionResult::Success)
    }

    /// Full fall damage: undo the bed template's halving.
    fn fall_on(&self, _level: &mut dyn LevelRandomHost, event: &mut FallOnEvent<'_>) {
        event.damage *= BEDROLL_FALL_MULTIPLIER / BED_FALL_MULTIPLIER;
    }

    /// No bounce (Java `onEntityLand`: vertical velocity zeroed).
    fn bounce_on(&self, _level: &mut dyn LevelRandomHost, event: &mut BounceOnEvent<'_>) {
        event.movement[1] = 0.0;
    }
}

// ---- signpost ----------------------------------------------------------------------------

/// The lines of each signpost, by `dimension|x,y,z` (Java `SignpostBlockEntity` NBT `Lines`).
/// Kept in level data rather than a block entity: the lines only change on placement.
pub static SIGNPOSTS: AttachmentType<BTreeMap<String, Vec<String>>> = AttachmentType {
    namespace: "dndclasses",
    name: "signpost_lines",
    default: BTreeMap::new,
    codec: Some(AttachmentCodec {
        encode: encode_lines,
        decode: decode_lines,
    }),
    copy_on_death: false,
    sync: false,
};

fn encode_lines(map: &BTreeMap<String, Vec<String>>) -> Result<Compound, AttachmentError> {
    let mut root = Compound::new();
    for (key, lines) in map {
        let list = lines
            .iter()
            .map(|l| Tag::String(l.as_str().into()))
            .collect();
        root.insert(key.as_str().into(), Tag::List(list));
    }
    Ok(root)
}

fn decode_lines(root: &Compound) -> Result<BTreeMap<String, Vec<String>>, AttachmentError> {
    Ok(root
        .iter()
        .filter_map(|(k, v)| {
            let Tag::List(list) = v else { return None };
            let lines = list.iter().filter_map(|t| {
                if let Tag::String(s) = t {
                    Some(s.to_string_lossy())
                } else {
                    None
                }
            });
            Some((k.to_string_lossy(), lines.collect()))
        })
        .collect())
}

pub fn signpost_key(dimension: &str, pos: [i32; 3]) -> String {
    format!("{dimension}|{},{},{}", pos[0], pos[1], pos[2])
}

/// The action-bar text for a signpost's lines (Java `SignpostBlock.onUse`): the blank notice, or
/// the lines joined with grey dashes.
pub fn signpost_text(lines: &[String]) -> Text {
    if lines.iter().all(|l| l.trim().is_empty()) {
        return colored(
            Text::translate("block.dndclasses.adventurers_signpost.blank", vec![]),
            "gray",
        );
    }
    let mut text = Text::literal("");
    for (i, line) in lines.iter().filter(|l| !l.trim().is_empty()).enumerate() {
        if i > 0 {
            text = text.append(colored(Text::literal(" - "), "gray"));
        }
        text = text.append(Text::literal(line.as_str()));
    }
    text
}

struct Signpost;

#[mod_api::horizon_part]
impl mod_api::BlockPart for Signpost {
    /// Faces the way the player looks (Java `getPlacementState`).
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<mod_api::BlockState>> {
        let facing = horizontal_facing(event.context.yaw);
        with(level, event.state, "facing", dir_name(facing)).map(Some)
    }

    /// Read the sign out on the action bar. An entrance signpost refreshes from the dungeon registry
    /// first (Java `SignpostBlockEntity.refresh`).
    fn use_without_item(
        &self,
        host: &mut dyn ServerHost,
        event: &mut UseWithoutItemEvent<'_>,
    ) -> Option<InteractionResult> {
        let dim = super::dim_id(event.click.dimension);
        let pos = event.click.pos;
        if let Some(text) = dungeon_lines(host, event.click.player, &dim, pos) {
            action_bar(host, event.click.player, text);
            return Some(InteractionResult::Success);
        }
        let key = signpost_key(&dim, pos);
        let lines = SIGNPOSTS
            .get(host, Holder::Level)
            .ok()
            .and_then(|m| m.get(&key).cloned())
            .unwrap_or_default();
        action_bar(host, event.click.player, signpost_text(&lines));
        Some(InteractionResult::Success)
    }

    fn on_destroyed_by_player(
        &self,
        host: &mut dyn ServerHost,
        event: &mut OnDestroyedByPlayerEvent<'_>,
    ) -> Option<bool> {
        let dimension = host
            .player(event.player)
            .and_then(|p| p.dimension(host))
            .map(|d| d.to_string());
        if let Some(dimension) = dimension {
            set_lines(host, &signpost_key(&dimension, event.pos), Vec::new());
        }
        None
    }
}

/// An entrance signpost's lines, joined (Java `SignpostBlockEntity.refresh` + `joined`): the dungeon's
/// name, its Challenge tier in dark red and, once its boss is dead, "Cleared" in dark green. The
/// worldgen data (`Dungeon` start key, `Theme`, `Tier`: `world::layout::dungeon::campaign::signpost`)
/// stands in for the registry until the dungeon is known, as the Java's lines set at generation did.
fn dungeon_lines(
    host: &mut dyn ServerHost,
    player: u128,
    dim: &str,
    pos: [i32; 3],
) -> Option<Text> {
    let level = host.player(player)?.level(host)?;
    let data = host.block_entity(level, pos)?.data(host)?;
    let Some(Tag::Long(start_key)) = data.get(&"Dungeon".into()) else {
        return None;
    };
    let start_key = *start_key;
    let (name, tier, cleared) = match dungeon::get(dim, start_key) {
        Some(d) => (d.name(), d.tier_text(), d.is_cleared()),
        None => {
            let theme = Theme::by_id(&nbt::string(&data, "Theme")?);
            let tier = nbt::int(&data, "Tier").unwrap_or(1);
            (
                state::dungeon_name(start_key, theme),
                state::tier_text(tier),
                false,
            )
        }
    };
    let mut lines = vec![name, colored(tier, "dark_red")];
    if cleared {
        lines.push(colored(
            Text::translate("block.dndclasses.adventurers_signpost.cleared", vec![]),
            "dark_green",
        ));
    }
    let mut out = Text::literal("");
    for (i, line) in lines.into_iter().enumerate() {
        if i > 0 {
            out = out.append(colored(Text::literal(" - "), "gray"));
        }
        out = out.append(line);
    }
    Some(out)
}

/// Keeps the worldgen data an entrance signpost is handed (Java `SignpostBlockEntity`).
struct SignpostEntity;

#[mod_api::horizon_part]
impl mod_api::BlockPart for SignpostEntity {}

#[mod_api::horizon_part]
impl mod_api::BlockEntityPart for SignpostEntity {}

fn set_lines(host: &mut dyn ServerHost, key: &str, lines: Vec<String>) {
    let mut map = SIGNPOSTS.get(host, Holder::Level).unwrap_or_default();
    let changed = if lines.is_empty() {
        map.remove(key).is_some()
    } else {
        map.insert(key.into(), lines.clone()).as_ref() != Some(&lines)
    };
    if changed {
        let _ = SIGNPOSTS.set(host, Holder::Level, map);
    }
}

/// An anvil-named signpost writes its name as the sign's line (Java `SignpostBlock.onPlaced`).
struct SignpostItem;

#[mod_api::horizon_part]
impl ItemPart for SignpostItem {
    fn on_block_placed_by(&self, host: &mut dyn ServerHost, event: &mut OnBlockPlacedByEvent<'_>) {
        let Some(placer) = event.placer else { return };
        let Some(dimension) = placer.dimension(host).map(|d| d.to_string()) else {
            return;
        };
        let name = event
            .stack
            .display_name_plain(host)
            .filter(|n| !n.trim().is_empty());
        set_lines(
            host,
            &signpost_key(&dimension, event.pos),
            name.into_iter().collect(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bedroll_takes_full_fall_damage() {
        assert_eq!(
            4.0 * BEDROLL_FALL_MULTIPLIER / BED_FALL_MULTIPLIER * BED_FALL_MULTIPLIER,
            4.0
        );
    }

    #[test]
    fn beds_fail_in_nether_and_end() {
        assert!(bed_works(LevelDimension::Overworld));
        assert!(!bed_works(LevelDimension::Nether));
        assert!(!bed_works(LevelDimension::End));
    }

    #[test]
    fn signpost_lines_round_trip() {
        let mut map = BTreeMap::new();
        map.insert(
            signpost_key("minecraft:overworld", [1, 64, -3]),
            vec!["Goblin Warren".to_string()],
        );
        assert_eq!(decode_lines(&encode_lines(&map).unwrap()).unwrap(), map);
        assert_eq!(
            signpost_key("minecraft:overworld", [1, 64, -3]),
            "minecraft:overworld|1,64,-3"
        );
    }
}
