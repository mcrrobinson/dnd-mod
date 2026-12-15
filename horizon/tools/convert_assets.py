#!/usr/bin/env python3
"""1.19.4 resource pack -> 26.3: src/main/resources/assets/dndclasses -> horizon/assets/dndclasses.

Run from anywhere with `python3 -I horizon/tools/convert_assets.py`. Regenerates its whole output
(horizon/assets/dndclasses and horizon/icon.png) deterministically.

- textures (with .mcmeta), sounds, sounds.json, particles, lang, geo/ and animations/: copied.
- block models and blockstates: copied; renamed vanilla ids fixed, blockstate variants' string
  booleans and numbers typed (1.19.4's Gson read "true"/"90", 26.3's codec does not).
- item models: models/item/ kept without `overrides`, and an `items/<id>.json` item model
  definition (1.21.4+) for every item model that is not only an override variant. 1.19.4 override
  predicates become 26.3 condition/select/range_dispatch models.

Spawn egg models (parent minecraft:item/template_spawn_egg, gone in 26.3) are copied plainly;
gen_registry.py replaces them afterwards.
"""
import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import hz_common as hz  # noqa: E402

SRC = os.path.join(hz.SRC, "assets", hz.MOD)
OUT = os.path.join(hz.HORIZON, "assets", hz.MOD)

COPIED = ("textures", "sounds", "particles", "lang", "geo", "animations")

notes = []


def note(msg):
    notes.append(msg)


# ---------------------------------------------------------------------------
# Models and blockstates


def renamed_assets(v):
    """Renamed vanilla block/item models and textures (`minecraft:block/grass`)."""
    if isinstance(v, str):
        path = v[len("minecraft:"):] if v.startswith("minecraft:") else v
        for old, new in hz.RENAMED_IDS.items():
            old, new = old.split(":")[1], new.split(":")[1]
            for kind in ("block/", "item/"):
                if path == kind + old:
                    return "minecraft:" + kind + new
        return v
    if isinstance(v, list):
        return [renamed_assets(x) for x in v]
    if isinstance(v, dict):
        out = {}
        variant = "model" in v
        for k, x in v.items():
            if variant and isinstance(x, str):
                if k == "uvlock" and x in ("true", "false"):
                    x = x == "true"
                elif k in ("x", "y", "weight") and x.lstrip("-").isdigit():
                    x = int(x)
            out[k] = renamed_assets(x)
        return out
    return v


def model_ref(m):
    return {"type": "minecraft:model", "model": m}


def ns(m):
    return m if ":" in m else "minecraft:" + m


