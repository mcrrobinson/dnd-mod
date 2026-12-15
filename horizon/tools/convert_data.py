#!/usr/bin/env python3
"""1.19.4 data pack -> 26.3: src/main/resources/data/{dndclasses,minecraft} -> horizon/data/.

Run with `python3 -I horizon/tools/convert_data.py`. Regenerates horizon/data/minecraft and every
folder of horizon/data/dndclasses except horizon/ (the registry declarations, written by
gen_registry.py), deterministically.

The 1.21.1 -> 26.3 steps follow Horizon's own carry-over and pack upgrade
(crates/horizon-port-pack/src/carry.rs, worldgen.rs, upgrade/); the 1.19.4 -> 1.21.1 steps are
vanilla's own format changes (1.20.5 components, 1.21 singular folders and enchantment registry).
"""
import json
import math
import os
import re
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hz_common as hz  # noqa: E402

SRC = os.path.join(hz.SRC, "data")
OUT = os.path.join(hz.HORIZON, "data")
OWNED_BY_REGISTRY = "horizon"  # data/dndclasses/horizon/ is gen_registry.py's
# Hand-written by a code package, not converted: the 26.3 enchantment definitions (the enchantments package).
HAND_WRITTEN = ("enchantment",)

FOLDERS = [  # 1.19.4 -> 26.3 (1.21 singular folders, 26.3 worldgen renames)
    ("recipes", "recipe"),
    ("loot_tables", "loot_table"),
    ("structures", "structure"),
    ("advancements", "advancement"),
    ("predicates", "predicate"),
    ("item_modifiers", "item_modifier"),
    ("functions", "function"),
    ("tags/blocks", "tags/block"),
    ("tags/items", "tags/item"),
    ("tags/entity_types", "tags/entity_type"),
    ("tags/fluids", "tags/fluid"),
    ("tags/game_events", "tags/game_event"),
    ("tags/functions", "tags/function"),
    ("worldgen/configured_feature", "worldgen/feature"),
    ("worldgen/configured_carver", "worldgen/carver"),
]

# Mod-specific JSON the Java reads itself: copied unchanged.
MOD_JSON = ("class_info.json", "race_info.json", "quests", "factions", "dialogue", "encounters",
            "dungeon_encounters", "saving_throws")

notes = {}


def note(kind, what):
    notes.setdefault(kind, {})
    notes[kind][what] = notes[kind].get(what, 0) + 1


def kind(v):
    t = v.get("type") if isinstance(v, dict) else None
    if not isinstance(t, str):
        return None
    return t[len("minecraft:"):] if t.startswith("minecraft:") else t


def full(i):
    return i if ":" in i else "minecraft:" + i


# ---------------------------------------------------------------------------
# SNBT (the small subset 1.19.4 loot `set_nbt` and recipe `nbt` use)


def parse_snbt(s):
    pos = [0]

    def ws():
        while pos[0] < len(s) and s[pos[0]] in " \t\r\n":
            pos[0] += 1

    def value():
        ws()
        c = s[pos[0]]
        if c == "{":
            pos[0] += 1
            out = {}
            ws()
            if s[pos[0]] == "}":
                pos[0] += 1
                return out
            while True:
                ws()
                k = key()
                ws()
                assert s[pos[0]] == ":"
                pos[0] += 1
                out[k] = value()
                ws()
                if s[pos[0]] == ",":
                    pos[0] += 1
                    continue
                assert s[pos[0]] == "}"
                pos[0] += 1
                return out
        if c == "[":
            pos[0] += 1
            ws()
            if re.match(r"[BIL];", s[pos[0]:pos[0] + 2]):
                pos[0] += 2
            out = []
            ws()
            if s[pos[0]] == "]":
                pos[0] += 1
                return out
            while True:
                out.append(value())
                ws()
                if s[pos[0]] == ",":
                    pos[0] += 1
                    continue
                assert s[pos[0]] == "]"
                pos[0] += 1
                return out
        if c in "\"'":
            return string(c)
        m = re.compile(r"[-0-9a-zA-Z_.+]+").match(s, pos[0])
        tok = m.group(0)
        pos[0] = m.end()
        num = re.fullmatch(r"(-?[0-9.]+(?:e-?[0-9]+)?)([bBsSlLfFdD]?)", tok)
        if num:
            n = float(num.group(1))
            if num.group(2) in "fFdD" and num.group(2) or "." in num.group(1):
                return n
            return int(n)
        if tok in ("true", "false"):
            return tok == "true"
        return tok

    def key():
        if s[pos[0]] in "\"'":
            return string(s[pos[0]])
        m = re.compile(r"[-0-9a-zA-Z_.+]+").match(s, pos[0])
        pos[0] = m.end()
        return m.group(0)

    def string(q):
        pos[0] += 1
        out = []
        while s[pos[0]] != q:
            if s[pos[0]] == "\\":
                pos[0] += 1
            out.append(s[pos[0]])
            pos[0] += 1
        pos[0] += 1
        return "".join(out)

    return value()


def text(v):
    """A 1.19.4 JSON text component, which may be a string holding JSON, as 26.3 reads it."""
    if isinstance(v, str):
        try:
            return json.loads(v)
        except ValueError:
            return v
    return v


def nbt_components(tag):
    """1.19.4 item NBT -> (26.3 components, leftover custom data or None)."""
    if isinstance(tag, str):
        tag = parse_snbt(tag)
    comps = {}
    rest = dict(tag)
    display = rest.pop("display", None)
    if isinstance(display, dict):
        display = dict(display)
        if "color" in display:
            comps["minecraft:dyed_color"] = display.pop("color")
        if "Name" in display:
            comps["minecraft:custom_name"] = text(display.pop("Name"))
        if "Lore" in display:
            comps["minecraft:lore"] = [text(x) for x in display.pop("Lore")]
        if display:
            rest["display"] = display
    if "CustomModelData" in rest:
        comps["minecraft:custom_model_data"] = {"floats": [float(rest.pop("CustomModelData"))]}
    if "Unbreakable" in rest:
        if rest.pop("Unbreakable"):
            comps["minecraft:unbreakable"] = {}
    if "Damage" in rest:
        comps["minecraft:damage"] = rest.pop("Damage")
    if "Enchantments" in rest:
        comps["minecraft:enchantments"] = {full(e["id"]): e.get("lvl", 1) for e in rest.pop("Enchantments")}
    if "Potion" in rest:
        comps["minecraft:potion_contents"] = {"potion": full(rest.pop("Potion"))}
    return comps, (rest or None)


