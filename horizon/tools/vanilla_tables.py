"""Vanilla numbers the registry generator needs, typed in from Minecraft's public block/item behaviour.

No Mojang file is read or copied: these are the handful of 1.19.4 block settings the mod's Java copies with
``FabricBlockSettings.copyOf(Blocks.X)``, the ``BlockSoundGroup`` -> "a vanilla block with those sounds" map Horizon's
``properties.sounds`` takes, ``MapColor`` ids, and the state properties of the 26.3 templates the generator picks.
"""

# Block settings copied by the Java: id -> (hardness, resistance, sounds block, requires_tool, light, non_opaque,
# no_collision). Sounds name a 26.3 block that has the same sound group.
BLOCKS = {
    "amethyst_block": (1.5, 1.5, "amethyst_block", True, 0, False, False),
    "amethyst_cluster": (1.5, 1.5, "amethyst_cluster", False, 5, True, False),
    "barrel": (2.5, 2.5, "oak_planks", False, 0, False, False),
    "basalt": (1.25, 4.2, "basalt", True, 0, False, False),
    "birch_leaves": (0.2, 0.2, "birch_leaves", False, 0, True, False),
    "birch_log": (2.0, 2.0, "birch_log", False, 0, False, False),
    "birch_planks": (2.0, 3.0, "birch_planks", False, 0, False, False),
    "birch_wood": (2.0, 2.0, "birch_wood", False, 0, False, False),
    "blackstone": (1.5, 6.0, "blackstone", True, 0, False, False),
    "bone_block": (2.0, 2.0, "bone_block", True, 0, False, False),
    "bricks": (2.0, 6.0, "bricks", True, 0, False, False),
    "brown_carpet": (0.1, 0.1, "brown_wool", False, 0, True, False),
    "brown_mushroom": (0.0, 0.0, "short_grass", False, 1, True, True),
    "brown_mushroom_block": (0.2, 0.2, "brown_mushroom_block", False, 0, False, False),
    "brown_wool": (0.8, 0.8, "brown_wool", False, 0, False, False),
    "calcite": (0.75, 0.75, "calcite", True, 0, False, False),
    "candle": (0.1, 0.1, "candle", False, 0, True, False),
    "chiseled_deepslate": (3.5, 6.0, "chiseled_deepslate", True, 0, False, False),
    "chiseled_stone_bricks": (1.5, 6.0, "chiseled_stone_bricks", True, 0, False, False),
    "clay": (0.6, 0.6, "clay", False, 0, False, False),
    "cobblestone": (2.0, 6.0, "cobblestone", True, 0, False, False),
    "copper_block": (3.0, 6.0, "copper_block", True, 0, False, False),
    "cracked_deepslate_bricks": (3.5, 6.0, "cracked_deepslate_bricks", True, 0, False, False),
    "crafting_table": (2.5, 2.5, "crafting_table", False, 0, False, False),
    "crimson_planks": (2.0, 3.0, "crimson_planks", False, 0, False, False),
    "crimson_stem": (2.0, 2.0, "crimson_stem", False, 0, False, False),
    "crying_obsidian": (50.0, 1200.0, "crying_obsidian", True, 10, False, False),
    "cut_copper": (3.0, 6.0, "cut_copper", True, 0, False, False),
    "dark_oak_planks": (2.0, 3.0, "dark_oak_planks", False, 0, False, False),
    "deepslate": (3.0, 6.0, "deepslate", True, 0, False, False),
    "deepslate_bricks": (3.5, 6.0, "deepslate_bricks", True, 0, False, False),
    "deepslate_tiles": (3.5, 6.0, "deepslate_tiles", True, 0, False, False),
    "dirt": (0.5, 0.5, "dirt", False, 0, False, False),
    "gilded_blackstone": (1.5, 6.0, "gilded_blackstone", True, 0, False, False),
    "glass": (0.3, 0.3, "glass", False, 0, True, False),
    "glass_pane": (0.3, 0.3, "glass", False, 0, True, False),
    "glow_lichen": (0.2, 0.2, "glow_lichen", False, 0, True, True),
    "gravel": (0.6, 0.6, "gravel", False, 0, False, False),
    "hay_block": (0.5, 0.5, "hay_block", False, 0, False, False),
    "iron_bars": (5.0, 6.0, "iron_bars", True, 0, True, False),
    "iron_block": (5.0, 6.0, "iron_block", True, 0, False, False),
    "lantern": (3.5, 3.5, "lantern", True, 15, True, False),
    "light_gray_carpet": (0.1, 0.1, "light_gray_wool", False, 0, True, False),
    "light_gray_wool": (0.8, 0.8, "light_gray_wool", False, 0, False, False),
    "lily_pad": (0.0, 0.0, "lily_pad", False, 0, True, False),
    "moss_block": (0.1, 0.1, "moss_block", False, 0, False, False),
    "moss_carpet": (0.1, 0.1, "moss_carpet", False, 0, True, False),
    "mossy_cobblestone": (2.0, 6.0, "mossy_cobblestone", True, 0, False, False),
    "mud_bricks": (1.5, 3.0, "mud_bricks", True, 0, False, False),
    "oak_fence": (2.0, 3.0, "oak_fence", False, 0, True, False),
    "oak_planks": (2.0, 3.0, "oak_planks", False, 0, False, False),
    "oxeye_daisy": (0.0, 0.0, "oxeye_daisy", False, 0, True, True),
    "polished_basalt": (1.25, 4.2, "polished_basalt", True, 0, False, False),
    "polished_blackstone": (2.0, 6.0, "polished_blackstone", True, 0, False, False),
    "polished_blackstone_bricks": (1.5, 6.0, "polished_blackstone_bricks", True, 0, False, False),
    "polished_deepslate": (3.5, 6.0, "polished_deepslate", True, 0, False, False),
    "red_mushroom_block": (0.2, 0.2, "red_mushroom_block", False, 0, False, False),
    "smooth_basalt": (1.25, 4.2, "smooth_basalt", True, 0, False, False),
    "smooth_stone": (2.0, 6.0, "smooth_stone", True, 0, False, False),
    "soul_lantern": (3.5, 3.5, "soul_lantern", True, 10, True, False),
    "spruce_fence": (2.0, 3.0, "spruce_fence", False, 0, True, False),
    "spruce_log": (2.0, 2.0, "spruce_log", False, 0, False, False),
    "spruce_planks": (2.0, 3.0, "spruce_planks", False, 0, False, False),
    "stone": (1.5, 6.0, "stone", True, 0, False, False),
    "stone_bricks": (1.5, 6.0, "stone_bricks", True, 0, False, False),
    "stripped_birch_log": (2.0, 2.0, "stripped_birch_log", False, 0, False, False),
    "white_bed": (0.2, 0.2, "white_bed", False, 0, True, False),
    "white_carpet": (0.1, 0.1, "white_wool", False, 0, True, False),
    "white_wool": (0.8, 0.8, "white_wool", False, 0, False, False),
}
for _c in ["orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "cyan", "purple", "blue", "green",
           "red", "black"]:
    BLOCKS[_c + "_carpet"] = (0.1, 0.1, _c + "_wool", False, 0, True, False)