def convert_overrides(item, base, overrides):
    """A 26.3 item model for an 1.19.4 model with `overrides`; None when the predicates have no
    known 26.3 form."""
    preds = set()
    for o in overrides:
        preds.update(o.get("predicate", {}).keys())
    base_model = model_ref(base)

    if preds and preds <= {"pulling", "pull"}:
        # Vanilla bow: pull = use ticks / 20 = use_duration * 0.05.
        fallback, entries = None, []
        for o in overrides:
            p = o["predicate"]
            if p.get("pulling", 0) < 1:
                continue
            if "pull" in p and p["pull"] > 0:
                entries.append({"threshold": p["pull"], "model": model_ref(ns(o["model"]))})
            else:
                fallback = model_ref(ns(o["model"]))
        on_true = {"type": "minecraft:range_dispatch", "property": "minecraft:use_duration",
                   "scale": 0.05, "entries": sorted(entries, key=lambda e: e["threshold"])}
        if fallback:
            on_true["fallback"] = fallback
        return {"type": "minecraft:condition", "property": "minecraft:using_item",
                "on_false": base_model, "on_true": on_true}

    if preds and preds <= {"pulling", "pull", "charged", "firework"}:
        # Vanilla crossbow.
        fallback, entries, arrow, rocket = None, [], None, None
        for o in overrides:
            p = o["predicate"]
            m = model_ref(ns(o["model"]))
            if p.get("charged", 0) >= 1:
                if p.get("firework", 0) >= 1:
                    rocket = m
                else:
                    arrow = m
            elif p.get("pulling", 0) >= 1:
                if "pull" in p and p["pull"] > 0:
                    entries.append({"threshold": p["pull"], "model": m})
                else:
                    fallback = m
        pull = {"type": "minecraft:range_dispatch", "property": "minecraft:crossbow/pull",
                "entries": sorted(entries, key=lambda e: e["threshold"])}
        if fallback:
            pull["fallback"] = fallback
        uncharged = {"type": "minecraft:condition", "property": "minecraft:using_item",
                     "on_false": base_model, "on_true": pull}
        cases = []
        if arrow:
            cases.append({"when": "arrow", "model": arrow})
        if rocket:
            cases.append({"when": "rocket", "model": rocket})
        if not cases:
            return uncharged
        return {"type": "minecraft:select", "property": "minecraft:charge_type",
                "cases": cases, "fallback": uncharged}

    if preds == {"custom_model_data"}:
        entries = [{"threshold": o["predicate"]["custom_model_data"],
                    "model": model_ref(ns(o["model"]))} for o in overrides]
        return {"type": "minecraft:range_dispatch", "property": "minecraft:custom_model_data",
                "entries": sorted(entries, key=lambda e: e["threshold"]), "fallback": base_model}

    # Single boolean-ish predicates: later overrides win, as in 1.19.4.
    boolean = {"blocking": "minecraft:using_item", "throwing": "minecraft:using_item",
               "cast": "minecraft:fishing_rod/cast", "damaged": "minecraft:damaged",
               "broken": "minecraft:broken"}
    if preds and all(len(o.get("predicate", {})) == 1 for o in overrides) and preds <= set(boolean):
        model = base_model
        for o in overrides:
            (k, _), = o["predicate"].items()
            model = {"type": "minecraft:condition", "property": boolean[k],
                     "on_false": model, "on_true": model_ref(ns(o["model"]))}
        return model

    note("items/%s.json: override predicates %s have no 26.3 form here; plain model emitted"
         % (item, sorted(preds)))
    return None


def convert_models(counts):
    models_src = os.path.join(SRC, "models")
    item_models = {}
    overrides = {}
    for f in hz.walk(models_src):
        src = os.path.join(models_src, f)
        if not f.endswith(".json"):
            hz.copy(src, os.path.join(OUT, "models", f))
            continue
        v = renamed_assets(hz.load(src))
        if f.startswith("item/"):
            name = f[len("item/"):-len(".json")]
            if "overrides" in v:
                overrides[name] = v.pop("overrides")
            item_models[name] = v
            counts["item models"] += 1
        else:
            counts["block models"] += 1
        hz.dump(os.path.join(OUT, "models", f), v)

    # Models another item model's overrides switch to are looks, not items.
    variants = set()
    for name, ovs in overrides.items():
        for o in ovs:
            t = o.get("model", "")
            if t.startswith(hz.MOD + ":item/") and t.split("/", 1)[1] != name:
                variants.add(t.split("/", 1)[1])
    for name in sorted(item_models):
        if name in variants and name not in overrides:
            continue
        base = "%s:item/%s" % (hz.MOD, name)
        model = None
        if name in overrides:
            model = convert_overrides(name, base, overrides[name])
            counts["override sets converted"] += model is not None
        if model is None:
            model = model_ref(base)
        hz.dump(os.path.join(OUT, "items", name + ".json"), {"model": model})
        counts["item definitions"] += 1
    counts["override variant models (no items/ entry)"] = len(variants)

    for f in hz.walk(os.path.join(SRC, "blockstates")):
        v = renamed_assets(hz.load(os.path.join(SRC, "blockstates", f)))
        hz.dump(os.path.join(OUT, "blockstates", f), v)
        counts["blockstates"] += 1