# ---------------------------------------------------------------------------
# Item predicates (match_tool, advancements): 1.19.4 -> 1.21.1


def item_predicate(p):
    if not isinstance(p, dict):
        return p
    p = dict(p)
    items = p.pop("items", None)
    tag = p.pop("tag", None)
    item = p.pop("item", None)
    if tag:
        p["items"] = "#" + tag
    elif items is not None:
        p["items"] = items[0] if isinstance(items, list) and len(items) == 1 else items
    elif item:
        p["items"] = item
    preds = dict(p.pop("predicates", {}))
    if "enchantments" in p:
        preds["minecraft:enchantments"] = [ench_predicate(e) for e in p.pop("enchantments")]
    if "stored_enchantments" in p:
        preds["minecraft:stored_enchantments"] = [ench_predicate(e) for e in p.pop("stored_enchantments")]
    if "nbt" in p:
        comps, rest = nbt_components(p.pop("nbt"))
        if comps:
            p.setdefault("components", {}).update(comps)
        if rest:
            preds["minecraft:custom_data"] = rest
    if "potion" in p:
        preds["minecraft:potion_contents"] = full(p.pop("potion"))
    if "durability" in p:
        preds["minecraft:damage"] = {"durability": p.pop("durability")}
    if preds:
        p["predicates"] = preds
    return p


def ench_predicate(e):
    e = dict(e)
    if "enchantment" in e:
        e["enchantments"] = e.pop("enchantment")
    return e


# ---------------------------------------------------------------------------
# Loot tables


def loot_1_21(v):
    """1.19.4 -> 1.21.1 loot functions and conditions, in place (keys still `function`/`condition`)."""
    if isinstance(v, list):
        for x in v:
            loot_1_21(x)
        return
    if not isinstance(v, dict):
        return
    f = v.get("function")
    if f:
        f = full(f)
        v["function"] = f
        if f == "minecraft:looting_enchant":
            v["function"] = "minecraft:enchanted_count_increase"
            v["enchantment"] = "minecraft:looting"
        elif f == "minecraft:set_nbt":
            comps, rest = nbt_components(v.pop("tag"))
            if comps and not rest:
                v["function"] = "minecraft:set_components"
                v["components"] = comps
            else:
                v["function"] = "minecraft:set_custom_data"
                v["tag"] = rest if not comps else dict(rest)
                if comps:
                    note("lossy", "set_nbt with both components and custom data: components dropped")
                v["tag"] = snbt(v["tag"])
        elif f == "minecraft:copy_nbt":
            v["function"] = "minecraft:copy_custom_data"
        elif f == "minecraft:enchant_randomly":
            if "enchantments" in v:
                e = v.pop("enchantments")
                v["options"] = e[0] if len(e) == 1 else e
        elif f == "minecraft:enchant_with_levels":
            if v.pop("treasure", False):
                v["options"] = "#minecraft:on_random_loot"
        elif f in ("minecraft:set_name",):
            v["name"] = text(v["name"])
        elif f == "minecraft:set_lore":
            v["lore"] = [text(x) for x in v.get("lore", [])]
            v.pop("replace", None)
            v.setdefault("mode", "append")
        elif f == "minecraft:set_potion":
            v["id"] = full(v["id"])
        elif not f.startswith("minecraft:"):
            note("mod loot function (needs a registered type in code)", f)
    c = v.get("condition")
    if isinstance(c, str):
        c = full(c)
        v["condition"] = c
        if c == "minecraft:alternative":
            v["condition"] = "minecraft:any_of"
        elif c == "minecraft:random_chance_with_looting":
            chance, mult = v.pop("chance"), v.pop("looting_multiplier")
            v["condition"] = "minecraft:random_chance_with_enchanted_bonus"
            v["enchantment"] = "minecraft:looting"
            v["unenchanted_chance"] = chance
            v["enchanted_chance"] = {"type": "minecraft:linear", "base": round(chance + mult, 6),
                                     "per_level_above_first": mult}
        elif c == "minecraft:match_tool" and "predicate" in v:
            v["predicate"] = item_predicate(v["predicate"])
        elif not c.startswith("minecraft:"):
            note("mod loot condition (needs a registered type in code)", c)
    for k, x in list(v.items()):
        if k not in ("function", "condition"):
            loot_1_21(x)


def snbt(v):
    if isinstance(v, dict):
        return "{" + ",".join("%s:%s" % (k, snbt(x)) for k, x in v.items()) + "}"
    if isinstance(v, list):
        return "[" + ",".join(snbt(x) for x in v) + "]"
    if isinstance(v, bool):
        return "1b" if v else "0b"
    if isinstance(v, (int, float)):
        return repr(v)
    return json.dumps(v)


LOOT_CONDITIONS = {
    "all_of", "any_of", "damage_source_properties", "enchantment_active_check", "entity_properties",
    "entity_scores", "environment_attribute_check", "float_value_check", "int_value_check",
    "inverted", "killed_by_player", "location_check", "match_block", "match_tool", "random_chance",
    "random_chance_with_enchanted_bonus", "survives_explosion", "table_bonus", "time_check",
    "weather_check", "block_state_property", "value_check", "reference",
}


def type_number(n):
    if not isinstance(n, dict):
        return
    if "type" not in n and "min" in n and "max" in n:
        n["type"] = "minecraft:uniform"
    k = kind(n) or ""
    for key in {"uniform": ("min", "max"), "binomial": ("n", "p")}.get(k, ()):
        if key in n:
            type_number(n[key])


