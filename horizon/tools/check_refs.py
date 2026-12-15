#!/usr/bin/env python3
"""Cross-check the ids the Rust code names against the mod's resources.

Scans horizon/src/**/*.rs for every "dndclasses:..." / "#dndclasses:..." string literal (and format! patterns
built on one), classifies each by the code around it and by its shape, and reports every id that no file under
horizon/assets or horizon/data provides and the code doesn't declare itself (payloads, attachments, GUI layers,
key mappings, screens, game rules, command arguments, sheet sources, attribute modifier ids, loot functions, the
block entity type, and the blocks the obstacles package declares from its *_ID constants are code-only). Also
checks translation keys passed to tr / tr_args / tr_or / tr_colored / Text::translate, and any literal shaped
like <kind>.dndclasses.<key>, against assets/dndclasses/lang/en_us.json.

    python3 -I horizon/tools/check_refs.py [-v]

Exits 1 when anything is missing that isn't listed in INTENTIONAL below; -v also lists what matched.
Stdlib only, read-only.
"""
import json
import os
import re
import sys

NS = "dndclasses"
HORIZON = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SRC = os.path.join(HORIZON, "src")
DATA = os.path.join(HORIZON, "data")
ASSETS = os.path.join(HORIZON, "assets")

# Ids that are knowingly unresolved, with the reason; GAPS.md lists the same.
INTENTIONAL = {
    ("entity type", "sling_stone"): "Java's thrown entity carries vanilla cobblestone; a declared snowball-template "
                                    "type needs one of the mod's own items, so it waits for a code-registered type",
}

# --- resource index ------------------------------------------------------------------------------------------------
DECL_KINDS = ("block", "item", "entity_type", "mob_effect", "creative_tab", "menu")
TAG_KINDS = ("block", "item", "entity_type", "worldgen/structure", "damage_type", "banner_pattern", "worldgen/biome")


def walk(base, ext):
    """Paths (no extension, '/'-separated) of files with `ext` under base."""
    out = set()
    for root, _, files in os.walk(base):
        for f in files:
            if f.endswith(ext):
                rel = os.path.relpath(os.path.join(root, f), base)
                out.add(rel[: -len(ext)].replace(os.sep, "/"))
    return out


def build_index():
    idx = {}
    decl = os.path.join(DATA, NS, "horizon")
    for k in DECL_KINDS:
        idx[k] = walk(os.path.join(decl, k), ".json")
    # A block declaration with an `item` makes an item of the same id.
    for b in sorted(idx["block"]):
        with open(os.path.join(decl, "block", b + ".json")) as f:
            if "item" in json.load(f):
                idx["item"].add(b)
    data = os.path.join(DATA, NS)
    for d in sorted(os.listdir(data)):
        p = os.path.join(data, d)
        if not os.path.isdir(p) or d in ("horizon", "tags"):
            continue
        if d == "worldgen":
            for w in sorted(os.listdir(p)):
                idx["worldgen/" + w] = walk(os.path.join(p, w), ".json")
        else:
            idx[d] = walk(p, ".json")
    for k in TAG_KINDS:
        idx["tag/" + k] = walk(os.path.join(data, "tags", k), ".json")
    idx["tag/any"] = set()
    for root, dirs, files in os.walk(os.path.join(data, "tags")):
        for f in files:
            if f.endswith(".json"):
                rel = os.path.relpath(os.path.join(root, f), os.path.join(data, "tags")).replace(os.sep, "/")
                kind_tags = rel[:-5].split("/", 2 if rel.startswith("worldgen/") else 1)[-1]
                idx["tag/any"].add(kind_tags)
    a = os.path.join(ASSETS, NS)
    with open(os.path.join(a, "sounds.json")) as f:
        idx["sound"] = set(json.load(f))
    idx["particle"] = walk(os.path.join(a, "particles"), ".json")
    tex = walk(os.path.join(a, "textures"), ".png")
    idx["texture"] = tex | {"textures/" + t + ".png" for t in tex} | {"textures/" + t for t in tex}
    idx["model"] = walk(os.path.join(a, "models"), ".json")
    idx["item_model"] = walk(os.path.join(a, "items"), ".json")
    with open(os.path.join(a, "lang", "en_us.json")) as f:
        lang = json.load(f)
    return idx, lang


