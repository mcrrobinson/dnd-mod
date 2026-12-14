//! Obstacles structures place (Java `classes/Obstacles/StructureObstacles`). The d20 package owns obstacles;
//! this is the smallest stand-in the pieces need until it merges.
// TODO(merge): d20 — replace with the d20 package's structure obstacle placement.

use super::canvas::{Canvas, Pos};
use super::place;

/// Scoreboard tag on a guardian beast, followed by its post's `x_y_z` (Java `GuardianBeastType.TAG_PREFIX`).
pub const GUARDIAN_TAG_PREFIX: &str = "dnd_guardian.";

/// Obstacle difficulty tier (Java `Obstacles.Tier`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tier {
    Easy,
    Medium,
    Hard,
    Deadly,
}

/// `StructureObstacles.guardianPost`: a Guardian Beast obstacle at `post` with `beasts` mobs of `entity`
/// bound to it, standing on the first of `spots` in this chunk. Draws no randoms from the piece.
#[allow(clippy::too_many_arguments)]
pub fn guardian_post(
    c: &mut dyn Canvas,
    post: Pos,
    entity: &str,
    spots: &[Pos],
    beasts: usize,
    tier: Tier,
    critical: bool,
) -> bool {
    // TODO(merge): d20 — place the GUARDIAN_BEAST obstacle block (tier, critical, seeded from `post`) and bind
    // the beasts' UUIDs to its block entity. Until then only the beasts are placed, tagged with their post.
    let _ = (tier, critical);
    if !c.contains(post) {
        return false;
    }
    let tag = format!("{GUARDIAN_TAG_PREFIX}{}_{}_{}", post[0], post[1], post[2]);
    let mut spot = 0;
    for _ in 0..beasts {
        let mut at = [post[0], post[1] + 1, post[2]];
        while spot < spots.len() {
            let candidate = spots[spot];
            spot += 1;
            if c.contains(candidate) {
                at = candidate;
                break;
            }
        }
        // The Java faced each beast a random way from the world's random; worldgen here has none to share.
        let mut nbt = place::mob_nbt(entity, at, 0.0, true);
        place::tag(&mut nbt, &tag);
        c.entity(nbt);
    }
    true
}