def type_function_numbers(f):
    k = (kind(f) or "")
    if k == "set_enchantments":
        for lvl in f.get("enchantments", {}).values():
            type_number(lvl)
    elif k == "limit_count":
        for key in ("min", "max"):
            type_number(f.get("limit", {}).get(key))
    else:
        key = {"set_count": "count", "enchanted_count_increase": "count", "set_damage": "damage",
               "enchant_with_levels": "levels"}.get(k)
        if key and key in f:
            type_number(f[key])


def rename_kind(v, key):
    if isinstance(v, dict) and "type" not in v and key in v:
        t = v.pop(key)
        v2 = {"type": t}
        v2.update(v)
        v.clear()
        v.update(v2)


def upgrade_loot(v):
    """1.21.1 -> 26.3 (carry.rs upgrade_loot): `conditions` -> one `condition`, `functions` ->
    `modifier`, kinds in `type`, bare `{min, max}` numbers typed."""
    if isinstance(v, list):
        for x in v:
            upgrade_loot(x)
        return
    if not isinstance(v, dict):
        return
    for pool in v.get("pools", []) if isinstance(v.get("pools"), list) else []:
        for key in ("rolls", "bonus_rolls"):
            if key in pool:
                type_number(pool[key])
    if isinstance(v.get("conditions"), list):
        lst = v.pop("conditions")
        for c in lst:
            upgrade_condition(c)
        v["condition"] = lst[0] if len(lst) == 1 else {"type": "minecraft:all_of", "terms": lst}
    if isinstance(v.get("functions"), list):
        lst = v.pop("functions")
        for f in lst:
            rename_kind(f, "function")
            type_function_numbers(f)
            upgrade_loot(f)
        v["modifier"] = lst
    for k, x in v.items():
        if k not in ("condition", "modifier"):
            upgrade_loot(x)


def upgrade_condition(c):
    if not isinstance(c, dict):
        return
    rename_kind(c, "condition")
    if isinstance(c.get("type"), str) and ":" not in c["type"]:
        c["type"] = "minecraft:" + c["type"]
    if "term" in c:
        upgrade_condition(c["term"])
    for t in c.get("terms", []):
        upgrade_condition(t)
    if c.get("type") == "minecraft:match_tool":
        named = named_tool_condition(c.get("predicate"))
        if named:
            c.clear()
            c["__named__"] = named
            return
    if c.get("type") == "minecraft:entity_properties" and "predicate" in c:
        upgrade_entity_predicate(c["predicate"])
    if c.get("type") == "minecraft:damage_source_properties":
        for key in ("direct_entity", "source_entity"):
            if key in c.get("predicate", {}):
                upgrade_entity_predicate(c["predicate"][key])


def named_tool_condition(p):
    if not isinstance(p, dict):
        return None
    if list(p) == ["predicates"] and list(p["predicates"]) == ["minecraft:enchantments"]:
        lst = p["predicates"]["minecraft:enchantments"]
        if len(lst) == 1:
            e = lst[0]
            lv = e.get("levels", {})
            if (e.get("enchantments") == "minecraft:silk_touch" and isinstance(lv, dict)
                    and lv.get("min", 1) <= 1 and "max" not in lv):
                return "minecraft:tool/can_silk_touch"
    if list(p) == ["items"] and p["items"] in ("minecraft:shears", ["minecraft:shears"]):
        return "minecraft:tool/can_shear"
    return None


def unnamed(v):
    """Replaces the `{"__named__": id}` placeholders upgrade_condition leaves with the bare id."""
    if isinstance(v, dict):
        if list(v) == ["__named__"]:
            return v["__named__"]
        return {k: unnamed(x) for k, x in v.items()}
    if isinstance(v, list):
        return [unnamed(x) for x in v]
    return v


ENTITY_FIELDS = ["distance", "movement", "location", "stepping_on", "movement_affected_by",
                 "effects", "nbt", "flags", "equipment", "periodic_tick", "team", "slots",
                 "components", "predicates", "type_specific"]
ENTITY_NESTED = ["vehicle", "passenger", "targeted_entity"]
VARIANT_KINDS = ["axolotl", "cat", "chicken", "cow", "fox", "frog", "horse", "llama", "mooshroom",
                 "painting", "parrot", "pig", "rabbit", "wolf"]


def upgrade_entity_predicate(p):
    """carry.rs upgrade_entity_predicate: fields as `minecraft:<field>` sub-predicates."""
    if not isinstance(p, dict):
        return
    if "type" in p:
        p["minecraft:entity_type"] = p.pop("type")
    for f in ENTITY_NESTED:
        if f in p:
            inner = p.pop(f)
            upgrade_entity_predicate(inner)
            p["minecraft:" + f] = inner
    for f in ENTITY_FIELDS:
        if f in p:
            p["minecraft:" + f] = p.pop(f)
    ts = p.pop("minecraft:type_specific", None)
    if not isinstance(ts, dict):
        return
    ts = dict(ts)
    k = (ts.pop("type", "any") or "any").replace("minecraft:", "")
    k = "cube_mob" if k == "slime" else k
    comp = None
    if k in VARIANT_KINDS and "variant" in ts:
        comp = (k + "/variant", ts.pop("variant"))
    elif k == "sheep" and "color" in ts:
        comp = ("sheep/color", ts.pop("color"))
    if comp:
        p.setdefault("minecraft:components", {})["minecraft:" + comp[0]] = comp[1]
    for f in ("looking_at", "entity_struck"):
        if f in ts:
            upgrade_entity_predicate(ts[f])
    if ts or not (k == "any" or k in VARIANT_KINDS):
        p["minecraft:type_specific/" + k] = ts


def convert_loot(v):
    loot_1_21(v)
    upgrade_loot(v)
    return hz.renamed_ids(unnamed(v))


# ---------------------------------------------------------------------------
# Recipes


def ingredient(v):
    if isinstance(v, str):
        return v
    if isinstance(v, dict) and len(v) == 1:
        if "item" in v:
            return v["item"]
        if "tag" in v:
            return "#" + v["tag"]
    if isinstance(v, list):
        ids = []
        for x in v:
            if isinstance(x, str) and not x.startswith("#"):
                ids.append(x)
            elif isinstance(x, dict) and list(x) == ["item"]:
                ids.append(x["item"])
            else:
                return None
        return ids[0] if len(ids) == 1 else ids
    return None