def code_declared():
    """Ids the Rust code declares itself, by kind."""
    out = {"block": set()}
    for root, _, files in os.walk(os.path.join(SRC, "obstacles")):
        for f in sorted(files):
            if f.endswith(".rs"):
                with open(os.path.join(root, f)) as fh:
                    out["block"] |= set(re.findall(r'_ID: &str = "%s:([a-z0-9_]+)"' % NS, fh.read()))
    out["item"] = set(out["block"])
    # Particle types `classes::particles` registers providers for (the sprite lists stay in assets/.../particles/).
    with open(os.path.join(SRC, "classes", "particles.rs")) as fh:
        out["particle"] = set(re.findall(r'const [A-Z_]+: &str = "%s:([a-z0-9_]+)"' % NS, fh.read()))
    return out


# --- classification ------------------------------------------------------------------------------------------------
# Code-only kinds: never backed by a resource file.
CODE_ONLY = {"payload", "attachment", "layer", "key mapping", "screen", "game rule", "command argument",
             "sheet source", "attribute modifier", "loot function", "block entity type", "click action",
             "prefix match", "data file id", "faction tag", "quest"}

# (kind, regex over the context: the line, the item header it sits in, and the lines just above). First wins.
RULES = [
    ("payload", r"PayloadId|PAYLOAD|payload|play_to_(?:server|client)|SkillAction|CHARACTER_(?:PICK|STATE)|"
                r"POWER_?UP|DOWNED_|OPEN_ATTUNEMENT|_SYNC\b"),
    ("attachment", r"[Aa]ttachment|ATTACHMENT"),
    ("layer", r"LAYER|[Ll]ayer\b|_BAR\b|hud_layer"),
    ("key mapping", r"KeyMapping|key_mapping|KEY_ID|consume_click|\bKEY\b"),
    ("screen", r"SCREEN"),
    ("game rule", r"RULE|[Gg]ame_?[Rr]ule"),
    ("command argument", r"_ARG\b|argument"),
    ("click action", r"click_action|ClickAction"),
    ("sheet source", r"sheet::register|d20::sheet|\bsheet\b|_FEATURES\b|\b(?:ADMIN|ASI|CLASS|RACE)\b"),
    ("attribute modifier", r"[Mm]odifier|MODIFIER|_SPEED_ID|_DAMAGE_ID|HEALTH_SCALE|TOUGH_ID|MOBILE_ID|ROOTED_ID|"
                           r"PRONE_ID|STONE_ID|from_parts"),
    ("loot function", r'"function"|\bFUNCTION\b|loot_function'),
    ("block entity type", r"BLOCK_ENTITY|block_entity"),
    ("data file id", r"FileToIdConverter|saving_throws"),
    ("faction tag", r"Matcher::Tag"),
    ("damage type", r"[Dd]amage_?[Tt]ype|DAMAGE_TYPE|damage_source|DamageSource|death_message|\bhurt\b|"
                    r"Damage\b|DAMAGE"),
    ("loot table", r"[Ll]oot|LOOT|\bchest\("),
    ("sound", r"[Ss]ound|SOUND|play_sound|MUSIC|music|\bTHEME|subtitles"),
    ("particle", r"[Pp]article"),
    ("structure", r"[Ss]tructure|STRUCTURE"),
    ("mob effect", r"effect_key|[Ee]ffect|EFFECT"),
    ("menu", r"[Mm]enu\b|MENU"),
    ("texture", r"TEXTURE|[Tt]exture|sprite|SPRITE|ICON|\bicon"),
    ("recipe", r"[Rr]ecipe|RECIPE"),
    ("advancement", r"[Aa]dvancement|ADVANCEMENT"),
    ("entity type", r"entity_type_key|[Ee]ntity|ENTITY|\bmob\b|MOB|spawn|SPAWN|\bkind\b|\bboss|BOSS"),
    ("block", r"block_key|[Bb]lock|BLOCK"),
    ("item", r"item_key|[Ii]tem|ITEM|stack|STACK|[Ss]word|[Aa]rmor|ARMOR|[Ww]eapon|WEAPON|[Gg]ear"),
]
RULES = [(k, re.compile(r)) for k, r in RULES]

# Resource kinds each class is checked against.
KIND_INDEX = {
    "block": ["block"], "item": ["item"], "entity type": ["entity_type"], "mob effect": ["mob_effect"],
    "damage type": ["damage_type"], "loot table": ["loot_table"],
    "structure": ["worldgen/structure", "worldgen/structure_set"], "sound": ["sound"], "particle": ["particle"],
    "menu": ["menu"], "recipe": ["recipe"], "advancement": ["advancement"], "texture": ["texture"],
}
TAG_CONTEXT = [
    ("tag/block", r"[Bb]lock|BLOCK"), ("tag/entity_type", r"[Ee]ntity|ENTITY|\bmob|MOB|kind|faction|attacker"),
    ("tag/item", r"[Ii]tem|ITEM|stack|STACK"), ("tag/worldgen/structure", r"[Ss]tructure|STRUCTURE"),
    ("tag/damage_type", r"[Dd]amage|DAMAGE"),
]
TAG_CONTEXT = [(k, re.compile(r)) for k, r in TAG_CONTEXT]

