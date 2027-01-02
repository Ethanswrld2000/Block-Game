# Legacy (repo: block-game)

An original voxel survival game in Rust on Bevy 0.20. Starting area: the Great Swamp.
The full research and phase plan lives in the Claude Doc "Block Game: Research and Build Plan".
This is not a Minecraft clone: original names, art, creatures and systems only.

## Layout

| Path | What | Rule |
| --- | --- | --- |
| `crates/voxel` | Coordinates, chunks, blocks, tile sheet | No Bevy, no rendering. Shared with a future server. |
| `crates/worldgen` | Terrain, biomes, caves, sky islands | Pure functions of (seed, position); thread-safe; no Bevy. |
| `crates/game` | The Bevy client; one plugin per system | Gameplay state separate from rendering, so multiplayer can come later. |
| `assets/textures/blocks.png` | 16x16 grid of 32x32 tiles | Placeholder art; Ethan repaints it. Keep tile positions stable. |
| `assets/textures/blocks.ron` | Tile name -> index, plus `variants` (extra versions per tile, `turn` = random quarter turn on top and bottom faces only; sides stay upright) | Regenerate with `python3 tools/gen_placeholder_art.py` (overwrites the PNG; `--only <tiles>` adds tiles without touching the rest). Core ground/wood/leaf tiles are drawn in `tools/drawn_tiles.py` (shapes, hue-shifted palettes, top-left light). |
| `assets/textures/stations.png` | One 32x32 tile per station material (`stations.ron`: name -> index) | Ethan repaints it; tiles must repeat seamlessly; `urn` is grey (tinted per urn). `tools/gen_station_art.py` overwrites it. |
| `assets/textures/ui.png` | UI sprite sheet, 2x pixels | Ethan repaints it; `ui.ron` lists each sprite's rect and slice. `tools/gen_ui_art.py` overwrites it. |
| `assets/textures/icons/` | Item sprites: `items`, `weapons` (tools), `blocks` (.png + .ron) | 20 px per inventory cell; Ethan repaints them. `tools/gen_item_art.py` only adds missing sprites (`--reset <sheet>` redraws). |
| `assets/fonts/` | Jersey 15 (OFL) | Compiled in; swap the `.ttf` files to change the font. |

## Commands

- `cargo run --features dev` - play, fast rebuilds (dynamic linking).
- `cargo run --release` - check real performance.
- `cargo run --release --features trace` - profile with Tracy.
- `cargo check`, `cargo clippy --workspace`, `cargo test --workspace` - before every hand-off.

## Conventions

- Bevy is pinned to one version; upgrade only between phases. Bevy 0.20 renamed things
  (`shadow_maps_enabled`, `FontSize::Px`, `CursorOptions` as its own component) and shaders are
  WESL (`import bevy_pbr::render::...`, `@group(constants::MATERIAL_BIND_GROUP)`); check compiler
  hints and the 0.20.1 example shaders on GitHub before assuming older API.
- Content (blocks, items, foods, biomes, skill nodes) goes in RON data files, not code.
- Chunks are 32^3 (`voxel::CHUNK_SIZE`). Chunks stack vertically. The world floats (`worldgen::floating`):
  nothing generates below `worldgen::WORLD_FLOOR` (y -520, the void; falling past it kills) and there is a
  ceiling at y 1000 (`worldgen::WORLD_CEILING`: nothing generates or can be placed there, movement stops under it).
- Heavy work (generation, lighting, meshing) runs on `AsyncComputeTaskPool`, never the main thread.
- Pixel art is sampled nearest-neighbour (`ImagePlugin::default_nearest()`).
- Target: 60 fps at 16-chunk view distance on Ethan's MacBook (Apple Silicon, Metal).

## Status

- Phase 1 (foundation): done.
- Phase 2 (voxel core): done. Data-driven blocks (`assets/data/blocks.ron`), palette chunks,
  binary greedy mesher (`voxel::mesher`), texture-array terrain shader (`assets/shaders/voxel.wesl`),
  threaded generation/meshing in `game::world`, break/place in `game::interact`, test terrain in `worldgen`.
- Phase 3 (world generation): done. Climate noise + spline heights, ridged mountains, flat swamp,
  overhangs, caves, ores, data-driven biomes (`assets/data/biomes.ron`, picked by height band plus
  nearest temperature/humidity), trees (`worldgen::trees`), sky islands (`worldgen::islands`, y 340-600),
  spawn in the Great Swamp. Saving: edited chunks only, lz4 (`voxel::save`, `game::save`) to
  `saves/world1/chunks` (override with `BLOCKGAME_SAVES`), autosave every 30 s and on exit.
  Water and ice are see-through (separate blended material in `game::chunk_mesh`).
  `cargo run -p worldgen --release --example worldstats` prints biome stats and writes a map.