def convert_recipe(name, r):
    t = r.get("type", "")
    res = r.get("result")
    if isinstance(res, str):
        res = {"id": res}
    elif isinstance(res, dict) and "item" in res:
        res = dict(res)
        res["id"] = res.pop("item")
    if isinstance(res, dict):
        if "count" in r and t.endswith("stonecutting"):
            res["count"] = r.pop("count")
        if res.get("count") == 1:
            res.pop("count")
        if "nbt" in res:
            comps, rest = nbt_components(res.pop("nbt"))
            if rest:
                comps["minecraft:custom_data"] = rest
            res["components"] = comps
        out = {"id": res.pop("id")}
        out.update(res)
        r["result"] = out
    if not t.startswith("minecraft:"):
        note("mod recipe type (needs a registered serializer in code)", t)
        return hz.renamed_ids(r)
    for key in ("key",):
        if isinstance(r.get(key), dict):
            for k, x in r[key].items():
                new = ingredient(x)
                if new is None:
                    note("unconvertible ingredient (kept)", name)
                else:
                    r[key][k] = new
    if isinstance(r.get("ingredients"), list):
        new = [ingredient(x) for x in r["ingredients"]]
        if None in new:
            note("unconvertible ingredient (kept)", name)
        else:
            r["ingredients"] = new
    for field in ("ingredient", "base", "addition", "template"):
        if field in r:
            new = ingredient(r[field])
            if new is None:
                note("unconvertible ingredient (kept)", name)
            else:
                r[field] = new
    return hz.renamed_ids(r)


# ---------------------------------------------------------------------------
# Advancements

CONTEXT_FIELDS = ["player", "entity", "source", "lightning", "bystander", "zombie", "villager",
                  "parent", "partner", "child", "projectile", "cause"]


def context_predicate(p):
    if isinstance(p, list):
        lst = p
        for c in lst:
            loot_1_21(c)
            upgrade_condition(c)
        return unnamed(lst[0] if len(lst) == 1 else {"type": "minecraft:all_of", "terms": lst})
    if isinstance(p, dict) and "condition" in p:
        loot_1_21(p)
        upgrade_condition(p)
        return unnamed(p)
    if isinstance(p, dict) and not any(k in p for k in ("predicate", "term", "terms")) \
            and not (isinstance(p.get("type"), str) and p["type"].replace("minecraft:", "") in LOOT_CONDITIONS):
        upgrade_entity_predicate(p)
        return {"type": "minecraft:entity_properties", "entity": "this", "predicate": p}
    return p


def convert_advancement(v):
    icon = v.get("display", {}).get("icon")
    if isinstance(icon, dict) and "item" in icon:
        new = {"id": icon.pop("item")}
        if "nbt" in icon:
            comps, rest = nbt_components(icon.pop("nbt"))
            if rest:
                comps["minecraft:custom_data"] = rest
            new["components"] = comps
        new.update(icon)
        v["display"]["icon"] = new
    for c in v.get("criteria", {}).values():
        trig = c.get("trigger", "")
        cond = c.get("conditions")
        if not isinstance(cond, dict):
            continue
        if trig in ("minecraft:enter_block", "enter_block") and "block" in cond and "blocks" not in cond:
            cond["blocks"] = cond.pop("block")
        if isinstance(cond.get("items"), list):
            cond["items"] = [item_predicate(x) for x in cond["items"]]
        if isinstance(cond.get("item"), dict):
            cond["item"] = item_predicate(cond["item"])
        for k in list(cond):
            if k == "victims" and isinstance(cond[k], list):
                cond[k] = [context_predicate(x) for x in cond[k]]
            elif k in CONTEXT_FIELDS:
                cond[k] = context_predicate(cond[k])
    return hz.renamed_ids(v)


# ---------------------------------------------------------------------------
# Worldgen (upgrade/registries.rs, features.rs, settings.rs, density.rs)

INT_PROVIDERS = {"uniform", "biased_to_bottom", "clamped", "clamped_normal", "trapezoid",
                 "very_biased_to_bottom"}


def flatten_providers(v):
    """1.19.4 int/float providers wrap their fields in `value`; 1.20.5+ has them inline."""
    if isinstance(v, list):
        return [flatten_providers(x) for x in v]
    if not isinstance(v, dict):
        return v
    v = {k: flatten_providers(x) for k, x in v.items()}
    if kind(v) in INT_PROVIDERS and isinstance(v.get("value"), dict) and len(v) == 2 \
            and not ({"absolute", "above_bottom", "below_top"} & set(v["value"])):
        inner = v.pop("value")
        v.update(inner)
    return v


def states(v):
    """`{"Name", "Properties"}` -> `{"id", "properties"}` (bare id for the default state)."""
    if isinstance(v, list):
        return [states(x) for x in v]
    if not isinstance(v, dict):
        return v
    if isinstance(v.get("Name"), str) and set(v) <= {"Name", "Properties"}:
        props = v.get("Properties")
        if props:
            return {"id": v["Name"], "properties": props}
        return v["Name"]
    return {k: states(x) for k, x in v.items()}


def hexcol(c):
    return "#%06x" % (c & 0xFFFFFF) if isinstance(c, int) else c


def spawner(s):
    s = dict(s)
    mn, mx = s.pop("minCount", None), s.pop("maxCount", None)
    if mn is not None and mx is not None:
        s["count"] = mn if mn == mx else {"type": "minecraft:uniform", "min_inclusive": mn,
                                          "max_inclusive": mx}
    return s


