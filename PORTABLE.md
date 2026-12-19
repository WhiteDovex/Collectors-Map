# Collectors Map 0.8.25 • Single-player test build

## Settings

Use Up and Down to highlight a group, Right to open it and Back to return to the same selection. By default the preview narrows from all pins to the highlighted group and then its category.

- **Collections** includes Collectible Cards, Kenton's Treasures, exploration, art and rare finds.
- **Activities** includes sports, stunts, standout vehicles, vehicle targets, missions and robberies.
- **Locations** includes local places, properties, services, food, shops and standard pickups.
- **Settings** opens directly. Press Up from Collections to reach it.

Open **Collectors Map > Settings** at the bottom of the list. Press D-pad Right or the keyboard Right arrow on a highlighted row to switch between ON and OFF. Cross (X) is the game destination button. Back returns to Settings in the category list. Preferences are saved in `%LOCALAPPDATA%\CollectorsMap\settings.ini` and shared across supported launchers for your Windows account.

- **Icons always on** starts off. Enable it to show the full filtered catalog across pause-map tabs and submenus. Stock tabs retain control of navigation.
- **Show collected**, **Fade collected**, **Standard loot**, **Standard vehicles** and **Standard weapons** start on. They affect marker visibility and appearance on both maps. The location lists stay available.
- **Hover cards** and **Snap to icons** start on. Each can be disabled independently.
- **Nearby on minimap** starts off. This experimental overlay requires compatible ScriptHook VI player and camera queries. It draws nearby icons during gameplay without setting destinations. It estimates the default on-foot radar scale, uses a 100 m search radius and skips overlaps and the player arrow. Driving, zoom changes, custom HUD settings and hidden radar may cause misplaced or unwanted icons. Turn it off if the overlay drifts.


Under Collectors Map, open Collections, select Kenton's Treasures, then Gold Doubloon. Press Right on a highlighted category to enter it. Pick a range (1-48, 49-96 or 97-99), then a location. Back returns to the previous selection. Down from Settings wraps to Collections.

The game renders the map and navigable lists. The DLL draws icons beside the rows through Present, with a transparent click-through strip as a desktop fallback. It uses the standard 16:9 UI scale and shows up to 10 native rows at once. Moving beyond either edge loads the next block while preserving the logical selection. Windowed or borderless mode is recommended. Exclusive fullscreen, a custom safe area or a different UI scale may hide or misalign the strip. Hover over Collectors Map for an overview of all categories at the current zoom. Highlight a category to narrow the icons immediately, back out to broaden the view, or switch tabs to hide them. Zoom in to separate nearby locations that share screen space. The selected icon is larger. Pins extend into the balance and control areas. The icon worker samples small screen regions inside the foreground game client for balances, controls, native toolbar visibility, sidebar chevrons and the border and title of native tutorial popups. It discards the pixels after detecting HUD shapes. It uses a local pixel mask to leave text and badge shapes visible. No images are saved. The overlay still sits above the game, so unusual UI layouts or unavailable window pixels can affect the result. Standout Vehicles use the saved vehicle type to choose car, bike, boat, plane or helicopter icons. Pan or zoom to see distant icons. Highlighting a location asks the native map to pan to it once. It does not create a Destination pin. Confirm an individual location to request a waypoint. Hold the reticle over a visible icon for a moment to inspect its card. The overlay is click-through. On a location list the selected row controls centering. On the rail or a category the reticle can center nearby markers without setting a waypoint.