# Vanilla blocks that are plain cubes with no behaviour of their own: a mod block copying one of these can use it as
# its template directly (inheriting map colour too). Others fall back to a neutral template.
PLAIN_CUBES = {
    "amethyst_block", "bricks", "brown_wool", "calcite", "chiseled_deepslate", "chiseled_stone_bricks", "clay",
    "cobblestone", "cracked_deepslate_bricks", "crimson_planks", "crying_obsidian", "dark_oak_planks",
    "deepslate_bricks", "deepslate_tiles", "gilded_blackstone", "iron_block", "light_gray_wool", "mossy_cobblestone",
    "mud_bricks", "oak_planks", "polished_blackstone", "polished_blackstone_bricks", "polished_deepslate",
    "smooth_basalt", "smooth_stone", "spruce_planks", "birch_planks", "stone", "stone_bricks", "white_wool",
    "blackstone",
}

# Pillar (axis) vanilla blocks without other behaviour.
PLAIN_PILLARS = {
    "basalt", "birch_log", "birch_wood", "crimson_stem", "deepslate", "polished_basalt", "spruce_log",
    "stripped_birch_log",
}

# BlockSoundGroup constant -> a 26.3 block with those sounds.
SOUND_GROUPS = {
    "AMETHYST_BLOCK": "amethyst_block",
    "AZALEA_LEAVES": "azalea_leaves",
    "BAMBOO_WOOD": "bamboo_planks",
    "BONE": "bone_block",
    "CHAIN": "iron_chain",
    "COPPER": "copper_block",
    "DEEPSLATE_BRICKS": "deepslate_bricks",
    "FUNGUS": "crimson_fungus",
    "GILDED_BLACKSTONE": "gilded_blackstone",
    "GLASS": "glass",
    "GRASS": "short_grass",
    "GRAVEL": "gravel",
    "HONEY": "honey_block",
    "LANTERN": "lantern",
    "MANGROVE_ROOTS": "mangrove_roots",
    "METAL": "iron_block",
    "MUD": "mud",
    "NETHER_WART": "nether_wart",
    "NYLIUM": "crimson_nylium",
    "SPORE_BLOSSOM": "spore_blossom",
    "STONE": "stone",
    "WART_BLOCK": "nether_wart_block",
    "WOOD": "oak_planks",
    "WOOL": "white_wool",
}