def biome(v):
    v = states(flatten_providers(v))
    spawners = v.pop("spawners", None)
    costs = v.pop("spawn_costs", None)
    prob = v.pop("creature_spawn_probability", None)
    attrs = v.setdefault("attributes", {})
    if isinstance(spawners, dict):
        attrs["minecraft:gameplay/natural_mob_spawns"] = {"modifier": "overlay", "argument": {
            "spawn_costs": costs or {},
            "spawns_by_category": {c: [spawner(s) for s in lst] for c, lst in spawners.items()}}}
    if prob is not None and abs(prob - 0.1) > 1e-7:
        attrs["minecraft:gameplay/creature_world_gen_spawn_probability"] = prob
    if isinstance(v.get("carvers"), dict):
        steps = v["carvers"]
        if any(s != "air" and lst for s, lst in steps.items()):
            note("lossy", "biome: liquid carvers (26.3 carves air only)")
        v["carvers"] = steps.get("air", [])
    eff = v.get("effects", {})
    moved = {}
    for frm, to in (("sky_color", "minecraft:visual/sky_color"), ("fog_color", "minecraft:visual/fog_color"),
                    ("water_fog_color", "minecraft:visual/water_fog_color")):
        if frm in eff:
            moved[to] = hexcol(eff.pop(frm))
    if isinstance(eff.get("music"), dict):
        m = eff.pop("music")
        m.pop("replace_current_music", None)
        moved["minecraft:audio/background_music"] = {"default": m}
    sounds = {}
    for frm, to in (("mood_sound", "mood"), ("ambient_sound", "loop"), ("additions_sound", "additions")):
        if frm in eff:
            sounds[to] = eff.pop(frm)
    if sounds:
        moved["minecraft:audio/ambient_sounds"] = sounds
    if "particle" in eff:
        p = eff.pop("particle")
        moved["minecraft:visual/ambient_particles"] = {"modifier": "append", "argument": [
            {"particle": p["options"], "probability": p["probability"]}]}
    for k in ("water_color", "grass_color", "foliage_color", "dry_foliage_color"):
        if k in eff:
            eff[k] = hexcol(eff[k])
    for k, x in moved.items():
        attrs.setdefault(k, x)
    return v


PROVIDERS = {"simple_state_provider": "simple_state_provider", "weighted_state_provider": "weighted",
             "rotated_block_provider": "rotated", "randomized_int_state_provider": "randomized_int",
             "rule_based_state_provider": "rule_based", "noise_provider": "noise",
             "dual_noise_provider": "dual_noise", "noise_threshold_provider": "noise_threshold"}
PATCHES = ("random_patch", "flower", "no_bonemeal_flower")


def trap(n):
    return {"type": "minecraft:trapezoid", "min": -n, "max": n, "plateau": 0}


def patch(config):
    tries, xz, y = config.get("tries", 128), config.get("xz_spread", 7), config.get("y_spread", 3)
    placement = [{"type": "minecraft:count", "count": tries},
                 {"type": "minecraft:offset", "x": trap(xz), "y": trap(y), "z": trap(xz)}]
    inner = config.get("feature")
    if isinstance(inner, dict):
        p = placed(inner)
        placement.extend(p.get("placement", []))
        feature_ = p["feature"]
    else:
        feature_ = {"type": "minecraft:simple_random_selector", "features": [inner]}
    return {"type": "minecraft:simple_random_selector",
            "features": [{"feature": feature_, "placement": placement}]}


def feature(v):
    if not isinstance(v, dict) or kind(v) is None:
        return v
    t = kind(v)
    if t in PATCHES:
        return patch(v.get("config", {}))
    if not v["type"].startswith("minecraft:") and ":" in v["type"]:
        note("mod feature type (needs a registered feature type in code)", v["type"])
    n = {"type": v["type"]}
    n.update(v.get("config", {}) if isinstance(v.get("config"), dict) else {})
    n = states(n)
    return nested(n)


def nested(v):
    if isinstance(v, list):
        return [nested(x) for x in v]
    if not isinstance(v, dict):
        return v
    t = kind(v)
    if t in PROVIDERS:
        if t == "simple_state_provider":
            s = v.get("state")
            return {"id": s} if isinstance(s, str) else s
        v = dict(v)
        v["type"] = "minecraft:" + PROVIDERS[t]
    if "placement" in v and "feature" in v:
        return placed(v)
    out = {}
    for k, x in v.items():
        if isinstance(x, dict) and "config" in x and "type" in x:
            out[k] = feature(x)
        else:
            out[k] = nested(x)
    return out


def placed(v):
    v = states(flatten_providers(v))
    if isinstance(v.get("feature"), dict):
        v["feature"] = feature(v["feature"])
    for i, m in enumerate(v.get("placement", [])):
        if kind(m) == "random_offset":
            xz, y = m.get("xz_spread", 0), m.get("y_spread", 0)
            v["placement"][i] = {"type": "minecraft:offset", "x": xz, "y": y, "z": xz}
        elif isinstance(m.get("type"), str) and not m["type"].startswith("minecraft:"):
            note("mod placement modifier type (needs code)", m["type"])
    return v


def structure(v):
    v = states(flatten_providers(v))
    if not v.get("type", "minecraft:").startswith("minecraft:"):
        note("mod structure type (needs a registered structure type in code)", v["type"])
    for o in v.get("spawn_overrides", {}).values():
        if isinstance(o.get("spawns"), list):
            o["spawns"] = [spawner(s) for s in o["spawns"]]
    return v


# --- noise settings and density functions (26.2 -> 26.3 rework)

VANILLA_FLAT = {"minecraft:zero", "minecraft:shift_x", "minecraft:shift_z", "minecraft:overworld/continents",
                "minecraft:overworld/erosion", "minecraft:overworld/ridges", "minecraft:overworld/ridges_folded",
                "minecraft:overworld/offset", "minecraft:overworld/factor", "minecraft:overworld/jaggedness",
                "minecraft:overworld_large_biomes/continents", "minecraft:overworld_large_biomes/erosion",
                "minecraft:end/sloped_cheese"}


