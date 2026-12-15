//! The placement helpers the Java `ModPiece.Builder` gave every piece: loot containers, mobs, banners, beds.
//! Each takes world positions and a [`Canvas`]; callers draw their randoms before calling, as the Java did.

use super::block::{BlockSpec, bool_str};
use super::canvas::{Canvas, Nbt, Pos};
use super::dir::Dir;
use crate::core::MOD_ID;

/// The block entity id of a container block, for its loot data.
fn container_entity(block: &BlockSpec) -> &'static str {
    match block.name {
        "minecraft:barrel" => "minecraft:barrel",
        "minecraft:trapped_chest" => "minecraft:trapped_chest",
        "dndclasses:larder_shelf" => "dndclasses:larder_shelf",
        n if n.ends_with("shulker_box") => "minecraft:shulker_box",
        _ => "minecraft:chest",
    }
}

/// A chest or barrel filled from `table` (`dndclasses:chests/...`) when first opened.
pub fn container(c: &mut dyn Canvas, pos: Pos, block: BlockSpec, table: &str, seed: i64) {
    c.set(pos, block);
    loot(c, pos, container_entity(&block), table, seed);
}

/// Sets the loot table of the container already placed at `pos`.
pub fn loot(c: &mut dyn Canvas, pos: Pos, entity_id: &str, table: &str, seed: i64) {
    if c.contains(pos) {
        c.block_entity(
            pos,
            Nbt::compound()
                .with("id", Nbt::str(entity_id))
                .with("LootTable", Nbt::str(table))
                .with("LootTableSeed", Nbt::Long(seed)),
        );
    }
}

/// The saved NBT of a mob of `id` standing on block `pos`, looking `yaw`, finalized as a structure spawn when
/// the chunk joins the world (Java `initialize(..., SpawnReason.STRUCTURE, ...)`).
pub fn mob_nbt(id: &str, pos: Pos, yaw: f32, persistent: bool) -> Nbt {
    let mut nbt = Nbt::compound()
        .with("id", Nbt::str(id))
        .with(
            "Pos",
            Nbt::List(vec![
                Nbt::Double(f64::from(pos[0]) + 0.5),
                Nbt::Double(f64::from(pos[1])),
                Nbt::Double(f64::from(pos[2]) + 0.5),
            ]),
        )
        .with(
            "Rotation",
            Nbt::List(vec![Nbt::Float(yaw), Nbt::Float(0.0)]),
        )
        .with("horizon:finalize", Nbt::Byte(1));
    if persistent {
        nbt.put("PersistenceRequired", Nbt::Byte(1));
    }
    nbt
}

/// Adds a `dndclasses:<name>` attachment value to an entity's saved NBT (under `horizon:attachments`), the way
/// Horizon saves attachments, so the entity loads with it.
pub fn attach(nbt: &mut Nbt, name: &str, value: Nbt) {
    let mut all = nbt
        .get("horizon:attachments")
        .cloned()
        .unwrap_or_else(Nbt::compound);
    let mut ours = all.get(MOD_ID).cloned().unwrap_or_else(Nbt::compound);
    ours.put(name, Nbt::compound().with("value", value));
    all.put(MOD_ID, ours);
    nbt.put("horizon:attachments", all);
}

/// Gives a mob a home it keeps within `range` blocks of (Java `MobEntity.setHome` / `setPositionTarget`), as the
/// `dndclasses:home` attachment `{pos: [x, y, z], range}`.
// TODO(merge): entities — the mobs' AI reads this attachment to restrict their wandering.
pub fn home(nbt: &mut Nbt, pos: Pos, range: i32) {
    attach(
        nbt,
        "home",
        Nbt::compound()
            .with("pos", Nbt::pos(pos))
            .with("range", Nbt::Int(range)),
    );
}

/// Adds a scoreboard tag (Java `addCommandTag`).
pub fn tag(nbt: &mut Nbt, tag: &str) {
    let mut tags = match nbt.get("Tags") {
        Some(Nbt::List(t)) => t.clone(),
        _ => Vec::new(),
    };
    tags.push(Nbt::str(tag));
    nbt.put("Tags", Nbt::List(tags));
}

/// Queues `nbt` (from [`mob_nbt`]) if its block `pos` is in this chunk.
pub fn spawn(c: &mut dyn Canvas, pos: Pos, nbt: Nbt) {
    if c.contains(pos) {
        c.entity(nbt);
    }
}

/// One banner layer: a pattern id (`minecraft:border`, `dndclasses:goblin_skull`) in a dye colour.
#[derive(Clone, Copy, Debug)]
pub struct Layer(pub &'static str, pub &'static str);

