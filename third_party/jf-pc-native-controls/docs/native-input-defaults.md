# Native Keyboard & Mouse: Default Settings and Bindings

Native input feeds keys and mouse buttons into the game's **own** control system, as the keyboard and mouse they are, instead of turning them into a pretend controller. It is a port of [Night6767/NativeKeyboardandMouse](https://github.com/Night6767/NativeKeyboardandMouse) build 22p (`GPL-3.0-or-later`).

This page describes the mod's shipped keys and how they behave. The [README](../README.md) has the install steps.

---

## The Files

The bindings are `mods\native-input\native-bindings.ini`. If the file is missing at start, the mod writes it from the shipped defaults, [`native-bindings.example.ini`](native-bindings.example.ini). Change it in the mod's menu (F2) or by hand. `bindings.ini` beside it holds the aim settings (`AimSensitivity`, `ScopeSensitivity`, `SteadyAimSensitivity`, `PhoneMouseMode`, `PhoneMouseStep`, `PhoneDotColor`, `PhoneDotOpacity`, `InvertY`, `AimToggle`, `InteractToggle`, `VehicleAutoCenter`), not keys.

**Other keyboards.** The keys on this page are a US keyboard's. When the mod writes the file, it looks up the Windows keyboard layout and takes the keys in the same places, so AZERTY walks on `Z` `Q` `S` `D`, QWERTZ has `Y` and `Z` swapped, and Dvorak walks on `,` `A` `O` `E`. Only the map stays on the key named `M`. A file that is already there keeps its keys: to get them for your layout, close the game, delete `native-bindings.ini` (your own key changes go with it) and start it again, or use **Reset all** in the menu. Do the same after changing to another layout.

The mouse always turns the camera directly (1:1): there is no emulated stick.

**When it does not install.** On a title build other than the one it was written for, with a bindings file that is empty or cannot be written, or when a hook cannot be placed, `native-input.log` gets a warning and nothing is changed in the game.

Movement is always analog (`MoveUp` / `MoveDown` / `MoveLeft` / `MoveRight` drive the left stick). All four `Move*` lines must exist in the file at start.

---

## The Menu (F2)

The rows are the lines of `native-bindings.ini`, in the classic PC control groups.

**The menu's key** is `MenuKey` in `mods\native-input\native-input.ini` ([`native-input.example.ini`](native-input.example.ini) is the default file). It takes `F1` to `F24` and is read when the game starts. `F5` to `F10` are best left alone: the mod and the launchers use most of them. Anything else falls back to F2, with a warning in `native-input.log`.

**The menu's language** is in its Settings tab, between two arrows: the 13 the game has. It is `Language` in the same file: `auto` takes Windows' own if the mod has a checked translation, else English. None of the translations is checked yet, so each shows only once chosen. A file `i18n\<language>\menu.ftl` beside it corrects or adds a language.

**The phone alone**: `PhoneOnly = 1` in the same file leaves everything below out but the phone by touch (`phone_only.rs`, `phone_mouse.rs`).

- Click a key, then press its new key, mouse button or wheel direction. The **+** adds a second key. **Esc** cancels.
- **Right click** a key to remove it. The menu asks first, as it does for the row's **X**.
- A **yellow** key is not the default, and a yellow **+** is where a default key was removed. The default is what the row's reset gives back: the mod's own key for that row, in the version you have installed.
- The **keyboard and mouse** at the right light up the keys in use; point at one to see everything on it. A **category** button limits both the list and the keyboard to that category, and a search to what it finds.
- The search takes keys only after a click on its box. **Esc** clears it.
- The two buttons at the end of a row put its defaults back or take all its keys off. Movement keys and both directions of an `Axis` line keep one key.
- After a change the note at the bottom says which other rows use the same key ("Also used by: ...").
- **Esc** always pauses. The **Pause** row is the extra key (**P**).

**Unsupported game settings**: the game's own **Aiming** and **Interact** (Settings > Controls > Accessibility) set to **Press** break the controls. The menu opens on a warning when either is, and again whenever they change (`gamesettings.rs` reads the game's profile save). Set them back to **Hold** and use the second tab's **Toggle aim** (`AimToggle = 1`) and **Toggle interact** (`InteractToggle = 1`) instead.

**Changes take effect without a restart**, from the menu and by hand. Left to a restart: a line for a controller button, an action or an `Axis` that had none when the game started, and the `@` anchors.

The game's button prompts show the bound key. Every key has a prompt icon of its own, so an action moved to a key that no controller button uses still gets the right cap. A picture of several directions (a TV's volume) shows the first key of each direction, not the arrows.

The pictures of keys and of the mouse are from Kenney's Input Prompts, in the prompts and in the F2 menu alike. A numpad key has a small grid of squares in its top right corner. A key without a picture shows its name on a plain cap.

---

## One Key per Action

The defaults give each action one key (or one mouse button), following the classic PC layout from the previous game in this series:

- **A line for a named action starts with `none,`** (`INPUT_DIVE = none, Ctrl`). `none` takes the controller button's keys off that action, then the listed keys are added. Without it the action would also answer to every key on its controller button, which gives keyboard doubles (dive on both Ctrl and the cover key).
- **Controller button lines carry one key.** Jump is **Space** only (`A = Space`). Crouch is **Ctrl** only (`B = Ctrl`, and `INPUT_DUCK = Ctrl @ INPUT_JUMP` asks for the on-foot duck by name).
- **Menu lines have no `none`.** `INPUT_FRONTEND_ACCEPT` / `INPUT_CURSOR_ACCEPT` are **LMB**, and `INPUT_FRONTEND_CANCEL` / `INPUT_CURSOR_CANCEL` are **RMB**. Without `none`, a controller's buttons and their keys (Space, Ctrl) still work in menus.
- **Rebinding keeps it that way.** In the menu, a new key for a named action (not a menu one) writes `none, <key>`. A new key for a controller button line replaces its first key and keeps the others.

A few default lines have no `none` because the action has no controller mapping to take keys from, or only adds to one: the wheel lines, `INPUT_RELOAD = R`, `INPUT_ACCURATE_AIM = Mouse3`, `INPUT_DUCK`, and the actions the bindings create a mapping for (`INPUT_VEH_PUSHBIKE_PEDAL`, `INPUT_VEH_PUSHBIKE_SPRINT`).