# Yarn MapColor constant -> MapColor id (0..61).
MAP_COLORS = {name: i for i, name in enumerate([
    "CLEAR", "PALE_GREEN", "PALE_YELLOW", "WHITE_GRAY", "BRIGHT_RED", "PALE_PURPLE", "IRON_GRAY", "DARK_GREEN",
    "WHITE", "LIGHT_BLUE_GRAY", "DIRT_BROWN", "STONE_GRAY", "WATER_BLUE", "OAK_TAN", "OFF_WHITE", "ORANGE",
    "MAGENTA", "LIGHT_BLUE", "YELLOW", "LIME", "PINK", "GRAY", "LIGHT_GRAY", "CYAN", "PURPLE", "BLUE", "BROWN",
    "GREEN", "RED", "BLACK", "GOLD", "DIAMOND_BLUE", "LAPIS_BLUE", "EMERALD_GREEN", "SPRUCE_BROWN", "DARK_RED",
    "TERRACOTTA_WHITE", "TERRACOTTA_ORANGE", "TERRACOTTA_MAGENTA", "TERRACOTTA_LIGHT_BLUE", "TERRACOTTA_YELLOW",
    "TERRACOTTA_LIME", "TERRACOTTA_PINK", "TERRACOTTA_GRAY", "TERRACOTTA_LIGHT_GRAY", "TERRACOTTA_CYAN",
    "TERRACOTTA_PURPLE", "TERRACOTTA_BLUE", "TERRACOTTA_BROWN", "TERRACOTTA_GREEN", "TERRACOTTA_RED",
    "TERRACOTTA_BLACK", "DULL_RED", "DULL_PINK", "DARK_CRIMSON", "TEAL", "DARK_AQUA", "DARK_DULL_PINK",
    "BRIGHT_TEAL", "DEEPSLATE_GRAY", "RAW_IRON_PINK", "LICHEN_GREEN",
])}

DYE_MAP_COLORS = {
    "WHITE": "WHITE_GRAY", "ORANGE": "ORANGE", "MAGENTA": "MAGENTA", "LIGHT_BLUE": "LIGHT_BLUE", "YELLOW": "YELLOW",
    "LIME": "LIME", "PINK": "PINK", "GRAY": "GRAY", "LIGHT_GRAY": "LIGHT_GRAY", "CYAN": "CYAN", "PURPLE": "PURPLE",
    "BLUE": "BLUE", "BROWN": "BROWN", "GREEN": "GREEN", "RED": "RED", "BLACK": "BLACK",
}