class Density:
    def __init__(self, cell, functions):
        self.cell = cell
        self.functions = functions
        self.generated = {}

    def named(self, settings, name, v):
        if isinstance(v, str):
            return v
        ns_, path = settings.split(":")
        i = "%s:%s/upgraded/%s" % (ns_, path, name)
        self.generated[i] = v
        return i

    def depends_on_y(self, v, visiting=None):
        visiting = visiting or set()
        if isinstance(v, (int, float)):
            return False
        if isinstance(v, str):
            i = full(v)
            if i == "minecraft:y":
                return True
            if i in self.functions:
                if i in visiting:
                    return False
                return self.depends_on_y(self.functions[i], visiting | {i})
            return i not in VANILLA_FLAT
        if isinstance(v, dict):
            t = kind(v)
            if t in ("y_clamped_gradient", "old_blended_noise", "beardifier", "shift"):
                return True
            if t in ("flat_cache", "end_islands", "find_top_surface", "constant", "blend_alpha",
                     "blend_offset", "shift_a", "shift_b"):
                return False
            if t == "noise":
                return v.get("y_scale") != 0.0
            if t == "shifted_noise":
                return v.get("y_scale") != 0.0 or any(
                    self.depends_on_y(v[k], visiting) for k in ("shift_x", "shift_y", "shift_z") if k in v)
            if t == "spline":
                return True
            for k, x in v.items():
                if k == "type":
                    continue
                if isinstance(x, list):
                    if any(self.depends_on_y(y, visiting) for y in x):
                        return True
                elif self.depends_on_y(x, visiting):
                    return True
        return False

    def density(self, v):
        if not isinstance(v, dict) or kind(v) is None:
            return v
        t = kind(v)
        arg = lambda n: v.get(n)  # noqa: E731
        if t in ("abs", "square", "cube", "half_negative", "quarter_negative", "squeeze", "blend_density"):
            return {"type": "minecraft:" + t, "input": self.density(arg("argument"))}
        if t == "invert":
            return {"type": "minecraft:reciprocal", "input": self.density(arg("argument"))}
        if t in ("add", "mul", "min", "max"):
            return {"type": "minecraft:" + t, "left": self.density(arg("argument1")),
                    "right": self.density(arg("argument2"))}
        if t == "interpolated":
            return {"type": "minecraft:interpolated", "cell_size_xz": self.cell[0],
                    "cell_size_y": self.cell[1], "input": self.density(arg("argument"))}
        if t == "flat_cache":
            raw = arg("argument")
            inp = self.density(raw)
            if self.depends_on_y(raw):
                inp = {"type": "minecraft:slice", "axis": "y", "coordinate": 0, "input": inp}
            return {"type": "minecraft:cache", "input": inp}
        if t in ("cache_2d", "cache_once", "cache_all_in_cell"):
            return {"type": "minecraft:cache", "input": self.density(arg("argument"))}
        if t == "y_clamped_gradient":
            if arg("from_y") == arg("to_y"):
                note("lossy", "density: y_clamped_gradient with from_y == to_y")
                return {"type": "minecraft:range_choice", "input": "minecraft:y",
                        "min_inclusive": -1000000.0, "max_exclusive": float(arg("from_y")),
                        "when_in_range": arg("from_value"), "when_out_of_range": arg("to_value")}
            return {"type": "minecraft:gradient", "axis": "y", "from_coordinate": arg("from_y"),
                    "to_coordinate": arg("to_y"), "from_value": arg("from_value"), "to_value": arg("to_value")}
        if t == "noise":
            n = dict(v)
            n["noise"] = noise_holder(arg("noise"))
            return n
        if t == "shifted_noise":
            n = {"type": "minecraft:noise", "noise": noise_holder(arg("noise")),
                 "xz_scale": arg("xz_scale"), "y_scale": arg("y_scale"),
                 "shift_x": self.density(arg("shift_x"))}
            if arg("shift_y") not in (0, 0.0, None):
                n["shift_y"] = self.density(arg("shift_y"))
            n["shift_z"] = self.density(arg("shift_z"))
            return n
        if t in ("shift_a", "shift_b", "shift"):
            return {"type": "minecraft:" + t, "noise": noise_holder(arg("argument"))}
        if t == "weird_scaled_sampler":
            if arg("rarity_value_mapper") == "type_2":
                th, sc = [-0.75, -0.5, 0.5, 0.75], [0.5, 0.75, 1.0, 2.0, 3.0]
            else:
                th, sc = [-0.5, 0.0, 0.5], [0.75, 1.0, 1.5, 2.0]
            nz = noise_holder(arg("noise"))
            fs = [{"type": "minecraft:mul", "left": {"type": "minecraft:noise", "noise": nz,
                                                     "xz_scale": 1.0 / s, "y_scale": 1.0 / s}, "right": s} for s in sc]
            return {"type": "minecraft:abs", "input": {"type": "minecraft:interval_select",
                                                       "input": self.density(arg("input")),
                                                       "thresholds": th, "functions": fs}}
        if t == "end_islands":
            return {"type": "minecraft:end_outer_islands"}
        if t == "constant":
            return arg("argument")
        if t in ("clamp", "range_choice", "find_top_surface", "interval_select"):
            n = dict(v)
            for k in ("input", "when_in_range", "when_out_of_range", "density", "upper_bound"):
                if k in v:
                    n[k] = self.density(v[k])
            if isinstance(v.get("functions"), list):
                n["functions"] = [self.density(f) for f in v["functions"]]
            return n
        if t == "spline":
            return {"type": "minecraft:spline", "spline": self.spline(arg("spline"))}
        if t in ("old_blended_noise", "blend_alpha", "blend_offset", "beardifier"):
            return v
        note("left as it is", "density function " + t)
        return v

    def spline(self, v):
        if not isinstance(v, dict):
            return v
        n = dict(v)
        if "coordinate" in v:
            n["coordinate"] = self.density(v["coordinate"])
        if isinstance(v.get("points"), list):
            pts = []
            for p in v["points"]:
                p = dict(p)
                if "value" in p:
                    p["value"] = self.spline(p["value"])
                pts.append(p)
            n["points"] = pts
        return n


def noise_holder(v):
    if not isinstance(v, dict):
        return v
    first, amps = v.get("firstOctave"), v.get("amplitudes")
    if first is None or amps is None:
        return v
    if not amps:
        return {"base_octave": 0, "amplitude_modifiers": [0.0]}
    o = {}
    base = parity_base_amplitude(amps)
    if base != 1.0:
        o["base_amplitude"] = base
    o["base_octave"] = first
    if len(amps) != 1:
        o["octave_count"] = len(amps)
    if any(a != 1.0 for a in amps):
        o["amplitude_modifiers"] = amps
    return o