---

## Default Bindings

These are the defaults of [`native-bindings.example.ini`](native-bindings.example.ini), in the tab's order. "Lines in the file" are the lines a row changes together; the key shown is the first line's.

### General

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Pause (Esc always works too) | P | `Menu` |
| First / Third person | V | `CameraView` |
| Cinematic camera (in camera menu) | R | `INPUT_CINEMATIC_CAM` |
| Next camera, CAMERA 1 / 2 / 3 (in camera menu) | Space | `INPUT_NEXT_CAMERA` |
| Focus (on animals) | RMB | `INPUT_FOCUS_CAM`, `INPUT_FOCUS_CAM_HOLD`, `INPUT_INTERACT_LOCKON` |
| Special ability | Caps Lock | `INPUT_SPECIAL_ABILITY` |
| Character selector (hold) | Alt | `INPUT_SHOW_SWITCH_CHARACTER` |
| Radio on foot (hold) | Y | `INPUT_PLAYER_MENU` |
| Radio on / off (on foot) | E | `INPUT_ON_FOOT_RADIO_ON_OFF` |
| Radio volume down (in radio menu) | Q | `INPUT_HUD_QUICK_SELECT_AUDIO_VOLUME_DECREASE` |
| Radio volume up (in radio menu) | E | `INPUT_HUD_QUICK_SELECT_AUDIO_VOLUME_INCREASE` |
| Radio tab left (in radio menu) | Wheel up | `INPUT_HUD_QUICK_SELECT_AUDIO_SELECTION_PREV` |
| Radio tab right (in radio menu) | Wheel down | `INPUT_HUD_QUICK_SELECT_AUDIO_SELECTION_NEXT` |
| Next character (in selector) | Middle mouse | `INPUT_SCRIPT_RB`, `INPUT_SWITCH_CHARACTER` |
| Map | M | `View` |
| Minimap (hold for camera menu) | Z | `DpadDown` |
| Context action / Interact | E | `INPUT_CONTEXT`, `INPUT_LOOT`, `INPUT_LOOT2`, `INPUT_CONTEXT_Y`, `INPUT_INTERACT_LOCKON_Y`, `INPUT_INTERACT_LOCKON_ROB`, `INPUT_SHOP_BUY`, `INPUT_MINIGAME_ACTION` (keypads), `INPUT_SCRIPT_RDOWN` (scene prompts) |
| Binoculars / flashlight / fishing rod | 5 | `WeaponSlot7` |
| Flashlight (on foot, not aiming) | H | `WeaponFlashlight` |
| Take a smoke (the one picked in the weapon wheel) | Shift+1 | `ItemSmoke` |
| Take Zombix | the key left of 1 | `ItemPills` |
| Adrenaline shot | Shift + the key left of 1 | `ItemAdrenaline` |
| Mask on / off | Shift+2 | `ItemMask` |
| Body armor on / off | Shift+3 | `ItemArmor` |
| Glasses on / off | Shift+4 | `ItemGlasses` |
| Hat on / off | Shift+5 | `ItemHat` |
| Drop bag | Shift+6 | `ItemBag` |
| Bike helmet on / off | Shift+7 | `ItemHelmet` |
| Headphones on / off (with their radio) | Shift+8 | `ItemHeadphones` |
| Menu select | LMB | `INPUT_FRONTEND_ACCEPT`, `INPUT_CURSOR_ACCEPT` |
| Menu back | RMB | `INPUT_FRONTEND_CANCEL`, `INPUT_CURSOR_CANCEL`, `INPUT_GAME_MENU_CANCEL` |
| Menu tab left | Q | `INPUT_FRONTEND_LB`, `INPUT_GAME_MENU_TAB_LEFT`, `INPUT_GAME_MENU_TAB_LEFT_ALT` (shops, wardrobe) |
| Menu tab right | E | `INPUT_FRONTEND_RB`, `INPUT_GAME_MENU_TAB_RIGHT`, `INPUT_GAME_MENU_TAB_RIGHT_ALT` (shops, wardrobe) |
| Scroll menu text | Wheel | (built in) |
| Shop styles up / down (tattoo, barber) | W / S | `ShopListUp` / `ShopListDown`: the controller's D-pad up / down on a shop's camera screen |
| Gym tap (in a set) | Left mouse | `GymTap`: the controller's A while a gym set is up |
| Trigger simulator: pin up / down | Wheel up / down | `TriggerBoxPinUp` / `TriggerBoxPinDown`, only while it holds a trigger on Pin |
| Trigger simulator: bigger pin steps (held) | Shift | `TriggerBoxBigStep`: 5% a step instead of 1% |

### On foot

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Move forward | W | `MoveUp` |
| Move back | S | `MoveDown` |
| Move left | A | `MoveLeft` |
| Move right | D | `MoveRight` |
| Sprint | Shift | `LS` |
| Jump | Space | `A` |
| Enter / Exit vehicle | F | `Y` |
| Crouch / Stealth | Ctrl | `B`, `INPUT_DUCK` |
| Look behind | C | `RS` |
| Dive | Ctrl | `INPUT_DIVE` |
| Middle finger (aiming at someone) | B | `INPUT_0xE2B557A3` |