_H4 = ["north", "south", "west", "east"]
_D6 = ["north", "east", "south", "west", "up", "down"]
_B = ["false", "true"]

# The 26.3 templates the generator uses, with their state properties (name -> values).
TEMPLATE_PROPS = {
    "minecraft:stone": {},
    "minecraft:glass": {},
    "minecraft:tinted_glass": {},
    "minecraft:moss_carpet": {},
    "minecraft:brown_mushroom": {},
    "minecraft:oxeye_daisy": {},
    "minecraft:lily_pad": {},
    "minecraft:white_glazed_terracotta": {"facing": _H4},
    "minecraft:wall_torch": {"facing": _H4},
    "minecraft:end_rod": {"facing": _D6},
    "minecraft:amethyst_cluster": {"facing": _D6, "waterlogged": _B},
    "minecraft:lantern": {"hanging": _B, "waterlogged": _B},
    "minecraft:soul_lantern": {"hanging": _B, "waterlogged": _B},
    "minecraft:snow": {"layers": [str(i) for i in range(1, 9)]},
    "minecraft:glass_pane": {k: _B for k in ["east", "north", "south", "waterlogged", "west"]},
    "minecraft:iron_bars": {k: _B for k in ["east", "north", "south", "waterlogged", "west"]},
    "minecraft:oak_fence": {k: _B for k in ["east", "north", "south", "waterlogged", "west"]},
    "minecraft:spruce_fence": {k: _B for k in ["east", "north", "south", "waterlogged", "west"]},
    "minecraft:nether_brick_fence": {k: _B for k in ["east", "north", "south", "waterlogged", "west"]},
    "minecraft:chorus_plant": {k: _B for k in ["down", "east", "north", "south", "up", "west"]},
    "minecraft:glow_lichen": {k: _B for k in ["down", "east", "north", "south", "up", "waterlogged", "west"]},
    "minecraft:brown_mushroom_block": {k: _B for k in ["down", "east", "north", "south", "up", "west"]},
    "minecraft:red_mushroom_block": {k: _B for k in ["down", "east", "north", "south", "up", "west"]},
    "minecraft:cobblestone_wall": {"up": _B, "waterlogged": _B,
                                   **{k: ["none", "low", "tall"] for k in ["east", "north", "south", "west"]}},
    "minecraft:quartz_pillar": {"axis": ["x", "y", "z"]},
    "minecraft:oak_log": {"axis": ["x", "y", "z"]},
    "minecraft:lilac": {"half": ["upper", "lower"]},
    "minecraft:birch_leaves": {"distance": [str(i) for i in range(1, 8)], "persistent": _B, "waterlogged": _B},
    "minecraft:brewing_stand": {"has_bottle_0": _B, "has_bottle_1": _B, "has_bottle_2": _B},
}
for _p in BLOCKS:
    TEMPLATE_PROPS.setdefault("minecraft:" + _p, {})
for _p in PLAIN_PILLARS | {"quartz_pillar", "hay_block"}:
    TEMPLATE_PROPS["minecraft:" + _p] = {"axis": ["x", "y", "z"]}
for _wood in ["oak", "spruce", "birch", "dark_oak", "crimson", "stone", "iron"]:
    TEMPLATE_PROPS[f"minecraft:{_wood}_stairs"] = {
        "facing": _H4, "half": ["top", "bottom"], "waterlogged": _B,
        "shape": ["straight", "inner_left", "inner_right", "outer_left", "outer_right"]}
    TEMPLATE_PROPS[f"minecraft:{_wood}_slab"] = {"type": ["top", "bottom", "double"], "waterlogged": _B}
    TEMPLATE_PROPS[f"minecraft:{_wood}_fence_gate"] = {"facing": _H4, "in_wall": _B, "open": _B, "powered": _B}
    TEMPLATE_PROPS[f"minecraft:{_wood}_door"] = {"facing": _H4, "half": ["upper", "lower"], "hinge": ["left", "right"],
                                                 "open": _B, "powered": _B}
    TEMPLATE_PROPS[f"minecraft:{_wood}_trapdoor"] = {"facing": _H4, "half": ["top", "bottom"], "open": _B,
                                                     "powered": _B, "waterlogged": _B}