- Phase 4 (sky and atmosphere): done. `game::clock` (20-minute days, seasons from
  `assets/data/seasons.ron`, saved to `time.ron`), `game::weather` (kinds in `assets/data/weather.ron`,
  blended into the `Conditions` resource; local biome fog/haze/temperature in `LocalClimate`),
  `game::sky` (sun/moon light, ambient, fog, sky dome `assets/shaders/sky.wesl`, season tint of
  foliage via the voxel material's `season` uniform and UV_1.y), `game::clouds` (blocky, y 236; three layers since phase 10; drift with `game::wind` since phase 11),
  `game::precipitation` (rain/snow pool), `game::lod` (distant terrain and islands as coloured
  columns out to 1500 blocks; `assets/shaders/lod.wesl` cuts it away only where a real chunk is drawn, from a per-chunk mask `World::drawn_mask`).
  Stars are round soft points that twinkle (`sky.wesl` `star_field`, sized in pixels so they stay points when zoomed) and turn around the sun's axis at `sky::STAR_TURNS_PER_DAY` (0.25, much slower than the sun; same sky every midnight); the moon has its own 8-day cycle and phases (`sky::moon_*`).
- Phase 5 (player): done. `game::player` (`Player` resource: AABB walking, gravity, jump, sprint,
  crouch edge-guard, swimming, head-bob, landing dip, fall `Damage` messages; Z toggles `MoveMode`
  Walk/Fly, dev), `game::items` (`assets/data/items.ron`: tools with per-material speeds, block items,
  torch; break time = hardness / speed), `game::interact` (one hand for now: 1-9/wheel select,
  hold LMB to mine, RMB places; left hand and weapon slot: see "Inventory redesign"), `game::hands`
  (view-model arm and held item, built per `Hand`), `game::torches` (torch blocks
  are `shape: torch`, skipped by the chunk mesher and drawn as entities with point lights via
  `World::shape_events`), `game::hud` (hotbar, hurt flash). Blocks have `hardness`/`material`.
- Phase 6 (survival): done. `game::survival`: pure rules in `health` (four layers, entry layers,
  mortal rule, healing cap, bleeding), `vitals` (food, air, warmth, weight; `Vitals::tick(Env)`),
  `food` (`assets/data/food_tiers.ron`; foods are `Food(tier, satiety)` in items.ron, items have
  `mass`), `camp` (bedroll, sleep, respawn; see "Sleeping" below), `hud`. `player::Body` carries speed/fall/dizzy/frozen
  from survival into movement; `player::DamageCause` picks the entry layer. Weather kinds have
  `chill` and `air`. Player state saves to `player.ron` (not in screenshot runs).
  `BLOCKGAME_VITALS=damage,fatigue,blood,injuries[,food,air,warmth]` sets bars for screenshots.
- Phase 7 (items and inventory): done. `game::inventory`: `grid` (items fill cells by size, rotate,
  stack; saved by item name), `Inventory` (pockets 20x10, worn `WearSlot`s, bag grid unused for now: no bag recipes or start bag; mass,
  insulation, per-layer protection), `Chests` (chest block, `chests.ron`), `crafting`
  (`assets/data/recipes.ron`, `Station::Hand|Camp`), `drops` (`assets/data/drops.ron`; unlisted
  blocks drop their own item), `world_items` (dropped stacks, pickup), `ui` (Tab screen; hit-testing
  via `ComputedNode::contains_point`, since `Interaction` is deprecated in 0.20). Items have `size`,
  `stack`, `color` and kinds `Wear`, `Bag`, `Material`. New characters get `assets/data/start_kit.ron`.
  The hotbar holds shortcuts (`interact::Hotbar`, `Wielded` = selected item if you have any);
  `interact` writes `Mined`/`OpenChest` messages (hand slots and tabs: see "Inventory redesign" below). Survival reads weight, clothes warmth
  (`vitals::clothed`) and armor from the inventory. `camera::Menus.open` frees the mouse.
  Saves: `inventory.ron`, `chests.ron`. `BLOCKGAME_INVENTORY=1` opens the screen for screenshots.
- Phase 8 (living world): done. `worldgen::structures` (barrows with a stair, hall and side rooms; names from
  syllables), `game::creatures` (kinds in `assets/data/creatures.ron`: temper Skittish/Neutral/
  Hostile/Spirit/Critter, box models, attacks with a `DamageCause`, spawn rules, drops; `brain` has
  the pure rules; ring spawner with caps; barrow wights once a day per barrow; spirits ignore walls,
  keep `brain::TORCH_FEAR` from placed or held torches, fade at dawn), combat via
  `interact::{Aimed, Strike}` (items have `damage`), `game::places` (place notices for
  villages, barrows and regions), chest loot (`assets/data/loot.ron`, rolled on first open;
  placed chests start empty via `interact::Placed`), season weather (`cold_snap`, `gale` with
  wind push in `player`, `DamageCause::Chill` -> Fatigue). Creatures ignore a flying player.
- Phase 9 (progression and polish): `game::progress` (pure `xp` levels from
  `assets/data/progression.ron`; pure `skills` from `assets/data/skills.ron`: three ancestral trees
  (Magician, Swift Warrior, Royal Knight) of skills in tiers 1-5 growing out from the middle of one map;
  each level (and each sky shrine) gives an ancestral soul (`Learned.souls`), a skill costs its tier in souls
  and opens once any skill in its `after` list is learned; nothing closes a route; `Learned.taken` holds skill ids
  (unknown ids and old-tree saves give their souls back on load); `Perks` sums the rewards (incl. `jump`,
  `protection`, `stamina`); `Spells` Levitation/Light/Warmth on G/X/V burn focus; `GainXp` message from mining,
  kills, crafting, `places` finds and the first sky island; K opens the tree on the inventory's Abilities tab (`progress::ui`);
  saved to `progress.ron`), `player::Body.levitate/feather`, `game::sound` (placeholder oggs from
  `tools/gen_placeholder_sounds.py`, material sounds in `assets/data/sounds.ron`, loops follow
  weather/levitation; no night loop, Ethan asked for it removed), `game::settings` (Esc pause menu or the title screen's Settings, `saves/settings.ron` shared by all
  worlds; tabs Graphics (preset Low/Medium/High/Ultra, view distance, FOV, anti-aliasing off/FXAA/MSAA 4x/SMAA, shadows,
  bloom, clouds), Sound, Controls (mouse speed, rebindable keys: gameplay code asks `controls::key(Action::..)`, never a
  fixed `KeyCode`, for those actions), Game (°F/°C, debug overlay)),
  `game::bench` (`BLOCKGAME_BENCH=60` flies a fixed route with vsync off and logs frame times;
  `BLOCKGAME_NO_CLOUDS=1`, `BLOCKGAME_VSYNC=1`).
- Creature skins: `creatures.ron` kinds name `skin: "x"` (or `skins: [...]`, one picked per
  creature) = `assets/textures/creatures/x.png`. `game::creatures::skin` (pure) unfolds each model
  box into a net (top/bottom row, then right/front/left/back) at 32 px per block, packed in list order
  (append new boxes so painted ones don't move; `uv: (x, y)` pins one). Boxes have `name`s for
  animation later. `cargo run --bin creature_skins` writes starter PNGs for missing skins and
  guides in `assets/textures/creatures/guides/`. No skin or missing PNG = flat `color`s. Hurt tints
  the skin red; spirits blend the PNG's alpha. `--features dev` hot-reloads PNGs (`bevy/file_watcher`).
  A PNG may be painted at 2x/4x as long as its shape matches (tested).
- Known gaps: vertices are 40 bytes, not the packed 8-byte format (performance pass); no snow cover yet; Wild creatures find
  their way with `combat::path` (`creatures::steer`) when chasing or wandering; boxes named `leg_*` swing in diagonal
  pairs and `tail*` sways as they walk (`creatures::limb_swing`, driven by `Creature.stride`).
- Phase 10 (UI overhaul): done. `game::theme`: UI sprite sheet `assets/textures/ui.png` + `ui.ron`
  (name -> rect and 9-slice borders, drawn at 2x; placeholder from `tools/gen_ui_art.py`, which
  overwrites the PNG), `theme.skin("panel")` / `theme.icon("icon_food")` / `theme.image(..)`;
  frames draw on the border box (`VisualBox::BorderBox`; Bevy's default is the content box).
  Font: Jersey 15 (`assets/fonts/ui.ttf`, `ui_bold.ttf`, OFL; Pixelify Sans was too hard to read; sizes in `theme::sizes` sit on its 1/27-em pixel grid) loaded into Bevy's default font
  handle so all text uses it; `theme.bold(size)` for headings; every UI `Text` gets `theme::SHADOW`
  unless it has `NoShadow`. Colours in `theme::colors`, sizes in `theme::sizes`. Inventory: one
  framed window (the 20x10 grid, plus a side panel with Crafting / Clothes / Chest tabs), item tooltips by the cursor, crafting list sorted makeable-first and scrolled with
  the wheel; hotbar shows block pictures. Clouds went back to blocky meshes, now three layers
  (`clouds::LAYERS`: low rain deck y 200, middle y 236, high wisps y 300) whose cover follows
  `Conditions.clouds`. `BLOCKGAME_PAUSE=1` (or `=settings[:graphics|sound|controls|game]`) opens the pause menu for screenshots; `BLOCKGAME_MENU=settings[:tab]` opens it over the title screen.
- Item sprites: done. `game::item_art` (`ItemArt`: every item's sprite from the three sheets in
  `assets/textures/icons/`, picked by kind: Tool -> weapons, Block -> blocks, else items; 20 px per
  cell; `image(id)` for UI, `model(id)` extrudes opaque pixels into a mesh once the PNGs load).
  `inventory::ui::icon` draws sprites at 2x (turned with `UiTransform` when the item is rotated) in
  grids, hotbar, worn slots and crafting rows. Held items and dropped non-blocks use the extruded
  sprite; blocks stay textured cubes. items.ron has no `model`/`color` any more; a test checks every
  item has a sprite of its size. Tools and weapons are real 3D models (`game::item_model`): each sprite pixel is a column as thick as
  `assets/textures/icons/models.ron` says for its part (`Box`, `Wedge` thinning to an edge, `Ridge` for blades; whole pixels),
  sides coloured from inside the dark outline; same frame as the extrusion, so hands, bodies, foes, drops and benches all use it.
- Exposure: `survival::exposure` (stages in `assets/data/exposure.ron`: cold, heat, air; each drains
  Fatigue down to the mortal line, the last stage deals Damage). Air meter = oxygen where you stand
  (`Vitals.air`; `Vitals.oxygen` is what the body gets after skills or a held breath, `breath` under
  water); temperature meter = felt °C (`Vitals.feels`, follows surroundings, time constant `follow` in exposure.ron). Both always
  shown and shake by stage. `BLOCKGAME_FEELS=-25` / `BLOCKGAME_OXYGEN=50` force them for screenshots.
  `Survival.temperature` lists every part of the felt temperature (biome, season, height, sun,
  weather, wet, torches, clothes, skills, spell); the HUD shows it top right (F6 toggles).
  The gameplay loop and what to build next: `docs/GAMEPLAY_LOOP.md`.
- Critters: `game::creatures::critters`. `temper: Critter` kinds in creatures.ron with a `critter: (...)` block
  (motion Bird/Hopper/Drifter, count, ring, calls, hearing, height, hop, rest, shy, near_water, min_temp,
  fair_weather, to_light): marsh finches and grey kites circle in flocks, land, hop and call; reed frogs hop
  and croak near water; dusk crickets, fireflies (`glow: true` boxes blink) and lamp moths (circle lights)
  at night; bog darters over water by day. Boxes named `wing_*` flap. Not hittable, no drops. Calls are
  panned (`PlaySound::ambient_at`, camera has a `SpatialListener`) and follow the ambience volume.
  Critter sounds: `python3 tools/gen_placeholder_sounds.py --only bird_ frog_ ...`. Spirits are off
  for now (spawn weight 0 in creatures.ron).
- Deer and critter pass: the fen stag (`Temper::Skittish`) is a shy grazer: `brain::shy_step` (pure) moods Graze (head
  down) / Amble (to a spot near its herd) / Alert (head up, turned to you; body turns if you're far round) / Flee (bounds
  away, `BOUND` hop on every landing, front and back leg pairs together, nose pitches with the bound; `flee_dir` picks the
  most open way in a fan). Notices you at 20 blocks (9 crouching), bolts at 10 (4), or as soon as you sprint near or a herd
  mate within 16 runs; spawns in herds of 2-4. Model boxes can have `tilt: (x, y, z)` degrees; `leg_<end>_<side>_*` boxes
  swing with their leg; Skittish heads (neck, head, snout, nose, ear*, eye*, antler*) pivot at the neck's root
  (`Creature.graze`, `look`). Dusk crickets are about 0.17 long now (head, thorax, wing case, long antennae, folded hind
  legs, cerci). Creatures and critters in water make wake rings like you (`wakes::Stirrer`, ring size from width,
  within 48 blocks); `wakes::WAKES` is 32 (array of 64 in voxel.wesl).
- Phase 11 (atmosphere, wind and critters everywhere): in progress. Critters spawn in every biome for now
  (`biomes: []`) and only leave below freezing (`min_temp: 0.0`); frogs and darters still need water nearby.
  Leaving ones only fade beyond 16 blocks (`critters::FADE_AWAY`), never in front of you. Dusk crickets
  are 1.6x bigger and out day and night.
  Atmosphere: `game::atmosphere` + `assets/data/atmosphere.ron` (grades by season, weather, biome and
  night: exposure, contrast, saturation, warmth, ground mist, season sunset colour). Terrain (voxel, water,
  LOD) fogs itself towards the sky's horizon colour in the view direction (`apply_atmosphere`, copied in
  `voxel.wesl` and `lod.wesl`; must match `sky.wesl` at the horizon; uniform `AtmosParams`, filled by
  `sky::update_sky`) plus height mist from `MIST_BASE`; Bevy's `DistanceFog` still covers other meshes.
  Camera is `Hdr` with soft `Bloom` (`BLOCKGAME_NO_BLOOM=1`) and TonyMcMapface (`BLOCKGAME_TONEMAP=agx|aces|..`
  to compare). Contrast is a power curve around mid grey (Bevy's linear `contrast` clips darks to black).
  Corner shading (AO) is baked by `voxel::mesher` (`Quad.ao`; quads merge only where shading stays right)
  and packed into UV_1.x's fraction (`chunk_mesh::pack_layer`). Sky: three-stop gradient, sun haze,
  sunset spread and anti-sun band; the faint star band at night is off for now (`sky::MILKY_WAY`). Nights: dim blue ambient, lifted by the moon.
- Weather timing: each weather picks the next one when it starts (`WeatherState.next/until`);
  clouds change only in the last minute before a change (`weather::CLOUD_LEAD_SECONDS`), the rest
  blends in over a minute after. Snow has hysteresis (`SNOW_STOPS_ABOVE`); fog veils the sky dome
  (`sky::fog_veil`, `SkyParams.haze.z`). `game::weather_hud` shows weather, next and countdown in `hud::TopRight` (a
  column at the top right; spawn panels there with `ChildOf`). Low and middle cloud layers are
  opaque (blended ones flickered by view angle) and thin out at their edge. Table: `docs/WEATHER.md`
  and `docs/weather.csv` (update when weather.ron or seasons.ron change).
- Phase 11, wind and foliage: `game::wind` (`Wind` resource: strength eases to the weather's `wind`
  over ~20 s; direction wanders slowly by itself (`wind::wander`, under ~0.6°/s) and veers a little per
  weather, eased over ~2 min; gusts; the weather HUD title names where it comes from). Clouds drift along
  it at `Wind::cloud_drift` (square root of the wind, so gales are ~5 blocks/s, not 24+); rain, snow and
  wind push follow it too (`weather::WIND_DIR` is gone). Clear days: cloud cover 0.1 (cold snap 0.06) and
  a stricter cloud threshold, so a few puffs and thin wisps. Ground plants: `shape: plant` blocks
  (`tall_grass`, `reeds`, `fern`, `bog_bloom`) are two crossed quads meshed into a third per-chunk mesh
  (`ChunkMeshes.plants`, no shadows), scattered by `worldgen::plants` from each biome's `plants` list in
  biomes.ron (patch noise; `shore: true` = only by the water), removed with the block under them, and
  replaced when you place a block into them. Sway: `assets/shaders/voxel_vertex.wesl` (and
  `voxel_prepass.wesl` for shadows, same `sway_offset`) bends plant tops and rustles leaves by world position
  and time, from the voxel material's `wind` uniform; how far a vertex sways is packed into UV_1.y with the
  season tint (`chunk_mesh::pack_tint_sway`). New tiles: `python3 tools/gen_placeholder_art.py --only <names>`
  paints just those into the existing blocks.png.
- Tree details: `voxel::Shape::{Vine, Twig, Pebble}` (+ `Plant`) are small "detail" blocks (`Shape::is_detail`)
  meshed into the plants mesh by `chunk_mesh::push_detail`; vines and twigs have `attach: north|south|east|west`
  in blocks.ron (`vine_*`, `twig_*`), `BlockDef::supports()` says what holds each up, and `interact::break_block`
  drops whatever loses its support (a vine strand falls with the leaf above it). `worldgen::trees` adds twigs,
  canopy and trunk vines and leaf tufts; `worldgen::plants` scatters `pebble`s. Right click snaps a twig off
  (stick) or picks a pebble up (`small_rock`). Logs are material `log`: bare hands and the pickaxe can't cut
  them (a speed of 0 in items.ron = can't break), only the axe.
- Urn stations: `game::station`. Every station grows around its own urn (`assets/data/urns.ron`, pure rules in
  `station::urns`): each urn has a tree of steps in tiers 1-3; a step takes specific items (`needs`, put in a few at
  a time, `Progress.offer` fills open steps in tree order and passes leftovers on) and `gives` a `Station("kind")`
  placed by the urn, an `Upgrade` (code asks `Urns::has("step")`; models change), `Recipes` (benches.ron recipes
  with that `unlock`) or another `Urn("name")` as an item (`tool_urn`, `carpentry_urn`, `gear_urn`, `vehicle_urn`,
  `hearth_urn`, `star_urn`, `golem_urn`).
  `later: true` steps fill and place their model but their use isn't built yet. The ancestral urn (sleeping station)
  stands by the bedroll; carried urns are set down with right click on the ground and picked up by crouching and
  right clicking with an empty hand. Right click an urn to open its tree (no look-at label on urns); things go in only from
  the tree's "Put in". The tree (`station::tree`: you look into the urn and its dark opens from the mouth over the screen, a
  UI shader `assets/shaders/urn_void.wesl` (`UrnVoid` UiMaterial); steps stand as a tree growing upward, each above the
  steps it comes after (`tree_layout`, pure); pointing at a step shows on the right what it gives, what it takes and
  "Put in"; each thing put in flies up from below the screen into its "It takes" picture on the forge's timing and pops with `craft_pop`, `station::fly_in`; `BLOCKGAME_URNOPEN=0.4` holds the opening that far for screenshots). Models are boxes in `station::models` (upgrades change them);
  concept sheets for real art in `docs/stations/` (`python3 tools/gen_station_concepts.py`). Personal storage is a
  chest at `inventory::STORAGE_AT` (not in the world; 8x5, 8x7 with the extra shelf). Saved to `urns.ron` (the old
  fusion `urn.ron` is gone). F9 = dev menu (`station::dev`, tabs: Urns (give/set down urns, items for the next step, finish
  steps, reset), Items (every item by kind, paged; click gives 1, 8 or a stack; Empty pockets), NPCs (spawn any kind
  ahead of you via `npc::SpawnKind`), World (season; Build house: a plank cube 5x3x5 inside with a door facing you
  and a torch, a few blocks ahead, `dev::house_cells`; Skip tutorial: `dev::skip_tutorial` finishes the guide through the
  `gate` step as if played: flags, cutscenes, bedroll ahead, the four stations, a campfire, rough axe, stones marked, Bram sent home)); F9 no longer hands out one of everything. Screenshots: `BLOCKGAME_CAMP=1` unrolls the bedroll in front of you, `BLOCKGAME_URNS=tool,hearth`
  sets urns down in a row ahead, `BLOCKGAME_URN=camp_mat,tool_bench` finishes steps, `BLOCKGAME_URNTREE=tool`
  opens a tree, `BLOCKGAME_DEVMENU=1|urns|items|npcs` the dev menu on that tab. The planning sheet is the Claude Sheet "Station Urn Trees".
- Hands-on benches: `station::board` (no menu: right click a bench and the camera glides down over its top,
  the HUD and arms step aside (`board_hides`), a strip of your things sits at the bottom; click one to pick it up,
  it hangs under the cursor; click a slot to set it down; knock the stone to work it; A/D next bench, Esc
  leaves and the board empties back into your pockets). Pure rules in `station::bench` (`Board`, slots per bench in
  `slots_of`, where things lie in `board::layout`, recipes in `assets/data/benches.ron`: slots, `work` goes, `makes`,
  `unlock`; the recipe using the most wins; `BenchData.learned` = urn steps done). Camp mat (sleeping station):
  base + tie, knapping stone (2 small rocks + stick = `rough_axe`, the first axe; portable bedroll and tent once
  taught). Tool bench: handle + material (stick + 3 small rocks = stone pickaxe, cobblestone tools; stone axe and
  flint spear after the improved tool bench). Carpentry bench: bed + vise, saw (logs -> planks, planks -> sticks,
  chest). Carpentry table (tool urn, after the carpentry bench): top + joint tray, mallet; building supplies
  (`floorboards`, `timber_wall`, `wattle_wall`, `thatch`: plain cube blocks). recipes.ron (Tab) keeps only what has no station yet. `Menus.still` stops walking at a bench.
  `BLOCKGAME_BOARD=stick,small_rock*2[,made]` (or `carpentry:log`, `mat:small_rock*2,stick`) opens a bench with
  those laid out (`-` skips a slot; the bench must stand, see above).
- Chopping: an axe blow (`swing: Chop`) that lands on a log sends `chop::Chop`, which shakes the
  tree through the voxel material's `shake` uniform (`shake_offset` in voxel_vertex.wesl and voxel_prepass.wesl).
  New characters start with only their clothes (`start_kit.ron`); the bedroll is an item woven by hand (Tab: 6 plant fiber + 2 sticks), hold it and right click the ground to lay it out (crouch + empty hand right click rolls it back into your pockets).
- Tool swings: `game::swing` (pure): items have `swing: Jab|Chop|Overhead` in items.ron (axe chops diagonally
  from the upper right, pick comes straight down). A swing is keyframed poses (wind up, strike, bounce, rest);
  mining lands one blow per swing at `Swing::contact` (`interact::Blow`, which plays the dig knock), each worth
  `period / break seconds`, so cracks and sound line up with the moment the tool meets the block.
- Title screen: `game::menu` (the game is called Legacy: window title and menu; Settings opens the settings panel; Continue the last-played world, New world with a name and a seed
  (numbers as is, words hashed, blank = random), Load world, Quit). Each world is `saves/<folder>/` with
  `world.ron` (name, seed, created, last_played; `save::list_worlds`/`create_world`); `world::WorldSeed`
  replaces the fixed `SEED` (kept for folders without a seed). Nothing of the game runs before a world
  opens: plugins add systems to `menu::GamePreStartup`/`GameStartup`/`GamePostStartup`/`GameUpdate`
  instead of Bevy's `Startup`/`Update` (entering `Screen::Game` runs the startup three once, then
  `GameUpdate` runs inside `Update`); systems in `First`/`PreUpdate`/`Last` need `.run_if(menu::in_game)`.
  "Save and quit to title" (pause menu) exits through the usual save-on-exit path, then `menu::relaunch_to_title`
  starts the game again on the title screen (a fresh process, so no state is left over).
- Every station works now (no `later: true` steps left). Boards (`station::board`, rules in `station::bench`)
  also cover the cooking pot (`SlotKind::Mix` slots fill in any order, recipes list a `mix`; a `Fire` slot burns
  `fuel` from benches.ron for a recipe's `heat`; stirring swirls the pot), cutting board, smoking rack, iron anvil
  (steel/alchemical anvil steps teach steel and spirit tools), sharpening stone (any tool: `Special::Sharpen`,
  `station::Edges` speeds mining, saved to `edges.ron`), magical lens (anything: `Special::Study` shows what it's
  made of and adds `lens:item` to the learned set; `Urns.studied`) and cauldron (draughts, unlocked by
  `lens:item`, `a+b` unlocks need both; drinking one (`survival::Ate`, `assets/data/potions.ron`, food tier 0)
  runs a spell free via `Spells.brewed` or gives focus). Herb rack teaches seasoned pot recipes. Stone fridge and
  the golem's pack are chests not in the world (`inventory::virtual_chest`). Bedframe/double bed: `camp::Bed::rest`.
  Telescope (`station::telescope`, `assets/data/constellations.ron`): on a clear night, look through it (zoomed
  view of the dome's own stars: constellation stars are drawn by `sky.wesl` from `sky::SkyStars`, charted ones get lines) and hold a constellation in the middle to chart it (`Urns.charted`, XP); improved telescope /
  diamond lens show tier 2 / 3. Golem (`station::golem`): `golem_heart` wakes it (a walking `StationKind::Golem`,
  right click follow/stay), `golem_hands` gives it a pack (crouch + right click) and it strikes hostile creatures
  near it; saved to `golem.ron`. Cooking moved out of the Tab list (roast meat, peat stew).
  `BLOCKGAME_BOARD=<station name>:...` opens any bench for screenshots (`pot:`, `cut:` short forms).
- Slot marks: `board::slot_marks` puts a faint picture of what goes in each empty bench slot (and the fire) over the
  board (`BenchData::wanted`: what the recipes still open take there, things you have first, taking turns; `2+` = some
  recipe needs more). Holding something, only its slot shows, glowing (`BenchData::slot_for`), and the hint names the
  place; setting it down in a slot that doesn't take it puts it in the one that does. `BLOCKGAME_BOARDHELD=stick` holds one.
- Arranging stations: `station::arrange`. "Arrange" in an urn's tree (shows once a step has placed a station) lifts the
  camera out above the urn; that urn's stations (not the urn, bedframe or golem) show as blue see-through ghosts. Click one
  to pick it up, it follows the mouse over the ground (0.5-block snap), Q / E turn it a quarter, click sets it down. Red =
  can't stand there (solid block inside, off the ground, overlapping a station, over `ARRANGE_RADIUS` 10 from the urn).
  Enter places all, Esc cancels. Saved in `Urns.arranged` (urn -> station -> along/side in the urn's frame + extra turns),
  so the layout follows a moved urn. `Station.turns` (0-3 quarter turns) replaced `turned`.
- Bench tools are their own models (`models::tool`, `board::BenchTool` children of the station): click the tool
  to lift it, it follows the cursor; click to swing it down (hammerstones, anvil hammer, knife, fan; one go when it
  lands, `board::swing_pose`; the tool bench's hammer hangs on a rack, the knife drops edge-down), hold the button and
  stir round the pot (ladle, paddle: a full turn = one stir) or saw back and forth (`board::Gesture`, `SAW_STROKE`). The sharpening wheel and the lens's
  focusing dial (now on a stand beside the plate) turn in place when clicked. Benches can have several views
  (`Layout.views`: pot and fire, cauldron and fire, rack and fire): W / S or the buttons under the title. The cooking
  pot and cauldron are open with see-through broth/brew (`Mat::alpha`, `models::liquid`). What's in them floats upright
  (`station::float`, pure: the ladle pushes things, they bump each other and the walls, tip when shoved and right
  themselves). `station::particles`: pixel-art camera-facing sprites (bubbles that pop, and a `Burst` message of chips,
  sparks, sawdust, bits, smoke, splashes, sparkles per go, `board::burst_of`). `station::forge`: when a recipe makes
  something, the parts used fly together with a holographic glint (`GlintMaterial`, `assets/shaders/glint.wesl`)
  flashing stronger, then pop (`craft_shimmer`/`craft_pop` sounds) into the made thing. `station::book`: a floating
  recipe book at the left shows each recipe as pictures. The strip of your things pages (arrows or wheel), usable
  first. The sharpening stone lays tools head to the wheel (`Layout.flip`). The telescope view is a round eyepiece
  with cross hairs (`telescope::lens_image`) and hides the HUD. Screenshots: `BLOCKGAME_BOARDVIEW=1` (second view),
  `BLOCKGAME_BOARDTOOL=lift|down|0.3`, `BLOCKGAME_SCOPE=1`, `BLOCKGAME_FORGE=0.8` (works the board and holds the
  craft coming together that many seconds in).
- NPCs: `game::npc` (kinds in `assets/data/npcs.ron`: name, title, looks colours, voice pitch/rate, walk speed,
  dialogue tree key). Ctrl+Shift+N (Cmd+Shift+N) spawns the first kind ahead of you. Pure parts:
  `npc::motion` (critically damped `Spring` on every joint, each with its own time in `motion::EASE` so arms trail the chest and forearms trail the arms; `walk`/`idle`/`gesture` poses (idle rests on one leg for seconds at a time, then shifts, offset per body by `Rig.idle_off`; talking hands beat unevenly, the left joining now and then); small steps when turning on the spot (`motion::turn_steps`); NPCs lean into starting and stopping like your body, `Gaze`: head on a slow
  spring, pupils lead on a fast one, idle glances, blinks), `npc::voice` (`speak`: text -> timed syllables; mouth,
  voice sounds `voice_0..3` and the typed subtitle all follow it), `npc::dialogue` (trees in `assets/data/dialogue.ron`,
  `goto: "node"` works without `Some`; flags, `needs`/`without`, `once`, tone tags, `again` opening, acts
  Follow/Stay/Wander). `npc::body`: jointed box model (hips, knees, torso, shoulders, elbows, neck, head) with eye
  whites, iris + pupil that move, blinking lids, mood brows and a rectangular mouth with upper and lower teeth;
  animates on real time. No scarf. Looks `body: Human|Mushroom|Small((..))` (`data::Species`) picks the shape (`body::Frame` +
  `human`/`mushroom`/`small`: same joints, own boxes; mushrooms a built-in cap in `hair` colour). `Small` is the small-creature
  archetype on four legs (Messler the rat): its build is data in npcs.ron (`data::Small`: trunk, leg, paw, head, snout, ear, tail,
  whiskers, stride, face size), so new small creatures need no code; hips carry the hind legs, the torso is the trunk with the front
  legs on its shoulders, and `body::small_body` trots them in diagonal pairs and turns dialogue anims into animal ones (Sit = up on
  the haunches, Wave/Point = a lifted paw, Bow = front dips).
  Dialogue nodes can have `anim:` (`dialogue::Anim`: Wave, Nod, HeadShake, Shrug, Bow, Point, Cheer once; Sit, Think held
  until another `anim`/`Stand` or the talk ends; poses in `motion::act`, layered in `body::step_act`). `npc::talk`: look at an NPC and press E: black bars, `Time<Virtual>` paused (so autoshot
  uses real time), HUD and arms hidden, camera eases to frame the speaker; click/Space/E/Enter continue, replies by
  mouse, 1-8 or W/S + Enter, Esc leaves. Not saved yet; no combat yet (room left in `npc::Order`).
  Screenshots: `BLOCKGAME_NPC=3` spawns one 3 blocks ahead, `BLOCKGAME_TALK=1` talks to it (`=replies` jumps to the replies).
- Rooms: `voxel::room::find_room` (pure) fills outward from a cell through open cells; walls (`BlockDef::is_wall`:
  solid full cubes that aren't `plant` material; leaves, plants, water, torches are holes) stop it. Closed within
  `MAX_ROOM` (4096) cells = a `Room` (`cells`, `shell`); otherwise `NotRoom::Open`/`InWall`/`Unknown` (unloaded).
  `station::room_at` runs it on the world. A carried urn can be set down in the open within `station::CAMP_URNS` (16) of the bedroll, `URN_SPACING` (8) from other urns;
  anywhere else only inside a closed room with a door and a torch (a proper home) and no other urn in it. Insulation tiers, doors and the
  shelter panel from the house plan aren't built yet.
- Floating world: `worldgen::floating`. The land is one island, `MAIN_RADIUS` 2000 blocks (about 2.5 miles across,
  coastline wobbles with `coast` noise), centred on spawn (`WorldGen::island_center`); the normal terrain is cut to it
  and its rim is lifted above sea level so seas stay inside. Underside: a rounded bowl ~300 blocks deep at the
  middle, hung with rounded lobes and stalactite drips (`underside`). Outer islands (jittered 520-block grid,
  radius 50-260, tops at y -140..240) float past the coast with the same climate, biomes and underside, and no
  water. `Column` has `land` (Void/Main/Outer), `bottom` and `water`; barrows are main island only.
  Rootstone no longer generates. `game::lod` draws undersides and leaves the void empty.
- Machination table (vehicle urn, tier 1): `StationKind::MachinationTable`, a board like the
  other benches (slots keel / rigging / envelope / engine, the drive wheel is a `ToolUse::Turn` tool). It builds
  machines: items of kind `Machine("name")` in items.ron, numbers in `assets/data/machines.ron`. Only the airship so
  far (8 planks, 6 cordage, 4 hide, 6 raw iron). `game::airship`: right click open ground with it to set it down
  (bow the way you look; needs ~4 x 9 x 7 clear), right click or E to board onto the deck (`Airships.deck`: ship and
  spot in its frame; `walk_deck` moves you with WASD inside the rails, `DECK_MIN`/`DECK_MAX`), right click within 1.4
  blocks of the helm to take it (`Airships.aboard`): W/S ahead/astern, A/D turn, Space/Ctrl rise/sink, E lets go back
  onto the deck; on deck E steps off over the nearest rail (`over_rail`). Pure flight rules in `airship::flight`
  (eased speed, oriented footprint, stops on solid blocks one axis at a time). At the helm or on deck `player::walk` is
  off (`airship::not_aboard`). Aboard, a panel bottom left (`airship::helm_ui`) replaces the old notices: on deck it lists walk / take the helm
  (by the helm) / step off; at the helm, speed ahead or astern, climb, height and heading, plus the flying keys (from
  `controls`, lit while pressed). `BLOCKGAME_HELM=1|deck` puts a ship where you stand with you at its helm or on deck. Crouch + right click a ship with an empty hand (not aboard) picks it back up as the
  `airship` item. Ships, the helm and the deck spot save to `airships.ron`.
- Urn split (Legacy prompts 2-4): the tool urn keeps only the tool bench and the anvils. Carpentry urn
  (`carpentry_urn`): carpentry bench, carpentry table, Joiner's Table (`chair`, `table`), tier 2 Door Frame
  (`wooden_door`) and Glass Kiln (`glass`, `window`; sand and glass need heat). Vehicle urn (`vehicle_urn`): the
  machination table. Gear urn (`gear_urn`): Sewing Table (the clothes that were on the Tab list), Armor Stand (bark
  and hide armor; iron helm and mail after the tier 3 `metal_armor` step), tier 2 Bladesmith Bench (`iron_dagger`,
  `iron_sword`, moved off the iron anvil; `rapier` after the `rapier` step) and the Sharpening Stone, tier 3 Gunsmith
  Bench (`makeshift_pistol`, `rifle`, `iron_shot`; guns fire, see `combat::guns`). The ancestral urn gives the three new
  urns (carpentry after the tool urn, gear and vehicle after carpentry). New benches reuse an older bench's board
  (`StationKind::base`: layout, slots, tool, size) and add a few parts of their own in `models::parts`. Chairs,
  tables and doors are box models (see Furniture below); glass and windows are see-through blocks.
- Dungeons (combat plan steps 4-6, Claude Doc "Block Game: Combat and Dungeon Plan"): one system. The five story
  dungeons are `worldgen::dungeons` (pure) data only: an id, theme and spot on the island, no gate is built any more
  (Ethan's call: the only way in is Brindlespheimer's vision at the stones, and every place in it is an astral island
  field). Saved chunks from older worlds get the ground back where a gate stood (`WorldGen::strip_old_gates`, on load).
  The delve floors below still work but no vision place uses them (`BLOCKGAME_DELVE` only). Only the five story dungeons exist (no scattered ones), placed once per world in order (`search_chain`): 1 the Rotting Gate
  (arch, rotting bog, 1 floor: kept simple, Messler is freed in its boss room), 2-4 gatehouses spaced along the way from the Gate to the castle (flooded crypt 3,
  root-choked hall 3, collapsed mine 4), 5 the vault in the castle court (frozen vault, 4). `Dungeon` has `id`, `name`,
  `theme`, `floors`, `chain`, `look` (Gatehouse/Arch/Vault), `door` (`inside(p)`), `outside`, `bounds` (the old gate's box);
  `WorldGen::{dungeons_in, dungeon(id), chain_dungeon(n), rotting_gate()}`. Spirit ward: `WorldGen::warded` covers
  barrows, villages and the whole pocket; `interact` won't break, place or pick there (notice "Dungeons Are
  Protected From Mining"), except `cracked_stone` and `cracked_floor`. Themes and the chain in `assets/data/dungeons.ron` (walls, floor, pillar, growth, pools, foes,
  `warden` = every floor's boss but the last, `boss` = the last's, hazard weights, puzzle kinds; every wall/floor/pillar/
  growth block must be solid and opaque, checked on load: no leaves or ice, which let the sky and wind in); room templates in
  `assets/data/rooms.ron` (kind Start/Fight/Trap/Puzzle/Ambush/Treasure/Secret/Rest/Shop/Boss, size, pillars, pits,
  hazards, foes, waves, elite chance, min floor, themes). `worldgen::delve` (pure): `floor(&Delves, &FloorPlan)` lays out
  one floor per run on a 36-block grid in the pocket (`POCKET`, x 7000, z -7000, +-1600, y 780; kept near the origin so f32 precision holds; 9-16 rooms, halves up to 15): start room (`way_out` in its west wall),
  the boss room (furthest dead end, one corridor in; `stair` out of its own wall unless last, behind `stair_seal`, which the
  boss's `floor_key` opens; `exit`, and on a story dungeon's last floor `passage`, open when the boss falls),
  a puzzle room (`Puzzle`: Plates / Levers / Timed, gate + vault + chest), rest room (campfire), trap rooms and trapped
  corridors, treasure (chest + trap or elite), maybe a shop (`shop` spot). Dead ends get rooms that never lock, so fight
  rooms and ambushes always have a way on (no secret rooms or cracked walls any more). Room shapes: walled-in corners
  (`solids`) and stepped vaulted ceilings; `hangings` (iron chains, `iron_chain` model blocks; stone drips near walls);
  `sconces` (block `sconce`, drawn by `torches::sconce_model`) on room walls (corridors are dark: bring a torch); rooms
  sealed together in `sections` on floor 2+; `Room.reward` Coin/Boon/Heal/Elite on fight rooms. `generate_pocket` draws it
  in the theme. `world::PocketFloor` makes chunk generation use it there; pocket chunks are never saved
  (`World::forget_pocket`); no height cold or thin air, no creatures or critters there.
  Game side: `game::dungeon` (`Nearby` gates) and `dungeon::spirit` (the spirit form, cast by the vision (`act: Vision`): the
  5.6 s cinematic; a spirit that falls wakes at the stones with its body's health back;
  walking 14+ blocks from the stones ends the form). Nobody walks into a dungeon: `delve::warp` follows the vision's cast: the view stretches and rolls, light streaks rush out and melt into a glowing white screen, the run's
  floor is built, the white holds until the ground round you is loaded and drawn (`World::drawn_around`; the warp marks the player ready), then cutscene `D_enter` (cutscenes.ron) drops you from near the start room's ceiling and looks round it
  (start rooms are big now: rooms.ron `start` half 10-12, height 10-12); the place notice shows after. `game::delve`: the warp starts a run
  (`delve::rules`: `Delve { runs, dungeons: id -> Remembered { cleared, done }, urns }` saved to `delve.ron`; a run starts
  on the first floor whose boss is still up; cleared dungeons start at floor 1 and their last boss and prize never return).
  `Below` holds the run, the floor and `edits` (block changes on the floor, put back whenever a pocket chunk is built
  again: slabs, opened gates, the opened stair, fallen floor). Foes spawn per room and wave as you come near
  (`kind_for`: theme foes by role, boss by `boss_for`; tags `delve::tag(room, wave, boss)`). `delve::locks`: fight rooms,
  ambushes and the boss arena drop `dungeon_slab`s in their doorways (or the whole section's) until every wave is down;
  the shut doors glow, a foe counter shows at the top; `RoomCleared` gives the reward. Boss falls: the exit and passage
  open, it drops `floor_key` (an item, every floor but the last; `delve::open_stair` takes it at the stair's seal; gone
  when you leave the floor, `forget_keys`), loot, waypoints (cleared marker, next story dungeon), the
  first full clear of a story dungeon drops its urn (`claim_urn`: 1 carpentry, 2 gear, 3 hearth, 4 vehicle). Ways: start
  room, `exit` or `passage` back to the stones with your loot, `stair` down.
  Floors stack: `delve::floors` builds each under the one before (`Floor.descent`); the stair is a passage to the next cell
  and a stairwell winding down round a stone core (`WELL`, 34-41 blocks, sconces) whose foot opens south into the next
  floor's start room. `PocketFloor` holds every floor of the run (`generate_pocket` takes them all; open space wins where
  two meet), so you walk down; reaching the foot (`Floor.stair`) makes the next floor current (`Travel::descend`, no teleport). Falling
  below loses what you picked up or put on during the run (`lost_on_death`). Rest room campfire heals within 4.5 blocks.
  `delve::hazards`: swinging blades, dart launchers (poison drains blood), fire jets, oil that burns and spreads,
  collapsing cracked floor, pits (holes with a step out; half are 4x4 shafts `DEEP_PIT` 13 deep, a heavy fall, with steps
  winding up their sides); they hurt foes too. No spikes or barrels (Ethan: off-style). Down a dungeon: dark grey fog
  close in (`sky::DUNGEON_FOG`), low ambient (`DUNGEON_AMBIENT`), drips and far growls (`delve::ambience`, sounds
  `drip_*`, `growl_*`), footsteps echo (`step_echo_*`); M shows the floor only as far as you've explored it (`delve::chart`). `delve::puzzle`: plates + pushable stones (lean or kick), levers +
  lamps (right click), timed gate. `delve::boons` + `assets/data/boons.ron`: rewards for cleared fight rooms (coin, boon,
  heal, elite's hoard; no floating marks), boons stack until you leave (Might, Ward, Fleet, Mend, Thirst, Fortune; read by
  `interact`, `survival::take_hits`, `survival::set_body`), Tallow the peddler in shop rooms (trades.ron `shop`, old coin, shop menu).
  Chests on a floor roll loot.ron `dungeon_prize/treasure/puzzle/secret`. Brindlespheimer stands at his mossy stones
  (`cast::keep_brindlespheimer`) and explains the rules on first talk (dialogue node `rules`, also in C03). Prisoners: Messler on the Rotting Gate's astral islands, Liora on
  the Flooded Crypt's (`astral`). Every way back (exit, passage, falling, the circle of lights) wakes you at the stones
  (`delve::wake_spot`), never at a gate. Story beat `Dungeon(n)` = story dungeon n cleared; Orrin and the
  star urn appear on the castle tower only after the vault is cleared. Screenshots: `BLOCKGAME_GATE=1` starts facing the
  Rotting Gate, `BLOCKGAME_DELVE=n[:floor]` starts a run in story dungeon n, `BLOCKGAME_SPIRIT=cast` runs the cinematic,
  `=1` starts as a spirit.
- Dungeon look and light: down a dungeon (`delve::in_dungeon`) `sky::update_sky` turns the sun off and holds the ambient
  at `sky::DUNGEON_AMBIENT` with dark haze, and `atmosphere` uses the plain grade with no mist, so the hour and weather
  don't show. Spirit-form arms are solid glowing blue (blended ones flickered). First-person look sway smooths the mouse's
  turn rate first (`pov::smooth_turn`), so uneven mouse input doesn't shake the hands.
- Chests: block `chest` is `model: chest` (box + lid). `chest_lid`: right click (`ReachChest` from `interact`) swaps it to
  `chest_open` (box only) and swings a lid model up on the side away from you while your right hand pushes it
  (`ChestOpen.grip`, used by `hands::pose_hands`) and the camera leans in; at `OPEN_AT` it sends `OpenChest`; closing the
  inventory lets the lid fall and puts `chest` back.
- Phased bosses: `combat::boss`. foes.ron kinds with `boss: Some((phases, attacks))` (all wardens and last bosses:
  `bog_warden`, `spore_matron`, `gloam_stalker`, `rotting_king`, `drowned_abbess`, `root_mother`, `pit_foreman`,
  `frost_regent`, scale 1.2-2.0 with their own extras): new phase at 66% and 33% (a roar, attacks come faster), 3-4 named
  attacks each (Slam ring, Volley fan of bolts, Charge, Summon adds), each with a warning; a boss bar (name, health, attack
  coming) at the top while one that has seen you is near.
- Player body and third person: `game::avatar` builds your body with `npc::body::build` (the NPC rig; looks in
  `assets/data/player.ron`, also used for the first-person arm) and moves it with `npc::body::drive` (shared with NPCs).
  P toggles `camera::View` third person: the camera is pulled back 4 blocks (less if a wall is in the way) only for
  drawing (`PostUpdate`), and put back at the eyes in `PreUpdate`, so aiming and every other system still use the eyes.
  Off at benches and in talks (`Menus.still`). The body's right fist (`Rig.hands`) carries a `hands::Held`, so it holds
  what you hold. Swings: `swing::Swing::limbs` gives the body's arms on the same keys as the first-person `pose`
  (axe = flat horizontal swing with a bite and hold; pick = high overhead, straight down). `BLOCKGAME_VIEW=third` for screenshots.
  Movement feel: the walk cycle advances by distance over `motion::stride(pace)` (about two unhurried strides a second
  at walking speed) and goes on top of the sprung stance unfiltered; no up-and-down bob (Ethan found it too much); hips
  sway sideways over the planted foot (`Pose.shift`), the chest's twist lags the hips (`Rig.chest` springs), arms
  and forearms trail the legs; the body turns Minecraft-style while moving
  (`motion::moving_facing`: toward the way you go, at most 75° from the head, forwards when backing up; standing it
  turns once the head is 50° off) and leans into speeding up, stopping and turns (`Drive.sway`, from `avatar`).
- Combat: `game::combat`. Swords (`swing: Slash` in items.ron: `iron_sword`, `steel_sword`, `spirit_sword`, made at
  the iron anvil) cut on left click and never mine: the cut lands at `Swing::contact` as `interact::Swung`, hitting every
  foe in a 55° sweep within `SWORD_REACH` (and the creature you aim at). Hold right click to block (`combat::Guard`,
  `swing::guard_pose` / `Limbs::guard`); a block raised under `ai::PARRY_WINDOW` before a cut lands parries it (the foe
  reels). Q kicks (see Combat core below). Foes: kinds in `assets/data/foes.ron`
  (NPC rig looks, weapon item held via `hands::Held::holding`, damage, reach, swing time, sight/forget/leash, style:
  aggression, caution, guard, poise). Pure mind in `combat::ai` (`Brain`: Idle, Return, Approach, Circle, Press, Attack,
  Recover, Guard, Backoff, Stagger; at most `PRESSERS` press you at once, the rest circle; gives up past `forget` or
  `leash` from home and walks back; guards when it sees your cut coming, guard breaks after `poise` blocks; hits
  interrupt its swing; fury when hurt). Pure A* in `combat::path` (steps up one block, drops up to 3, no corner cutting,
  budgeted; goes as near as it can when there's no way). Ghosts (`ghost: true`): own materials made blue and see-through,
  shimmering per part, a faint light, `BurstKind::Wisp` particles trailing (and a burst on death). Sound `clash`.
  Dev keys: Ctrl+Shift+J (Cmd on a Mac) spawns a Hollow Warden, Ctrl+Shift+H a Fen Shade, 6 blocks ahead; either gives
  you an iron sword on the hotbar if you have no sword. Foes don't despawn. Poise is a hidden meter: a blocked blow barely moves a foe and wears one
  point; only when it runs out (at least `ai::MIN_POISE` 3 blocks, more if foes.ron `poise` is higher) is the guard broken and
  the foe knocked back; it refills after `POISE_REST` at `POISE_REGEN`. Walking foes never step off a drop of more than
  `path::MAX_DROP` (3) blocks (`path::sheer`; knockbacks still can push them off). Foes in a fight keep `ai::SPREAD` apart,
  stepping round you rather than away (`ai::spread`), and each circles on its own ring.
- Combat core (plan step 1, Claude Doc "Block Game: Combat and Dungeon Plan"): fighting wears the existing Fatigue bar
  (`combat::stamina`, pure rules on `Health`; no separate stamina bar): light cut 2, heavy 4, kick 3, a blocked cut 3, never
  below `stamina::FLOOR` (55, where sprinting stops too); at the floor cuts, kicks and guard still work (the old "winded" lockout is gone, Ethan found it read as a bug), but a block
  breaks and the cut lands; badly hurt (a mortal layer) it costs nothing more. Swords (`interact::sword`): tap = light cut on release, three chain into a combo (`interact::combo_cut`:
  `Slash`, `SlashBack`, then a 1.25x `Slash`) if clicked within `COMBO_WINDOW` (0.45 s) of the last; hold past `TAP`
  (0.22 s) to charge a heavy cut (`Swing::Heavy`, arm held at `swing::charge_pose`), released for `heavy_mult` (1.6-2.4x)
  over `CHARGE` (0.7 s); a heavy cut (`Swung.heavy`) breaks a raised guard outright (`ai::Brain::struck`). No dodge (Ethan's
  call). A parry (guard raised under `ai::PARRY_WINDOW`) costs nothing and sends `feel::SlowMo` (game at 0.3x for 0.6 real s,
  easing back). Blows on a foe that hasn't noticed you do `ai::BACKSTAB` (3x). `combat::kick` (Q, replaced the shove):
  the nearest foe within 2.6 blocks in a 50° arc is booted back (4 damage, staggered, guard broken); hitting a wall within
  `SLAM_WINDOW` slams it (8 more, longer stagger). First person shows a shin and boot (`LegView`); third person kicks the
  body's right leg (`Drive::kick`, `kick::leg_body`).
- Strapped shields and swing weight: shields sit on the outside of the left forearm, not in the fist
  (`combat::shield::{body_strap, view_strap}`, pure, tested; `hands::strap_shields` for your arms, `hold_shields` for foes):
  face out at your side when down, rolled a quarter turn round the forearm to face the front when raised. A cut that only
  meets raised guards bounces off (`HandAnim::rebound`, `swing::recoil_pose`/`recoil_limbs`, `RECOIL_TIME`); nothing swings
  until it settles. `game::swing_trail`: a pale additive ribbon behind the blade while a cut is under way (camera space in
  first person). You move at `player::ATTACK_SLOW` (half) while cutting or recoiling, after a short step in (`Swing::step`:
  slashes 0.35, heavy moves 0.7, `interact::LUNGE_TIME`). Camera: `Swing::nudge` turns the view a little the way the blade
  goes when a cut lands (`feel::Kick.yaw`), impacts from `feel::SHAKE_FROM` shake it briefly (`Kick.jolt`).
- Player stagger: `combat::stagger`. Cutting into a foe's raised guard too often staggers you: `hits_to_stagger` (a sword
  guard takes 4 of your hits, a shield fewer the better it is, from items.ron `shield.cost`: iron 2, wood/hide 3), counted per
  foe (`Foe.blocks`, forgotten after `FORGET` 3 s, reset by a blow that gets through). Anything can write
  `stagger::Staggered { strength }` (0..1; the gorilla's ground pound): the view is thrown back and reels, eyes dip, both
  arms fly up (`view`, `arms`), and for `LOCK` of it no cuts, kicks or guard, walking at `STAGGER_SLOW`. No damage or launch.
- Foe guard: guarding foes drop into a fighting stance (`Drive.brace`, `motion::brace`: lead leg forward, knees bent, hips
  lowered, both feet down; sword side leads, shield side behind a shield) and a sword guard brings the free fist up
  (`Limbs::foe_guard`). Heavy cuts no longer glow red (only their slower wind-up shows them). Eyes are wide, low
  rectangles (`body::EYE`, `EYE_IRIS`, `EYE_PUPIL`, `LID`).
- Dungeon foes in foes.ron: `sporecaster` (ranged: `ranged: Some((speed, color))` shoots bolts a raised guard blocks),
  `rot_brute` (slow, heavy), `mire_skitter` (fast).
- Boss urns and the cast (Legacy prompts 8-9): story dungeons' last bosses drop the urns (see Dungeons); the ancestral
  urn no longer gives those four. Foes below roll loot.ron `rotting`, bosses `rotting_warden` (`Loot::roll`): dungeon-only `mold_bloom`
  (tier 2 urn steps need 3), `deepstone_shard` and `warden_sigil` (tier 3 steps need 4 + 1). The cast in npcs.ron and
  dialogue.ron: Bram Holloway, Gilm, Wren Calloway, Liora Vance, Messler, Orrin Vale, Brindlespheimer. NPC looks have
  `scale` (Gilm 0.55 = one block tall), `extras` (boxes on Head/Torso/Hips: caps, ears, hats, robes) and
  `blank` (no expression). Kinds with `urn: Some(..)` move in by that urn (`npc::homes`, see NPC homes below; flag `recruited`). `npc::people` saves every
  NPC but those with a post to `people.ron` (order, flags, place). Nothing places the cast in the world yet: Ctrl+Shift+N
  spawns the next kind each press; `BLOCKGAME_NPC=3 BLOCKGAME_NPC_KIND=gilm` for screenshots.
- Landmarks and cast services (Legacy prompts 10-12): `worldgen::landmarks` (pure, once per world): Sporrow, a village of
  giant mushroom houses (`mushroom_stem`/`mushroom_cap` blocks) 60-110 blocks from the Rotting Gate, a `Village`
  (so `villages_in` and warding include it; empty, no villagers); Gilm's stone hut with a forge just outside it (`gilm_forge`); the castle
  (`castle`): a walled court on a plinth on the highest level-enough mountain ground, a 7x7 tower 20 high with a stair round
  the inside coming out on the roof. Positions are logged at startup. `game::cast`: Brindlespheimer stands at his stones
  (`STONES_POST`, not saved); Gilm (at his hut) and Orrin (on the tower roof) are placed once per world, the Star Urn is set
  on the tower once (`urns.placed["star"]`; the ancestral urn no longer gives it); `cast.ron` remembers what was placed.
  `cast::services` (`assets/data/services.ron`, `trades.ron`): dialogue replies with `service:` are done between picking and
  the next node (`npc::talk::{TalkInput, TalkRun}`, `Talk::take_service`/`go_to`, `{key}` vars, `Talk.extra` flags):
  Orrin `weather` (WeatherState next/until), Messler `feed` (teaches the next `messler_teaches` recipe: `Urns.taught`, merged
  into the learned set) and remarks on `board::Cooked` (made/failed/burnt), Gilm and Liora `commission:<n>` (Gilm only what
  you can't make yet: `knows:<item>`), Wren and Tallow `shop`: the talk closes and `cast::shop` opens a shop menu (one row per ware: picture, price in red/green with how many you have, Buy; Wren today's `stock`, Tallow all of trades.ron `shop`; Esc closes). `cast::wren`: on even days Wren lands a small
  flying machine by the vehicle urn and stays (`WREN_POST`, not saved); the next day she flies off.
- Voice lines, cutscenes, encounters (Legacy prompts 13-15): `assets/data/lines.ron` holds every voiced line (id, speaker,
  text, `trigger` for barks, `direction`); dialogue.ron `say` lists line ids. `game::lines`: a line plays
  `assets/voice/<id>.ogg` if it exists, else the `npc::voice` babble; the subtitle always shows. `lines::Bark { speaker,
  trigger, at }` says a random bark (Messler's cooking remarks use it). `game::cutscene` (`assets/data/cutscenes.ron`; pure
  runner and triggers in `cutscene::script`): triggers Near (NPC + line of sight), Area (place: camp, gate, sporrow, castle,
  forge), Cleared (encounter), Boss (story dungeon n cleared), Made (bench item, `board::Crafted`), Placed (block), TimeAfter (flag + hours);
  actors are NPC dialogue keys, brought in (spawned, placed or walked to their mark via `Npc.cue`/`face`; any cue walk that gets no nearer for `npc::CUE_STUCK` (2 s) puts the NPC on its mark, `npc::CueStall`) before the steps:
  Say, Camera, CameraMove, Walk, Face, Wait, Fade, Encounter, Flag, Clue, Give, Swap, Place. An NPC that speaks in a cutscene counts as met (its next talk opens on `again`). Eye contact: NPCs look at your head, never the camera; `cutscene::gazes` fills `npc::body::LookAt` so actors look at the speaker and the speaker at whoever spoke before; dialogue cameras follow a face with drag (`talk::drag`, `FRAME_DRAG` 0.55 s). Draws through the talk's bars
  (`Talk.scene`), locks input, hides the HUD, world keeps running; click ends a line, hold Esc skips (lasting steps still
  apply). Once per world: `Story { flags, clues, played, made, placed }` saved to `story.ron`. Authored: C03 (near Brindlespheimer), C15 (airship made; Wren and Liora). `game::encounter` (`assets/data/encounters.ron`,
  pure rules in `encounter::rules`): foes + counts, `from` Around(r) / Place(name, r) / Airship(r) (a red drop ship comes
  down, they drop), `then` flag / cutscene. Started by a cutscene's Encounter step or `StartEncounter`; dying resets it
  (foes go, all return when you're back within 48 blocks); the one running saves to `encounter.ron` and starts over on load.
  Screenshots: `BLOCKGAME_CUTSCENE=C03`, `BLOCKGAME_ENCOUNTER=bog_ambush`.
- Story beats, journal, the raid (Legacy prompts 16-17): `game::story` (`assets/data/story.ron`; pure rules in
  `story::beats`): a beat lists conditions (NewWorld, Day, Hours, AtCamp, Urn, Step, Dungeon, Met, Recruited, Flag, Played,
  DayAfter(`flag:`/`played:`/`step:` key, dates in `Story.when`), Near, Area, Made, Placed) and starts one cutscene; it fires
  once (when that cutscene has played). C01-C16 are all wired (C06b and C08b are the second halves of C06 and C08).
  `cutscene::Story` also keeps `met`, `when`, clues in order found, and `edits` (Swap/Place steps wait there until their
  area is loaded: `apply_edits`). New cutscene steps `Follow(actor)` and `Remove(actor)`. Cutscene start requests queue
  while one plays (`Playing::busy`). `cutscene::Places` (camp = bedroll, else the ancestral urn; gate, sporrow, castle,
  forge) is shared with encounters (`Place(name, r)` now spawns at the place). Prisoners (see Dungeons; `story::PRISON_POST`, gone with the visit) until C08/C09 set `liora_found`/
  `messler_found` and they follow you. Flags from the game: `fed_messler` (Messler's feed service), `used_telescope`.
  J opens the journal (clue texts in story.ron `clues`; `BLOCKGAME_JOURNAL=1`). New NPC kinds `sporrow_elder` and `aunt`. The raid: C11 (night after C10, at camp) ends in encounter `raid_camp`
  (5 `court_soldier`s from an airship: rifle bolts at range, a cut within `close`, the new foes.ron field), then C12
  removes Bram, places a `grave` block at camp and swaps Sporrow's mushroom blocks for `burnt_stem`/`burnt_cap`.
- The Far Reach (the ending's island): `worldgen::floating::Far` (`WorldGen::far`, `Land::Far`), a floating island a quarter
  the main island's area (`FAR_RADIUS` 1000), its middle `FAR_FROM_SPAWN` (4400) from spawn along one of the two diagonals
  clear of the dungeon pocket and the astral region; top based at y 40, ~260 deep, no water; outer islands keep clear of it.
  Only an airship gets there. Four biomes, one per quarter (`far_quarters`, pure: angle from north with wandering, blended
  borders): biomes.ron `region: far` with `quadrant: Some(north|east|south|west)` (all four required) and optional
  `rock: Some("..")` (rock under the surface layers). North Lanternwood (rolling hills, `duskmoss`, `TreeKind::Lantern`:
  leaning `lanternwood_log`, flat violet crown, glowing `lantern_pod`s), east Bone Steppe (flat, `chalk_soil`/`chalk`,
  `TreeKind::Bone`: rib cages of `bone_block`, tusks), south Ember Wastes (stepped mesas, `ash_soil`/`cinder` over
  `basalt`, `TreeKind::Basalt` column clusters, `ember_vent`s glow), west Sky Reef (tiered shelves, `shell_sand` over
  `reefstone`, `TreeKind::Coral` with glowing `coral_tip`s, reef mounds). Glow is block light (`light` in blocks.ron).
  Tiles appended in `gen_placeholder_art.py` after the ores. No creatures of its own yet.
  The aunt's home (`landmarks::AuntIsland`, still named so) is in the Lanternwood, `AUNT_OUT` (0.42 of the radius) north of
  the middle: a 7x7 stone cottage with a plank roof, a hearth (torch) under a chimney on the back wall, a stone path to a
  broken arch, door facing the main island; drawn by `structures::place` (`draw_aunt_home`), no trees round it.
  `game::cast` places the aunt outside her door once (`cast.ron` key `aunt_far`; an aunt from an older world's sky island is
  removed then). Waystones there say "The Far Reach".
- Crew (Legacy ending): C15 (airship made) ends with Wren and Liora joining your crew (cutscene step `Crew(actor)`: order
  Follow, npc flag `npc::homes::CREW`). Crew follow you everywhere and never head home (`join`, `move_in`, `keep_home`,
  `arrive` skip them). "Wait here for me." has them stand; "Come with me." (needs `crew`) brings them back. Boarding:
  `airship::crew` stands every following crew member on deck at `CREW_SPOTS` while you're at the helm or on deck
  (`Npc.riding`: no walking or gravity of its own, carried with the ship), and steps them off beside you
  (`crew_step_off`) when you leave the ship.
- Inventory redesign: `inventory::ui` is one window with folder tabs (Items, Equipment, Stats, Abilities, Journal; submodules
  `ui/equipment.rs`, `ui/stats.rs`, `ui/abilities.rs`); `InvScreen { open, tab }` says which is up. Items: the pockets
  grid with the weapon and hand slots over it, the 1-9 hotbar under it (drop an item on a key to put it there, click a key
  to take it in the right hand, right click clears; `Hover::Hotbar`), side panel Crafting / Chest. Equipment: a live picture of you
  (`inventory::preview`: a second `npc::body` rig on render layer 3 filmed into `PreviewImage`; idles, looks towards the
  cursor, drag turns it, shrugs when gear changes) with armor slots left, clothes (and the Back/bag slot) right, weapon and
  hands under it, and a strip of carried gear. `preview::Dressed` bodies (the picture and your third-person body) wear a
  box per worn piece in the colour of its sprite. Stats: cards with bars (health, body, gear, temperature, progress, skill
  totals). Abilities: spell cards, and the skill tree drawn over `ui::TreeArea` (`progress::ui` follows the tab; K opens
  the inventory on this tab; the tree no longer has its own screen). Hands: `Inventory.left` is a real left-hand slot (any
  stack, out of the pockets, saved in inventory.ron); `Inventory.weapon` holds one `Item::is_weapon` (tool with no mining
  speeds); `interact::Hands { right, drawn }`: R (`interact::DRAW_KEY`) draws the weapon into the right hand, R or 1-9
  puts it away. Drawing and putting away are animated (`interact::Sheath`, `swing::draw_pose`/`draw_limbs`, `DRAW_TIME`
  0.55 s): the hand reaches to the left hip (or over the shoulder for `swing::Stow::Back` weapons, 4+ cells tall) and the
  weapon changes hands at `DRAW_SWAP`; clicks wait until it's done. Put away, your body wears it there (`hands::Held::stowed`). `interact::OffHand` mirrors the left hand; right click uses the right item if it has a right-click use,
  else the left (`interact::right_click_hand`: place, eat); a torch in either hand lights and warms (`holding_torch`).
  Both first-person arms exist (`hands`); the left shows only while holding something. Look: new sprites in ui.png
  (`tab`, `tab_active`, `tab_hover`, `slot_glow`, `card`, `plinth`, `sil_*` empty-slot silhouettes, `icon_bag/figure/star/sword`;
  the sheet is now 256x192), slots that take what you hold glow and others dim, drag and drop, window scales in, tabs
  slide, slots lift and settle (`ui::animate`), UI sounds `ui_*` (`gen_placeholder_sounds.py --only ui_`).
  Screenshots: `BLOCKGAME_INVENTORY=items|equipment|stats|abilities`, `BLOCKGAME_SKILLTREE=1` (= abilities),
  `BLOCKGAME_DRAWN=1` starts with the weapon drawn.
  Journal tab: J opens the inventory on it (J again closes); `story` draws the journal book over `ui::JournalArea`
  (like the skill tree over `TreeArea`); `BLOCKGAME_JOURNAL=1|all` opens it for screenshots.
- Biome regions: biomes.ron `region: main|outer|sky|air` (default main). Outer islands pick from `outer` biomes
  (main ones if none), each sky island gets one `sky` biome from the climate under its centre
  (`WorldGen::island_biome`), and open air (void columns, or 40+ blocks over the land above `SKY_MIN - 40`) uses an
  `air` biome (`open_sky`) in `biome_at`. `guaranteed: Some((radius, near, far))` places a biome once per world on the
  main island (`WorldGen::zones`, logged at startup), never by climate: `fungal_growth` (giant mushrooms,
  `TreeKind::Mushroom`), 350-1100 blocks from spawn, radius 170.
- Crystal Grove (`crystal_grove` in biomes.ron, guaranteed once on the main island 450-1300 blocks from spawn, radius 150):
  `glimmer_moss` ground, silverwood trees (`TreeKind::Silverwood`: white trunk bent two thirds up, teal dome with
  weeping strands; `silverwood_log`/`_leaves`, lying `_x`/`_z`), crystal spires (`star_crystal`; the biome's `bushes`
  draw spires for silverwood, `trees::crystal_spire`), `moonpetal` and `crystal_shard` plants. Star crystal, shards and
  moonpetals glow: voxel material uniform 107 `z..=w` is their tile range (keep those three tiles next to each other),
  faint by day (`MAGIC_DAY_GLOW`), full at night; `glowcaps` lights crystals violet at night.
- Biome round 2: titles are plain names (Swamp, Oak Forest, Meadow, Desert, Pine Forest, Beach, Rocky Highlands,
  Snowy Mountains, Ocean, Sky Islands, Redwood Forest, Mushroom Forest, Open Sky); internal names unchanged. Biomes no
  longer change felt temperature: `weather::BASE_TEMPERATURE` (0.3 = 9 °C) everywhere, plus season, height, sun, weather
  (biome temperature/humidity only place biomes; snow now comes from season and weather alone). Fuller crowns (oak, pine,
  swamp), `bushes` in biomes.ron (leaf mounds from `trees::draw_bush`), plant patches never fully empty, new plant blocks
  `shrub`, `dry_brush`, `brown_mushroom`, `glowcap` in every biome's list. Redwood Forest (`TreeKind::Redwood`: 2x2 trunk
  30-43 tall, buttress roots, deep cone; `redwood_log`/`redwood_leaves`; `trees::REACH` 7, `TALLEST` 48). Mushroom Forest
  ground is `spore_soil`; glowcaps glow at night (voxel material uniform 107 `glow`: layer + strength from `sky::night_glow`;
  emissive in voxel.wesl with alpha 0 so the camera exposure doesn't dim it).
- Villages and villagers removed (Ethan's ask): no stilt villages, no `villager`/`mushroom_folk` creatures,
  no `Temper::Villager`, no `UseCreature`. Sporrow's houses stay for the story (C11/C12), empty.
- Saving what's in the world: `save::{read_ron, write_ron, screenshot_run}`. Items on the ground (`ground_items.ron`, with
  their age), wild creatures and when barrows woke (`creatures.ron`; not villagers or critters), foes (`foes.ron`; not
  tagged encounter/Rotting Gate foes or a dungeon run's foes, which start over), spirit form (`spirit.ron`: dungeon id and
  the body's waiting health; the run's rooms refill), and what posted NPCs (Brindlespheimer, Wren) remember
  of your talks (`posts.ron`, by `Npc.post`, given back when they appear).
- Shelter and campfire: `survival::shelter` (pure). `survival::find_cover` checks once a second: a wall block over your
  head = `Cover::Roof` (half the weather's chill kept off), and if `station::room_at` finds a closed room where you stand,
  `Cover::Room` (all the weather's chill and 60% of the night's cold). Shows as "Shelter" in the temperature breakdown.
  Campfire: block `campfire` (`shape: torch`, so `torches` tracks it: `Torches::fires()` gives `Fire::Torch|Campfire`;
  drawn as a stone ring, crossed sticks, a big flame and a brighter light), made on the camp mat (4 small rocks + 4 sticks);
  warms up to +24 °C close by, fading out at 10 blocks (`CAMPFIRE_MAX` 28 all told).
- Map and waypoints: `game::map`. M opens a top-down map 2048 blocks across (`map::paint`, pure, on the
  `AsyncComputeTaskPool`; biome colour shaded by height, blue water, dark void), repainted when opened over 512 blocks
  from where it was painted. Red mark = you, gold = waypoints. On the map: click adds a waypoint, Space marks where you
  stand, right click removes one (on Bram's map a click on a dungeon's X marks it). A compass bar (`map::compass`, under the
  weather dial) shows N/NE/E... and ticks for 90° either side of where you look, plus an icon and distance for every marker
  ahead: `map::Icon` Pin (gold, yours), Dungeon (red), Guide (cyan, the guide's marks), Region (green, journey).
  Saved to `waypoints.ron`. `BLOCKGAME_MAP=1` opens it for screenshots.
- Farming: `game::farming` + `assets/data/crops.ron` (stages = plant blocks, `days` per stage, `wet` speed-up with water
  within 4 blocks). Seeds are block items for stage 0 (`barley_seeds` from tall grass, `tuber_eye` from ferns); `interact`
  only lets `shape: plant` blocks go on soil. `Fields` (saved to `crops.ron`) remembers each sown crop; every 2 s loaded
  crops are set to the stage they've reached. Ripe barley drops `barley` (3 make `bread` in the cooking pot), ripe tubers
  `mire_tuber` (food). Tiles `barley_0..2`, `tuber_0..2` in `gen_placeholder_art.py`.
- Music and thunder: `sound::music` plays one track now and then (sounds.ron `music`: `day`/`night` lists by
  `brain::spirit_hours`, `gap` seconds of quiet between, `first` before the first), scaled by the new Music setting.
  Placeholder tracks `music_day_0/1`, `music_night_0` from `gen_placeholder_sounds.py --only music_`. Thunder follows each
  lightning flash after 0.3-7 s (`thunder_delay`), quieter and deeper the later it comes. Voice lines still need recordings
  (`assets/voice/<line id>.ogg`; `lines` plays them when present).
- Guns: `combat::guns`. Items with `gun: (damage, range, reload, ammo)` in items.ron (`Item::gun`; they are
  weapon-slot tools) fire on left click from the right hand: one `ammo` (`iron_shot`, 8 from 1 raw iron + 1 coal at the
  gunsmith bench) per shot, `reload` seconds between, a straight shot from the eyes (`ray_hits_body`) hitting the nearest
  foe or creature before any solid block. Sound `gunshot`, smoke at the muzzle, chips where it hits a wall. `interact`
  never mines or strikes with a gun.
- Furniture and doors: `voxel::Shape::Model` blocks with `model: chair|table|door|door_open` are meshed as a few
  boxes into the chunk's detail mesh (`chunk_mesh::model_boxes`, textured with the block's side tile); facing comes from
  wall blocks beside them (a door spans the gap between two walls; a chair's back goes against a wall). They collide as a
  whole block if `solid`; `is_wall` counts solid models, so a shut door closes a room. Right click a door to swap
  `wooden_door` <-> `wooden_door_open` (`interact::door_swap`), with the doors stacked above and below it; it won't shut
  on you.
- Away camps and twigs: hold a `portable_bedroll` or `portable_tent` and right click the ground to lay it out on a clear
  2x2 patch (`camp::Away`, `Camp.away`, one at a time, saved in player.ron); right click it to sleep there (no home-bed extras; a
  tent wakes you warm); inside a pitched tent `find_cover` gives `Cover::Room`; crouch + empty hand right click packs it
  up. Home camp and respawn don't move. Snapped twigs grow back after `farming::regrow::REGROW_DAYS` (2) game days if the
  cell is empty and the trunk still stands (`twigs.ron`).
- Sky island chests: grid islands with radius >= `worldgen::islands::CHEST_RADIUS` (24) keep a chest at their middle
  (`WorldGen::island_chest`), filled from loot.ron `sky_island` the first time it's opened.
- The Tab crafting list holds only the bedroll; cordage, torches and ember herbs are made on the camp mat.
- Lighting: block-based (`voxel::light`, pure). Per chunk at mesh time, over the chunk plus 16 blocks each side
  (its 26 neighbours) and the `world::SKY_REACH` (3) chunks above them: sky light (15 straight down open columns,
  then spreading sideways and down, one level per step) and block light (`light` in blocks.ron: torch 14, campfire
  15). Opaque blocks and shut doors stop it (`BlockRegistry::light_tables`). `voxel::mesher::mesh_lit` bakes smooth
  corner light into `Quad.light` (faces merge only where it matches); `chunk_mesh` puts it in the vertex colour
  (r sky, g torch). `voxel.wesl`: sun and sky (ambient) scale with the sky level, Bevy point lights (held torch,
  Light spell) are kept apart (`point_lights`) so they still shine underground, torch light is added warm, and fog
  in sealed places goes dark (`apply_atmosphere_lit`). Edits remesh the chunks whose light changes
  (`World::set_block`). Placed torches have no point lights any more; they get a textured stick, a stacked flickering
  flame and fire particles (flame licks, embers, smoke; `torches::spawn_fire_particles`). Bodies built with
  `npc::body::build` (NPCs, foes, your third-person body; not ghosts or the inventory picture, `Rig.follows_light`) take
  the light at their head (`World::light_at`, from each chunk's half-resolution `Light::coarse` kept after meshing):
  `body::match_light` dims their colours and shine by the sky level and adds warm torch glow, eased. Creatures and the
  first-person arm still use Bevy's lights only.
- Moving and glowing lights use Bevy point lights (block light is for blocks): glowing creature boxes (`glow: true`,
  firefly lanterns) carry a small light that blinks with them; `game::glowcaps` moves a pool of 12 cool lights to the
  nearest glowcap patches at night (`World::find_blocks`); dropped torches, spore bolts, dungeon veils, and stations or
  the golem with glowing parts (`station::models::glow_light`: fire, crystal, spirit glass, brew, lit marks) light up too.
- Block textures: the terrain texture array has mipmaps (`blocks::mip_chain`: linear-light averages, cut-out tiles keep their
  coverage); `voxel.wesl` samples with `textureSampleGrad` from the unbroken quad UVs so levels don't jump at block edges, and
  picks a version and turn per block from `variants` in blocks.ron (`voxel::tiles::variant_table`, uniform 106). Variant tiles
  must sit at consecutive indices (`<tile>_2`, `<tile>_3`, ...).
- Books: `game::book` is the one book UI (leather cover, gilt corners, paper pages, page numbers, ribbon). `book::build`
  makes one (`BookLook`: 1 page or a 2-page spread, page size, wheel); the owner calls `Book::set_pages`, and when
  `Book::take_refill` is true fills `Book::shown()` (page entities + page numbers). Corner arrows, Left/Right (and the
  wheel if allowed) turn the page: the leaf folds over the spine (`turn_leaves`). `book::paginate` splits entries into
  pages by size. Used by the bench recipe book (`station::book`, one page) and the journal (J, a spread).
  Screenshots: `BLOCKGAME_BOOKTURN=0.5` turns the first open book and holds the leaf there; `BLOCKGAME_JOURNAL=all` shows every clue.
- Region goals: `game::journey` + `assets/data/journey.ron` (pure rules in `journey::rules`). Regions in order (swamp,
  forests, desert, snowy mountains, deep caves, sky islands), each with goals: Mine, Slay (`journey::CreatureSlain` from
  `creatures`), Make (`board::Crafted`), Reach (biome), Find (`progress.found` key prefix), Below (height), Sky. Goals of any
  region count whenever done; each gives XP once. Finishing a region moves the list on and sets a waypoint at the nearest
  ground of the next one (`journey::nearest`, on the `AsyncComputeTaskPool`; `target` in the data). The list shows beside the
  map (M, `map::GoalsSlot`). Saved to `journey.ron`.
- Opening and guide: C01 (cutscenes.ron) is the opening: you fly in on your airship (camera circling it), a court
  warship closes in (zoom), shoots you down, you fall in first person, black just before the ground, then you wake on
  your back (eyelids open, the view tips upright, you sit up) and Bram walks up and talks; it ends on flag `guide_on`.
  Cutscene camera steps (none of them wait; follow with `Wait`): `Cut`, `Orbit`, `Dive` (fall, speeding up), `Zoom`,
  `Shake`, `Roll`, `Flash`, `Lids`, `Sound`; cutscene-only airships in `cutscene::props` (`Ship`, `ShipTo`, `Fire`,
  `Unship`; your ship is `airship::build_model` with your body at the helm, the court ship `cast::wren::build_ship`);
  marks and targets can follow them (`Ship("ours")`, kept in `Places` as `ship:<name>`). `game::guide`
  (`assets/data/guide.ron`, pure rules in `guide::rules`): day one with Bram, one step at a time (sticks and stones,
  plant fiber, set up camp (weave the bedroll, lay it out), the camp mat (step id `bed`), rough axe, campfire, raw wood, block
  crafter, wood slats, sleep the first night (`Goal::Slept`), the Rotting Gate (`place: "gate"` waypoint, goal
  `Flag("met_brindlespheimer")`)), done = story flag `guide:<id>`; C01 ends with Bram handing you the Ancestral Urn and
  leaving until camp is up (then he waits by the urn; `npc::homes`), and some steps open with Bram walking over and
  saying it (cutscenes `G_fiber`, `G_camp`, `G_bed`, `G_sleep`; simple lines, no choices). The journal (J) lists the steps first; guide waypoints
  (`map::Waypoints::guide`, not saved, cyan) point at the nearest matching blocks in the loaded world.
  Bram stays after the opening (no C02 any more): `npc::homes::guiding` keeps him following you while the guide runs
  (`guide_on` and not `guide_done`), then he heads for the ancestral urn. Every guide step after the first has a Bram
  cutscene (`G_*`, played once no menu is open) telling you what's next; the campfire step's is `G_maptable`. Cutscene
  step `Stand(mark, target)` puts you on the ground at a mark; while the camera is away from your eyes your body shows
  facing the target and the first-person arms hide (`cutscene::Playing::staged`). `G_maptable` stands you across the
  table from Bram, films over your shoulder, then orbits the two of you once.
  Main quest after day one (same guide.ron; Bram stops walking with you once the `gate` step is done,
  `guide::rules::day_one`): free Messler in the Rotting Gate, back to camp where `M_maptable` has Messler tell you
  to build a house (at least 5 by 5 inside and 3 high, a door, a torch; materials "for later"), the carpentry bench,
  a wooden door, a torch, then `house` (`Goal::Home`). The journal shows only the step under way ("Main quest: ...",
  step n of N), then the clues; finished steps aren't listed.
  A proper home = a closed room at least `guide::rules::HOME_MIN` (5 x 3 high x 5) inside, with a door in its walls and a torch (any light) inside
  (`guide::home_missing`). Doors come from the carpentry bench (6 planks +
  2 sticks) and door frame.
- Early game (Ethan's flow): no house before the Carpentry Urn (Rotting Gate depth 1). Logs, standing or felled, drop
  `raw_wood` (2 each, drops.ron; recipes that took logs take raw wood). Ancestral urn step `block_crafter` (after the camp
  mat: 4 raw wood + 4 sticks) places the Block Crafter (`StationKind::BlockCrafter`, the carpentry bench's board): raw wood
  -> `wood_slats`, the first building block. Sleeping needs a campfire within `camp::FIRE_REACH` (6) or a closed room
  (`camp::warm_enough`). The first sleep sets story flag `slept`.
- Station textures: `station::skin`. Each `models::Mat` with a tile (`Mat::tile_name`) gets its tile from `stations.png`, cut into
  one repeating texture per material once loaded; boxes are meshed by `skin::box_mesh` with world-scale UVs (one tile per block,
  `TILES_PER_BLOCK`), so the pixel size matches the terrain whatever the box size. Glowing and liquid materials stay flat.
  Used by `place_stations` and the golem.
- Region clothes: `Wear` items can have `cooling` (°C off felt heat, never below comfortable; `vitals::clothed`) and `air`
  (share of missing air made up, best worn piece counts; `vitals::helped`). Sewing table: `linen_robe`, `sun_hat` (desert),
  `fur_boots` (peaks), `reed_breather` (deep caves and sky; Head slot, so it trades against a hood).
- Hit feel: `combat::feel`. Your blows that land (`feel::Impact`, strength 0..1 from `hit_foe`: blocked 0.25, hurt 0.55,
  guard break 0.8, kill 1.0; creature hits too; `Strike.yours` is false for the golem) stop the game briefly
  (`Time<Virtual>` at 4% speed for 0.03-0.1 real seconds) and nod the camera; `player::Damage` jolts it (`feel::Kick`, a
  spring added in `player::ride_camera`). Foes rock back when hit (`Foe.flinch`), and every hurting blow adds a low `hit` thud.
- Sky shrines: grid sky islands with radius >= `worldgen::islands::SHRINE_RADIUS` (40) keep a `sky_shrine` block (glows,
  can't be broken) `SHRINE_OFFSET` (5) blocks east of their chest. Right click (`shrine::UseShrine` from `interact`) gives
  +1 skill point and XP once per shrine (`shrine:x,y,z` in `Progress.found`). Tiles `sky_shrine`, `sky_shrine_top` are
  appended after the variant tiles in `gen_placeholder_art.py` so nothing moves.
- First-person feel: `game::pov` (`Pov`: eased `sprint`, `Spring`s for the hands' `drop` and look lag). Sprint widens
  the FOV by `pov::SPRINT_FOV` (8°, negative narrows; skipped while `Menus.still`), hands sink while falling, are knocked
  down on landing and spring back, hop on a jump, trail the mouse, and drop into a low tilted carry while sprinting
  (`hands::pose_hands`, eased out during swings, guard and eating). Landing also nods the view down (`ride_camera`).
- Urn grab: `station::grab`. Right click an urn with an empty hand: both first-person hands take its shoulders
  (`Grab.grips`, used by `hands::pose_hands`) and the camera leans over its mouth (`grab::lean_view`) over
  `REACH_SECONDS`; at `OPEN_AT` the tree opens from the mouth. Closing the tree lets go and leans back. The mouth is a
  quad with `MouthMaterial` (`assets/shaders/urn_mouth.wesl`): the same dark as the tree's background, worked out per
  screen pixel from the same clock (`grab::void_clock`), so the hole grows out of it seamlessly. `void_inside` and its
  helpers are copied between `urn_void.wesl` and `urn_mouth.wesl` and must stay the same.
- Extreme weather and gusts: weather.ron has an extreme version of each kind (`heatwave`, `heavy_overcast`, `downpour`,
  `tempest`, `thick_fog`, `deep_freeze`, `windstorm`), rare via small seasons.ron chances. `wind::Wind` gusts every
  `GUST_EVERY` (20-30 s, `gust_shape`); `Wind::gusting()`/`velocity()` include the gust. `game::wind_streaks`: gizmo line
  trails that ride the wind, more the harder it blows, none under a roof. Wind push on the player is small
  (`player::WIND_PUSH`, from 10 blocks/s, mostly during gusts).
- Snow cover and flowing water: `game::cover` (`assets/data/cover.ron`; pure rules in `cover::rules` and `cover::flow`). Every
  `every` seconds `columns` random columns within `radius` of you whose top is open to the sky get a look: snowfall (any
  season, whenever `Conditions.snowing`) adds a `snow_layer_1..8` (`voxel::Shape::Layer`, `level` eighths high; drifts to
  the lowest spot beside it first; layer 8 is solid). Plants and pebbles stay in the snow: layers with `fills_around: true`
  get a `snow_layer_<n>+<detail>` block per Plant/Pebble block, made by the registry after the listed ones
  (`BlockDef::inside`; meshed as the layer plus the detail; digging it leaves the detail; crops don't grow under it). Above
  freezing snow melts slowly, faster the warmer it is (`MELT_FULL`). Rain adds a level of water where walls hold it on two
  sides or more. Water flows (`cover::flow`, every `FLOW_EVERY` 0.15 s): `puddle_<n>` = n eighths, `water` = 8 (a source
  block); open all round (below and four sides air) gives its water out at once, else down first, then an eighth per pass
  to each side two lower or one it can fall from; total kept (except water falling out of the loaded world). A source
  block in a body of `flow::ENDLESS` (11)+ connected source blocks never runs low: it fills the cell below and gives an
  eighth to any side with less, staying full, so a pit dug by a river or the sea fills right up. Only cells next to a
  change move (`World::changed` from `set_block`, `cover::Flowing`). Water washes away plants and pebbles; puddles aren't
  held up (they run). Puddles stay while it rains; once it stops, water short of a full block dries a level at a time
  (`Flowing::shallow`, chance `dry` per second; not saved, older puddles dry through the column looks).
  Wading (`player::Wading`, feet cell when not swimming): puddles and water slow you by depth (`WADE_DRAG`), snow layers
  more (`SNOW_DRAG`); footsteps splash in water, crunch in thin snow, slosh from `deep_from` eighths (sounds.ron `wade`;
  `step_splash/snow/slosh_0..2`, `gen_placeholder_sounds.py --only step_splash step_snow step_slosh`).
  F9 dev menu, World tab: pick a season (`Seasons::next_start` jumps the day forward to its first day).
- Rainbows and lightning bolts: after rain or a storm gives way to drier weather, `Conditions.rainbow` rises with the change
  and fades 1-2.5 game hours later (`weather::rainbow_strength`); `sky.wesl` `rainbow` draws a main bow 40-42.5° and a faint
  second bow round the point opposite the sun (`sky::rainbow_centre`, kept from sinking far below the horizon so midday bows
  show), by day only. `game::lightning`: each strike (`Conditions.strikes`, distance `strike_far`, also used by the thunder)
  draws a forked bolt (`bolt_shape`, pure) from the low cloud deck to the ground, mostly ahead of you, as camera-facing
  additive ribbons that glow with the flash. Screenshots: `BLOCKGAME_RAINBOW=1`, `BLOCKGAME_BOLT=0.3` (holds a bolt that far off).
- Weather dial: `game::weather_dial` (UI shader `assets/shaders/weather_dial.wesl`) at the top middle, hung upside down and half off
  the top of the screen (the shader lays it out turned half round, pictures kept upright), so the pointer (now) shows at the bottom. Inner sky disc turns with
  the time of day (top = now, clockwise = later: sun at noon, moon with its phase at midnight, stars at night); the ring is a
  one-day forecast (`weather_dial::forecast`, worked out like `change_weather`), each weather's colour, pattern and picture
  from its numbers (`look`). Storm warning: `WARN_SECONDS` (60) before a `severe` weather (lightning, wind >= 12, chill <= -10,
  downpour) a red countdown line shows under the dial, the rim pulses red and Bram (within 40 blocks) barks `storm_coming`.
  The map's waypoint strip sits below it (`DIAL_SPACE`).
- Falling trees: `voxel::fell` (pure). Blocks have `tree: trunk|crown` and `axis: x|y|z` in blocks.ron (lying logs
  `log_x/z`, `swamp_log_x/z`, `redwood_log_x/z` have no `tree`, so they never fall again; the mesher turns bark along the
  grain, end tiles face along it; they drop the standing log). Breaking a trunk block runs `fell::topple`: each trunk
  (corner-joined trunk blocks) next to the cut that no longer rests on non-tree solid ground falls with its crown: crown
  blocks it reaches before any other standing trunk nearby does (one BFS from every trunk at once, `CROWN_REACH` 8; the
  stump counts as another tree). It turns a quarter turn toward the chopped wedge (`Mined.toward`; else away from the player, `fell::away`, along x or z), logs on their
  side; each landing column lifts its logs out of the ground until they fit and drops as far as they can (crown-only
  columns are never lifted); crown blocks that land in the way, or more than `CROWN_HEAP` (2) above the lowest block in
  their column, are gone. `chop::fell_trees` takes it out of the world and swings it over as one mesh
  (`chunk_mesh::loose`), then `land` places the blocks; nothing is meshed on the main thread (chunks remesh in the
  background, the falling mesh stays up to `LAND_WAIT` until they show). Crushed logs, and twigs/vines that lost their
  hold, drop as items (`Mined.felled` = true, which never fells anything itself).
- Wedge chopping: the registry makes `<log>_notch_<side>_<1..7>` blocks for every standing trunk block (`voxel::Notch`,
  `BlockRegistry::{notched, base}`; `Model::Notch`, drawn by `chunk_mesh::notch_boxes` as a stepped V, bark outside, end grain in
  the cut). Each blow on a standing trunk deepens the wedge in the side first cut (`interact::wedge`; a notch keeps its share of
  the work, `notch_progress`); the blow after stage 7 cuts it through and the tree falls toward the wedge. Notched logs drop and
  lie down as the plain log. Trees are taller: swamp 14-20, oak 11-16, pine 16-23, redwood 36-49 (`trees::TALLEST` 54).
- Chipped stone and ore: the registry makes `<block>_chip_<face>_<1..7>` for plain breakable stone and ore cubes
  (`voxel::Chip`, `BlockRegistry::chipped`, `Model::Chips`; same hardness, so stone timing is unchanged). Each blow
  knocks more quarter-block cubes out of the struck face (`voxel::chips`, pure, pattern seeded by the block's place in
  its chunk; drawn by `chunk_mesh::push_chips`); a chipped block keeps its share of the work. Not in warded places. Ore
  blocks hold 1-3 ore cubes (`chips::ore_cells`, ore tile; the stone round them uses the stone tile): the pick goes round
  them and one pops out as a drop (`interact::OreChunk`) once `POP_OPEN` (4) of its sides are open; the rest pop when the
  block breaks (`Mined.ore` = drops rolled). Ore takes `interact::ORE_EXTRA_SWINGS` (4) more swings than stone.
- Soil-layer slopes: world generation keeps the ground's leftover height over each whole block (`Column::rise`, 0/2/4/6
  eighths, `rise_of`) and, where a neighbouring column stands taller, puts that much of the surface soil on top
  (`WorldGen::surface_layer`: `<surface>_layer_<n>` if such a block exists, else the surface's `dig_to` layers, so grass
  gets `dirt_layer_*`). Not under water, on cliffs, snow caps or in cave mouths. Main, outer and Far Reach land.
- Tool-based mining: bare hands can't break stone, ore, logs or wood (items.ron `hand` speeds 0; giant mushrooms are wood);
  hardness went up 1.5x (base tools take about 12 swings). Soil dug without a tool that lists its material (a shovel) goes
  down a quarter at a time: blocks.ron `dig_to` (dirt/grass/moss -> `dirt_layer_6` -> 4 -> 2 -> gone; sand, mud, gravel,
  clay, peat have their own layers; snow -> `snow_layer_6`), `Items::dug_to`, `interact::dig_down`; the last layer drops
  the block. Shovels swing `Dig` (thrust and scoop, `swing::DIG`/`BODY_DIG`) and take the whole block. Leaves and brush
  take a few punches; blocks.ron `slows` (brush, reeds, ferns, tall grass) cuts walking speed (`player::brush`). Stone and
  deeprock drop small rocks; 4 small rocks make cobblestone at the tool bench, and stick + 2 small rocks a stone shovel.
- UI polish: one light from the top left on every interactive sprite (`gen_ui_art.py` `ring`: 1 px lighter top/left, darker
  bottom/right inner edge; swapped on `button_down`, `slot_selected`, `tab_active`; slots are raised now). UI moves are
  snappy and stepped (`theme::stepped`, `theme::SNAP` ~0.1 s in 2-4 whole steps): the inventory window drops in, tabs and
  side tabs slide, slots lift, a picked-up stack hops to the cursor and a put-down one drops in. Health bars: shaded `fill`
  sprite, bright leading edge, a pale chunk of what was just lost that drains after `GHOST_HOLD`, and pixels bubbling up
  through the blood (`survival::hud::bubble`, pure; more and faster while bleeding). The temperature meter's icon is a
  thermometer (`icon_temp`), a snowflake in any cold stage (`icon_cold`), the flame in any heat stage. `game::pickups`:
  a note on the right for each pick-up from the ground (`inventory::PickedUp` from `world_items::pick_up`); the same item
  within `MERGE` (2 s) adds to its count, otherwise it fades after `HOLD` (rules in `pickups::Feed`, pure).
- Held items, shields, hit feedback: items.ron `hold: (spin, tilt)` turns a held model round its handle / tips it at the
  grip (picks, axes and hammers have spin 90, so the points and blade face what they strike; icons unchanged). Shields
  are a real model (`item_art::shield_mesh`: the sprite's own pixels as voxel columns, bowed out in `SHIELD_STEP` terraces with a
  boss, grip bar at the middle, held there by the fist); foes' shields
  turn with their guard (`combat::hold_shields`: face out at the side when down, to the front when raised). A blow that
  hurts a foe (not a blocked one) sets `Foe.hurt`, flashing its body red (`Rig.flash`, `npc::body::match_light`; ghosts
  in `haunt`) over `combat::HURT_FLASH`. Picking up from the ground plays `pickup` (`gen_placeholder_sounds.py --only pickup`).
- NPC homes: `npc::homes`. Nobody follows you: a `Follow` reply or cutscene step makes a met/freed NPC with an urn say its
  `wait_urn` bark ("let me know when you've got your ... urn"; `to_urn` if it's already down), walk off and despawn (`Order::Leave`;
  Messler leaves the dungeon that way); its talk memory waits in `Homes` (`homes.ron`). Once that urn stands in the world it
  turns up 30-45 blocks away and walks over (put there after 60 s if stuck); within `homes::LINK` (10) blocks, and once its
  npcs.ron `home_after` step is done (Bram: `map_table`), it says `join_urn` and moves in (flag `recruited`): its own bedroll by
  the urn, never more than `homes::LEASH` (15) blocks away. The urn's tree says who lives there (`homes::Residents`).
- Camp routines: `npc::routine`. Residents sleep from 21:30 to 6:00 (staggered a quarter hour per kind, `routine::asleep_at`):
  they walk to their bedroll and lie down on their back, side or stomach (`npc::lying`, random each night), eyes shut (`Npc.asleep`, `body::Rig.sleep`; four-legged bodies just shut
  their eyes). By day each picks a chore every 20-45 s (`Npc.chore`): tend a station near its urn (stands at it, `Think`), sit by
  a campfire (`Sit`) or stroll. Barks in lines.ron: `camp_chat` (now and then when you're within 6 blocks, at most one per 90 s)
  and `goodnight` (turning in near you). Bram while guiding isn't a resident, so it doesn't touch him.
- Bram's map: guide steps after the rough axe: bring Bram 6 raw wood, then 6 plant fiber (`Goal::Give`: stand by him with it),
  then the ancestral urn's `map_table` step (`StationKind::MapTable`). The map is a real sheet on the table (`map::table`: the
  island picture is its texture, with the X's, waypoints and you drawn in). Right click the table (`map::OpenIslandMap`) and the
  camera bends over it: wheel zooms towards the cursor (`table::NEAR`..`FAR` above the sheet), drag moves, click adds a waypoint
  (on an X: marks that dungeon), right click removes, Space marks where you stand, Esc or M steps back (`BLOCKGAME_MAPZOOM=0.3`
  for screenshots). `map::island` is the whole island (384 px, 12 blocks each), blank parchment except where you've been (`ExploredMap`, filled
  within 72 blocks of you, saved to `explored.ron`), with a red X only on story dungeons you've been shown (`island::revealed`: the Rotting Gate from the start, story dungeon n once flag `map_reveal:n` is set; others aren't marked).
  `BLOCKGAME_MAP=island` opens it for screenshots. Once the table is built and Bram is within 40 blocks, story beat `bram_map`
  plays `G_maptable`: Bram walks to the table (place `map_table` in `cutscene::Places`), the camera looks down on it and he
  points out the Rotting Gate's X; its flag `bram_map` makes `map::show_gate` add a marker on Brindlespheimer's stones and open his map. Back at camp after freeing Messler (C09), beat `messler_map` plays `M_maptable`: Messler shows the Flooded Crypt on the map (flag `map_reveal:2`; `show_gate` opens the map, no marker: the way in is the stones), then leaves until his urn is down.
- Water surface: `water_slope` in voxel.wesl sums 10 waves in fixed world directions; the wind (`wind` uniform xy/z) only
  sets their heights, speed comes from wavelength (deep water, sqrt(g/k)) rounded to repeat over Bevy's 3600 s time wrap, so a
  gale is rough, not fast, and a turning wind never sweeps the pattern. Wakes: `game::wakes` (`Wakes`, pure) drops a ring every
  0.35 blocks you move in water (a splash going in, a small one treading), the last 24 go to the translucent material's
  `wakes` uniform (108) and `wake_slope` draws them as spreading rings. Reflections/glints unchanged.
- Waystones: `game::waystone`. Block/item `waystone` (glowing stone, tiles `waystone`, `waystone_top`), made in pairs at the
  iron anvil (2 raw iron + 1 deepstone shard). Each one set down is remembered with the island it stands on
  (`waystone::island_name`: Main / Outer / Sky / The Far Reach), saved to `waystones.ron`; breaking it removes it. Right click
  one (`UseWaystone` from `interact`): a list of the other stones, nearest first, with island, distance and direction;
  click one and you come out on top of it (waits for the ground to load). Esc or Close shuts the list.
- Astral plane: one Brindlespheimer, at his mossy stones (`worldgen::landmarks::Stones`, `WorldGen::brindle_stones`, place
  `stones` in `cutscene::Places`; `cast::keep_brindlespheimer`), unsure why he's there. His reply `act: Vision` opens the vision
  (`astral::vision`, drawn like an urn tree on the same `UrnVoid` dark, violet): places from `assets/data/astral.ron` in story
  order (one opens when the story dungeon before it is cleared). Going casts the spirit form (`Spirit::cast_into`) and warps;
  your body waits at the stones (`Below.home`: runs, astral visits and a fallen spirit come back there). Every place is `Islands`
  (`Dungeon`, a delve run, is kept in the code but unused): a realm of its own: `worldgen::astral` (pure) lays out floating islands on a jittered 72-block grid round a start island in
  the `ASTRAL` region (x -7000, z 7000, y 760; nothing else generates there; chunks built from `world::AstralArea`, never
  saved, warded), every island bridged towards the start plus extra bridges, dressed in the dungeon's theme, fresh every
  visit. `astral` runs a visit: waves of the theme's foes from the islands round you, faster, bigger, tougher and more elite
  the longer you stay (`astral::rules::pressure`); rare boss islands (`BOSS_CHANCE`, one sure at ring `SURE_RING`) wake the
  theme's boss when you step on; the first one down clears the place (`Delve::clear`, story `Dungeon(n)`), drops its urn and
  frees the prisoner chained at the far side (Messler, C09, at the Rotting Gate; Liora, C08, at the Flooded Crypt). You fall in
  with the old dungeon drop (`astral::arrive` starts cutscene `D_enter` after the warp). Ways out are blue flames
  (`astral::flames`; `IsleKind::Flame` islands, `FLAME_CHANCE` from ring 2, one sure on ring 2, plus one in the start
  island's circle; `Area::flame`/`in_flame`): a skystone ring marks `FLAME_RADIUS` (3.5); inside it `player::Lift` floats
  you up and after `flames::HOLD` (3 s) you're back by Brindlespheimer, facing him. Falling off or the spirit falling
  also wakes you at the stones. Look: violet starry sunless sky and haze (`sky::ASTRAL_*`), drifting motes, no rain.
  Screenshots: `BLOCKGAME_VISION=1`, `BLOCKGAME_ASTRAL=2` (`=2:boss`).
  The plane is a realm of its own: no overworld clouds, rain, snow, rainbows, sun, moon, seasons, high-altitude wind,
  weather dial or storm warnings reach it. Its own weather (`astral::weather`, `assets/data/astral_weather.ron`; pure
  rules in `AstralWeather::advance`): Stillness, Starfall (shooting stars, gizmo lines), Mote Tide (thick motes, close
  haze), Void Gale (cold wind that pushes you), Rift Storm (violet lightning from above the islands into the void, with
  thunder); written into `weather::Conditions` by `astral::weather::conditions` (in `WeatherSet`, after the blend) while
  the camera is there; the weather HUD shows it. The only way in is the vision: found in the region with no visit, or
  flown out past its edge, you wake at the stones. `BLOCKGAME_ASTRAL_WEATHER=starfall` holds one.
  Weathers are picked ahead (`AstralWeather::ahead`, `forecast`), so the weather dial shows the plane's own: on the plane
  `weather_dial` draws a violet star disc (no sun or moon, shader `state.z` = 1) and the plane's weathers on the ring
  (`astral_look`; patterns Still/Starfall/Motes, icons Sparkle/ShootingStar). Rift flashes only tint the haze a little
  (`sky::RIFT_DOME_FLASH`; a full flash strobed the whole screen). The overworld's distant land (`lod`) is hidden on the
  plane; the islands you see there are the plane's own. Threat level: `astral::rules::threat` (1-10, one per
  `THREAT_STEP` 120 s, names in `THREAT_NAMES`; describes `pressure`, doesn't change it), shown under the dial with a
  bar to the next level (`weather_dial::threat_line`) and a notice when it rises.
  Calm start (Ethan: the jungle overwhelmed at once): threat 1-3 (`rules::CALM`, 360 s) are only the theme's own foes,
  two at first (cap 2, +1 per level, a wave every 40 s easing to 28, health/damage 0.8 -> 1; the first wave at
  `FIRST_WAVE` 20 s brings `FIRST_GROUP` 2);
  at threat 4 `pressure` is what the first minutes used to be (`rules::late`). Bats, spiders, watchers, wizards,
  tensillators and serpents wait for the calm to end and count their `first`/caps from then (`rules::clock`).
  Wave foes come in `rules::WAVE_NEAR`..`WAVE_FAR` (14-30) blocks from you (`rules::wave_spot`, from the islands round you
  or your own, the start island too) and hunting you (`SpawnFoe.hunt`, `ai::Brain::hunt`: aware at once, no line of sight
  needed; `Brain.hunts` takes the hunt up again when you land after flying or come back within `forget`); ones whose
  home is over `WAVE_GONE` (90) from you go. Before, they came in 50-90 out, past their sight, and stood idle.
  Colours (Ethan): blue, purple and green are the plane's general palette; the sky and haze stay violet (`zenith`,
  `horizon` in astral_weather.ron); motes are `BurstKind::AstralMote` (blue, purple or green stars), rift
  lightning is green (`lightning::RIFT`), and the dial's disc and ring use the same three.
- The Hanging Wilds (astral jungle, Ethan: the first astral place now; the Rotting Gate's `rotting_bog` theme stays in
  dungeons.ron for a later place): dungeons.ron chain 1 is theme `jungle` (name "The Hanging Wilds"; Messler is still its
  prisoner). A theme with `astral: Some((..))` (`delve::FloraDef`, looked up into `Theme.flora`) is overgrown by
  `worldgen::overgrowth` (pure): `Area::trees` puts big 2x2 `jungle_log` trees (buttress roots, branches of lying
  `jungle_log_x/z` ending in leaf pads, a broad umbrella crown of `jungle_leaves`) on plain, flame and start islands, clear
  of the middle, bridges, barrels, the house and each other; boss islands get `giants` round the arena between the pillars.
  `Area::strands` lists every vine strand (`vine_*` blocks): under crowns and pads, ending `STRAND_CLEAR` (3) above the
  ground over an island (giants' always reach that low, for swinging and the boss), full `vine_len` over the void; island
  undersides near the edge hang strands too. Ground plants (`plants`, `plant_share`) and leaf bushes fill the rest.
  Chunks reach higher and lower for it (`overgrowth_reach`). Wave and cultist spawns use `Area::open_spot` (off the trunks).
  Foes: theme `foes` (`spirit_jaguar`; `spirit_warrior` to add once it is in foes.ron: the game test `every_theme_spawns_real_foes_of_the_right_role` needs every listed foe and the boss in foes.ron); `boss` is a placeholder
  (`gloam_stalker`) until the great jungle gorilla takes it. Tiles `jungle_log_side/top`, `jungle_leaves` appended in
  `gen_placeholder_art.py`.
- Astral cultists: `astral::cult`. Some plain astral islands (ring 2+, astral.ron `cult`: chance, group size, `near`,
  sphere `margin`) hold a group of `astral_cultist`s (foes.ron: hooded, blue bolts, dagger up close). Within `near` they're
  set out round the island hidden but for glowing blue eyes, still and watching you (`combat::Lurking` keeps them out of
  `think`; `Veiled` lists the hidden parts). Stepping onto the island, or hitting one, makes the group cast: bodies show and
  a blue sphere (`rules::Cult::sphere`, island radius + margin) closes round the island; `contain` keeps you inside
  (`rules::keep_inside`) until every cultist of that island is down (fallen into the void counts), then it fades. Tags:
  `astral::cult_tag(cell)`; they don't count as wave foes.
- Abandoned houses (astral islands): `worldgen::astral::House`. Plain islands with radius >= `HOUSE_MIN_RADIUS` (13) hold
  one at `HOUSE_CHANCE` (0.18): 7x7 walls in the theme (corner pillars, tops broken, windows), plank floor with gaps, a roof
  with holes and one back corner fallen in, door towards the start island (`Area::house`, `houses_near`). Its chest
  (`House::chest`, `Area::house_chest`) rolls loot.ron `astral_house` (brewing things, draughts, coin), afresh every visit
  (`astral::Trip::forget` drops astral chests). Its alchemy station is put there by `station::house_alchemy` (at
  `House::alchemy`, within 3 cells of you, not saved).
- Astral barrels: block `astral_barrel` (`voxel::Model::Barrel`, two crossed boxes, tiles `barrel_side`/`barrel_top`,
  material `barrel`, hardness 1) stand in groups of 1-3 on some astral islands (`BARREL_CHANCE`, none on boss islands) and
  one in each abandoned house (`House::barrel`), from `worldgen::astral::Area::barrels`. Not warded: fists, tools and sword
  cuts (`interact`, on a landed cut) break them; drops.ron `astral_barrel` spills brewing things (cloud moss, moss, ember
  herb, swamp reed, spirit ember, marsh berries).
- Spirit jaguars: foes.ron `spirit_jaguar`, a four-legged (`body: Small`) ghost that keeps its own purple and green
  (`glow: Some(..)`, `combat::Ghost.glow`) and swipes with its right front paw (`Drive.swipe`, `body::swipe_pose`). They
  join every astral place's waves (astral.ron `foes`), see you from 34 blocks, chase up to 220 from where they came in,
  and bound across the gaps between islands (`leap: Some(14.0)`; pure rules in `combat::pounce`: a gap = no ground within
  `DROP` 3 under the straight way, landing `SHORT` of you on ground).
- Vision crystals: places 3-5 in astral.ron (Root-choked Hall, Collapsed Mine, Castle Vault) also need a `crystal` given to
  Brindlespheimer (reply "I brought a crystal.", service `crystal` in `cast::services`; story flag `crystal:<chain>`,
  `astral::rules::{crystal_for, crystal_given}`); sealed ones say so in the vision. 3 and 4 take a `vision_crystal`: from
  journey.ron regions with `reward` (desert, mountains, caves; `journey::count` hands it over) or Gilm's one-time commission
  (services.ron `once: true`, flag `got:<tree>:<item>`). 5 takes the `heart_crystal`: the `skyheart` block on the Shardfall
  Isle (`worldgen::landmarks::HeartIsle`, `WorldGen::heart_isle`, once per world, 900-1600 from spawn, `SKY_MIN` + 270, above
  every other island: a glimmer-moss meadow with star-crystal spires on one long downward spike, floating shards round it,
  `islands::span` shapes it). Giving the last vision crystal marks it on the map. Main quest step `crystal`.
- Giant worm: `game::worm` (numbers in `assets/data/worm.ron`, pure rules in `worm::rules`). A chain of 30 box segments led by a
  fanged head that swims through solid ground (doesn't dig it; unloaded ground counts as solid): `Mode::Wander` round its home
  underground in long sweeps (`wander_turn`, a new far goal every `wander_every`), `Burrow` after you within `sense` (heads under
  you, dives deeper when close), `Leap` out at you once close and `leap_depth` below (ballistic, tops out `leap_over` above you),
  falling back in. Out of the ground it falls. The head weaves gently (`sway`) and steers clear of its own body; the body is a
  chain pulled by the head (`Worm::follow`: each segment exactly its gap behind the one ahead, each joint bent at most `bend`,
  pushed out of earlier segments). Segments face along the body's line at their joint (`Worm::tangent`), turned without roll
  and eased at `turn_ease` (`draw`). Each segment has its own health (fists/tools via `Aimed`/`Strike`, swords via `Swung`); a
  destroyed one splits the worm (`Worm::split`): every run of living segments at least `min_segments` long is a worm, its front
  segment a new head. Head bites, body bruises (`hit_every`). Not saved; ignores a flying player. `SpawnWorm { at }`, the
  dev menu's Creatures tab ("Giant worm") or Ctrl+Shift+U spawns one.
  Screenshots: `BLOCKGAME_WORM=19[:1.2]` runs a worm's hunt for a spot that far ahead of the camera until it's that many
  seconds into a leap, then holds it still.
  Ice worm (worm.ron is a list of kinds; `ice`, the Rime Gnawer, index `rules::ICE_WORM`): every segment wears an ice
  `shell` that takes blows first (`rules::Blow`: Shell/Cracked/Flesh/Dead; the cracking blow does nothing more, the plates
  and spikes come off); `frost_hide` makes body touches Chill; `fast_in` blocks (snow, ice) speed it by `fast`
  (`Worm.pace`); at middle range (`rear.range`, past `leap_range`) it rears its head `rise` out of the ground, looks at
  you and spits icicle fans (`Mode::Rear`, `Event::Spit` -> `combat::Shoot`), then sinks back; it leaps only up close.
  `wild` turns one up by itself in the Snowy Mountains (one at a time, gone past `gone`). Dev menu Creatures tab "Ice worm";
  `BLOCKGAME_WORM_KIND=ice`, `BLOCKGAME_WORM=20:rear` holds it reared.
- Watcher angel: `game::watcher` (numbers in `assets/data/watcher.ron`, pure rules in `watcher::rules`). A flying eye with
  feathered wings and a gold halo (box model: eyeball with veins, iris + pupil that move to where it looks, lids that blink,
  narrow while it circles and open wide to scream). States: Wander (drifts round where it came in) -> Circle (orbits you
  at `circle_radius`, watching your guard) -> Scream after `guard_wait` (1.5 s) with your guard down -> a hard lunge
  (`scream_mult`); guard kept up, a plain Windup -> Lunge after `circle_max`. A blow (`Strike`/`Swung`) throws it away
  tumbling (Hurt) -> Dazed (drifts, eye rolling) -> Regain (looks at you) -> Windup -> Lunge. A lunge caught on your guard
  bounces it off (parries slow time, the scream lunge costs twice the stamina). Eyes keep `ROOM` apart. On the astral
  places in watcher.ron `flock.areas` (not the jungle) flocks of 1-3 (`rules::size`) come in from open air 22-34 blocks out at about your eye height, first after 45 s,
  then faster as `astral::rules::pressure` rises, capped by `rules::cap`; scaled by place strength and pressure; they go
  with the visit, and their fall rolls the astral loot (`FoeSlain` with the astral tag). Not saved. Ctrl+Shift+Y or the
  dev menu's Creatures tab spawns three; sounds `watcher_*` (`gen_placeholder_sounds.py --only watcher_`). Screenshots:
  `BLOCKGAME_WATCHER=3[:circle|scream|lunge|hurt|dazed]` holds them still in front of you.
- Bone serpent: `game::serpent` (numbers in `assets/data/serpent.ron`, pure rules in `serpent::rules`). A floating skeleton
  snake: a skull and 26 vertebrae (ribs, spine) that slither up and down (the skull rides a vertical wave over its path,
  `slither`/`slither_rate`, and the chain traces it). Once it sees you it circles `radius` (15) out, `low..high` (5-8) above
  you; every `flame_every`th vertebra carries a blue spirit flame and shoots it at you (`combat::Shoot` bolts, Chill, a raised
  guard blocks them) while circling; every `swoop_every` s it dives to bite and climbs back (the melee window). It never
  splits: one health pool (`Serpent::hit`), a blue bar under the boss bar. It arrives skull first up through a big flat
  `portal::OpenPortal` (`PORTAL_SCALE` skull sizes, held for `rules::rise_seconds`; `Mode::Rise`, eyes shut until it's out). In the astral plane it's rolled for every `spawn_roll` s while none
  is about (`serpent::rules::spawn_chance`: rare at threat 1, likelier each level) and goes when the visit ends; dev menu Creatures tab "Bone serpent". Not saved.
- Tensillator: `game::tensillator` (numbers and model in `assets/data/tensillator.ron`, pure rules in `tensillator::rules`).
  A walking heap of lumps on four mismatched legs with pieces (`pieces`: Bone/Blade/Plank/Rock/Pipe) stuck in it. Close by
  (`reach`) it rips the piece nearest its arm out (Rip) and swings it `swings` times (Windup -> Swing), then pushes it back
  (Reattach); from `throw_min`..`throw_max` it rips one out and throws it on a ballistic arc (`rules::aim_throw`; a held piece
  is thrown too if you back off). Thrown or knocked-off pieces grow back after `regrow`; with none left it bashes with its arm.
  Blows at least `shed_at` knock a piece off; dying, it comes apart. Guard blocks swings and throws (parry staggers it). On the
  astral plane it comes only in the chains in `spawning.areas` (1 = the jungle), out of a flat portal; goes with the visit;
  dev menu Creatures tab "Tensillator". Not saved. Sounds `tensillator_*` (`gen_placeholder_sounds.py --only tensillator_`).
- Spiders: `game::spider` (kinds in `assets/data/spiders.ron`, pure rules in `spider::rules`): `cave_spider` and
  `spirit_spider` (glowing blue/purple/green, for the spirit jungle; opaque glow, trails wisps). Box body (front body,
  tipped abdomen with chevrons, eight eyes, fangs that spread when it rears, feelers) on eight 3-segment legs. They climb
  with `game::crawler` (pure, reusable for any wall-walker): `crawler::path` A* over holds (open cells touching a solid
  block by a face or edge; a step must keep a shared block to cling to, so never across open air; floor cheapest, ceiling
  dearest), `Crawler` follows a way turning to the surface normal and falls when its hold goes, `crawler::legs` steps each
  foot to the nearest surface by where it wants to be (`foothold`: straight down, else the closest solid block face), only
  while the legs beside and across from it are down (wave gait), joints by two-bone IK with a steep tarsus (`legs::joints` never stretches a bone: a foot past reach is drawn at the
  straightened leg's end, and such a foot steps without waiting; feet never go inside blocks; in the air the legs hang,
  `legs::dangle`). Falls and leaps move in 0.2-block pieces with the body's leading edge tested, so nothing is skipped;
  pushes into blocks are refused (`Crawler::nudge`); `crawler::clearance` shifts the drawn body so its shell stays out of blocks. Modes:
  Wander -> Hunt (repaths to you every 0.4 s) -> Windup (front legs up) -> bite -> Recover; drops from a ceiling onto you
  (1.5x), leaps from the floor; blows knock it off (`Hurt`); a raised guard bounces bites. `SpawnSpiders { kind, at, count,
  boost, astral }` puts them in (portal on the astral plane; astral ones go with the visit and their fall rolls its loot,
  tag `astral::TAG | 0x60`). Dev menu Creatures tab "Climbers", Ctrl+Shift+B a cave spider. On the astral plane
  `spider::packs` brings packs of spiders.ron `astral.kind` (spirit spiders) onto your island or a bridged one, only in the
  chains listed in `astral.areas` (1, the spirit jungle), faster and more as `astral::rules::pressure` rises. Not saved.
- Jungle creatures: `spirit_warrior` in foes.ron (NPC-rig ghost, green glow, feather crest, bark mask, flint spear) and the
  existing `spirit_jaguar` are the jungle theme's foes. Bats: `game::bat` (kinds in `assets/data/bats.ron`, pure rules in
  `bat::rules`): Roam -> Circle (jinking orbit over your head) -> Swoop (dive at your eyes) -> Climb; blows and a raised guard
  throw them (Hurt). `spirit_bat`: glowing swarms of 4-7. `night_bat`: big and dark; a dive that meets you with your guard down
  latches onto your face (`bat::FaceBat`; drawn in front of your eyes, wings wrapped round), drinks `drain` a second straight
  from the Blood bar, and is torn off by `clicks` attack clicks (forgotten at `fade` a second), or lets go after `hold`; while
  it's on, `interact` ignores clicks and each one punches. Flocks come during astral visits to bats.ron `places` (chain 1, the
  jungle), sooner as the pressure grows; a kind's own `places` overrides that: the jungle gets `spirit_night_bat` (the face
  bat's glowing spirit version), not `night_bat`. Dev menu Creatures tab: "Spirit bats", "Night bat", "Spirit night bat". Sounds `bat_*`
  (`gen_placeholder_sounds.py --only bat_`). Screenshots: `BLOCKGAME_BAT=spirit|night|face`. Not saved.
- Flying fish: `game::fish` (kinds in `assets/data/fish.ron`, pure rules in `fish::rules`). Box fish (`crypt_flier`) that swim
  in any non-solid block with "water" in its name (`fish::is_water`, so poisoned water too), never leaving it sideways. Swim
  -> once it senses you it follows you along the water and rises -> Leap at the surface within `leap_range`: a glide on
  spread fins (`glide` share of gravity) aimed through your eyes (`rules::aim_leap`), biting once; a raised guard throws it
  -> Fall -> Swim if it comes down in water, else Flop: on its side, hopping every `flop_every` towards the nearest water
  (`rules::nearest_water`, `water_reach`), dying if dry past `dry_after`. Blows knock it away (often onto land). Schools on
  fish.ron `places` (2, the Flooded Crypt) come up in water round you: 1 at a time while the plane is calm, `late` counts
  after (`rules::school_size`). No portal (they come up from the water). Dev menu Creatures tab "Flying fish" (nearest water
  ahead, else on the ground). Not saved. Sounds `fish_*` (`gen_placeholder_sounds.py --only fish_`).
- Eyeball wizard: `game::wizard` (numbers in `assets/data/wizard.ron`, pure rules in `wizard::rules`). A robed caster with an
  eyeball head (iris follows you, blinks) floating `hover` over the ground (never over a drop deeper than `ledge`), staff in
  its right hand. Wander -> Stalk (keeps `keep_near`..`keep_far` from you, sidestepping) -> Channel every `cast_every` s
  (staff overhead, orb glows, a mark follows your feet) -> Loose: the mark stops and a meteor falls on it over `fall` s
  (the Starfall streak, `astral::weather::star_streak`, with a glowing head and light); `damage` within 40% of `radius`,
  less out to the edge. A blow knocks it back and breaks the cast. Astral places listed in `spawn.areas` (astral.ron
  `chain`; 1 = the jungle) get them through portals near you, sooner with pressure (`rules::next_in`, `cap`); they go with
  the visit, their fall rolls the astral loot (tag `TAG | 0x60`); `spawn.areas` is empty for now (Ethan: not in the jungle).
  Dev menu Creatures tab "Eyeball wizard"; `SpawnWizard`.
  Not saved. Screenshots: `BLOCKGAME_WIZARD=stalk|channel|meteor`.
- Mermaid: `game::mermaid` (numbers and colours in `assets/data/mermaid.ron`, pure rules in `mermaid::rules`). A drowned
  spirit of the Flooded Crypt with its own box model (tail of 4 joints beating front to back down to the flukes, shell top
  and belt, long hair, fin ears, glowing eyes, coral crown) floating `hover` over solid ground (never over a drop deeper than
  `ledge`, so over the crypt it keeps to the pillars). Wander -> Stalk (keeps `keep_near`..`keep_far`, circling) -> Windup
  every `throw_every` s (trident drawn back over the shoulder, the tell) -> throws a trident (`rules::Flight`, a low arc,
  aimed `trident.lead` of the way ahead of where you're going) -> Rearm (empty hand, a new trident forms) -> Stalk. A raised
  guard blocks a trident (costs stamina), otherwise Piercing damage; thrown ones stick where they land for `stick` s. A blow
  knocks it back and breaks the throw. Astral places in `spawn.areas` (2, the Flooded Crypt) get them through portals near
  you, nothing before the calm start ends, then one at a time (`rules::cap`, +1 per 4 minutes, up to 3); they go with the
  visit, their fall rolls the astral loot (tag `TAG | 0x60`). Dev menu Creatures tab "Mermaid". Not saved.
  Screenshots: `BLOCKGAME_MERMAID=stalk|windup|throw`.
- Void prism: off for now (Ethan: doesn't match the art style; prism.ron `enabled: false`: it never comes on the plane, Ctrl+Shift+L
  does nothing, and it isn't in the dev menu; the code stays). `game::prism` (numbers in `assets/data/prism.ron`, pure rules in `prism::rules`). A floating double pyramid
  (dark violet body, glowing green seam and edges, `double_pyramid` mesh) of the astral plane. Drift (hovers `range` 14
  off and `hover` 4 up, circling you slowly, backing off as you close in) -> Charge (`charge` 2.5 s: spins up, an orb
  swells, a thin green sight line locks on you) -> Fire (`fire` 3.5 s: a huge green-cored, blue-glowing beam, radius
  `beam_radius`, up to `beam_range` 70, stopping at the first solid block; it swings after you at `track` 14°/s, so you
  can outrun it sideways or hide behind blocks; `beam_dps` while it touches you, `rules::beam_touches`) -> Cool (`cool` 4 s:
  sinks to your eye height and hangs there, the time to hit it) -> Drift. Fists, tools and swords hit it (`Aimed`/
  `Strike`/`Swung`). On the plane one comes from the open air 30-40 blocks out once the threat level reaches `threat`
  (7, Dire), at most `most` (1) at a time, another `again` (90 s) after one falls; scaled by place strength and pressure;
  goes with the visit; its fall rolls the astral loot (`FoeSlain`, astral tag | 0x50). Not saved. When enabled,
  Ctrl+Shift+L puts one ahead of you. Sounds `prism_*` (`gen_placeholder_sounds.py --only prism_`).
  Screenshots: `BLOCKGAME_PRISM=drift|charge|fire|cool` holds one still ahead of the camera.
- Notices: `game::notice` is the one way to tell the player something on screen (the old `survival::Toast` and the
  big place title cards are gone). Write a `notice::Notice` message: `Notice::info(..)`, `good`, `warn`, `xp(why, xp)`,
  `place(name, about)`, plus `.detail(..)` (smaller words after), `.keyed(..)` (replaces the showing one with that key,
  e.g. eating's count), `.hold(secs)`. Slim `panel_light` pills under the compass (top 27%), a tone-coloured bar on
  the left and an icon for XP/level/place, newest at the bottom, at most `MOST` (4); the same words again just
  refresh. Rules in `notice::Board` (pure). Uses real time, so talks don't freeze them. Screenshot runs hold them;
  `BLOCKGAME_NOTICE=1` shows one of each kind.
- Three stations (Ethan's simplification): the Crafting Mat (`camp_mat`; carried, see Carried crafting mat), the Carpentry Station
  (`carpentry_bench`, made on the mat; makes blocks, the cooking pot and the map table) and the Cooking Pot. They are
  items of kind `Station("<name>")`: right click the ground to set one down (`station::place_station`, saved in
  `Urns.stations`), crouch + empty hand right click picks it up, and so does mining it (left click, `station::BREAK_SECONDS` of blows, `interact` sends `station::MineStation`). It needs a full block (`is_wall`) under every cell of its footprint, only air in its space (no grass or other plants), no other station or you in the way (`station::planned`); while you hold one a see-through preview shows where it would go, blue if it fits, red if not (`placing_ghost`); standing stations (not the golem or bedframe) block movement with their bounding box (`World::station_boxes`, read by `collide::world_boxes`); a block under it taken away breaks it and drops its item (`drop_unsupported_stations`); `Urns::has(name)` is true once one stands. Urns no
  longer place any bench or the map table. The mat and carpentry station have one pile (`bench::pile`, four `Mix`
  slots, recipes list a `mix`); knocks as before. Every recipe in benches.ron is at one of the three; `unlock: "tier:N"`
  opens when spirit realm area N-1 is cleared (`station::tier_key`, `sync_learned`). Clicking a recipe in the bench's
  book lays its parts out from your pockets (`board::lay_out`); the book's last page lists the upgrade tiers. Every
  item's source: the "Every item" tab of the Claude Doc "Block Game: Gear Progression Plan". Urns themselves go next.
- Carried crafting mat: `station::roll`. Bram hands his mat over in `G_bed` (story flag `roll::FLAG`; `roll::has_mat` also
  counts `guide:camp` / `guide_done`, so older saves and Skip tutorial have it); no more weaving recipe. F
  (`controls::Action::Mat`) rolls it out in front of you (`roll::spot`: flat ground, plants may poke through): the model
  unrolls away from you with a roll at its far edge (`roll_model`), both first-person hands push it (`MatRoll::hands` in
  `hands::pose_hands`) and the view looks down at it, then its board opens; leaving the board rolls it back up. While out it
  is a `SetDown` with `carried: true` (never picked up as an item; dropped on load). Crafting mat items from older saves
  still set down as before. Guide steps can have a `tip` (notice while the step is under way; `{<action id>}` = its key).
- Alchemy station (`StationKind::AlchemyStation`, item `alchemy_station`, made at the carpentry station from 2 glass,
  2 wood slats, 2 small rocks; set down by hand like the three stations): a glass beaker on an iron ring over a brass
  burner. One slot, `beaker` (`bench::ALCHEMY_SLOTS`, 4), so one kind of thing: recipes in benches.ron take 2-4 of it
  (`slots: { "beaker": (item, n) }`), no unlock. The burner knob is the tool (`ToolUse::Turn`): "Turn up the fire", and
  the flame grows with each turn (`board::burner_flame`, `models::FLAME_*`). Glass is `Mat::Glass` (see-through).
- Potion bottles: `game::potion`. Draughts (potions.ron, with `color`) are glass flasks with a cork, in either hand,
  in third person and dropped (`potion::spawn_bottle`, from `hands::update_held` and `world_items`). The liquid
  (`Liquid`) is the flask's box cut by a level surface (`potion::slosh::liquid`, pure, keeps its volume however the
  bottle tips) whose facing springs towards felt gravity (gravity minus the bottle's own acceleration), so it sloshes
  as you walk, stop and turn. Drinking (`survival::eat` on a tier-0 food) raises the flask to your mouth and tips it back
  (`potion::drink_pose` in `hands::pose_hands`) while it drains (`drained`). `BLOCKGAME_DRINK=light_draught[:0.6]`
  puts two in your left hand and holds the drink that far through.
- Ore veins: `worldgen::ores` (pure) + `assets/data/ores.ron`: each kind has a y band, the rocks it grows in, a chance per
  16-block cell, vein length and thickness, and fill. Veins are capsules worked out from world cells after the terrain and
  caves are filled, so they cross chunk edges and show on cave walls. Ores: coal and copper shallow, iron mid, silver from
  y -70, gold and garnet in deeprock below y -150 (drop `raw_copper`, `raw_silver`, `raw_gold`, `garnet`). blocks.ron
  `rock:` names the rock an ore sits in (shown round its chunks when chipped; default stone).
  The hole stays in the face first struck and keeps growing there whatever face you hit next (`interact::chip`), so
  looking round the block never moves it.
- Caves (`worldgen::CaveField`): chambers open wider with depth (`CHEESE_SHALLOW` 0.62 to `CHEESE_DEEP` 0.47 by y -260),
  two crossing tunnel networks whose width wanders (`TUNNEL_THIN`..`TUNNEL_WIDE`, `cave_width` noise), and cave mouths
  on the main island where `cave_mouth` noise is over `CAVE_MOUTH` (tunnels may break the surface there).
- Sleeping: no keys. Hold the bedroll (or portable bedroll / tent) and right click the top of the ground to lay it out;
  right click a laid-out bed (`camp::BedAim`, which `interact` treats like a station) to sleep once the sun is down
  (`camp::is_night`) with a campfire within `FIRE_REACH` (or in a closed room); crouch + empty hand right click packs it up.
  No HUD camp line any more. Sleeping plays `survival::sleep_scene`: your body lies down on the bed (`Rig::lie`, the
  NPC sleep pose, one of `npc::lying::Lying` Back/Side/Stomach picked at random each time; `avatar` reads `Sleep::body`), then up to 4 timelapse shots while the clock runs to 6:00 (the camp,
  then places `AROUND` 60 blocks out), each from a spot with a 50-block cube of clear air round the camera
  (`pick_shots`, pure, from loaded chunks), drifting slowly round what it films, black between shots; then you get up
  and the camera returns to your eyes. HUD and arms hidden through the talk's bars (`Talk.scene`), `Menus.still` set.
- 3D items: `game::item_3d`. Items that are real things (`Station(..)` items, carried urns, the airship) get their
  model (`ItemModels`: the same boxes as in the world, `models::parts` + bench tool, `airship::model_boxes`). At the start
  each is filmed once (orthographic camera on render layer 6, `FILM_SECONDS`) into a picture the size of its sprite at 2x,
  which `ItemArt::image` hands out instead of the sprite (`set_icon`). First person carries one in both hands
  (`hands::Carried`, fists on its sides, `CARRY_*`); a body's fist (third person, inventory picture) holds a small copy;
  dropped, it lies as a small copy (`world_items`).
- Lost below: `game::lost`. Foes, creatures, critters, bodies and dropped items under `lost::lost_below` are despawned:
  16 under `WORLD_FLOOR` on the island world, 60 under the astral start island over the astral field (`lost::cull::<T>`,
  added by each plugin; foes by `combat::lose_fallen`, which writes `FoeLost`, no drops). An astral boss lost that way can be
  woken again on its island (`astral::rewake`). NPCs are never removed: one that falls out is set down beside you
  (`lost::catch_people`).
- Portals and ragdolls: `game::portal`. Portals open only in the astral plane (`worldgen::in_astral`); in the regular world
  spawns just appear (`Emerging::there`) and bodies sink into the ground. Fresh spawns (`SpawnFoe.portal`, true unless loaded from
  a save or dropped from an encounter airship; wild creatures from `spawn_around`/`spawn_asked`/wights, not critters or spirits)
  come in through a blue flame portal (`portal::arrive`/`arrive_scaled`, `OpenPortal`, shader `assets/shaders/portal.wesl`): ground
  within 4 blocks below = a flat ring on the ground they rise up out of, else an upright ring in the air facing you that they come
  out through (`Emerging::out_of`); watchers, prisms and the serpent open their own flat rings. While `Emerging` there's no
  thinking, moving or boss attacks; foes' eyes shut via `Rig.shut`, hostile creatures' `eye*` boxes hidden, until `rules::awake`.
  Deaths: foes (not ghosts) and creatures become a `Ragdoll` (`portal::ragdoll::Fall`, pure: topples about the feet the way it was
  hit, stops against walls, joints on underdamped springs jolted on landing; `npc::body::go_limp`; creature legs via `LooseBox`);
  once still, in the astral plane a flat portal opens under it and it sinks in. Bodies falling into the void are removed.
  Timings in `portal::rules`.
  Screenshots: `BLOCKGAME_PORTAL=rise:0.9` / `=fall:0.6`.
  Watcher angels and void prisms rise through flat portals too (`Emerging`, kept out of their `think`/`draw` until out);
  the bone serpent opens its own; astral cultists come in without one (`portal: false`), since they start hidden.
- Collision by real shape: `game::collide` (pure sweep/slide/step-up over a cell-box lister; `world_boxes` reads the
  world). Solid models collide with their drawn boxes (`chunk_mesh::model_boxes`: chairs, tables, doors, chests, barrels;
  an open door's panel too), notched logs and chipped stone with what's left, firm dug layers by level
  (`player::stand_height`), other solid blocks whole; snow layers, puddles, plants, torches and chains are passed through.
  Used by the player, NPCs, foes, creatures (ledges up to `creatures::STEP_UP` 0.5 walked up) and dropped items
  (rest on table tops and seats; lifted out if a block is put over them).
  Spawns are fitted by real shape too (`collide::fit` / `fit_in`): the player when it arrives (start, respawn, load),
  foes, NPCs (not on a deck), walking creatures and the tensillator are lifted out of whatever they'd be inside (at most
  `FIT_LIFT` 3), else moved to the nearest column with room (2 blocks round), then set down on the real top of what's under them.
- Jungle boss: `game::gorilla` (numbers in `assets/data/gorilla.ron`, pure rules in `gorilla::rules`). A dungeon theme whose
  `boss` is `gorilla::BOSS` ("great_gorilla") gets this fight instead of a foes.ron boss (`astral::visit`, `SpawnGorilla` with
  the boss island's tag; its fall writes `FoeSlain`, so the place clears as usual). The first time, cutscene `J_ancestor`
  plays first (place `jungle_arena` = the boss spot): the evil ancestor Corvane Hessly (npcs.ron `ancestor`) shows the
  court visions through telepathic portals (cutscene step `Portal(mark, width, height, hold)`: a standing portal facing the
  camera), talks, and escapes through one; then the gorilla drops in from 14 blocks up. It knuckle-runs, swipes, grabs you
  (`Mode::Hold`: you're held over its head; hit it and it drops you) and throws you, and leaps to hanging vines (blocks
  `rope`, `hanging_vine*`, `vine_*` strands 3+ long with air below) to swing with no damping, letting go aimed at you
  `release_boost` faster. Musical: while it fights near you its bongo loop plays (`sound::BossMusic { track, clock }`: the
  usual music stops; `clock` = real seconds since it started) and gorilla.ron `track` (bpm, loop beats, drop beats) times
  `Mode::Pound`: boom on the two beats before each drop and on the drop; the third launches you up `pound_launch` and
  staggers you if you're on the ground within `pound_radius`. Track: `boss_gorilla` (`gen_placeholder_sounds.py --only boss_`,
  120 bpm, 48 beats = 24 s, drop on beat 0; keep the timing if it's replaced). Ctrl+Shift+G or the dev menu's Creatures tab
  spawns one ahead (no cutscene). Not saved.
  Look (Ethan: greatly updated): a furred silverback (dark coat, silver saddle down the back, tall crest, black face with
  a heavy brow, sunk glowing amber eyes, a jaw pivot with fangs that opens to roar, swipe and pound, knuckle pads, glowing
  teal spirit cuffs and chest chevrons, a belt with a string of teeth and two bongo drums); health 560.
  `BLOCKGAME_GORILLA=<blocks ahead>[:roar|pound|swipe|hold]` holds one still on the ground ahead of the camera.
- Fur: `game::fur` (reusable; the gorilla is its only user so far). Shell texturing, as in Viva Piñata and Shadow of the
  Colossus: each furred box is drawn `layers` + 1 times, each shell pushed out along the face normals (`shell_mesh`, UVs in
  blocks from the base box so strands line up) and drooping a little; `assets/shaders/fur.wesl` cuts each shell away where
  its height is over the strand's hashed length (strands on a grid of `density` per block, clumped), darkens roots, lightens
  tips, sways the tips in whole pixels. Only the base shell casts shadows. `FurStyle` comes from data (gorilla.ron `coat`);
  `Coat::new` makes the shell materials, `Coat::spawn_box` a furred box, `Coat::set_color` tints it (hurt flash).
- Ropes and hanging vines: `game::rope`. Blocks `rope` and `hanging_vine` are `shape: rope` (hang from the block or rope above,
  `BlockDef::supports`; not in the chunk mesh: `World::rope_events` feeds `rope::Ropes`, which draws each column as one `Strand`
  entity, crossed quads with the block's tile, so a vine is a rope with another tile). Use (E) within `rope::REACH` of a strand
  takes hold; WASD leans the way you want to swing (relative to the view) and builds the swing; Use or Jump lets go with the
  swing's speed (`player::walk` is off while holding, `rope::not_holding`). Pure pendulum in `rope::swing` (`Swing`, `Feel`:
  gravity, damping, pump, `release_boost`, `max_angle`; `Feel::PLAYER` has natural damping); creatures that swing use
  `rope::nearest`, their own `Feel` and `Strand::hold`. Rope: 2 cordage -> 2 rope at the crafting mat; placing rope on a rope adds
  to its bottom. `game::velocity::Velocity` (blocks/s, from Transform movement) is required on `Foe`, `Creature` and `Npc`.
- Quest tracker: `story::tracker`. The journal lists trackable quests (only the main quest for now, `tracker::quests`)
  with a Track / Tracked button; the tracked one's current step shows in a small panel in `hud::TopRight` under the
  weather (hidden in menus, talks and cutscenes). Tracking is on by default; off = story flag `untracked:<id>`.
- Boats: `game::boat`. A rowboat (items.ron `boat`, kind `Machine("boat")`, made at the Carpentry Station from 6 planks,
  4 sticks, 2 cordage once `tier:2` is open; numbers in machines.ron `boat`). Hold it and right click open water to set it
  down (bow the way you look); right click it (or E) to sit at the oars: W / S row, A / D turn, E steps out onto the nearest
  dry ground (else over the side); crouch + empty hand right click takes it back. Saved to `boats.ron`. Sailing rules are pure
  in `boat::sail` (shared with the ghost ships): a `Vessel` floats at the water line, moves one axis at a time only where
  every footprint point is over water at about the same height (`afloat`), and rides the level as it changes. Water = full
  blocks named `water` or `*_water` (`boat::is_water_block`, `Water`); `boat::surface` finds a column's top. Water raised
  without blocks (the Flooded Crypt's tide) goes in `boat::RaisedWater` (hulls over water blocks float up on it, up to 6).
  At the oars `player::walk` is off (`boat::not_rowing`) and `in_water` stays false.
- Ghost ships: `game::ghost_ship` (kinds, spawning and crew looks in `assets/data/ghost_ships.ron`, pure rules in
  `ghost_ship::rules`). Drowned ships that come up out of the water through a flat portal, sail only on water (A* over water
  cells with room to each side, `rules::path`, repathed each second) and make passes at you: in to the start of a run
  `pass_side` to your side, past you `pass_reach` either way, then back the other way (a new way if stuck `STUCK` s). A cannon
  on each side fires a ballistic cannonball (`rules::aim_throw`, `Ball`) when you're off that side within `arc` and
  `fire_range`; it bursts on blocks, water or you (full damage close, less out to `splash`). Crew of npc rigs with the ghost
  look (`combat::Ghost`): captain at the helm, two rowers pulling with the oars, two gunners who rock back when their cannon
  fires; part of the ship, gone with it. Not pilotable. One health pool (fists/tools aimed, sword cuts that reach its side,
  gunshots via `combat::ShotBox`, a box any entity can carry to be hit by guns); a bar under the serpent's; beaten it sinks
  bow first (`rules::Mode::Sink`). The legendary ship (`legendary_ghost_ship`, "The Hollow Regent", `fly: Some(..)`) also
  lifts off after `sail_time` (or when it can't reach you on the water), flies its passes `height` over your head, climbing
  over blocks (`rules::blocked`), and after `fly_time` lands back on its water. Astral places in `spawn.areas` (2, the
  Flooded Crypt) get them after the calm start (`first` 45 s past threat 4, cap 1 growing slowly), on open water `near..far`
  from you; the legend at most once per visit from threat `legendary_threat` (7). They go with the visit; their fall rolls the
  astral loot (tag `TAG | 0x70`). Dev menu Creatures tab: "Ghost ship", "Legendary ghost ship" (on water near you; the legend
  comes up flying if there's none). Not saved.
- Flooded Crypt sea (astral chain 2): dungeons.ron theme `sea: Some((..))` (`delve::SeaDef`) puts water in place of the void
  under its astral islands (`Area::with_sea`, `worldgen::astral::SeaLevels`): block `foul_water` (see-through, not solid) `depth`
  deep over a `bed`, top block `below` under the start island's top (y 748), a rim wall at `SEA_HALF` (`in_sea`); islands are stone
  pillars standing on the bed with a growth tide line; `lows` of plain islands are low pillars (`Isle.low`, top `low_rise` over the
  water, no houses). `Area::is_sea(x, z)` = open water. `game::astral::sea`: the water drains Blood (`poison`/s, `linger` s after);
  the tide (`sea::tide_at`, pure): a bell (`tide_bell`, `gen_placeholder_sounds.py --only tide_`) and notice `warn` s before, then it
  rises `height` blocks over the low pillars, holds, drains, every `every` s from `first`. The tide isn't blocks: a flat sheet of the
  water (`chunk_mesh::sheet_mesh`) rises over the calm water; `sea::Tide { level }` is the water's top now and `Tide::water_at(p)`;
  `player` swims in it (`player::is_liquid` = any see-through non-solid cube). Jumping while swimming against a wall heaves you out
  (`player::CLIMB_OUT`). `BLOCKGAME_TIDE=1` holds the tide full; `BLOCKGAME_CAMERA` now works with `BLOCKGAME_ASTRAL`.
- Next: see `docs/GAMEPLAY_LOOP.md`.

## Testing without a screen

Screenshot and bench runs skip the title screen and open `saves/world1` (`BLOCKGAME_WORLD=<folder>` picks
another, and also skips it in normal runs); `BLOCKGAME_MENU=1|new|load` keeps the title screen up for a screenshot.
`BLOCKGAME_SCREENSHOT=shot.png cargo run` waits for chunk loading to settle, saves a screenshot and quits.
`BLOCKGAME_CAMERA=x,y,z,yaw,pitch` (or `x,y,z,@tx,ty,tz` to look at a point) places the camera first.
`BLOCKGAME_TIME=day:hour` and `BLOCKGAME_WEATHER=rain` set the scene; the clock stands still during a screenshot run.
With `BLOCKGAME_CAMERA` the shot is taken flying (`BLOCKGAME_WALK=1` stands there instead); without it, from the player standing at spawn.
`BLOCKGAME_SLOT=n` starts with hotbar slot n in hand; `BLOCKGAME_SKILLS=n` gives n souls and learns the Magician's first two skills;
`BLOCKGAME_CAST=levitate,light` starts spells; `BLOCKGAME_SKILLTREE=1` opens the tree; `BLOCKGAME_LOOK=fen_stag` turns the camera to the nearest creature of a kind;
`BLOCKGAME_SWING=0.55` freezes the right arm that far through a swing; `BLOCKGAME_LINEUP=1` stands a still model of every creature skin in a row in front of the camera.
In the cloud container: `BEVY_ASSET_ROOT=$PWD BLOCKGAME_SCREENSHOT=/tmp/s.png WGPU_BACKEND=vulkan xvfb-run -s "-screen 0 1280x720x24" ./target/debug/block-game`
(needs `mesa-vulkan-drivers xvfb libxkbcommon-x11-0`).