### Combat

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Aim | RMB | `LT` |
| Close aim (sights / optic, while aiming) | MMB; `C` too (`RS`) | `INPUT_ACCURATE_AIM` |
| Take cover | Q | `RB` |
| Detonate | G | `INPUT_DETONATE` |
| Reload | R | `X`, `INPUT_RELOAD` |
| Attack | R | `INPUT_MELEE_ATTACK_LIGHT`, `INPUT_MELEE_ATTACK`, `INPUT_MELEE_ATTACK_COMBO`, `INPUT_MELEE_GRAPPLE_ATTACK_LIGHT`, `INPUT_MELEE_GRAPPLE_ATTACK`, `INPUT_MELEE_ATTACK_HEAVY`, `INPUT_MELEE_GRAPPLE_ATTACK_HEAVY`, `INPUT_MELEE_GRAPPLE_ATTACK_HOLD_ON`, `INPUT_MELEE_ATTACK_HOLD_ON` |
| Grab | T | `INPUT_MELEE_GRAPPLE`, `INPUT_MELEE_GRAPPLE_HOLD_ON`, `INPUT_MELEE_GRAPPLE_AUTO_GRAB`, `INPUT_MELEE_GRAPPLE_RELEASE` |
| Block / Dodge | Space | `INPUT_MELEE_BLOCK`, `INPUT_MELEE_COUNTER` |
| Fire weapon | LMB | `RT` |
| Weapon wheel | Tab | `LB` |
| Weapon wheel tab (weapons / items) | E | `INPUT_HUD_QUICK_SELECT_NEXT_WHEEL` |
| Previous item in slot (in weapon wheel) | Wheel up | `INPUT_HUD_QUICK_SELECT_PREV_ITEM` |
| Next item in slot (in weapon wheel) | Wheel down | `INPUT_HUD_QUICK_SELECT_NEXT_ITEM` |
| Sidearms | 1 | `WeaponSidearms` |
| Long guns | 2 | `WeaponLongGuns` |
| Melee weapon | 3 | `WeaponSlot6` |
| Explosives | 4 | `WeaponSlot5` |
| Sidearm 1 toggle, Sidearm 2 toggle | none | `WeaponSlot1`, `WeaponSlot2` |
| Long gun 1 toggle, Long gun 2 toggle | none | `WeaponSlot3`, `WeaponSlot4` |
| Bare hands | none | `WeaponSlot8` |
| Swap items in hands (one in each) | Wheel (not while aiming), Left | `INPUT_ITEM_HAND_SWAP` |
| Switch shoulder | X | `INPUT_SWITCH_SHOULDER` |
| Scope zoom in | Wheel up | `INPUT_SNIPER_ZOOM_IN_SECONDARY` |
| Scope zoom out | Wheel down | `INPUT_SNIPER_ZOOM_OUT_SECONDARY` |
| Steady aim (hold, zoomed in) | Shift | `SteadyAim` |
| Weapon flashlight (while aiming) | H | `INPUT_WEAPON_SPECIAL` |
| Tag target (binoculars) | LMB | `INPUT_TAG_TARGET` |

At a door to break open, the Attack key (`R`) kicks it and the prompt shows it.

While the weapon wheel is held, the mouse points at a slice, and the wheel (or LMB / RMB) cycles the items in it.

In a fist fight, tap R for a light attack and hold it for a heavy one, grab with T and block or dodge with Space. R still reloads, and LMB still fires and throws. Attack can be moved to LMB in the menu. Grab is not on LMB by default: a click grabbed passers-by.

### Vehicle general

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Vehicle settings (hold) | Q | `INPUT_VEH_OPEN_VEHICLE_MENU` |
| Vehicle menu up (radio / settings) | none (mouse) | `VehicleMenuUp` |
| Vehicle menu down | none (mouse) | `VehicleMenuDown` |
| Vehicle menu left | none (mouse) | `VehicleMenuLeft` |
| Vehicle menu right | none (mouse) | `VehicleMenuRight` |
| Vehicle menu select / on / off | Space | `VehicleMenuSelect` |
| Headlights | H | `INPUT_VEH_HEADLIGHT_NEXT` |
| Hook / unhook trailer | T | `INPUT_VEH_TOGGLE_HOOK_ATTACH` |
| Arm up | Shift | `Axis INPUT_VEH_ARTICULATED_ARM_MOVE_UD` |
| Arm down | Ctrl | `Axis INPUT_VEH_ARTICULATED_ARM_MOVE_UD` |
| Claw | LMB | `INPUT_VEH_ARTICULATED_ARM_ATTACHMENT` |
| Hotwire right ring left / right | Left / Right arrow | `Axis INPUT_0xBD2044F6` |
| Hotwire right ring up / down | Up / Down arrow | `Axis INPUT_0x1AAAE62A` |

With the vehicle menu open, the mouse moves between its rows and through the choices; the keys above do the same. A key pressed in that menu does only that until it is let go: RMB on `VehicleMenuSelect` does not aim there, `W` on `VehicleMenuUp` does not accelerate. A key already held when the menu opens keeps its usual use.

### Cars / bikes / boats

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Accelerate | W | `INPUT_VEH_ACCELERATE`, `INPUT_VEH_CAR_ACCELERATE`, `INPUT_VEH_BOAT_ACCELERATE`, `INPUT_VEH_OAR_DRIVEN_BOAT_ACCELERATE`, `INPUT_VEH_UNDOCK_FROM_ACCELERATE` |
| Brake / Reverse | S | `INPUT_VEH_BRAKE`, `INPUT_VEH_CAR_BRAKE`, `INPUT_VEH_BOAT_BRAKE`, `INPUT_VEH_UNDOCK_FROM_REVERSE` |
| Lean forward | Shift | `Axis INPUT_VEH_MOVE_UD` |
| Lean back | Ctrl | `Axis INPUT_VEH_MOVE_UD` |
| Fire drive-by weapon | LMB | `INPUT_VEH_ATTACK`, `INPUT_VEH_CAR_ATTACK`, `INPUT_VEH_BOAT_ATTACK` |
| Middle finger | B | `MiddleFinger` |
| Talk to people (from a vehicle) | RMB | `VehicleInteract` |
| Fire truck cannon | T | `VehicleCannon` |
| Handbrake | Space | `INPUT_VEH_HANDBRAKE`, `INPUT_VEH_HANDBRAKE_ALT` |
| Horn | E | `INPUT_VEH_HORN` |
| Nitrous / KERS (in a car that has it) | Shift | `Nitrous` |
| Left turn signal | , | `BlinkerLeft` |
| Right turn signal | . | `BlinkerRight` |
| Duck in the seat (hold) | X | `INPUT_VEH_DUCK` |
| Bicycle sprint | Shift | `INPUT_VEH_PUSHBIKE_SPRINT`, `INPUT_VEH_PUSHBIKE_SPRINT_ALT` |
| Bicycle brake | S | `INPUT_VEH_PUSHBIKE_FRONT_BRAKE`, `INPUT_VEH_PUSHBIKE_REAR_BRAKE` |
| Bicycle pedal | W | `INPUT_VEH_PUSHBIKE_PEDAL`, `INPUT_VEH_PUSHBIKE_PEDAL_ALT` |
| Bicycle bunny hop | Space | `INPUT_VEH_PUSHBIKE_JUMP` |
| Bicycle bell | E | `INPUT_VEH_PUSHBIKE_BELL` |

