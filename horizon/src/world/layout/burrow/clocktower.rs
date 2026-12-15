//! The clocktower room north of the Commons (Java `ClocktowerPiece`): 13 by 17 and 14 high, a great calcite clock
//! face on the far wall with a Clockface at its hub, a brass pendulum, a bell, rows of gearwall, and a spruce
//! gallery reached by a ladder with the burrow's strongbox (a DC 15 lock).

use super::{CLOCKFACE, GEARWALL, VAULT_LOOT, doorway, hanging_lantern, room, sentinel};
use crate::world::layout::block::{BlockSpec, slab};
use crate::world::layout::builder::Builder;
use crate::world::layout::dir::Dir;
use crate::world::layout::families::{CUT_RIVETED_BRASS, GNOMISH_BRICKS, RIVETED_BRASS};
use crate::world::layout::random::java_round;

pub const HALF: i32 = 7;
pub const NEAR: i32 = -super::commons::HALF;
pub const FAR: i32 = -26;
pub const TOP: i32 = 14;
/// The gallery floor's top (you stand at this y).
pub const GALLERY: i32 = 7;
/// The clock face's hub, on the far wall.
const HUB_Y: i32 = 8;
const FACE: f64 = 5.5;

fn b(name: &'static str) -> BlockSpec {
    BlockSpec::new(name)
}

pub fn build(bd: &mut Builder) {
    room(bd, -HALF, FAR, HALF, NEAR, TOP, GNOMISH_BRICKS.base());
    doorway(bd, 0, NEAR, true, 3, 4);
    // A checker of gnomish bricks and deepslate tiles.
    for a in -HALF + 1..HALF {
        for c in FAR + 1..NEAR {
            if (a + c) % 2 == 0 {
                bd.set(a, -1, c, b("minecraft:deepslate_tiles"));
            }
        }
    }

    // The clock face, set into the far wall.
    for a in -6..=6 {
        for y in HUB_Y - 6..=HUB_Y + 6 {
            let r = f64::from(a * a + (y - HUB_Y) * (y - HUB_Y)).sqrt();
            if r > FACE {
                continue;
            }
            bd.set(
                a,
                y,
                FAR,
                if r > FACE - 1.0 {
                    CUT_RIVETED_BRASS.base()
                } else {
                    b("minecraft:calcite")
                },
            );
        }
    }
    // Hour marks: glowstone at twelve, three, six and nine.
    for quarter in 0..4 {
        let angle = f64::from(quarter) * std::f64::consts::PI / 2.0;
        let a = java_round(angle.sin() * 4.0);
        let y = HUB_Y + java_round(angle.cos() * 4.0);
        bd.set(a, y, FAR, b("minecraft:glowstone"));
    }
    // The hands: the minute hand to twelve, the hour hand to ten.
    hand(bd, 0.0, 3.2);
    hand(bd, -std::f64::consts::PI / 3.0, 2.2);
    // At the hub, a Clockface that keeps the real time.
    bd.set(0, HUB_Y, FAR, b(CLOCKFACE).facing(Dir::South));

    // The pendulum: a long chain with a brass bob, and a bell from the ceiling.
    bd.fill(
        0,
        3,
        FAR + 4,
        0,
        TOP - 1,
        FAR + 4,
        b("minecraft:iron_chain"),
    );
    bd.set(0, 2, FAR + 4, RIVETED_BRASS.base());
    bd.set(
        0,
        TOP - 1,
        NEAR - 6,
        b("minecraft:bell")
            .with("attachment", "ceiling")
            .facing(Dir::South),
    );

    // The mechanism: rows of turning gearwall along both side walls, under the gallery.
    for c in FAR + 2..=NEAR - 2 {
        for y in 2..=4 {
            bd.set(-HALF, y, c, b(GEARWALL));
            bd.set(HALF, y, c, b(GEARWALL));
        }
    }

    // The gallery: spruce slabs (top half) two wide along both side walls, railed with fences.
    for a in -HALF + 1..HALF {
        if a.abs() < HALF - 2 {
            continue;
        }
        for c in FAR + 1..NEAR {
            bd.set(a, GALLERY - 1, c, slab("minecraft:spruce_slab", true));
            if a.abs() == HALF - 2 {
                bd.set(a, GALLERY, c, b("minecraft:spruce_fence"));
            }
        }
    }
    // The ladder up to it on the east wall, through a hole in the gallery.
    let ladder_c = NEAR - 4;
    for y in 0..=GALLERY {
        bd.set(
            HALF - 1,
            y,
            ladder_c,
            b("minecraft:ladder").facing(Dir::West),
        );
    }

    // The strongbox at the gallery's far end, and lanterns on the gallery and on chains.
    bd.container(
        HALF - 1,
        GALLERY,
        FAR + 1,
        b("minecraft:chest").facing(Dir::West),
        VAULT_LOOT,
    );
    bd.set(-(HALF - 2), GALLERY, FAR + 1, b("minecraft:lantern"));
    bd.set(HALF - 1, GALLERY, NEAR - 2, b("minecraft:lantern"));
    bd.set(-(HALF - 1), GALLERY, NEAR - 2, b("minecraft:lantern"));
    hanging_lantern(bd, -3, TOP - 1, FAR + 8, 4);
    hanging_lantern(bd, 3, TOP - 1, FAR + 8, 4);
    hanging_lantern(bd, 0, TOP - 1, NEAR - 3, 5);

    sentinel(bd, 0, 0, NEAR - 6, 8);
}

/// A clock hand from the hub at `angle` (radians clockwise from twelve), `length` long.
fn hand(bd: &mut Builder, angle: f64, length: f64) {
    let mut t = 1.0;
    while t <= length {
        let a = java_round(angle.sin() * t);
        let y = HUB_Y + java_round(angle.cos() * t);
        bd.set(a, y, FAR, b("minecraft:polished_blackstone"));
        t += 0.5;
    }
}
