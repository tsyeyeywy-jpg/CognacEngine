# Cognac Trainer

This optional story-mode plugin uses ViceHook 0.28.1 on Xbox Series build 1.0.2.1. Make a separate manual save first. Changes to money or mission progress may be autosaved.

## Controls

Press F4 to open or close the menu. Use the arrows, Enter and Esc, or the number pad with Num Lock on. Use 8 and 2 to move, 4 and 6 to adjust, 5 to select and 0 to go back. Q, E and Tab cycle between sections. F10 takes priority.

## Features

- Player restores health, clears the wanted level and toggles God Mode, infinite stamina and police attention. Reset Effects also turns off infinite ammo. These effects continue while F4 is closed and stop on a change of character.
- Money lets you select Wallet, Stash or Checking and an amount from $1,000 to $1,000,000. Select Add Money twice within five seconds. The game may cap or decline deposits, particularly before the bank account opens.
- Missions lists named, currently offered story missions that do not start automatically. Return to free roam first. Choose a mission and select Skip Mission twice. A change in mission or character cancels the confirmation.
- Vehicle Spawner offers 232 entries in 30 classes. Choose a class, model, distance and whether to enter the new vehicle. Spawn in an open area in free roam. Release Vehicle hands the last vehicle back to the game.
- Vehicle Workshop repairs, washes and paints the current vehicle. Paint uses the nearest available body color.
- Weapons offers 117 items across 15 categories including tools. Infinite Ammo uses the infinite clip where supported. The game may refuse unavailable items.
- Teleport travels on foot in free roam. Place a marker on the map, close the map and select Go to Waypoint. Esc cancels travel. Slots A–C remember positions during this session. Return Trip takes you back to the previous point of departure.
- Weather & Time offers ten weather choices, a clock, lightning and five scene presets. Apply Scene sets the weather and time together. Natural Weather also unfreezes time.
- Wardrobe changes complete outfits only. Choose a collection and outfit and select Wear Outfit. Save Current Look stores the current outfit in slot A, B or C for this character during this session. Original Outfit restores the look worn before the first change. Some combinations may fit differently.
- Character Models switches to a temporary actor in free roam on foot. Confirm twice. Make a manual save first. Return to your own character before manually saving, reloading plugins or starting a mission. While a model is active, the trainer asks ViceHook to defer autosaves and switches back if one is queued. Pause-menu saves are outside this mechanism. Switching characters clears outfit slots and player effects.
- Preferences changes the screen edge, accent color, row density and hints for this session. Free Roam Autosave requests the game's autosave slot every 3 minutes by default. Choose Off, 3, 5 or 10 minutes. A completed game autosave restarts the timer. Requests wait during missions, combat, travel, temporary model use or an active save.

## Build and verification

The build uses the pinned [vehicle and model index](https://github.com/0x000NULL/vicehook/blob/v0.28.1/menu/spawnlist.h) and [weapon index](https://github.com/0x000NULL/vicehook/blob/v0.28.1/menu/weaponlist.h) from ViceHook under its MIT license.

Run build.ps1 on Windows x64 with Visual Studio C++ Build Tools and the Windows SDK. It verifies the pinned [ViceHook release](https://github.com/0x000NULL/vicehook/releases/tag/v0.28.1) and [mission index](https://github.com/0x000NULL/vicehook/blob/v0.28.1/menu/storylist.h), builds CognacStory.asi, renders the banner and runs simulated tests. The tests use no game files or saves.

Keep the contents of the output folder together in runtime\mods, including LICENSE and NOTICE.md for ViceHook and Story\Inter-LICENSE.txt. Use a single copy of ViceHook. Disable mod loading in the launcher to start without plugins. Moving CognacStory.asi out of mods while the game is closed disables only this menu.