**The middle finger.** The game has it on the fire button: driving with no weapon out, firing is the insult, and it makes people attack you. `MiddleFinger` has it on its own key, and the fire key does nothing until a weapon is out. With no key on `MiddleFinger`, the fire key does it, as without the mod. A controller keeps both on its button.

On foot the middle finger is a different action: hold the aim button (RMB) on someone, then `B`. The game calls it `INPUT_OPEN_EMOTE_WHEEL`; its line is `INPUT_0xE2B557A3`, the same action by number. The key presses a controller's RB there, as the game ignores a keyboard key on that action.

**The fire truck's cannon** is on the fire button in the game as well. `VehicleCannon` has it on its own key, so that LMB only steers there; both can be held at once. It is for any vehicle on the ground with weapons of its own; a boat's guns stay on the fire key. With no key on it, the fire key fires the cannon. `T` is otherwise the trailer hook, which a fire truck does not have.

**Talking to people from a vehicle** is the game's `INPUT_INTERACT_LOCKON_VEH`, on a controller's D-pad Up there (on foot it is the aim button, `INPUT_INTERACT_LOCKON`). `VehicleInteract` gives it keys of its own, and while it has some, the action leaves the `DpadUp` line, so the Up arrow no longer opens it. Empty, the Up arrow does it, as without the mod.

### Aircraft

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Throttle up | W | `INPUT_VEH_FLY_THROTTLE_UP`, `INPUT_VEH_PLANE_THROTTLE_UP` |
| Throttle down | S | `INPUT_VEH_FLY_THROTTLE_DOWN`, `INPUT_VEH_PLANE_THROTTLE_DOWN` |
| Yaw left | A | `INPUT_VEH_FLY_YAW_LEFT`, `INPUT_VEH_PLANE_YAW_LEFT` |
| Yaw right | D | `INPUT_VEH_FLY_YAW_RIGHT`, `INPUT_VEH_PLANE_YAW_RIGHT` |
| Roll left | Numpad 4 | `Axis INPUT_VEH_FLY_ROLL_LR` and the other five roll axes (`FLY_`/`PLANE_` × `LR`/`LEFT_ONLY`/`RIGHT_ONLY`) |
| Roll right | Numpad 6 | as above |
| Pitch forward (nose down) | Numpad 8 | `Axis INPUT_VEH_FLY_PITCH_UD` and the other five pitch axes (`FLY_`/`PLANE_` × `UD`/`UP_ONLY`/`DOWN_ONLY`) |
| Pitch back (nose up) | Numpad 5 | as above |
| Fire | Space (LMB steers) | `INPUT_VEH_FLY_ATTACK`, `INPUT_VEH_PLANE_ATTACK` |

The numpad keys need Num Lock on.

A race drone has no yaw actions: it yaws on the look's left / right (`INPUT_LOOK_LR`). There the yaw keys, `A` / `D`, push that all the way.

**Steering with the mouse.** Holding the key of `MouseSteer` (LMB, under Vehicle) in any vehicle, the mouse steers and the camera follows behind, whatever the vehicle's "camera returns behind" row says. The keys above go before the mouse. On a motorcycle or bicycle, pulling the mouse back leans back and pushing it forward leans forward, and the lean stays until you move the mouse back or stop steering. In a car or boat and on a bike it rests while aiming, and the key keeps its other uses (LMB still fires). In an aircraft the key only steers: the guns are on Space, and on LMB too once `MouseSteer` is another key. The push springs back when the mouse rests, but a helicopter keeps its forward or backward lean until you move the mouse back or let go of the key (with `vehicle`, until you press it). The settings are in the menu's Steering tab and in `bindings.ini`, for `MouseCar`, `MouseBoat`, `MouseBike`, `MousePlane` and `MouseHelicopter`:

| Line | Default | Meaning |
|---|---|---|
| `MouseCar`, ... | `camera` | `camera`: the mouse looks around, and steers while the key is held. `vehicle`: the other way round. |
| `MouseCarSpeed`, ... | `0.5` | `0.1` to `1`. Higher is faster: less mouse movement for the whole push. |
| `MouseBikeLean` | `1` | `0`: the mouse only steers; the lean keys still lean. |
| `MousePlaneAxes`, `MouseHelicopterAxes` | `roll` | The mouse's left / right: `roll` or `yaw`. |
| `MousePlaneInvert`, `MouseHelicopterInvert` | `0` | `1`: pushing the mouse forward raises the nose. |
| `MouseCarCameraReturns`, ... | `1` | `1`: the camera swings back behind once the mouse has rested 3 seconds, as in previous Title; `0`: it stays where the mouse left it. A controller always brings it back. |

**Speed limiter and cruise control.** Off until turned on in the menu's LAB tab. In a car, on a motorcycle or in a boat the wheel sets a speed limit, from 0 to 100% of the vehicle's own top speed in steps of 5. A small bar shows it and fades out after 2.5 seconds; it stays away in cutscenes and cinematic cameras. At 0% the gas key still starts the engine, and the number flashes when the key is pressed again or held. Going faster than the limit, the vehicle brakes down to it, with the gas key held or not. The brake key brakes as deep as the limit too (50% is half the brake), and from a standstill it backs up by it (100% backwards is 30% of the top speed). The percentage is also the deepest the pedal goes, in cruise too, so a low one does not spin the wheels; up a hill the vehicle may stay below its speed. Another vehicle than the last one starts at 85%; back in the last one its limit is kept, until the game is closed. The wheel turned up with the middle mouse button held is cruise: it begins with the speed there is and holds it, shown in blue above the limit, and the wheel then changes that speed instead of the limit. Too fast, it coasts, and brakes softly only when it is about 30 km/h over. The gas key adds to it, up to the limit. The brake key ends it, and so do the wheel below 0%, getting out and opening a menu; the limit is what it was. While driving, the middle button is told to the game only once it is let go (the phone) or has been held 0.35 seconds without the wheel (the WAINK app). With the weapon wheel, the radio or the phone up, the wheel is theirs. In `bindings.ini`:

These are its keys, under LAB in the menu's key bindings. They are only its while you drive with it switched on:

| Action | Key | Line |
|---|---|---|
| Limit / cruise speed up, down | Wheel up / down | `LimiterUp`, `LimiterDown`: a key held goes on. |
| Cruise (hold + speed up) | MMB | `LimiterCruise` |
| Cruise control on / off | (none) | `LimiterCruiseToggle`: on at the speed the vehicle has. |
| Back to the starting limit | (none) | `LimiterReset`: the limit goes to `ThrottleStart`. |

And its settings:

| Line | Default | Meaning |
|---|---|---|
| `ThrottleWheel` | `0` | `1`: the wheel sets the speed. |
| `ThrottleRemember` | `1` | Back in the vehicle driven last, its limit is kept. `0`: every drive begins with `ThrottleStart`. |
| `ThrottleStart` | `0.85` | `0` to `1`: the limit another vehicle begins with. |
| `ThrottleMinBrake` | `0.9` | `0` to `1`: the brake key brakes as deep as the limit, but never less than this. `1`: always the whole brake. Backing up still goes by the limit. |
| `ThrottleBarPlace` | `0` | `-0.45` to `0.45`: how far right of the middle, in widths of a 16:9 screen. |
| `ThrottleBarHeight` | `0.8` | `0.1` to `0.9`: how far down the screen. |
| `ThrottleBarSize` | `1` | `0.5` to `2`. Below `0.7` only the number shows. |
| `ThrottleBarOpacity` | `0.9` | `0.1` to `1`: at its most, before it fades. |

### Parachute

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Open parachute | LMB / F | `INPUT_PARACHUTE_DEPLOY` |
| Detach | F | `INPUT_PARACHUTE_DETACH` |
| Brake left | Q | `INPUT_PARACHUTE_BRAKE_LEFT` |
| Brake right | E | `INPUT_PARACHUTE_BRAKE_RIGHT` |
| Smoke | X | `INPUT_PARACHUTE_SMOKE` |

### Cellphone