/// The Java pattern codes the pieces used, as 26.3 pattern ids.
pub fn pattern(code: &'static str) -> &'static str {
    match code {
        "bo" => "minecraft:border",
        "bri" => "minecraft:bricks",
        "mc" => "minecraft:circle",
        "cre" => "minecraft:creeper",
        "cr" => "minecraft:cross",
        "cbo" => "minecraft:curly_border",
        "ld" => "minecraft:diagonal_left",
        "rd" => "minecraft:diagonal_right",
        "flo" => "minecraft:flower",
        "gra" => "minecraft:gradient",
        "hh" => "minecraft:half_horizontal",
        "vh" => "minecraft:half_vertical",
        "moj" => "minecraft:mojang",
        "mr" => "minecraft:rhombus",
        "sku" => "minecraft:skull",
        "ss" => "minecraft:small_stripes",
        "sc" => "minecraft:straight_cross",
        "bs" => "minecraft:stripe_bottom",
        "cs" => "minecraft:stripe_center",
        "dls" => "minecraft:stripe_downleft",
        "drs" => "minecraft:stripe_downright",
        "ls" => "minecraft:stripe_left",
        "ms" => "minecraft:stripe_middle",
        "rs" => "minecraft:stripe_right",
        "ts" => "minecraft:stripe_top",
        "bt" => "minecraft:triangle_bottom",
        "tt" => "minecraft:triangle_top",
        "bts" => "minecraft:triangles_bottom",
        "tts" => "minecraft:triangles_top",
        "glb" => "minecraft:globe",
        "pig" => "minecraft:piglin",
        other => other,
    }
}

/// The racial pattern `dndclasses:<name>`.
pub fn racial(name: &'static str) -> &'static str {
    match name {
        "goblin_skull" => "dndclasses:goblin_skull",
        "bloodtusk" => "dndclasses:bloodtusk",
        "clan_anvil" => "dndclasses:clan_anvil",
        "sylvan_leaf" => "dndclasses:sylvan_leaf",
        "three_breaths" => "dndclasses:three_breaths",
        "infernal_pact" => "dndclasses:infernal_pact",
        "gnome_cog" => "dndclasses:gnome_cog",
        "green_dragon" => "dndclasses:green_dragon",
        other => other,
    }
}

/// Sets the patterns of the banner placed at `pos` (wall or standing), bottom layer first.
pub fn patterns(c: &mut dyn Canvas, pos: Pos, layers: &[Layer]) {
    if !c.contains(pos) {
        return;
    }
    let list = layers
        .iter()
        .map(|Layer(p, color)| {
            Nbt::compound()
                .with("pattern", Nbt::str(p))
                .with("color", Nbt::str(color))
        })
        .collect();
    c.block_entity(
        pos,
        Nbt::compound()
            .with("id", Nbt::str("minecraft:banner"))
            .with("patterns", Nbt::List(list)),
    );
}

/// Static `<color>_wall_banner`, `<color>_banner` and `<color>_bed` ids for the 16 dyes.
pub fn dyed(color: &str, kind: &str) -> &'static str {
    macro_rules! table {
        ($($c:literal),*) => {
            match (color, kind) {
                $(
                    ($c, "wall_banner") => concat!("minecraft:", $c, "_wall_banner"),
                    ($c, "banner") => concat!("minecraft:", $c, "_banner"),
                    ($c, "bed") => concat!("minecraft:", $c, "_bed"),
                    ($c, "wool") => concat!("minecraft:", $c, "_wool"),
                    ($c, "carpet") => concat!("minecraft:", $c, "_carpet"),
                    ($c, "candle") => concat!("minecraft:", $c, "_candle"),
                    ($c, "stained_glass") => concat!("minecraft:", $c, "_stained_glass"),
                    ($c, "stained_glass_pane") => concat!("minecraft:", $c, "_stained_glass_pane"),
                    ($c, "terracotta") => concat!("minecraft:", $c, "_terracotta"),
                    ($c, "concrete") => concat!("minecraft:", $c, "_concrete"),
                )*
                _ => "minecraft:air",
            }
        };
    }
    table!(
        "white",
        "orange",
        "magenta",
        "light_blue",
        "yellow",
        "lime",
        "pink",
        "gray",
        "light_gray",
        "cyan",
        "purple",
        "blue",
        "brown",
        "green",
        "red",
        "black"
    )
}

/// A wall banner of `color` hanging on the wall behind it, facing `facing`.
pub fn wall_banner(c: &mut dyn Canvas, pos: Pos, facing: Dir, color: &str, layers: &[Layer]) {
    c.set(
        pos,
        BlockSpec::new(dyed(color, "wall_banner")).facing(facing),
    );
    if !layers.is_empty() {
        patterns(c, pos, layers);
    }
}

/// A bed with its foot at `pos` and its head one block towards `facing` (both world).
pub fn bed(c: &mut dyn Canvas, pos: Pos, facing: Dir, color: &str) {
    let b = BlockSpec::new(dyed(color, "bed")).facing(facing);
    c.set(pos, b.with("part", "foot"));
    c.set(
        [pos[0] + facing.dx(), pos[1], pos[2] + facing.dz()],
        b.with("part", "head"),
    );
}

/// A fence-like block with its connection towards `side` set.
pub fn connected(b: BlockSpec, side: Dir, on: bool) -> BlockSpec {
    b.with(side.name(), bool_str(on))
}