def parity_base_amplitude(amps):
    n = len(amps)
    amplitude = 0.5 ** (-(n - 1)) / (0.5 ** (-n) - 1.0)
    octaves = []
    for m in amps:
        if m != 0.0:
            octaves.append(amplitude * m)
        amplitude *= 0.5
    target = math.fsum(abs(a) for a in octaves)
    variance = sum((0.2702247831245211 * abs(a)) ** 2 for a in octaves)
    dev = math.sqrt(variance)
    new = 0.0 if dev == 0 else target * 0.3333333333333333 / (dev * math.sqrt(2))
    if new == 0.0:
        return 1.0
    idx = [i for i, m in enumerate(amps) if m != 0.0]
    span = idx[-1] - idx[0]
    parity = 0.5 * 0.3333333333333333 / (0.1 * (1.0 + 1.0 / (span + 1)))
    return parity / new


def noise_settings(sid, v, out_files):
    """1.19.4 noise settings -> 26.3 (via 26.2: `initial_density_without_jaggedness` dropped,
    26.2's `preliminary_surface_level` taken as 0)."""
    router = dict(v.get("noise_router", {}))
    if "initial_density_without_jaggedness" in router:
        router.pop("initial_density_without_jaggedness")
        note("lossy", "noise settings: initial_density_without_jaggedness dropped "
                      "(26.2's preliminary_surface_level taken as 0)")
    noise = dict(v.get("noise", {}))
    cell = (noise.get("size_horizontal", 1) * 4, noise.get("size_vertical", 2) * 4)
    d = Density(cell, {})
    conv = lambda name: d.density(flatten_providers(router.get(name, 0.0)))  # noqa: E731
    climate = {k: d.named(sid, k, conv(k)) for k in
               ("temperature", "vegetation", "continents", "erosion", "depth", "ridges")}
    final = conv("final_density")
    surface = d.named(sid, "preliminary_surface_level", conv("preliminary_surface_level"))
    noise.pop("size_horizontal", None)
    noise.pop("size_vertical", None)
    n = {"noise": noise, "default_block": states(v.get("default_block")),
         "default_fluid": states(v.get("default_fluid"))}
    if v.get("aquifers_enabled", True):
        n["aquifers"] = {
            "barrier": conv("barrier"),
            "exclusion": {"type": "minecraft:min",
                          "left": {"type": "minecraft:sub", "left": -0.225, "right": climate["erosion"]},
                          "right": {"type": "minecraft:max",
                                    "left": {"type": "minecraft:sub", "left": climate["depth"], "right": 0.9},
                                    "right": 0.0}},
            "fluid_level_floodedness": conv("fluid_level_floodedness"),
            "fluid_level_spread": conv("fluid_level_spread"), "lava": conv("lava"),
            "surface_level": surface}
    rule = states(v.get("surface_rule", {"type": "minecraft:sequence", "sequence": []}))
    if v.get("ore_veins_enabled", False):
        note("lossy", "noise settings: ore veins not rewritten as 26.3 material rules")
    n["noise_router"] = {
        "temperature": climate["temperature"], "vegetation": climate["vegetation"],
        "continents": climate["continents"], "erosion": climate["erosion"], "depth": climate["depth"],
        "ridges": climate["ridges"],
        "chunk_surface_level": {"type": "minecraft:interpolated", "cell_size_xz": 16, "cell_size_y": 1,
                                "input": surface},
        "final_density": {"type": "minecraft:add", "left": final, "right": {"type": "minecraft:beardifier"}}}
    ns_, path = sid.split(":")
    rule_id = "%s:%s/upgraded/material_rule" % (ns_, path)
    out_files["worldgen/material_rule/%s/upgraded/material_rule.json" % path] = rule
    n["material_rule"] = rule_id
    params = [("temperature", "temperature"), ("humidity", "vegetation"),
              ("continentalness", "continents"), ("erosion", "erosion"), ("weirdness", "ridges")]
    spawn = []
    for p in v.get("spawn_target", []):
        for key in ("depth", "offset"):
            if p.get(key, 0.0) != 0.0:
                note("lossy", "noise settings: spawn target %s other than 0" % key)
        point = {}
        for param, f in params:
            if param in p and isinstance(climate[f], str):
                point[climate[f]] = p[param]
        spawn.append(point)
    n["spawn_target"] = spawn
    for key in ("sea_level", "disable_mob_generation", "legacy_random_source"):
        if key in v:
            n[key] = v[key]
    for i, f in d.generated.items():
        out_files["worldgen/density_function/%s.json" % i.split(":", 1)[1]] = f
    return n


def dimension_type(v):
    """1.19.4 dimension type -> 26.3 (fields read by horizon-world's dimension_type.rs)."""
    v = flatten_providers(dict(v))
    out = {}
    for k in ("has_skylight", "has_ceiling", "coordinate_scale", "min_y", "height", "logical_height",
              "infiniburn", "ambient_light", "monster_spawn_light_level", "monster_spawn_block_light_limit"):
        if k in v:
            out[k] = v[k]
    attrs = {}
    if "fixed_time" in v:
        out["has_fixed_time"] = True
        note("lossy", "dimension_type: fixed_time %s -> has_fixed_time (26.3 has no time value)" % v["fixed_time"])
        out["timelines"] = "#minecraft:in_nether"
    effects = v.get("effects", "minecraft:overworld")
    if effects == "minecraft:the_nether":
        out["skybox"], out["cardinal_light"] = "none", "nether"
    elif effects == "minecraft:the_end":
        out["skybox"] = "end"
    elif effects != "minecraft:overworld":
        out["skybox"] = "none"
        note("lossy", "dimension_type: custom effects %s -> skybox none (client DimensionEffects need code)" % effects)
    if v.get("ultrawarm"):
        attrs["minecraft:gameplay/water_evaporates"] = True
        attrs["minecraft:gameplay/fast_lava"] = True
    if "natural" in v:
        attrs["minecraft:gameplay/nether_portal_spawns_piglin"] = bool(v["natural"])
    if "piglin_safe" in v:
        attrs["minecraft:gameplay/piglins_zombify"] = not v["piglin_safe"]
    if "respawn_anchor_works" in v:
        attrs["minecraft:gameplay/respawn_anchor_works"] = v["respawn_anchor_works"]
    if "has_raids" in v:
        attrs["minecraft:gameplay/can_start_raid"] = v["has_raids"]
    if "bed_works" in v:
        attrs["minecraft:gameplay/bed_rule"] = (
            {"can_sleep": "when_dark", "can_set_spawn": "always"} if v["bed_works"]
            else {"can_sleep": "never", "can_set_spawn": "never", "destroy_on_use": True})
    if attrs:
        out["attributes"] = attrs
    return out