This build uses the saved IGN Leonida atlas and index from the earlier local mod, GTAVIMap data by jeanropke (https://jeanropke.github.io/GTAVIMap/), and supplemental local POIs. The 9,945 visible locations include data from multiple sources. The current live IGN catalog and redistribution permissions have not been verified.

Use the single file **collectors_map.dll** on Windows x64. The catalog and marker adapter are built in. There is no separate map window.

## Compatibility

On supported ScriptHook VI 1.12 installations the pause-map markers draw during Direct3D 12 presentation. The last `pause pins via` entry in collectors-rail.log shows whether the game used D3D12 Present or the desktop fallback. The fallback can drift while panning. The hover card, sidebar and gameplay minimap use the desktop overlay on both paths.

- The runner must call `victory_on_title_mapped` with the v1 mapping information before the game starts and keep the module loaded. The DLL checks the game image for the supported Xbox Series master 1.0.2.1 layout.
- Automatic progress and manual waypoint requests require ScriptHook VI with a compatible v1 API (1.12 or later) and build 1794606036. The live camera projection and sidebar visibility still need in-game verification.
- Use offline. SixM is excluded. No Kitty-specific setting is required. Compatibility with every fork has not been tested.

## Installation

1. Close the game and back up any previous Collectors Map files. Disable the old `collectors-map.asi` if installed.
2. Add the DLL once to the runner's host DLL list. On forks using `LARP_LOAD_DLLS`, append its absolute path to the semicolon-separated list before the runner starts. Keep existing entries. If your launcher resets the list, use its own host DLL configuration.
3. In Pause → Map, choose the three-line icon between Exploration and Vehicles. Check that the car opens Vehicles, the pistol opens Ammu-Nations, and the final two entries open Style and Food & Drink. Check the same order going back up.

Look for `collectors-rail.log` in the runner's logs folder or working directory. To remove the mod, close the game, remove the DLL entry and restore any previous files you backed up.

## Location matching

The 125 Cocaine Flamingos use saved IGN numbers matched one-to-one to nearby game coordinates. Locations in close pairs are estimates. Gold Doubloon follows the numbered location keys in the places data. The 269 meteorites with coordinates in the saved IGN media index are ordered by number. The remaining 37 local points appear under Other fragments, with no assumed IGN number. The importer uses proximity to match some names to game coordinates, including style pickups, hoops and meteorites. These matches are estimates. Nearby items can be ambiguous. For 4,513 XY-only points the mod uses the native terrain height when available and the current map center height while waiting. Explicit elevations are preserved.

## Reticle and pickup status

Rest the center circle on a visible collector marker for about 120 ms. The mod requests one native pan to the nearby point and shows a card until the reticle moves away. Hover never sets a destination. Confirming a location in the list still targets the highlighted row. Zoom closer to separate overlapping markers.

Cards show the name, category and an available location hint (6,431 entries). There are no photo downloads or manual completion controls. The optional ScriptHook VI adapter reads collection counts in batches of 16 every 100 ms of script time. Allow about four seconds for a full refresh, longer if scripts pause on the map. The DLL never writes to the save.

The catalog maps 623 individual IDs across 480 cards, 99 Gold Doubloons and 44 basketball hoops. A positive count fades the pin while preserving its hue and adds a Completed badge. Unsupported entries, including vehicles, and unavailable counts retain their original colors without a status badge. Coverage and reticle alignment still need confirmation in game.

Standard weapon pickups use white icons with black outlines. Unique weapon variants retain gold icons. The hunter-stand pickup uses the in-game Laird 350 Sniper label.

The overview still shows every group. Standard Weapons, Standard Vehicles and Standard Loot use neutral icons. Standout Vehicles and Unique Weapons keep their own filters. Vehicle Targets, Vehicle Services, Style Shops, Style Collectibles and Special Finds separate other roles. Special Finds includes rewards and named gold items without assigning a rarity. The importer merges matching names or reviewed aliases within 25 world units of a corresponding unique entry.

## Easter eggs

Collectors Map > Activities > Missions > Easter eggs contains 324 stops. Open Quest Lines for numbered walkthroughs. Follow each card for timing, puzzle clues and return visits. Numbers describe a suggested route, not tracked quest progress. The other folders group discoveries by theme. Vice City Portals appears only under Quest Lines.

The route order and notes use these guides:
- [President's Bunkers](https://www.videogameschronicle.com/guide/gta-6-presidents-bunker-questline-walkthrough-all-locations-codes-puzzles-and-rewards/0/)
- [Vice City Portals](https://www.videogameschronicle.com/guide/gta-6-vice-city-retro-easter-egg-walkthrough-rewards/)
- [Ghost Ship and Cursed Knife](https://www.videogameschronicle.com/guide/gta-6-cursed-knife-ghost-ship-easter-egg-walkthrough/)
- [Killer Karen](https://www.videogameschronicle.com/guide/gta-6-killer-karen-mission-guide/)
- [Circles of Hell](https://www.pushsquare.com/guides/gta-6-satan-walkthrough)
- [Grayson Ghost Cat](https://gta6smash.com/news/gta-6-ghost-cat-grayson-pet-cemetery/)

The December 18, 2026 review added 20 locations and updated 32 existing cards using [GTABase](https://www.gtabase.com/gta-6/map/?feature=easter-eggs) and [GTA6Map.city](https://gta6map.city/). Community coordinates and event conditions may vary in game. The DLL makes no network requests.

The reviewed additions and hints are recorded in data/egg_sources.tsv in the source package. IDs starting with s- refer to GTA6Map.city secrets, the rest to GTABase markers. Rebuild with expand.py followed by hover.py and progress.py. New locations are checked against the whole catalog for matching names and coordinates and against nearby Easter eggs. Existing pins retain their original game coordinates.
