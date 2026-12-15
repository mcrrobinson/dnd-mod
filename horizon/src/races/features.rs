//! Racial head features on players (Java `RaceFeatures`): elf ears, tiefling horns, half-orc tusks and a
//! dragonborn snout with frills, small boxes in head space so they follow the head's turn and nod. Drawn
//! by every client for every player it sees, skipped while the head slot holds anything or the player
//! is invisible.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use mod_api::{
    ClientHost, CubeListBuilder, EquipmentSlot, Holder, HumanoidPart, LayerDefinition,
    MeshDefinition, ModelPart, PartPose, PosedParts,
};

use super::DragonAncestry;
use crate::core::{CHARACTER, DndRace};
use crate::systems::lifecycle::ANCESTRY;

/// `assets/dndclasses/textures/entity/race/features.png`: one grey texture tinted per race.
pub const TEXTURE: &str = "dndclasses:entity/race/features";

pub const HORN: u32 = 0x9E4D57;
pub const TUSK: u32 = 0xFAF2D1;
pub const EMBER: u32 = 0xC73829;
pub const FROST: u32 = 0xDBEDFF;
pub const STORM: u32 = 0x4775EB;
/// Ears use the skin's head-side pixels in Java; a player's skin isn't a sprite here, so a skin tone.
// TODO(horizon-api): no sprite name for a player's skin texture to draw extra parts with.
pub const EAR: u32 = 0xE8B796;

/// Players this client can see: entity id -> (race, ancestry), refreshed every client tick.
fn races() -> &'static Mutex<HashMap<u32, (DndRace, DragonAncestry)>> {
    static R: OnceLock<Mutex<HashMap<u32, (DndRace, DragonAncestry)>>> = OnceLock::new();
    R.get_or_init(Default::default)
}

/// How far from the local player other players' races are looked up.
const LOOKUP_RANGE: f64 = 96.0;

/// `client_tick_post`: the race and ancestry of every player near the local one (the synced
/// `CHARACTER` and `ANCESTRY` attachments).
pub fn client_tick(host: &mut dyn ClientHost) {
    let mut found = HashMap::new();
    if let Some(p) = host.local_player()
        && let (Some(level), Some(pos)) = (p.level(host), p.entity().position(host))
    {
        let r = LOOKUP_RANGE;
        let nearby = level
            .entities_in(
                host,
                [pos[0] - r, pos[1] - r, pos[2] - r],
                [pos[0] + r, pos[1] + r, pos[2] + r],
            )
            .unwrap_or_default();
        for e in nearby {
            if !e
                .kind(host)
                .is_some_and(|k| k.id(host) == "minecraft:player")
            {
                continue;
            }
            let Some(uuid) = e.known_uuid(host) else {
                continue;
            };
            let race = CHARACTER
                .get_existing(host, Holder::Player(uuid))
                .ok()
                .flatten()
                .map(|c| c.race)
                .unwrap_or_default();
            if race == DndRace::None {
                continue;
            }
            let ancestry = ANCESTRY
                .get_existing(host, Holder::Player(uuid))
                .ok()
                .flatten()
                .unwrap_or_default();
            found.insert(e.id(), (race, ancestry));
        }
    }
    if let Ok(mut map) = races().lock() {
        *map = found;
    }
}

struct Models {
    ears: ModelPart,
    horns: ModelPart,
    tusks: ModelPart,
    snout: ModelPart,
}

fn models() -> &'static Models {
    static M: OnceLock<Models> = OnceLock::new();
    M.get_or_init(|| Models {
        ears: ears(),
        horns: horns(),
        tusks: tusks(),
        snout: snout(),
    })
}

// Head space: the head cube is x -4..4, y -8..0 (up is -y), z -4..4 (the face is at z -4).

fn pose(x: f32, y: f32, z: f32, xr: f32, yr: f32, zr: f32) -> PartPose {
    PartPose::offset_and_rotation(x, y, z, xr, yr, zr)
}

/// Long pointed ears swept up and back.
fn ears() -> ModelPart {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    mesh.add_or_replace_child(
        root,
        "right_ear",
        CubeListBuilder::create()
            .tex_offs(0, 0)
            .add_box([-1.0, -4.0, -0.5], [1.0, 4.0, 1.0]),
        pose(-4.2, -3.5, 0.5, -0.45, 0.0, -0.55),
    );
    mesh.add_or_replace_child(
        root,
        "left_ear",
        CubeListBuilder::create()
            .tex_offs(0, 0)
            .mirror()
            .add_box([0.0, -4.0, -0.5], [1.0, 4.0, 1.0]),
        pose(4.2, -3.5, 0.5, -0.45, 0.0, 0.55),
    );
    LayerDefinition::create(mesh, 32, 32).bake_root()
}

