# Converters (1.19.4 Fabric -> Horizon / 26.3)

Stdlib-only Python 3.9+. They read `src/main/resources` (and `src/main/java` for registrations) and regenerate
`horizon/assets/dndclasses/`, `horizon/data/` and `horizon/icon.png` deterministically. Run from the repo root, in
this order (gen_registry.py rewrites spawn egg assets that convert_assets.py writes):

```sh
python3 -I horizon/tools/convert_assets.py   # textures, sounds, lang, particles, models, blockstates, items/, geo, animations
python3 -I horizon/tools/convert_data.py     # recipe, loot_table, advancement, tags, worldgen, dimension, mod JSON, jukebox_song, banner_pattern
python3 -I horizon/tools/gen_registry.py     # data/dndclasses/horizon/{block,item,entity_type,mob_effect,creative_tab}, GAPS.md tables
python3 -I horizon/tools/check_json.py       # every output JSON parses
```

Each script wipes only the output it owns, so re-running is safe. Don't hand-edit generated files: change the source
resources, the Java, or the tables (`vanilla_tables.py`, and `DYNAMIC_*` / `*_OVERRIDES` at the top of
`gen_registry.py`). `horizon/GAPS.md` keeps its hand-written text; only the part between the generated markers is
rewritten.

| File | What |
|-|-|
| `hz_common.py` | shared paths, JSON writing, renamed vanilla ids |
| `javasrc.py` | forgiving reader of the Java (fields, helper methods, balanced expressions) |
| `vanilla_tables.py` | vanilla block settings the Java copies, sound groups, map colours, template state properties |

To check against Horizon's loader, copy `assets/` and `data/` next to a content `horizon-mod.toml` and run
`cargo horizon-mod check` (see GAPS.md for the two fields an older tool build refuses).