# Entity attribute constants (yarn EntityAttributes) -> 26.3 attribute ids.
ATTRIBUTES = {
    "GENERIC_MAX_HEALTH": "minecraft:max_health",
    "GENERIC_MOVEMENT_SPEED": "minecraft:movement_speed",
    "GENERIC_ATTACK_DAMAGE": "minecraft:attack_damage",
    "GENERIC_ATTACK_SPEED": "minecraft:attack_speed",
    "GENERIC_ARMOR": "minecraft:armor",
    "GENERIC_ARMOR_TOUGHNESS": "minecraft:armor_toughness",
    "GENERIC_FOLLOW_RANGE": "minecraft:follow_range",
    "GENERIC_KNOCKBACK_RESISTANCE": "minecraft:knockback_resistance",
    "GENERIC_ATTACK_KNOCKBACK": "minecraft:attack_knockback",
    "GENERIC_FLYING_SPEED": "minecraft:flying_speed",
    "GENERIC_LUCK": "minecraft:luck",
}

# Attributes each living entity template has (26.3 default attribute rows, the ones the Java sets).
_LIVING = {"minecraft:max_health", "minecraft:movement_speed", "minecraft:armor", "minecraft:armor_toughness",
           "minecraft:knockback_resistance", "minecraft:follow_range", "minecraft:attack_knockback"}
TEMPLATE_ATTRIBUTES = {
    "minecraft:zombie": _LIVING | {"minecraft:attack_damage"},
    "minecraft:skeleton": _LIVING | {"minecraft:attack_damage"},
    "minecraft:drowned": _LIVING | {"minecraft:attack_damage"},
    "minecraft:wolf": _LIVING | {"minecraft:attack_damage"},
    "minecraft:cat": _LIVING | {"minecraft:attack_damage"},
    "minecraft:parrot": _LIVING | {"minecraft:flying_speed"},
    "minecraft:villager": _LIVING,
    "minecraft:wandering_trader": _LIVING,
}

# Tool tiers (1.19.4 ToolMaterials): attack damage bonus, durability, mining speed.
TOOL_TIERS = {
    "WOOD": (0.0, 59, 2.0), "STONE": (1.0, 131, 4.0), "IRON": (2.0, 250, 6.0), "DIAMOND": (3.0, 1561, 8.0),
    "GOLD": (0.0, 32, 12.0), "NETHERITE": (4.0, 2031, 9.0),
}
TOOL_TIER_PREFIX = {"WOOD": "wooden", "STONE": "stone", "IRON": "iron", "DIAMOND": "diamond", "GOLD": "golden",
                    "NETHERITE": "netherite"}

ARMOR_SLOTS = {"HELMET": ("head", "helmet"), "CHESTPLATE": ("chest", "chestplate"),
               "LEGGINGS": ("legs", "leggings"), "BOOTS": ("feet", "boots")}

EQUIP_SOUNDS = {
    "ITEM_ARMOR_EQUIP_IRON": "minecraft:item.armor.equip_iron",
    "ITEM_ARMOR_EQUIP_GOLD": "minecraft:item.armor.equip_gold",
    "ITEM_ARMOR_EQUIP_LEATHER": "minecraft:item.armor.equip_leather",
    "ITEM_ARMOR_EQUIP_NETHERITE": "minecraft:item.armor.equip_netherite",
    "ITEM_ARMOR_EQUIP_GENERIC": "minecraft:item.armor.equip_generic",
    "ITEM_ARMOR_EQUIP_CHAIN": "minecraft:item.armor.equip_chain",
    "ITEM_ARMOR_EQUIP_DIAMOND": "minecraft:item.armor.equip_diamond",
}