HEADER = re.compile(r"^\s*(?:pub(?:\([a-z]+\))?\s+)?(?:const|static|fn|enum|struct|impl|mod)\b")


def rs_files():
    for root, dirs, files in os.walk(SRC):
        dirs.sort()
        for f in sorted(files):
            if f.endswith(".rs"):
                yield os.path.join(root, f)


def test_lines(lines, path):
    """Line numbers (0-based) inside test code: a tests.rs / tests/ file, or after `#[cfg(test)]`."""
    rel = os.path.relpath(path, SRC).replace(os.sep, "/")
    if rel.endswith("tests.rs") or "/tests/" in rel or rel.endswith("_tests.rs"):
        return set(range(len(lines)))
    for i, l in enumerate(lines):
        if l.strip().startswith("#[cfg(test)]"):
            return set(range(i, len(lines)))
    return set()


def context(lines, i):
    """The line, the nearest item header above it, and the two lines above."""
    header = ""
    for j in range(i, max(-1, i - 80), -1):
        if HEADER.match(lines[j]):
            header = lines[j]
            break
    return " ".join([lines[i], header, lines[max(0, i - 1)], lines[max(0, i - 2)]])


TAG_HINT = re.compile(r"in_tag|_TAG\b|\bTAG\b|Tag\(|\btag\b|\bhunt\(|\bLAIRS\b|is_in\(")
DEF_KINDS = [("item", r"\bitem_key\("), ("block", r"\bblock_key\(|BlockSpec::new\("),
             ("entity type", r"\bentity_type_key\(|\bsummon\("), ("mob effect", r"\beffect_key\("),
             ("particle", r"\bparticle_key\("), ("loot table", r"loot_table"), ("damage type", r"damage_type"),
             ("sound", r"play_sound|Music::new\(")]
DEF_KINDS = [(k, re.compile(r)) for k, r in DEF_KINDS]
EXTRA_ROLES = [("menu", re.compile(r"\bmenu_part\(|\bmenu_key\(|open_mod_menu"))]
# Calls that settle what an id is; a kind read off anything looser only counts if no resource of any kind matches.
DEFINITIVE = re.compile(r"\b(?:item_key|block_key|entity_type_key|effect_key|particle_key|block_entity_type_key)\(|"
                        r"BlockSpec::new\(|in_tag\(|loot_table|damage_type|play_sound|Music::new\(|\bsummon\(")


def classify(rid, near, ctx, line, near_tag=None):
    """(kind, strong): `near` is the literal's line plus the lines using the constant it initialises; `ctx` adds
    the item header and the lines above. A kind read off `near` is strong, one read off `ctx` is a guess."""
    if rid.startswith("#") or TAG_HINT.search(near if near_tag is None else near_tag):
        for text in (line, near, ctx):
            for k, r in TAG_CONTEXT:
                if r.search(text):
                    return k, True
        return "tag/any", True
    path = rid
    if path.endswith("_") or path.endswith("/") or re.search(r"starts_with|strip_prefix|_PREFIX", line):
        return "prefix match", True
    if re.match(r"(textures|entity|item|block|gui|particle|mob_effect)/", path):
        return "texture", True
    if re.match(r"(chests|entities|gameplay|magic|blocks|underdark)/", path) and not re.search(r"sheet", ctx):
        return "loot table", True
    if "." in path:
        return "sound", True
    for text, strong in ((line, True), (near, True), (ctx, False)):
        for k, r in RULES:
            if r.search(text):
                return k, strong
    return "unknown", False


CONST = re.compile(r'\b(?:const|static)\s+([A-Z][A-Z0-9_]*)\s*:\s*&(?:\'static\s+)?str\s*=\s*"#?%s:' % NS)