# ---------------------------------------------------------------------------
# Data registries 1.19.4 kept in Java code, written as 26.3 data

# ModItems: MusicDiscItem(comparator, sound, settings, length seconds).
JUKEBOX_SONGS = [
    ("steel_on_steel", "music_disc_steel_on_steel", 6, 98),
    ("awake_cart", "music_disc_awake_cart", 6, 88),
    ("tooth_and_claw", "music_disc_tooth_and_claw", 6, 105),
    ("silent_footsteps", "music_disc_silent_footsteps", 6, 170),
    ("music_box", "music_box_music_disc", 6, 16),
]


def generated(out_ns, count):
    for sound, item, comparator, length in JUKEBOX_SONGS:
        hz.dump(os.path.join(out_ns, "jukebox_song", sound + ".json"), {
            "sound_event": "%s:%s" % (hz.MOD, sound),
            "description": {"translate": "item.%s.%s.desc" % (hz.MOD, item)},
            "length_in_seconds": float(length), "comparator_output": comparator})
        count("jukebox_song (generated)")
    # ModBannerPatterns: one pattern per banner_pattern tag pattern_item/<name>.
    tagdir = os.path.join(SRC, hz.MOD, "tags", "banner_pattern", "pattern_item")
    for f in hz.walk(tagdir):
        name = f[:-len(".json")]
        hz.dump(os.path.join(out_ns, "banner_pattern", name + ".json"), {
            "asset_id": "%s:%s" % (hz.MOD, name),
            "translation_key": "block.minecraft.banner.%s.%s" % (hz.MOD, name)})
        count("banner_pattern (generated)")


# ---------------------------------------------------------------------------


def target(rel_path):
    for before, after in FOLDERS:
        if rel_path.startswith(before + "/"):
            return after + rel_path[len(before):]
    return rel_path


def main():
    counts = {}

    def count(k):
        counts[k] = counts.get(k, 0) + 1

    out_mod = os.path.join(OUT, hz.MOD)
    hz.wipe(os.path.join(OUT, "minecraft"))
    if os.path.isdir(out_mod):
        for child in sorted(os.listdir(out_mod)):
            if child != OWNED_BY_REGISTRY and child not in HAND_WRITTEN:
                hz.wipe(os.path.join(out_mod, child))

    worldgen_extra = {}
    for ns_ in sorted(os.listdir(SRC)):
        top = os.path.join(SRC, ns_)
        if not os.path.isdir(top):
            continue
        for f in hz.walk(top):
            src = os.path.join(top, f)
            dst_rel = target(f)
            dst = os.path.join(OUT, ns_, dst_rel)
            first = f.split("/")[0]
            if f.startswith(MOD_JSON) or first in MOD_JSON:
                hz.copy(src, dst)
                count("mod-specific (copied)")
                continue
            if not f.endswith(".json"):
                hz.copy(src, dst)
                count("other (copied)")
                continue
            v = hz.load(src)
            if first == "recipes":
                v = convert_recipe(f, v)
                count("recipe")
            elif first == "loot_tables":
                v = convert_loot(v)
                count("loot_table")
            elif first == "advancements":
                v = convert_advancement(v)
                count("advancement")
            elif first == "tags":
                v = hz.renamed_ids(v)
                count("tags/" + dst_rel.split("/")[1])
            elif first == "damage_type":
                for field, values in (("death_message_type", ("default", "fall_variants", "intentional_game_design")),
                                      ("effects", ("hurt", "thorns", "drowning", "burning", "poking", "freezing"))):
                    if field in v and v[field] not in values:
                        note("lossy", "damage_type %s %s -> %s" % (field, v[field], values[0]))
                        v[field] = values[0]
                count("damage_type")
            elif first == "dimension_type":
                v = dimension_type(v)
                count("dimension_type")
            elif first == "dimension":
                v = hz.renamed_ids(flatten_providers(v))
                count("dimension")
            elif first == "worldgen":
                reg = f.split("/")[1]
                if reg == "biome":
                    v = biome(v)
                elif reg == "configured_feature":
                    v = feature(flatten_providers(v))
                elif reg == "placed_feature":
                    v = placed(v)
                elif reg == "structure":
                    v = structure(v)
                elif reg == "noise_settings":
                    sid = "%s:%s" % (ns_, f.split("/", 2)[2][:-len(".json")])
                    extra = {}
                    v = noise_settings(sid, v, extra)
                    worldgen_extra.update({(ns_, k): x for k, x in extra.items()})
                else:
                    v = states(flatten_providers(v))
                v = hz.renamed_ids(v)
                count("worldgen/" + target(f).split("/")[1])
            else:
                note("copied without conversion", first)
                count("other json (copied)")
            hz.dump(dst, v)

    for (ns_, path), v in sorted(worldgen_extra.items()):
        hz.dump(os.path.join(OUT, ns_, path), v)
        count("worldgen/" + path.split("/")[1] + " (generated)")
    generated(out_mod, count)

    for k in sorted(counts):
        print("%-50s %d" % (k, counts[k]))
    for kind_, items in sorted(notes.items()):
        print("note: %s:" % kind_)
        for what, n in sorted(items.items()):
            print("    %s (%dx)" % (what, n))


if __name__ == "__main__":
    main()