# Keys the Rust port reads that the Java en_us.json lacks: Java built these lines from literals or concatenation,
# or the code's own fallback carries the English. Appended to the copied en_us.json; a key Java gains wins.
PORT_LANG = [
    # Java DungeonMaps.create: Text.translatable("item.dndclasses.dungeon_map", name) = "Map to %s".
    ("item.dndclasses.dungeon_map.named", "Map to %s"),
    # Java SendingStoneScreen's title, field and button (screen.dndclasses.sending_stone*), now a notice dialog.
    ("item.dndclasses.sending_stone.screen.title", "Sending Stone"),
    ("item.dndclasses.sending_stone.screen.label", "Message"),
    ("item.dndclasses.sending_stone.screen.send", "Send"),
    # Java ObstacleText.name: name + " (" + tier + ")"; cannot: name + ". " + who.
    ("obstacle.dndclasses.name_tier", "%s (%s)"),
    ("obstacle.dndclasses.cannot", "%s. %s"),
    # Java SavingThrow: a failed save that would have halved the damage reads "full damage".
    ("save.dndclasses.effect.half_damage.failure", "full damage"),
    # The code's fallbacks (Java sent these as literals).
    ("dialogue.dndclasses.trade_again", "Right-click again to trade."),
    ("message.dndclasses.brewing_stand.paladin", "Paladins cannot brew potions!"),
    ("message.dndclasses.staff.wizard_only", "Only Wizards can wield elemental staffs!"),
]


def add_port_lang(counts):
    """Append PORT_LANG to the copied en_us.json, keeping the Java file's text byte for byte above it."""
    path = os.path.join(OUT, "lang", "en_us.json")
    with open(path, encoding="utf-8") as f:
        text = f.read()
    have = json.loads(text)
    extra = [(k, v) for k, v in PORT_LANG if k not in have]
    if extra:
        body = text.rstrip()
        assert body.endswith("}"), "en_us.json doesn't end in }"
        body = body[:-1].rstrip()
        lines = ",\n".join("    %s: %s" % (json.dumps(k), json.dumps(v, ensure_ascii=False)) for k, v in extra)
        with open(path, "w", encoding="utf-8") as f:
            f.write(body + ",\n" + lines + "\n}\n")
    counts["lang keys added for the port"] = len(extra)


def check_lang():
    for f in hz.walk(os.path.join(SRC, "lang")):
        d = hz.load(os.path.join(SRC, "lang", f))
        keys = [k for k in d if k.startswith("itemgroup.")]
        if keys:
            note("lang/%s: creative tab keys %s are 1.19.4 Fabric names; Horizon reads the tab file's "
                 "title or itemGroup.%s.<file> (set by gen_registry)" % (f, keys, hz.MOD))
        vanilla = sorted({k.rsplit(".", 1)[0] for k in d if k.startswith("item.minecraft.")})
        if vanilla:
            note("lang/%s: %d item.minecraft.* potion keys kept (26.3 still names potions "
                 "item.minecraft.<potion|splash_potion|lingering_potion|tipped_arrow>.effect.<name>)"
                 % (f, len([k for k in d if k.startswith("item.minecraft.")])))


def main():
    hz.wipe(OUT)
    hz.wipe(os.path.join(hz.HORIZON, "icon.png"))
    counts = {k: 0 for k in ("block models", "item models", "blockstates", "item definitions",
                             "override sets converted")}
    for top in COPIED:
        n = 0
        for f in hz.walk(os.path.join(SRC, top)):
            hz.copy(os.path.join(SRC, top, f), os.path.join(OUT, top, f))
            n += 1
        counts[top] = n
    hz.copy(os.path.join(SRC, "sounds.json"), os.path.join(OUT, "sounds.json"))
    convert_models(counts)
    add_port_lang(counts)
    check_lang()

    icon = os.path.join(SRC, "icon.png")
    size = hz.png_size(icon)
    if size and size[0] == size[1] and size[0] <= 512 and os.path.getsize(icon) <= 256 * 1024:
        hz.copy(icon, os.path.join(hz.HORIZON, "icon.png"))
        counts["icon.png"] = 1
    else:
        note("icon.png not copied: %s, %d bytes" % (size, os.path.getsize(icon)))

    for k in sorted(counts):
        print("%-45s %d" % (k, counts[k]))
    for n in notes:
        print("note:", n)


if __name__ == "__main__":
    main()