def load_sources():
    """[(rel path, lines, test line set)] and {CONST: [lines using it]} over non-test code."""
    files, uses = [], {}
    for path in rs_files():
        with open(path) as f:
            lines = f.read().split("\n")
        files.append((os.path.relpath(path, HORIZON).replace(os.sep, "/"), lines, test_lines(lines, path)))
    names = {m.group(1) for _, lines, _ in files for l in lines for m in [CONST.search(l)] if m}
    word = re.compile(r"\b(%s)\b" % "|".join(sorted(names))) if names else None
    for _, lines, tl in files:
        for i, l in enumerate(lines):
            if i in tl or not word or CONST.search(l):
                continue
            for m in word.finditer(l):
                uses.setdefault(m.group(1), []).append(l)
    return files, uses


def scan(files, uses):
    """{(kind, id): [locations]} for non-test literals, {(kind, id)} guessed from loose context, test-only ids,
    and format! patterns."""
    refs, weak, definitive, tests, patterns = {}, set(), set(), set(), {}
    lit = re.compile(r'"(#?)%s:([a-z0-9_/.\-]+)"' % NS)
    fmt = re.compile(r'format!\(\s*"(#?)%s:([a-z0-9_/.\-]*\{[^"]*)"' % NS)
    for rel, lines, tl in files:
        for i, l in enumerate(lines):
            code = l.split("//", 1)[0] if not l.lstrip().startswith("//") else ""
            near = near_tag = code
            m = CONST.search(code)
            if m:
                name = m.group(1)
                near = " ".join([code] + uses.get(name, []))
                # Only usages that pass the constant itself to a tag call make it a tag.
                tag_call = re.compile(r"(?:_tag|Tag|tag|hunt)\([^;]*\b%s\b" % name)
                near_tag = " ".join([code] + [u for u in uses.get(name, []) if tag_call.search(u)])
                def_call = re.compile(r"(?:%s)[^;]*\b%s\b" % (DEFINITIVE.pattern, name))
                near_def = " ".join([code] + [u for u in uses.get(name, []) if def_call.search(u)])
            else:
                near_def = code
            # A doc comment right above that names the id as a tag counts as the code's own word for it.
            doc = " ".join(x for x in lines[max(0, i - 3):i] if x.lstrip().startswith("///"))
            for m in lit.finditer(code):
                rid = m.group(1) + m.group(2)
                if i in tl:
                    tests.add(rid)
                    continue
                doc_tag = " tag" if ("#%s:%s" % (NS, m.group(2))) in doc else ""
                n = near + doc_tag
                kind, strong = classify(rid, n, context(lines, i), code, near_tag + doc_tag)
                if DEFINITIVE.search(near_def):
                    # The call the id (or its constant) is passed to says what it is.
                    if not kind.startswith("tag/") and kind not in CODE_ONLY and not (kind == "loot table" and "/" in rid):
                        kind = next((k for k, r in DEF_KINDS if r.search(near_def)), kind)
                    definitive.add((kind, rid))
                elif not strong:
                    weak.add((kind, rid))
                refs.setdefault((kind, rid), []).append(f"{rel}:{i + 1}")
                # An id can name several things (an item and the menu it opens): extra roles read off the calls.
                for extra, rx in EXTRA_ROLES:
                    if extra != kind and rx.search(n):
                        refs.setdefault((extra, rid), []).append(f"{rel}:{i + 1}")
                        definitive.add((extra, rid))
            for m in fmt.finditer(code):
                if i in tl:
                    continue
                tmpl = m.group(1) + m.group(2)
                rx = re.sub(r"\\\{[^}]*\\\}", "[a-z0-9_/]+", re.escape(tmpl.lstrip("#")))
                above = " ".join(x for x in lines[max(0, i - 6):i] if x.lstrip().startswith("//"))
                doc_tag = ("#%s:" % NS) in above or re.search(r"\btag\b", above) is not None
                kind, _ = classify(tmpl.replace("{", "x").replace("}", ""), near + (" tag" if doc_tag else ""),
                                   context(lines, i), code)
                patterns.setdefault(tmpl, (kind, rx, f"{rel}:{i + 1}"))
    return refs, weak | {r for r in refs if r[0] not in CODE_ONLY and not r[0].startswith("tag/")} - definitive, \
        tests, patterns


def lang_refs(files):
    keys = {}
    call = re.compile(r'\b(?:Text::)?(?:tr|tr_args|tr_or|tr_colored|translate|translatable)\(\s*"([^"]+)"'
                      r'(?:\s*,\s*"([^"]*)")?')
    shaped = re.compile(r'"([a-z_]+\.%s\.[a-z0-9_.]+)"' % NS)
    for rel, lines, tl in files:
        for i, l in enumerate(lines):
            if i in tl or l.lstrip().startswith("//"):
                continue
            for m in call.finditer(l):
                k = m.group(1)
                # Keys outside the mod's namespace are vanilla's (gui.back, book.pageIndicator).
                if NS in k:
                    keys.setdefault(k, [f"{rel}:{i + 1}", m.group(2)])
            for m in shaped.finditer(l):
                keys.setdefault(m.group(1), [f"{rel}:{i + 1}", None])
    return keys


