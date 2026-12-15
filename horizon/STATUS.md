# Port status

| Package | Branch | Java scope | State |
|-|-|-|-|
| core scaffold | horizon-port | `DndCharacter`, `DndRace`, `Ability`, `ManaManager` | done |
| assets | horizon/assets | `src/main/resources`, registry declarations | done (merged); effect attribute modifiers in `data/dndclasses/effect_modifiers.json` need applying in code |
| systems | horizon/systems | mana regen, specials key, class stats, picker/character creation, progression, guidebook, party, rests, downed, `/dndclass` `/dndrace` `/party`, HUD | todo |
| classes | horizon/classes | 15 classes' traits and specials, races' traits, breath weapon | in progress: all 15 classes' passives, weaknesses and root specials, race traits and Breath Weapon ported; subclass features (beyond a few passives) left |
| d20 | horizon/d20 | ability scores, saves, conditions, skill checks, stealth, creature study, feats, obstacles | todo |
| items | horizon/items | items, armor, magic items, enchantments, potions, staffs, instruments, banner patterns, block behaviour | todo |
| entities | horizon/entities | mobs, bosses, AI, renderers, geckolib conversion | in progress: geo runtime (all 19 models load), MobSpec, boss framework + structure spawns, Owlbear, Rust Monster, Goblin Warrior, Goblin Warlord; rest listed in PORTING.md |
| world | horizon/world | structures, Underdark dimension, features | todo |
| campaign | horizon/campaign | quests, factions, dialogue, DM, dungeons, tavern, raids, hirelings, music | in progress: quest engine (data, manager, party sharing, rewards, drops, visits, `/quest`, synced Journal view, persistence), factions + reputation (`/rep`, kills, caps, rivals, decay, raid/bounty/trade/theft API) done; DM mode core (`/dm on|off|status|grant|revoke|veil`, encounters `list|spawn|clear`, `freeze|unfreeze`, `narrate|title|say|mood`, `loot give|plant`, encounter data + spawner) done; NPC dialogue engine (data merge, rules, sessions, d20 checks stubbed, payloads, chat stand-in for the panel), faction tier effects, Hobbit Tavern (bounty board + notices, rooms, ale, quest leads, innkeeper prices) done; Journal/tracker/toast UI, dialogue panel, hirelings + synergies todo; event music (server dungeon/fortress/theme checks, boss/raid/mood bar tracks, stings + ducking, client picker with low-health and travel) done; DM rolls/roll calls/conditions, dungeon runtime, goblin raids todo |