| Row in the tab | Default | Lines in the file |
|---|---|---|
| Use phone | MMB (`Mouse3`) | `INPUT_PHONE` |
| WAINK app (hold) | MMB held | `INPUT_PHONE_CAMERA` (a controller's D-pad up held); `none` keeps the Up arrow off it |
| Move / select by mouse (hold / click, phone out) | MMB | `PhoneMouse`; in touch mode, held: the camera |
| Camera zoom in (phone camera, photo mode) | Wheel up | `PhotoZoomIn` |
| Camera zoom out (phone camera, photo mode) | Wheel down | `PhotoZoomOut` |
| Camera filter left (phone camera, photo mode) | Left arrow | `PhotoFilterLeft` |
| Camera filter right (phone camera, photo mode) | Right arrow | `PhotoFilterRight` |
| Hang up / refuse call (not while aiming) | RMB | `INPUT_PHONE_NOTIFICATION_REJECT` |
| Phone up | Up arrow | `DpadUp` |
| Phone down / TV volume down | Down arrow | `INPUT_GAME_MENU_DOWN`; also down in menus and lists: `INPUT_FRONTEND_DOWN`, `INPUT_FRONTEND_NAV_DOWN`, `INPUT_FRONTEND_MAP_NAV_DOWN`, `INPUT_HUD_QUICK_SELECT_AUDIO_DOWN`, `INPUT_INTERACT_OPTION2`, `INPUT_SCRIPT_PAD_DOWN` |
| Phone left | Left arrow | `DpadLeft` |
| Phone right | Right arrow | `DpadRight` |

In trackball mode (below) the mouse wheel steps left / right through it (`INPUT_GAME_MENU_LEFT`, `INPUT_GAME_MENU_RIGHT`; no row in the tab).

The mouse works the phone in one of two ways, `PhoneMouseMode` in `bindings.ini` ("Phone by mouse" in the menu).

**`touch`**, the default: the mouse is a finger on the phone's screen, shown as a dot that starts in the middle each time the phone comes out. It shows once the mouse is used, so with a controller it never does. What the dot is on is selected, LMB taps it (the dot grows a little and settles back), LMB held drags the page (the dot stays grown until let go), which glides on when let go, or swipes sideways between pictures, and the wheel scrolls. Holding the key of `PhoneMouse` (MMB) turns the camera meanwhile, and when it is let go the camera glides back to where it faced, left / right and up / down; a click of it selects. These lines of `bindings.ini` are read again while the game runs:

| Line | Default | Meaning |
|---|---|---|
| `PhoneMouseMode` | `touch` | `touch` or `trackball` |
| `PhoneMouseStep` | `70` | `5` to `120`. Touch: the dot's speed. Trackball: mouse counts for one step. Lower is faster. |
| `PhoneDotColor` | `8E8E93` | Any color as `RRGGBB`, with or without a `#` before it, such as `00FFAA`. The menu has nine; with another one here, none of them is marked there, and picking one replaces it. |
| `PhoneDotOpacity` | `0.75` | `0.1` to `1`. |

**`trackball`**: hold the key of `PhoneMouse` (MMB) and move the mouse: each short movement is one press of the arrow that way, and the camera stands still. The movement one press takes is `PhoneMouseStep` in `bindings.ini` (`70` mouse counts, `5` to `120`; "Phone step distance" in the menu). A click without moving selects, as `Space`. The press that takes the phone out is not this: held, it opens the WAINK app, and the mouse aims its camera at once (a click keeps the camera still while the phone comes out). In the camera's viewfinder the key does nothing of this. In bed, where the phone is already in the hand and only `Up` brings it up, the key is `Up`.

Menu back (RMB) closes the phone; Ctrl (a controller's B) still does.

**Another mod's app page over the phone** (`phone_overlay.rs`; PandaMart's, for one). While [VISE](https://github.com/letilav0/VISE)'s phone state (`vise_core_get_gameui_api`, `phone_screen_state`) says an app draws its own page over the phone, that page has no rows the mod can find, so there is no dot and nothing reaches the home screen under it. The keys become a controller's buttons for the page: the arrows and the wheel the D-pad, LMB, `Enter` and a click of `PhoneMouse` A, RMB and `Backspace` B, the menu tab keys LB / RB; the confirm, back and tab keys you set in the menu work too, `Esc` stays the pause menu. `PhoneMouse` held and the mouse moved steps the D-pad as in trackball mode, in either mode; the camera stands still. A key still held when the page closes (the Back that closed it) does nothing until it is let go, so it does not close the phone as well.

**The phone's camera.** The mouse turns it and LMB takes the photo. The four `Photo...` lines are its zoom and filters; while the camera is up their keys do nothing else.

**Photo mode** (the pause menu's). The mouse turns the camera around the scene, WASD moves it and the `PhotoZoom...` keys zoom. Its menu at the left goes by the arrow keys, not the mouse. "Save photo" writes a PNG of the game's window into `mods\native-input\photos`; the game has nowhere of its own to save it on these launchers. The game's window has to be in front, and what lies over it is in the photo.

### Minigame keys

`MousePointing` is not a key and has no row in the tab; edit it by hand. The two `Axis` lines are the "Hotwire right ring" rows under Vehicle. See [Minigames](#minigames) below.

```ini
MousePointing = INPUT_0xBD2044F6, INPUT_0x1AAAE62A, INPUT_LOCKPICK_SINGLE_STICK_LR, INPUT_LOCKPICK_SINGLE_STICK_UD
Axis INPUT_0xBD2044F6 = Right, Left
Axis INPUT_0x1AAAE62A = Down, Up
```

The two `Axis` lines put the hotwire's right ring on the arrow keys (the left ring is WASD); the mouse counts when no arrow is held.

---

## Minigames

Actions that read the right stick in a minigame get the mouse through a built-in table, [`native_mouse_axes.tsv`](../apps/native-mod/src/native_mouse_axes.tsv) (the lock pick, script and rotate rows' action list and the position / delta split are from larpcity/larp#2092, by nicolasferreiraxn). While the game has one of them active, the camera does not turn.

| Input | Axis | Mode |
|---|---|---|
| `INPUT_LOCKPICK_RIGHT_LR` / `_UD` | X / Y | position |
| `INPUT_LOCKPICK_SINGLE_STICK_LR` / `_UD` | X / Y | position |
| `INPUT_SCRIPT_RIGHT_AXIS_X` / `_Y` | X / Y | delta |
| `INPUT_MINIGAME_ROTATE_RIGHT_STICK_X` / `_Y` | X / Y | delta |
| `INPUT_MINIGAME_FISHING_RIGHT_AXIS_X` / `_Y` / `_DOWN_ONLY` | X / Y | reel |
| `INPUT_GAME_MENU_RIGHT_AXIS_Y` (a book's text) | Y | scroll |
| `INPUT_SHOP_MENU_STICK_LEFT` (marks a shop's mirror, the barber's) | X / Y | turn |
| `INPUT_MINIGAME_TOPDOWN_AIM_LR` / `_UD` (the arcade shooter) | X / Y | aim |
| The seven `INPUT_MINIGAME_POOL_*` actions | X / Y | pool |

- **Position mode:** the mouse sets the stick's position and it stays there when the mouse stops (accumulated, unit circle). The hotwire ring's two actions (`INPUT_0xBD2044F6` / `INPUT_0x1AAAE62A`) are not in the table; the example ini lists them in its `MousePointing` line.
- **The left stick (snap gun, hotwire's left ring, prying):** the `Move*` keys move `INPUT_SNAPGUN_LR` / `_UD`, `INPUT_LOCKPICK_LEFT_LR` / `_UD` and `INPUT_MINIGAME_ROTATE_LEFT_STICK_X` / `_Y` as a stick (`native_glide.rs`): from the middle a key is a whole push its way within a tenth of a second; from there a tap turns it about 5 degrees, a held key turns it faster and faster up to that key's direction, and it stays where the keys leave it. They have sources of their own, so walking does not change. An analog keyboard's travel is the stick itself.
- **Turn mode:** a shop's camera screen only, while the action that turns its camera is on (tattoo parlor, barber). The shop's other screens (its tabs, the buy popup) keep the menu pointer and its left click. The mouse moves the camera and it stays where the mouse leaves it (the right stick held at that lean): left / right at the tattoo parlor, every way at the barber. In a vehicle (the tuner's garage) the camera circles the car instead: it turns with the mouse's moves and stops when the mouse does, as in photo mode. W / S are the D-pad's up / down there, the tattoo styles (`ShopListUp` / `ShopListDown`, the F2 rows Shop styles up / down). Hold the left mouse to zoom in and the right mouse to zoom out (the triggers). The right mouse is not back on this screen; Ctrl (the B button's key) is.
- **Reel mode:** fishing. Position mode, but only while the aim button (right mouse) is held: roll the mouse in small circles to wind the line in. The camera stands still meanwhile.
- **Delta mode:** the mouse's motion of each frame is the stick, so it returns to rest when the mouse stops. Where the game keeps the camera's look on as well (the gas pump's refuel), the mouse also turns the camera, as a controller's right stick does there.
- **`MousePointing = INPUT_<name>, ...`** in the ini is an optional, additive override: it adds actions in position mode (a name or `INPUT_0x<hash>`). An action already in the table keeps the table's mode. It reloads live.

### Pool (billiards)

Any of the seven `INPUT_MINIGAME_POOL_*` actions in the table marks the table's game. While it runs and the aim button (right mouse) is held:

- **Aim:** the mouse's X turns the aim, as far as the mouse goes (`AIM_PER_COUNT` in `native_pool.rs`), and up to `AIM_FAST_GAIN` times as far when it goes quickly. The title turns it by rate, so the right stick is held until the turn is made; it stops with the mouse, and a move the other way drops what is left.
- **Cue tip:** hold Space (or the spin key, Y, F by default) and the mouse sets the tip, a held position in the unit disc, on the left stick the placement actions read. Space places the ball outside the aim and sets the tip inside it (only one hears a press).
- **Table camera (from above):** the RS key (C by default, the `RS` line) at the table and for a few seconds after, not right mouse: the camera is the focus action (`INPUT_FOCUS_CAM`), which is on right mouse elsewhere, and right mouse is the aim at the table.
- **Placing the ball:** WASD (the `Move*` keys) move it in straight lines (they do not walk while the ball is placed: the place action's key, Space by default, goes in and out of it); `INPUT_MINIGAME_POOL_REPOSITION_CUE_BALL_LR` / `_UD` and `INPUT_MINIGAME_POOL_SHOOT_UD` each have an axis source of their own (an `Axis` line overrides the keys; the stroke defaults to S back, W forward).
- **Aim lock:** with the left mouse held the mouse's X never turns the aim. With no click the mouse only aims; there is no stroke without a click.
- **Power, hold:** left mouse held: the left stick's Y swings back and to the centre by itself, `SWING_SECS` (1 s) each way, and the power meter follows it; letting go pushes the stick full forward, the shot at that power.
- **Manual stroke:** left mouse held and the mouse moved `MANUAL_BACK` counts (40) up or down: the mouse takes the stick over from where the swing had it, as a held position. Pulling back adds power (`STROKE_RANGE` counts for the full travel), pushing forward takes it off (`STROKE_FORWARD_GAIN` times as fast), and a push through the centre faster than `STROKE_SHOT_RATE` counts a second is the shot. A slower push, or letting go of the left mouse, is no shot.
- The left mouse button is not an accept button during the aim.

### Mini golf

A round is recognised by the actions it turns on (`golf_on` in `native_input.rs`): `INPUT_SPORTS_LEFT_AXIS_X` / `_Y`, `INPUT_GAME_MENU_RS` and `INPUT_MINIGAME_QUIT`, without the right stick's sports action. While the aim button (right mouse) grips the putter:

- **Aim:** the mouse aims as it does in play; with the left mouse held it does not turn the aim.
- **Power:** left mouse held, the power climbs and falls by itself; letting go always strikes at the current value, and so does a fast push of the mouse forward.
- **No manual backswing:** unlike the pool cue, the putter does not follow the stick, on a controller either: the left stick only tells the title when to strike. So pulling the mouse back does nothing useful here.
- **Hole camera:** the RS key (C by default), not right mouse, as the pool table's camera.

### Meditation

A gym set's actions with `INPUT_SCRIPT_RIGHT_AXIS_X` on as well (`native_meditation.rs`):

- **Breathing:** the aim button (right mouse) held is both triggers, fully pulled. The mouse does not matter and there is no meter.
- **The two marks:** WASD is the left stick and the mouse the right one, with or without the aim button. The keys take 200 ms to a full push. 50 mouse counts are a full push, which fades once the mouse rests (`Tuning` in `native_meditation.rs`).

### Home gym

The bench press, pull-ups, squats, deadlifts and kettlebell. A controller holds both triggers: pulled all the way the weight rises, let almost off it comes down, in between it stays. While a set is up:

- **Right mouse** holds the set (both triggers); letting go ends it, as letting go of both triggers does.
- **Where the mouse was when right mouse was pressed is the anchor.** The mouse above it is full force (the weight rises), below it the weight comes down; held still it stays on its side. The game decides what up and down do for each piece (the bench unracks on the first lift).
- **Below the anchor is a trigger's travel.** The first half of the way down lowers the weight under control; further down the triggers ease off, and at the bottom (120 counts) they are let go: the weight drops on the player and costs stamina, as when a controller lets both triggers go. A slammed mouse drops it; a slow, short move lowers it.
- The mouse counts past the anchor stop at 120 either way (`Tuning::reach` in `native_gym.rs`), so crossing back is always a short move.
- An upright pink meter right of the player, in the style of the game's own meters, shows the mouse's place: the thin line across its middle is the anchor, the fill goes up from it while lifting and down while lowering.
- **E is the tap** (a controller's A): spammed on the bike and treadmill to keep the meter in its zone, and the push harder on the weights. **Left mouse taps too** (`GymTap = Mouse1`, the F2 row Gym tap; empty it to turn it off), so a set plays one-handed on the mouse. It is pressed as the virtual pad's A only while a set is up, not bound to the action: the game uses the same action for every scene's A button, and a binding put the left mouse on all of their prompts. During a set the left mouse reaches nothing else. The depth reaches the game as the virtual pad's analog triggers, since the game reads native input's mouse-button sources as all or nothing.

---

### Trigger Simulator

A controller's triggers by hand, for a minigame with no handling of its own (`settings/panel/triggers.rs`). Shift + the menu's key opens and closes it; the "Stuck?" button in the menu's title opens it too.

- **Its keys are its own.** While it works, the key of each ticked trigger (LMB for LT, RMB for RT at first) does not reach the game, nor do the pin's keys while a trigger is on Pin. A strip under the window names the actions on now that those keys would have done.
- **What it sends** goes on the pretend pad's triggers, over everything else that sets them.
- **Closing it** gives the keys back. With "Disabled when window hidden" off it only hides, and the triggers keep working.
- **Its settings** are the `TriggerBox...` lines in `native-input.ini`, written by the window itself: `TriggerBoxLT` and `TriggerBoxRT` (on / off, key, mode, range, pin, hold / latch, ramp speed, pulse rate, depth reach), `TriggerBoxLink`, `TriggerBoxKeepWorking` (`1`: keeps working when closed) and `TriggerBoxPlace`.

## Camera View Key, Minimap and the Camera Menu

`CameraView = V` is read by native input itself, not by a game action:

- **A short press** of V in play switches between third and first person, on foot and in vehicles, returning to the third-person view that was left. When the view leaves first person, the camera keeps facing the way the player looked. The launcher's own first-person option (F7) is turned off.
- **Z** is the controller's D-pad down (`DpadDown = Z`): a tap shows the minimap, holding it opens the game's own camera menu, as on a controller. The Down arrow is not on it: down in the menus, the map and other lists, the same controller button, has its own lines (`INPUT_FRONTEND_DOWN = Down` and those after it). The phone's down and a TV's volume down have their own line (`INPUT_GAME_MENU_DOWN = none, Down`), so they show the arrow, not Z.

---

## Menus

- **Menu tabs on Q / E.** While a menu is up, every control on the LB / RB buttons follows the keys of `INPUT_FRONTEND_LB` / `INPUT_FRONTEND_RB` (Q / E), not the buttons' play keys (Tab / Q). So a menu never hears one key as both tabs. A controller keeps LB / RB. The tabs of a shop's menus and of the wardrobe change only at a controller's own buttons, so there the keys of `INPUT_GAME_MENU_TAB_LEFT` / `_RIGHT` are sent as LB / RB presses. The radio menu is the exception: its tabs are on the mouse wheel, and Q / E are its volume.
- **Close aim.** While aiming on foot, the keys of `INPUT_ACCURATE_AIM` (middle mouse) and of `RS` (`C`) are sent as a controller's right stick click: a press zooms to the sights or optic and it stays. From a key the zoom started and dropped at once. Middle mouse is the phone only when not aiming.
- **Scopes.** The title's own look scale does not follow the zoom, so one mouse count would turn the view by the same angle at every zoom: about 2 pixels without a scope and 14 in the closest one (1440p). Here a count moves the picture as far through a scope as without one. `ScopeSensitivity` in `bindings.ini` is the scope's own sensitivity, in `AimSensitivity`'s unit; `same` follows the mouse's. The finer steps begin at a vertical field of view of 30 degrees and are whole from 20 (rifle scopes, binoculars). `ScopeSensitivity` and the steady aim apply below 37: the close aim (middle mouse) down the sights or an optic too, not the plain aim. A launcher option that widens the field of view moves that.
- **Steady aim.** Holding the key of `SteadyAim` (`Shift`) while zoomed in leaves `SteadyAimSensitivity` (`0.3`: 30%) of that. While aiming zoomed in the key does not also sprint.
- **The horn.** In a vehicle, the keys of `INPUT_VEH_HORN` (`E`) are sent as a controller's left stick click, so the horn sounds for as long as the key is held. From a key it gave only a short honk.
- **Nitrous and KERS.** The game has no action of its own for them: in a car with nitrous, or an electric car with KERS, the horn (a controller's left stick click) fires it on the gas, and the horn does not sound. `Nitrous` (`Shift`) is that click in such a car, with the horn off while it is held. The horn key (`E`) is the click too, but the game is told that the horn is sounding already, so it only honks. A controller's own click still fires the boost. Anywhere else `Shift` keeps its other jobs, such as the bike lean. With `Nitrous` empty, or set to the horn's key, that key is the click as on a controller: the boost where the car has one, the horn elsewhere.
- **Turn signals.** The game has actions for them (`INPUT_VEH_INDICATOR_LEFT` / `_RIGHT`, a controller's D-pad left / right) that do nothing. `BlinkerLeft` (`,`) and `BlinkerRight` (`.`) switch the lights as the game's own script call does (`SET_VEHICLE_INDICATOR_LIGHTS`; the hazard lights are a third light it has no call for), and back on if the game changes them. The same key again switches them off, the other one changes side, and both together are the hazard lights: either key then switches those off.
- **Scissor lifts.** A lift's raise / lower is the bike lean (`INPUT_VEH_MOVE_UD`), which the game reads from a controller's left stick only. While the lean is on with no throttle (a lift, not a bike or a car), `W` / `S` raise and lower it, as its prompt says, besides the lean keys. `Ctrl` is a controller's `B` there, which gets off the lift.
- **Mouse buttons click.** While one of the game's menus is up, the mouse buttons stop pressing the controller buttons they are bound to (`RT = Mouse1`, `LT = Mouse2`) on the game's plain mappings; LMB / RMB act as menu select / back through their own lines.
- **Wheel.** In the game's menus the wheel scrolls the list or text under the cursor, or the page's own when the cursor is beside it (Brief's text, for one). A list that is all in view has nothing to scroll: there a notch moves the highlight one row. On the world map it zooms, except over the lists at the left.

---

## Resetting to the Defaults

The defaults are the bindings built into the mod's DLL, written for your keyboard layout: the same file a new install starts with. They change with each version, so resets always give this version's keys:

- A row's reset button rewrites that row's lines with their default values.
- **Reset all** (then **Yes**) replaces `native-bindings.ini` with the defaults.

Earlier versions kept a copy of the file as it was before the menu's first change (`native-bindings.ini.default`) and reset to it, so it kept old defaults after an update. The mod now deletes that file at the start.

---

## Editing `native-bindings.ini` by Hand

The file can be edited while the game runs; it is read again within a moment (see the restart exceptions above). `#` or `;` starts a comment (the menu keeps a line's comment when it rewrites the line). Names are not case-sensitive.

| Line | Meaning |
|---|---|
| `<button> = <key>, <key>, …` | Controller button lines: `A`, `B`, `X`, `Y`, `LB`, `RB`, `LT`, `RT`, `LS`, `RS`, `Menu`, `View`, `DpadUp`, `DpadDown`, `DpadLeft`, `DpadRight`. Every action on that button answers to these keys. |
| `MoveUp` / `MoveDown` / `MoveLeft` / `MoveRight` `= <key>` | The left stick, analog (all four must exist at start). |
| `INPUT_<NAME> = none, <key>, …` | Keys for one action by its name. `none` takes the button's keys off it first. `INPUT_0x<hash>` names an action by hash. |
| `INPUT_<NAME> = <key> @ INPUT_<OTHER>` | Creates a mapping for an action the game has none for, owned by `INPUT_<OTHER>`'s context. |
| `Axis INPUT_<NAME> = <plus key>, <minus key>` | Gives that action's stick axis its own keys (plus = right / down). A third and a fourth are a second plus and minus key, `none` to leave one out. |
| `CameraView = <key>` | The camera view key (above). |
| `SteadyAim = <key>, …` | The steady aim key (above). Empty: none. |
| `PhoneMouse = <key>, …` | The phone by mouse (see [Cellphone](#cellphone)). Empty: none. |
| `PhotoZoomIn` / `PhotoZoomOut` / `PhotoFilterLeft` / `PhotoFilterRight` `= <key>, …` | The phone camera and photo mode (see [Cellphone](#cellphone)). Empty: none. |
| `MousePointing = INPUT_<NAME>, …` | Extra actions where the mouse holds a stick position (see [Minigames](#minigames)). |

**Key names:** letters `A`–`Z`, digits `0`–`9`, `Space`, `Shift`, `Ctrl`, `Alt`, `Tab`, `Enter`, `Esc`, `Backspace`, `Up`, `Down`, `Left`, `Right`, `Numpad0`–`Numpad9`, `Mouse1` (left), `Mouse2` (right), `Mouse3` (middle), `Mouse4`, `Mouse5`, `WheelUp`, `WheelDown`, or any virtual-key code as `0x..` (for example `0x14` Caps Lock, `0xBE` period). `Shift`, `Ctrl` and `Alt` mean either side, on button, `Axis`, `Move*` and `CameraView` lines alike.

`native-input.log` lists each action name it found and bound. The launcher's own keyboard path is off, so a key never presses both itself and a pad button.
