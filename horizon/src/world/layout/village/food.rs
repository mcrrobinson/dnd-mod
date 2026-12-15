//! What hobbits put on their plates and hang in their kitchens (Java `HobbitFood`).

use crate::world::layout::random::JavaRandom;

const PLATES: &[&str] = &[
    "minecraft:bread",
    "minecraft:bread",
    "minecraft:pumpkin_pie",
    "minecraft:pumpkin_pie",
    "minecraft:cooked_chicken",
    "minecraft:cooked_porkchop",
    "minecraft:cooked_mutton",
    "minecraft:cooked_beef",
    "minecraft:cooked_rabbit",
    "minecraft:cooked_salmon",
    "minecraft:cooked_cod",
    "minecraft:baked_potato",
    "minecraft:baked_potato",
    "minecraft:apple",
    "minecraft:cookie",
    "minecraft:mushroom_stew",
    "minecraft:rabbit_stew",
    "minecraft:beetroot_soup",
    "minecraft:honey_bottle",
    "minecraft:sweet_berries",
    "minecraft:glow_berries",
    "minecraft:melon_slice",
    "minecraft:golden_carrot",
    "minecraft:carrot",
    "minecraft:brown_mushroom",
];
const HANGING: &[&str] = &[
    "minecraft:porkchop",
    "minecraft:cooked_porkchop",
    "minecraft:chicken",
    "minecraft:rabbit",
    "minecraft:mutton",
    "minecraft:bread",
    "minecraft:beetroot",
    "minecraft:carrot",
    "minecraft:wheat",
    "minecraft:salmon",
    "minecraft:cod",
    "minecraft:dried_kelp",
];
const PRODUCE: &[&str] = &[
    "minecraft:apple",
    "minecraft:carrot",
    "minecraft:potato",
    "minecraft:beetroot",
    "minecraft:melon_slice",
    "minecraft:sweet_berries",
    "minecraft:brown_mushroom",
    "minecraft:red_mushroom",
    "minecraft:wheat",
    "minecraft:egg",
    "minecraft:honeycomb",
    "minecraft:pumpkin_pie",
    "minecraft:bread",
];

pub fn plate(random: &mut JavaRandom) -> &'static str {
    random.pick(PLATES)
}

pub fn hanging(random: &mut JavaRandom) -> &'static str {
    random.pick(HANGING)
}

pub fn produce(random: &mut JavaRandom) -> &'static str {
    random.pick(PRODUCE)
}
