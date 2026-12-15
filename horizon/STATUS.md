# Port status

| Package | Branch | Java scope | State |
|-|-|-|-|
| core scaffold | horizon-port | `DndCharacter`, `DndRace`, `Ability`, `ManaManager` | done |
| assets | horizon/assets | `src/main/resources`, registry declarations | done (merged); effect attribute modifiers in `data/dndclasses/effect_modifiers.json` need applying in code |
| systems | horizon/systems | mana regen, specials key, class stats, picker/character creation, progression, guidebook, party, rests, downed, `/dndclass` `/dndrace` `/party`, HUD | todo |
| classes | horizon/classes | 15 classes' traits and specials, races' traits, breath weapon | in progress: all 15 classes' passives, weaknesses and root specials, race traits and Breath Weapon; skill-tree actives, passives and subclass features (`classes::skills`, entry points for systems: `activate`, `after_activate`, `mana_cost`, `kill_xp`); race passives (`races::passives`: Keen Senses outline, Trance, Second Breakfast, Stonecunning, Tinker, Ambitious, Diplomat) and Breath Weapon block effects; client visuals left |
| d20 | horizon/d20 | ability scores, saves, conditions, skill checks, stealth, creature study, feats, obstacles | todo |
| items | horizon/items | items, armor, magic items, enchantments, potions, staffs, instruments, banner patterns, block behaviour | todo |
| entities | horizon/entities | mobs, bosses, AI, renderers, geckolib conversion | in progress: geo runtime (all 19 models load), MobSpec, boss framework + structure spawns, Owlbear, Rust Monster, Goblin Warrior, Goblin Warlord; rest listed in PORTING.md |
| world | horizon/world | structures, Underdark dimension, features | todo |
| campaign | horizon/campaign | quests, factions, dialogue, DM, dungeons, tavern, raids, hirelings, music | todo |