def main():
    verbose = "-v" in sys.argv
    idx, lang = build_index()
    declared = code_declared()
    files, uses = load_sources()
    refs, weak, tests, patterns = scan(files, uses)
    any_kind = set().union(*(v for k, v in idx.items() if not k.startswith("tag/")))
    found, code_only, missing, elsewhere, intentional = {}, {}, {}, {}, {}

    for (kind, rid), locs in sorted(refs.items()):
        path = rid.lstrip("#")
        if kind in CODE_ONLY:
            code_only.setdefault(kind, []).append(rid)
            continue
        if kind.startswith("tag/"):
            ok = path in idx[kind] if kind in idx else False
            other = (not ok) and path in idx["tag/any"]
        elif kind == "unknown" or (kind, rid) in weak:
            ok = path in any_kind or path in idx["tag/any"] or path in declared["block"]
            other = False
        else:
            ok = any(path in idx.get(k, ()) for k in KIND_INDEX[kind])
            ok = ok or path in declared.get(kind.replace(" ", "_"), ()) or path in declared.get(kind, ())
            other = (not ok) and path in any_kind and kind != "menu"
        if ok:
            found.setdefault(kind, []).append(rid)
        elif (kind, rid) in INTENTIONAL:
            intentional[(kind, rid)] = locs
        elif other:
            elsewhere.setdefault(kind, []).append((rid, locs[0]))
        else:
            missing.setdefault(kind, []).append((rid, locs[0]))

    # A menu backed by the held item's slots (MenuSlotPlace::HeldItem) needs the item to carry a container.
    for (kind, rid) in sorted(refs):
        if kind == "menu" and rid in idx["item"] and rid in idx["menu"]:
            with open(os.path.join(DATA, NS, "horizon", "item", rid + ".json")) as f:
                if "minecraft:container" not in json.load(f).get("components", {}):
                    missing.setdefault("item container component", []).append((rid, refs[(kind, rid)][0]))

    pat_missing = []
    for tmpl, (kind, rx, loc) in sorted(patterns.items()):
        if kind in CODE_ONLY:
            continue
        pool = idx.get(kind, idx["tag/any"]) if kind.startswith("tag/") or tmpl.startswith("#") else set().union(
            *(idx.get(k, set()) for k in KIND_INDEX.get(kind, [])), set()) or any_kind
        if not any(re.fullmatch(rx, p) for p in pool) and ("pattern", tmpl) not in INTENTIONAL:
            pat_missing.append((tmpl, kind, loc))

    lkeys = lang_refs(files)
    lang_missing = sorted((k, v) for k, v in lkeys.items() if k not in lang and ("lang", k) not in INTENTIONAL)

    total = sum(len(v) for v in found.values())
    print(f"ids: {len(refs)} kind/id pairs in code ({len(tests)} more in tests only); "
          f"{total} resolve to resources, {sum(len(v) for v in code_only.values())} code-only")
    if verbose:
        for k in sorted(found):
            print(f"  ok {k}: {len(found[k])}")
        for k in sorted(code_only):
            print(f"  code-only {k}: {', '.join(sorted(code_only[k]))}")
    bad = 0
    for title, groups in (("MISSING", missing), ("NOT UNDER THE EXPECTED KIND (found as another kind)", elsewhere)):
        for k in sorted(groups):
            print(f"{title} {k}: {len(groups[k])}")
            for rid, loc in groups[k]:
                print(f"    {rid}  ({loc})")
            bad += len(groups[k])
    if pat_missing:
        print(f"MISSING format! patterns: {len(pat_missing)}")
        for tmpl, kind, loc in pat_missing:
            print(f"    {tmpl} [{kind}]  ({loc})")
        bad += len(pat_missing)
    print(f"lang: {len(lkeys)} keys referenced, {len(lang_missing)} missing from en_us.json")
    for k, (loc, fb) in lang_missing:
        print(f"    {k}  ({loc})" + (f"  fallback: {fb!r}" if fb else ""))
    bad += len(lang_missing)
    if intentional:
        print(f"intentional leftovers: {len(intentional)}")
        for (k, rid) in sorted(intentional):
            print(f"    {k} {rid}: {INTENTIONAL[(k, rid)]}")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