/// Two ram horns curling from the temples: out to the side, then down and forward.
fn horns() -> ModelPart {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    for side in [-1.0f32, 1.0] {
        let out = if side < 0.0 { -3.0 } else { 0.0 };
        let base = mesh.add_or_replace_child(
            root,
            if side < 0.0 {
                "right_horn"
            } else {
                "left_horn"
            },
            CubeListBuilder::create()
                .tex_offs(0, 0)
                .add_box([out, -2.0, -1.0], [3.0, 2.0, 2.0]),
            pose(side * 4.0, -6.0, -0.5, 0.0, 0.0, side * -0.35),
        );
        mesh.add_or_replace_child(
            base,
            "curl",
            CubeListBuilder::create()
                .tex_offs(0, 8)
                .add_box([-0.75, 0.0, -0.75], [1.5, 3.5, 1.5]),
            pose(side * 2.4, -1.0, 0.0, -0.45, 0.0, side * 0.25),
        );
    }
    LayerDefinition::create(mesh, 32, 32).bake_root()
}

/// Two lower tusks jutting up past the upper lip at the corners of the mouth.
fn tusks() -> ModelPart {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    for (name, x, zr) in [("right_tusk", -2.5, -0.2), ("left_tusk", 2.5, 0.2)] {
        mesh.add_or_replace_child(
            root,
            name,
            CubeListBuilder::create()
                .tex_offs(0, 0)
                .add_box([-0.5, -2.5, -0.5], [1.0, 2.5, 1.0]),
            pose(x, -1.5, -4.6, -0.2, 0.0, zr),
        );
    }
    LayerDefinition::create(mesh, 32, 32).bake_root()
}

/// A blunt snout with a nose ridge, cheek frills sweeping back and spines down the back of the head.
fn snout() -> ModelPart {
    let mut mesh = MeshDefinition::new();
    let root = mesh.root();
    mesh.add_or_replace_child(
        root,
        "snout",
        CubeListBuilder::create()
            .tex_offs(0, 0)
            .add_box([-2.0, -3.5, -7.0], [4.0, 3.0, 3.0]),
        PartPose::ZERO,
    );
    mesh.add_or_replace_child(
        root,
        "nose_ridge",
        CubeListBuilder::create()
            .tex_offs(0, 12)
            .add_box([-1.0, -4.5, -6.5], [2.0, 1.0, 2.5]),
        PartPose::ZERO,
    );
    for side in [-1.0f32, 1.0] {
        mesh.add_or_replace_child(
            root,
            if side < 0.0 {
                "right_frill"
            } else {
                "left_frill"
            },
            CubeListBuilder::create()
                .tex_offs(16, 12)
                .add_box([-0.5, -3.0, 0.0], [1.0, 3.0, 4.0]),
            pose(side * 4.3, -1.0, -1.0, 0.6, side * -0.45, 0.0),
        );
    }
    for i in 0..3 {
        let f = i as f32;
        mesh.add_or_replace_child(
            root,
            &format!("spine_{i}"),
            CubeListBuilder::create()
                .tex_offs(16, 12)
                .add_box([-0.5, -2.0, 0.0], [1.0, 2.0, 3.0]),
            pose(0.0, -8.2 + f * 2.6, 3.6 + f * 0.3, 0.5, 0.0, 0.0),
        );
    }
    LayerDefinition::create(mesh, 32, 32).bake_root()
}

/// The model and tint for a race, None for races without head features.
pub fn feature_for(race: DndRace, ancestry: DragonAncestry) -> Option<(&'static ModelPart, u32)> {
    let m = models();
    Some(match race {
        DndRace::Elf => (&m.ears, EAR),
        DndRace::Tiefling => (&m.horns, HORN),
        DndRace::HalfOrc => (&m.tusks, TUSK),
        DndRace::Dragonborn => (
            &m.snout,
            match ancestry {
                DragonAncestry::Frost => FROST,
                DragonAncestry::Storm => STORM,
                _ => EMBER,
            },
        ),
        _ => return None,
    })
}

/// `render_player_post`: the player's racial head feature on the posed head.
pub fn render_player(
    host: &dyn ClientHost,
    entity_id: u32,
    parts: Option<&PosedParts>,
    draw: &mut dyn mod_api::BlockEntityDrawContext,
) {
    let Some(head) = parts
        .and_then(|p| {
            p.parts
                .iter()
                .flatten()
                .find(|p| p.part == HumanoidPart::Head)
        })
        .filter(|h| h.visible)
    else {
        return;
    };
    let Some((race, ancestry)) = races().lock().ok().and_then(|m| m.get(&entity_id).copied())
    else {
        return;
    };
    let Some((model, tint)) = feature_for(race, ancestry) else {
        return;
    };
    let Some(e) = host.entity(entity_id) else {
        return;
    };
    if e.is_invisible(host).unwrap_or(false) {
        return;
    }
    let helmet = host
        .living(e)
        .and_then(|l| l.equipment(host, EquipmentSlot::Head))
        .is_some_and(|s| s.count() > 0);
    if helmet || !draw.model_frame() {
        return;
    }
    let mut part = model.clone();
    part.load_pose(head.pose);
    draw.model_part(&part, TEXTURE, tint);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn features_by_race() {
        assert!(feature_for(DndRace::Elf, DragonAncestry::None).is_some());
        assert!(feature_for(DndRace::Human, DragonAncestry::None).is_none());
        assert_eq!(
            feature_for(DndRace::Dragonborn, DragonAncestry::Storm).map(|f| f.1),
            Some(STORM)
        );
        assert_eq!(models().snout.children().count(), 7);
    }
}
