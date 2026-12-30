# Changelog

Each version's section is the text of its release page.

## 1.5.3

- `Shift` now fires KERS in electric cars, the same way it fires nitrous (issue #63).
- The mod now supports Coroq (v1.5.1). Coroq needs a few settings and a small file documented in the readme.
- The mod now supports Tequila (v0.7.2), both the classic and the native version (issues #84, #91 and #93). The mod's menu, the mouse and Tequila's own `F10` menu all work. Two lines need changing in Tequila's `bindings.ini`, documented in the readme. Thanks to KHudson4207 for PR #99.
- larp-more-better 0.9: HDR and SDL controller support work again with the mod in, and the game no longer takes 10 seconds longer to start (issues #49 and #96). Thanks to CFinley for PR #101.
- `W` `A` `S` `D` now aim the left stick at any angle in the snap gun, hotwire and prying minigames (issue #58). Press a direction, then tap another key to turn it a little, or hold it to turn it further. It stays where you let go. Before, you only had 8 directions.
- Cutting a container's lock with the grinder now works with the mouse (issue #41). Hold left mouse, then move the mouse down to stay in the pink band.
- You can now turn the map with the mouse (issue #47). Hold right mouse and drag left or right to turn it, up or down to tilt it. A right click still goes back.
- The bulldozer and excavator arm prompt now shows its keys, `Shift` and `Ctrl`. Before, it had a name but no key.
- The grab prompt now shows its key, `T` by default (issues #78 and #89). Before, it only said "Grab", with no key.
- Phone by touch: the dot now stays bigger for as long as you hold the click, also while you drag. Before, it shrank back like a simple click.

## 1.5.2

- Fixed Darner support (issues #75 and #79).
- `F2` is already used by Darner, so the README has the line to put the mod's menu on `F5`.
- Fixed a crash in the pause menu while a save loads, and the Save page not taking the mouse until a restart.

## 1.5.1

- Fixed larp-more-better. Thanks to CFinley for fixing a big part of it (PR #83). I tested it myself.
- The README has the lines to put in `lmb.toml` for 0.9.

## 1.5.0

- Button prompts and the F2 menu now show the same pictures of keys and mouse buttons (issue #35). Before, most keys were plain caps with letters. Pictures from Kenney's Input Prompts, initial PR by CFinley. I added it to F2 menu and fixed some small issues.
- `W`, `S` and the up arrow no longer zoom scopes and binoculars (issues #66 and #71). Now only the scope zoom keys do, the mouse wheel by default. Thanks to CFinley.
- The binocular zoom prompt now shows the mouse wheel, or the keys you set for zoom. Before, it showed the arrow keys (issue #71).
- The reset arrow in the F2 menu is now in the middle of its button.
- The speed limiter (Lab feature) now has a configurable minimum braking power rather than always follow the limit. Default at 90%.

## 1.4.1

- Fixed the speed limiter and cruise control: below 100%, `W` did nothing (issues #51 and #59). Thanks to themirx00, kreezy and CristianS.
- Holding `W` + `S` while stopped now does a steady burnout at any limit above 0%. Thanks to themirx00.

## 1.4.0

- Steering with `A` / `D` while the phone is out or you're in a call no longer turns the camera (issue #44). This started in 1.3.3.
- The middle finger on foot works again, on `B` and on a controller: hold right mouse (LT) on someone, then press `B` (RB). Before, neither did anything.
- Turn signals: `,` for left and `.` for right. Press the same key again to turn them off, or both together for the hazard lights. They stay on until you turn them off. Before, no key worked them. You can change both keys in the F2 menu.
- New experiment, off until you turn it on in F2 > LAB: a **speed limiter and cruise control** for cars, motorcycles and boats. Scroll to set how fast you can go, from 0 to 100% of the vehicle's top speed. `W`, `S` and reversing are all limited, and a small bar shows the limit. Hold middle mouse and scroll up for cruise: the vehicle holds its speed until you press `S`. Before, `W` was always full gas. Built on work by eitchtee.
- You can change the limiter's keys in the new LAB category of the F2 key bindings. It also has cruise on / off and back to your starting limit, with no key until you set one. The starting limit and the bar's place, size and opacity are in the LAB tab.
- Trigger Simulator, for when a minigame gets you stuck: `Shift` + `F2` opens a small window that works a controller's LT and RT with your mouse or keys. It can hold a trigger part way, fill it slowly, follow your mouse or tap it for you. The `?` button explains each mode with examples. You can also open it from the "Stuck?" button in the F2 menu. Before, a minigame the mod doesn't handle needed a controller.
- The gym meter now uses the game's own pink and gray.

**Menus**

- The mouse now works in all of the pause menu: Map, Brief, Progress, Jason & Lucia, Help, Settings, and the save and load pages. Click rows, cards, pictures, tabs and the buttons at the bottom right. Before, only some of it worked.
- Clicking a tab goes straight to it. Before, the menu stepped through every tab on the way.
- The wheel scrolls the list or text under the cursor, and lists stay still when you point at them. Before, they moved by themselves near the top and bottom.
- Settings: click the arrows beside a choice, and click or drag the sliders.
- Map: click a place in the left menu to pin it. You no longer see the mouse cursor and the map's ring at the same time.
- Jason & Lucia: click a character to see them up close, and click anywhere to go back.
- Fixed the lag when opening the map and in the Jason & Lucia animations.
- On ultrawide screens, the top bar and the sides of the Jason & Lucia page now fill the screen, and the mouse works all the way to the edges.

## 1.3.3

**Keys and controls**

- The binoculars come up on right click near people. Before, the same click also locked on to talk, and the binoculars often stayed down. With empty hands or a gun, right click works as before.
- Drone races: `A` / `D` now turn the drone left and right (issue #28). Before, only the mouse could turn it, and slowly. Hold left mouse and move to tilt it, and use `W` / `S` for up and down. While you hold `A` or `D` in a drone, the mouse doesn't move the camera.
- Fixed left click grabbing people on larp-more-better 0.8.1
- With larp-more-better's own keyboard and mouse on, the game now stops at the start with a message that sends you to the README. Before, F2 and the mod's keys just didn't work, with no explanation (issue #33).
- Phone by touch: the dot now grows a little and settles back when you click, so you can see the click land. Before, it only became more solid.
- Button prompts and the F2 menu show a picture of the mouse with the button to press in red, instead of `LMB`, `Mouse 4` or `Wheel ↑` (issue #2). Pictures by ch3bastian, added to the prompts by eitchtee.

**Menus**

- The F2 menu now comes in 13 languages (issue #21): English, French, German, Italian, Spanish (Spain and Latin America), Brazilian Portuguese, Polish, Russian, Japanese, Korean, and Simplified and Traditional Chinese. Pick yours in the new Settings tab. Before, it was only in English.
- The translations were made with AI and no native speaker has checked them yet, so the menu stays in English until you choose another language. The names of the game's own settings are still in English. To correct a line, put it in `mods\native-input\i18n\<language>\menu.ftl`.
- Search in the F2 menu finds actions by their translated or English name.

## 1.3.2

**1.3.2 in short**

- **Nitrous on its own key**, `Shift`, split from the horn. Putting the horn and nitrous on the same key uses the game's own handling, so the horn doesn't sound when you use nitrous.
- **Toggle aim and Toggle interact**, plus a warning when the game's own Aiming or Interact is on Press (issue #4).
- **Camera menu fixed:** CAMERA 1 / 2 / 3 is on `Space`.
- **Mouse in the game's menus** (work in progress).
- **Works with larp-more-better 0.8:** your keys show in prompts again, and the pointer shows in the F2 menu.
- **Works with PandaMart** (tested): no crash, and its page works with the keys and mouse.
- **Trackball support for mods we don't support:** phone apps from other mods that draw their own page over the phone fall back to Trackball. Hold middle mouse and move to step the highlight, and click to select.
- **New LAB tab** for experimental features, starting with analog keyboards (issue #26).

---

**Keys and controls**

- Nitrous has its own key, `Shift`, split from the horn (`E`). If you put both on the same key, the mod uses the game's own handling, so the horn doesn't sound when you use nitrous.
- Toggle aim, in the F2 menu's Mouse / Camera tab: press the aim key once to aim, and again to stop. Use it instead of the game's Aiming = Press.
- Toggle interact, beside it: press once to lock on to someone to talk, and again to let go.
- The game's own Aiming and Interact set to Press (Settings > Controls > Accessibility) break the controls (issue #4). When either one is on Press, the F2 menu now opens on a warning telling you to set it back to Hold.
- The camera menu's CAMERA 1 / 2 / 3 works now. It was on `R`, which only turned on the cinematic camera. Hold `Z` and press `Space` to change camera; `R` still turns on the cinematic camera. While `Z` is held, `Space` does nothing else. It has its own row in the F2 menu, "Next camera (in camera menu)".
- The camera no longer moves while you pick a lock with the mouse.

**Menus**

- The mouse works in the game's menus (work in progress).
  - In the pause menu, the highlight follows the cursor, and the wheel moves it one row at a time.
  - Left click opens the row under the cursor, and a click beside the list does nothing.
  - Right click goes back.
  - In Settings and its pages, rows work the same way, and clicking a tab at the top of Settings or the map switches to it.
  - Not done yet: the buttons at the bottom of the screen (Select, Back…) can't be clicked, and clicking a map tab still steps through the tabs in between.
- The Mouse / Camera tab of the F2 menu now has headings: Camera, Phone, On foot.

**Works with other mods**

- larp-more-better 0.8 (issue #18):
  - Prompts show your keys again instead of Xbox buttons. LMB 0.8 brings its own key icons, and the mod now takes their place.
  - The mouse pointer shows in the F2 menu. LMB 0.8 hid it until you left the game window.
  - There are new install steps for it, as it keeps its settings in `lmb.toml`.
- PandaMart and other mods' phone apps that draw their own page over the phone (PandaMart issue #20, issue #14):
  - Opening PandaMart no longer crashes the game.
  - Its page works with the keys and mouse in Trackball style. To move the highlight, hold middle mouse and move, or use the wheel or the arrow keys. Left click, middle click or `Enter` selects. Right click or `Backspace` goes back.
  - Leaving the page no longer puts the phone away.

**LAB (experimental)**

- There's a new LAB tab in the F2 menu for experimental features. Each one is off by default and does nothing until you turn it on there.
- Analog keyboards (issue #26, thanks to Ego). When this is on, `W` `A` `S` `D` respond to how far you press them: walk slowly on foot, or give part-way gas, brake and steering when driving. It needs the [Universal Analog Plugin](https://github.com/AnalogSense/universal-analog-plugin) and a keyboard it supports. Without the plugin, the keys work as usual and the F2 menu says the plugin is missing.

**Other**

- The mod no longer writes `native-input.log` unless you add `Log = 1` to `native-input.ini`. With logging off, an old log file is deleted at startup.

## 1.3.1

- Fixed taps on fire / throw / attack: the mod made the game read the trigger as a half-pressed stick, so a quick press was not seen as one. Throwing into a bin works again (tap left click at its prompt), a tap in first person no longer starts the aimed throw and cancels it, throwing works with a controller, and Attack works on left click.
- Kicking open a door that can be broken open is now part of Attack. The menu's separate "Kick door open" row is gone, so the kick follows Attack's key. If you already moved Attack to another key, set the Attack row once more and the kick moves with it: until then `R` still kicks, and does one attack.
- The WAINK app (the car scanner) opens by holding middle mouse, as holding D-pad up does on a controller; a click still opens the phone. The mouse aims WAINK's camera at once. Hold `Q` over a car to scan it. The Up arrow no longer opens WAINK, so it can go on another key: WAINK has its own row in the menu's Cellphone tab.
- PlayStation button icons while you use a controller (issue #10). They follow the launcher's Button icons setting (VODKA's PlayStation option); with no setting there, they show when a PlayStation controller is plugged in. `Prompts = playstation`, `xbox`, `keys` or `auto` in the mod's `bindings.ini` picks them instead (read when the game starts). Key caps still show while you use the keyboard and mouse.
- A controller at rest keeps its button icons: they used to flip back to key caps as soon as the sticks stopped moving. Only a key press, a click, the wheel or a mouse move brings the key caps back.
- Keys keep their actions on all of the game's controller presets (Settings > Controls): Default, Classic and Left handed. On Classic, Space used to sprint instead of jumping.
- The weapon and clothes wheels no longer flicker between two slots as you point with the mouse, which made picking a hat hard. The wheel now always points at the middle of one of its 8 slots, a shake of the hand at a border no longer flips it, and the nudge as you let go of Tab no longer picks the slot next to the one you wanted.

## 1.3.0

**1.3.0 in short**

- **Steer with the mouse.** Hold left click to drive cars, bikes and boats and to fly planes and helicopters. There's a new Steering tab for each kind of vehicle with settings.
- **The phone is an interactable touchscreen.** Click to tap, drag to swipe, the wheel scrolls. You can also look around while on the phone in a car holding middle mouse click.
- **Fixed the phone camera and photo mode.** The mouse fully works for both, and photo mode's screenshots get saved into the mod folder.
- **Fixed many shop cameras and some controls:** tattoo and barber cameras, the tuner's garage and the gas pump all now work.
- **New keys in vehicles:** middle finger on `B` (on foot too: right mouse on someone, then `B`), fire truck cannon on `T`, duck on `X`, radio menu on `Q`, right click talks to people.
- **More minigame support:** Wyatt's car gas, the "Building a Life" screws, the prying "Pull" prompt.
- **Migration tool for update:** when a default key changes, a page asks whether to keep your key or take the new one. Resets always go back to this version's keys.
- **Better F2 menu:** Click a key in the keyboard picture to see what's on it, and keys you changed show in gold.
- **Works with more setups:** VIctory Bogdy, and default keys keep their places on AZERTY, QWERTZ and Dvorak keyboards (not tested in game yet).

---

- After an update that changes default keys, the F2 menu opens and lists each change and why it was made. For each one, keep your key or take the new one.
- Vehicles can be steered with the mouse. Hold left click: the mouse steers a car, bike or boat and pitches and rolls a plane or helicopter, and the camera follows. On motorcycles and bicycles, pulling the mouse back or pushing it forward also leans, which can be turned off.
- The menu has a new Steering tab with settings of their own for cars, boats, bikes, planes and helicopters: whether the mouse steers without holding the key, how fast, and for planes and helicopters roll or yaw and inverted pitch.
- Camera now automatically follow cars after a few seconds by default, the old settings is now split into a per vehicle camera follow settings.
- Planes and helicopters fire with `Space`, as left click steers now.
- Ducking in your seat in a car has a key, `X` (hold). It had none before: the controller has it on B, which is `Ctrl`, a bike's lean back.
- The middle finger has a key of its own, `B`. Left click no longer does it while you drive with no weapon out, so steering with the mouse does not make people angry.
- The middle finger works on foot: hold right mouse on someone, then press `B`. Before, only a controller's RB did it there. Its key is in the menu under On foot.
- The fire truck's cannon is on `T`, so you can steer with left click and spray at the same time. Its key is in the menu under Cars / bikes / boats.
- Right click talks to people from a vehicle, as it does on foot. Its key is in the menu under Cars / bikes / boats.
- The Up arrow no longer opens the phone. Middle mouse still does. Apply a second binding on up arrow for the phone if you want that back.
- A middle click with the phone out no longer also sends "open phone" and "switch character" for a moment.
- The "Pull" prompt of the prying minigame at the start of the story shows both mouse buttons, as both have to be held. It showed only the right one.
- In early chapter 2, when you rev Wyatt's car outside the motel, the gas can be held inside the pink band. Hold `W` and move the mouse: a pink meter shows how much gas you give, up is more. Below its black line is the band's range, and the top of the meter is full gas, which starting the car needs. `W` alone always gave full gas there and went past the band.
- The screws in "Building a Life" turn with the mouse: move it along the arc, and the stick stays where you leave it. `W` `A` `S` `D` turn them too (they did nothing there before). The prompt says Mouse.
- Shop cameras turn with the mouse. At the tattoo parlor and the barber the camera stays where the mouse leaves it, left mouse zooms in and right mouse zooms out, and `W` / `S` change the styles (`ShopListUp` / `ShopListDown`). Only the camera screen takes the mouse: the shop's other screens keep the menu pointer and its left click. In the tuner's garage the camera circles the car, and at the gas pump it turns with the mouse while you refuel.
- The gym's tap (left mouse in a set) has a line of its own, `GymTap`, and a row in the menu.
- In a vehicle, the radio and vehicle settings menu is now on `Q` by default (hold it), which is easier to reach while driving. On foot the radio is still on `Y`.
- The phone's camera works with the mouse: it turns the camera, left click takes the photo, the wheel zooms, and the Left / Right arrows change the filter. The prompts show those keys.
- Photo mode in the pause menu works too: the mouse turns the camera and the wheel zooms. "Save photo" now saves a PNG, in `mods\native-input\photos`.
- In the menu's keyboard picture, a click on a key keeps it selected until you click it again, and a click on one of the bindings listed under it finds that binding in the list.
- Bindings on a key that is not their default are shown in gold in the list under a key.
- The phone is a touchscreen: with it out the mouse is your finger, shown as a dot. Click to tap, hold left mouse and move to drag or swipe, or turn the wheel to scroll. Hold middle mouse to turn the camera; let go and it goes back the way it faced, as when you let go of the stick. With a controller the dot never shows.
- The phone's touchscreen can be used by itself, without the mod's keyboard and mouse: set `PhoneOnly = 1` in `mods\native-input\native-input.ini`. It is the same DLL and the same switch in every launcher, for those who keep the launcher's own keys, TrueKeys or a controller. The menu (`F2`) then has only the dot's speed, color and opacity.
- "Phone by mouse" in the menu changes between this (Touch) and the way it was (Trackball: hold middle mouse and move, click it to select).
- The dot's color and opacity can be picked in the menu. `PhoneDotColor` in `bindings.ini` takes any other color, as RRGGBB.
- "Phone step distance" also sets the dot's speed. The default is now 70 (was 50); if you are updating, its Reset button sets it.
- In Trackball, the press that takes the phone out can stay down and move the selection right away.
- The mod now works with VIctory Bogdy (tested with V2.5). Before, that launcher's own keyboard and mouse stayed on, and keys such as `V` did both the mod's action and the launcher's. Its Bogdy Menu opens on `F2`, as the mod's menu does: the README has how to move either one.
- `V` always leaves first person. The launcher's own first-person option (`F7`, its menu or its settings file) used to force the view back each frame; with the mod that option now does nothing.
- AZERTY, QWERTZ, Dvorak and other keyboard layouts start with the default keys in the same places as on a US keyboard: `Z` `Q` `S` `D` to walk on AZERTY, `,` `A` `O` `E` on Dvorak. The map stays on `M`. Keys you already have are not changed: the README has how to get the new ones. Not tested in game on these layouts yet: please report what you find.
- The menu's defaults and its reset buttons now always use the keys of the version you have installed. Before, they went back to a copy of your file from the first time you changed a key, so a default that changed in an update (the fire truck's cannon, for one) still showed and reset to the old key. That copy, `native-bindings.ini.default`, is deleted at the start.

## 1.2.1

- The camera menu (hold `Z`) changes tabs with `Q` / `E`, as the other menus do, and its prompts show those keys.
- The mod now works with larp-more-better (tested with v0.5.1), where it did nothing before. That launcher's own keyboard and mouse has to be off: the README has the lines for its `env.ini`, and the log names them when they are missing.
- The flashlight has a key of its own: `H` on foot takes it out and puts it away. While aiming `H` is still the weapon flashlight, and in a vehicle the headlights.

## 1.2.0

- Meditation can be played with the keyboard and mouse. Hold right mouse to breathe in and let go to breathe out, with no meter; then WASD moves the left mark and the mouse the right one.
- Meditation's prompt shows its keys. Prompts for a whole stick were blank.
- Weapons and items on keys, without the weapon wheel: `1` sidearms, `2` long guns, `3` melee weapon, `4` explosives, `5` binoculars, flashlight and fishing rod. `Shift+1` smokes the one picked in the wheel, `Shift+2` to `Shift+5` put the mask, body armor, glasses and hat on or off, `Shift+6` drops the bag, `Shift+7` and `Shift+8` put the bike helmet and headphones on or off, and the key left of `1` takes Zombix (with `Shift`: adrenaline). Each has its own row in the menu.
- Keys can be bound with Shift, Ctrl or Alt held (`Shift+2`).

## 1.0.2

- The vehicle menu (hold Y in a vehicle: radio, vehicle settings) can be worked with keys: five new rows under Vehicle general, for up, down, left, right and select. Select is on Space, the others have no key until you give them one. The mouse still works as before.
- The cinematic camera (hold Z, then R) no longer leaves the picture blurred with every key dead.

## 1.0.1

- The phone by mouse: the distance for one step goes up to 120 again, for a slower selection, and is 50 until it is changed.
- Saving a key or a setting tries again for a moment when another program has the file open.
- The log says so when the launcher has not connected the game's input after 30 seconds.

## 1.0.0

First release. Native keyboard and mouse for the Xbox Series build 1.0.2.1, as one DLL for the
launcher's `mods` folder. Played with VODKA and LARP.

- Real keyboard and mouse bindings in the game's own controls, with 1:1 mouse look and key prompts.
- Smooth aim through a scope, where the stock mouse camera moves in big steps, with its own sensitivity.
  Hold Shift while zoomed in for steady aim, at 30% of it; the key and the amount can be changed.
- The phone by mouse: hold the middle button and move to move the selection, click it to select.
  The distance for one step can be changed in the menu.
  The middle button also brings the phone up in bed.
- A menu on F2, beside the game: click a key to change it, + for a second one, search by action or key.
- Controllers keep working through the launcher.
