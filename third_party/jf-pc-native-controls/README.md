# JF PC Native Controls & Phone Touchscreen Emulation


Native keyboard and mouse for the Xbox Series build 1.0.2.1, as one DLL for your launcher's `mods`
folder. Tested with VODKA, LARP, larp-more-better (v0.5.1 and v0.8.0), VIctory Bogdy (V2.5),
Darner (v2026.12.26.01), Coroq (v1.5.1) and Tequila (v0.7.2); other launchers are not tried yet.

Keys and mouse buttons go to the game's own actions instead of being turned into a pretend
controller. So each action can have its own key, the on-screen prompts show that key, and the mouse
turns the camera 1:1. The default keys follow the classic PC layout, adapted where this game differs.

- **Change most keys while playing**, in a menu beside the game (**F2**).
- **Smooth aim through a scope.** The stock mouse camera gets choppy as a scope zooms in, as if on a
  grid; here it stays as fine as without one, with its own sensitivity and a key to hold for steady aim.
- **Mouse touchscreen controls for the phone:** the mouse is your finger on the screen. Tap, drag and scroll. (The back button and various UI element are currently fake)
- **Steer with the mouse**: hold left mouse in any vehicle, and lean a bike or fly with it too.
- **Minigames made for the mouse:** gym, pool, mini golf, fishing, lock picking and more.
- **A controller still works** next to the keyboard and mouse.

[Install](#install) · [Keys](#keys) · [Minigames](#minigames) · [Steer with the mouse](#steer-with-the-mouse) · [Change the keys](#change-the-keys) · [Known issues](#known-issues) · [Build](#build)

[⚠️ Here the main community Tread for the mod, but please file git issue for bug, it's easier to track. ⚠️](https://git.gtahub.st)

## Install

1. Download `jf-pc-native-controls-<version>.zip` from the releases page.
2. Copy `mods\native_input.dll` into the `mods` folder beside your launcher's exe.
3. Start the game as usual.

**With VODKA from the Americas Launcher**, the `mods` folder is
`%LOCALAPPDATA%\AmericasLauncher\sources\vodka\target\release\mods`. VODKA's own keyboard options (F10) can stay off.

**With larp-more-better 0.9**, put `native_input.dll` in the `mods` folder beside `larp-launcher.exe`
(make the folder if there is none). Close the launcher, open `lmb.toml` in the same folder (the launcher
makes it on its first start), and add these lines under `[overrides]` (or add `[overrides]` if it is absent):

```toml
[overrides]
LARP_CONTROLS = "pad"
LARP_NATIVE_KBM_PASSTHROUGH = "1"
LARP_PROMPTS = "xbox"
```

`LARP_CONTROLS = "pad"` keeps LMB's built-in keyboard and mouse path off, `LARP_NATIVE_KBM_PASSTHROUGH = "1"`
gives native-mod input ownership to JF PC Native Controls, and `LARP_PROMPTS = "xbox"` prevents LMB from
selecting another prompt style for the native-mod prompt integration.

**With larp-more-better 0.8**, put `native_input.dll` in the `mods` folder beside `larp-launcher.exe`
(make the folder if there is none). Its own keyboard and mouse has to be off. Close the launcher, open
`lmb.toml` in the same folder (the launcher makes it on its first start) and add these lines at the end.
If the file already has an `[overrides]` line, put the other lines under it instead.

```toml
[overrides]
LARP_CONTROLS = "pad"
LARP_MAP_MOUSE = 0
LARP_MOUSE_CAMERA = "off"
LARP_PROMPTS = "xbox"
LARP_VEHICLE_AUTO_CENTER = "on"
```

Without them, the launcher's keyboard and mouse and the mod's both want the same mouse. The game then doesn't
start, and a message sends you here (**JF PC Native Controls: the game was not started**). With only some of
the lines it can start, but one key can do two things at once, such as sprint and jump. `LARP_PROMPTS = "xbox"`
only turns off the launcher's own key icons: the prompts still show your keys.

**With an older larp-more-better (0.5 to 0.7)**, the `mods` folder goes beside `launcher.cmd`, not in `bin`.
Put these lines in `env.ini` beside `options.ini` (make the file if there is none).

```ini
LARP_CONTROLS = pad
LARP_MAP_MOUSE = 0
LARP_PROMPTS = xbox
LARP_VEHICLE_AUTO_CENTER = on
```

**With VIctory Bogdy**, the `mods` folder is the one beside `victory-amd.exe`. Its own keyboard and mouse is
turned off by the mod. Its Bogdy Menu and the mod's menu both open on `F2`, so move one of them. Start the
game once so that the files are there, close it, then change one of these:

- **Bogdy Menu's key:** in `mods\BogdyMenu\settings.ini`, set `menu_key=Home`. While playing, it is in
  Bogdy Menu under Settings > Hotkeys.
- **The mod's key:** in `mods\native-input\native-input.ini`, set `MenuKey` to another key from `F1` to `F24`,
  such as `MenuKey = F4`. Pick one that Bogdy Menu's Hotkeys page and the launcher (`F5` to `F10`) do not use.

**With Darner**, the `mods` folder is the one beside `darner.exe`. Its built-in keyboard and mouse (TrueKeys) is
turned off by the mod. `F2` also turns Darner's "What limits FPS" display on and off, so give the mod's menu another
key: start the game once, close it, then set `MenuKey = F5` in `mods\native-input\native-input.ini`.

**With Tequila**, the `mods` folder is the one beside `tequila.exe`. The mod works with both of Tequila's versions, the
classic one and the native one (**Play > Experimental: Native PC renderer**), with the same settings. Tequila's own
keyboard and mouse has to be off:

1. If you never started Tequila, start the game once so that it makes its `bindings.ini`. Close the game and the launcher.
2. Put `native_input.dll` in that `mods` folder (make the folder if there is none).
3. Open Tequila's `bindings.ini`. It is in `%APPDATA%\app.tequila.launcher`, or beside `tequila.exe` if you start
   Tequila from America's Launcher. It is not the `bindings.ini` in `mods\native-input`, which has the mod's keys.
4. Change these two lines, save the file and start the game:

```ini
Enabled = 0
Prompts = xbox
```

`Enabled = 0` turns Tequila's keyboard and mouse off. While it is on, the game doesn't start and a message sends you
here (**JF PC Native Controls: the game was not started**). `Prompts = xbox` only turns off Tequila's own key icons: the
prompts still show your keys. `F2` opens the mod's menu and `F10` still opens Tequila's settings. The mouse works in
both; in Tequila's, the first click selects a row and the next one changes it. In the native version, if the mouse does
not turn the camera after you closed `F10` with a click, press `W` or `Esc`.

To get Tequila's own keyboard and mouse back, set `Enabled = 1` and `Prompts = auto`, and take `native_input.dll` out of
the `mods` folder.

**With Coroq**, the `mods` folder is `%LOCALAPPDATA%\coroq\mods` (make the folder if there is none). Coroq only loads
the mods it is told to, and its own keyboard, mouse and key icons have to be off:

1. Put `native_input.dll` in that `mods` folder.
2. Make a folder `native-input` in it, and in there a text file named `coroq-overlay.toml` with the
   [text below](#the-coroq-overlaytoml-file). It empties Coroq's own keys; without it one key does two things at once.
3. Open a Command Prompt (`cmd`, not PowerShell) and paste these lines:

```bat
setx COROQ_MODS "native_input.dll"
setx COROQ_MOUSE "0"
setx COROQ_TRUEKEYS "0"
setx COROQ_PS_PROMPTS "0"
setx COROQ_SETTINGS "%LOCALAPPDATA%\coroq\mods\native-input\coroq-overlay.toml"
```

4. Close Coroq or America's Launcher completely, open it again and start the game.

| Setting | What it does |
| `COROQ_MODS` | The mods to load. For more than one, put `;` between them: `native_input.dll;other.dll` |
| `COROQ_MOUSE` | `0` turns Coroq's own mouse off |
| `COROQ_TRUEKEYS` | `0` turns its TrueKeys support off |
| `COROQ_PS_PROMPTS` | `0` turns its own button icons off: the prompts still show your keys |
| `COROQ_SETTINGS` | The settings file Coroq uses instead of its own, here the one with no keys in it |

If `F2` does nothing, the mod was most likely not loaded: check that Coroq and the launcher were restarted after step 3.
To get Coroq's own keyboard and mouse back, paste this in a Command Prompt, then restart the launcher:

```bat
for %v in (MODS MOUSE TRUEKEYS PS_PROMPTS SETTINGS) do reg delete HKCU\Environment /v COROQ_%v /f
```

#### The coroq-overlay.toml file

It has every key of Coroq's, set to nothing. Keep all the lines: a key left out goes back to Coroq's default.

<details>
<summary>Show the text to copy</summary>

```toml
[mouse]
enabled = false
[prompts]
style = "xbox"

[keys]
A = ""
B = ""
X = ""
Y = ""
LB = ""
RB = ""
LT = ""
RT = ""
LS = ""
RS = ""
View = ""
Menu = ""
DpadUp = ""
DpadDown = ""
DpadLeft = ""
DpadRight = ""
MoveUp = ""
MoveDown = ""
MoveLeft = ""
MoveRight = ""
LookUp = ""
LookDown = ""
LookLeft = ""
LookRight = ""
Sprint = ""
Walk = ""
SteadyAim = ""
MouseSteer = ""
SensitivityDown = ""
SensitivityUp = ""
FreeCursor = ""
FirstPerson = ""
YawLeft = ""
YawRight = ""
RollLeft = ""
RollRight = ""
AircraftFire = ""

[keys.vehicle]
A = ""
B = ""
X = ""
Y = ""
LB = ""
RB = ""
LT = ""
RT = ""
LS = ""
RS = ""
View = ""
Menu = ""
DpadUp = ""
DpadDown = ""
DpadLeft = ""
DpadRight = ""
MoveUp = ""
MoveDown = ""
MoveLeft = ""
MoveRight = ""
LookUp = ""
LookDown = ""
LookLeft = ""
LookRight = ""
Sprint = ""
Walk = ""
SteadyAim = ""
MouseSteer = ""
SensitivityDown = ""
SensitivityUp = ""
FreeCursor = ""
FirstPerson = ""
YawLeft = ""
YawRight = ""
RollLeft = ""
RollRight = ""
AircraftFire = ""

[keys.boat]
A = ""
B = ""
X = ""
Y = ""
LB = ""
RB = ""
LT = ""
RT = ""
LS = ""
RS = ""
View = ""
Menu = ""
DpadUp = ""
DpadDown = ""
DpadLeft = ""
DpadRight = ""
MoveUp = ""
MoveDown = ""
MoveLeft = ""
MoveRight = ""
LookUp = ""
LookDown = ""
LookLeft = ""
LookRight = ""
Sprint = ""
Walk = ""
SteadyAim = ""
MouseSteer = ""
SensitivityDown = ""
SensitivityUp = ""
FreeCursor = ""
FirstPerson = ""
YawLeft = ""
YawRight = ""
RollLeft = ""
RollRight = ""
AircraftFire = ""

[keys.aircraft]
A = ""
B = ""
X = ""
Y = ""
LB = ""
RB = ""
LT = ""
RT = ""
LS = ""
RS = ""
View = ""
Menu = ""
DpadUp = ""
DpadDown = ""
DpadLeft = ""
DpadRight = ""
MoveUp = ""
MoveDown = ""
MoveLeft = ""
MoveRight = ""
LookUp = ""
LookDown = ""
LookLeft = ""
LookRight = ""
Sprint = ""
Walk = ""
SteadyAim = ""
MouseSteer = ""
SensitivityDown = ""
SensitivityUp = ""
FreeCursor = ""
FirstPerson = ""
YawLeft = ""
YawRight = ""
RollLeft = ""
RollRight = ""
AircraftFire = ""

[keys.passenger]
A = ""
B = ""
X = ""
Y = ""
LB = ""
RB = ""
LT = ""
RT = ""
LS = ""
RS = ""
View = ""
Menu = ""
DpadUp = ""
DpadDown = ""
DpadLeft = ""
DpadRight = ""
MoveUp = ""
MoveDown = ""
MoveLeft = ""
MoveRight = ""
LookUp = ""
LookDown = ""
LookLeft = ""
LookRight = ""
Sprint = ""
Walk = ""
SteadyAim = ""
MouseSteer = ""
SensitivityDown = ""
SensitivityUp = ""
FreeCursor = ""
FirstPerson = ""
YawLeft = ""
YawRight = ""
RollLeft = ""
RollRight = ""
AircraftFire = ""

[keys.menu]
A = ""
B = ""
X = ""
Y = ""
LB = ""
RB = ""
LT = ""
RT = ""
LS = ""
RS = ""
View = ""
Menu = ""
DpadUp = ""
DpadDown = ""
DpadLeft = ""
DpadRight = ""
MoveUp = ""
MoveDown = ""
MoveLeft = ""
MoveRight = ""
LookUp = ""
LookDown = ""
LookLeft = ""
LookRight = ""
Sprint = ""
Walk = ""
SteadyAim = ""
MouseSteer = ""
SensitivityDown = ""
SensitivityUp = ""
FreeCursor = ""
FirstPerson = ""
YawLeft = ""
YawRight = ""
RollLeft = ""
RollRight = ""
AircraftFire = ""
```

</details>

#### After the install

The first start makes the folder `mods\native-input\` with the keys and settings in it.

To update, replace the DLL; your keys stay. To take it out, delete the DLL. Nothing else of the
launcher is changed.

## Keys

The keys below are a US keyboard's. On AZERTY, QWERTZ, Dvorak and other layouts the mod starts with the keys in the
same places: `Z` `Q` `S` `D` to walk on AZERTY, `,` `A` `O` `E` on Dvorak. The map stays on `M`. The menu (**F2**)
shows the keys as your keyboard has them. The layout is the one Windows uses when the game first starts with the mod.

If you had the mod before this, your keys stay as they were. To get the ones for your layout, close the game, delete
`native-bindings.ini` in `mods\native-input` (your own key changes go with it), or use "Reset all key bindings" in the menu,
and start it again.

The keys stay the same whichever controller preset the game is on (Settings > Controls: Default, Classic or Left handed).

These are the defaults. The complete list, with every line of the keys file, is in
[`docs/native-input-defaults.md`](docs/native-input-defaults.md).

### General and on foot


| Key                           | What it does                                                                               |
| ----------------------------- | ------------------------------------------------------------------------------------------ |
| `W` `A` `S` `D`               | Move                                                                                       |
| `Shift` / `Space` / `Ctrl`    | Sprint / jump / crouch (dive while swimming)                                               |
| `E` / `F`                     | Interact / enter or exit a vehicle, each on its own key                                    |
| `Q`                           | Take cover; hold to eat or drink to the end                                                |
| `C`                           | Look behind                                                                                |
| `V`                           | Switch between third and first person                                                      |
| `Z`                           | Tap: minimap. Hold: camera menu                                                            |
| `M`                           | Map                                                                                        |
| `Alt` (hold)                  | Character selector: middle mouse for the next character,`E` to ask the driver to pull over |
| `Y` (hold)                    | Radio: wheel for its tabs,`Q` / `E` for the volume                                         |
| Middle mouse                  | [Phone](#phone); right mouse closes it or hangs up                                         |
| `5`                           | Binoculars / flashlight / fishing rod                                                      |
| `H`                           | Flashlight in the hand, out or away                                                        |
| Key left of`1`                | Take Zombix; with`Shift`, an adrenaline shot                                               |
| `Shift`+`1`                   | Smoke the one picked in the weapon wheel                                                   |
| `Shift`+`2` / `3` / `4` / `5` | Mask / body armor / glasses / hat, on or off                                               |
| `Shift`+`6`                   | Drop the bag                                                                               |
| `Shift`+`7` / `8`             | Bike helmet / headphones, on or off                                                        |
| `Caps Lock`                   | Special ability                                                                            |
| Right mouse (hold), then `B`  | Middle finger at the person you aim at                                                     |
| `Esc` or `P`                  | Pause                                                                                      |

### Phone

The mouse works the phone in one of two ways. Pick one under "Phone by mouse" in the menu (**F2**, the
mouse and camera tab).

**Touch** is the default. A dot on the phone's screen is your finger. It starts in the middle and shows once
you move the mouse, so it stays out of the way on a controller:


| Mouse                      | What it does                                                                                                |
| -------------------------- | ----------------------------------------------------------------------------------------------------------- |
| Move                       | Move the dot; what it is on is selected                                                                     |
| Left click                 | Tap                                                                                                         |
| Hold left mouse and move   | Drag the page; let go while moving and it glides on. Sideways on a picture with dots under it: the next one |
| Wheel                      | Scroll                                                                                                      |
| Hold middle mouse and move | Turn the camera; let go and it goes back                                                                    |
| Right mouse                | **Back**: one page back, and on the home screen it closes the phone. Also hangs up a call                   |

**Right mouse is the key you will use most:** it goes back a page, like the back button of a real phone.

| Call a contact | Set a destination |
| :---: | :---: |
| **Read the news** | **Buy a property** |

**Trackball** is like the phones of old: hold middle mouse and move to go from one item to the next, and
click it to select. The wheel goes left and right.

"Phone step distance" is the dot's speed in Touch and how far to move for one item in Trackball; lower is
faster. The dot has nine colors and its own opacity in the menu. For any other color, set `PhoneDotColor` in
`mods\native-input\bindings.ini` to its RRGGBB code. It changes while the game runs:

```ini
PhoneDotColor = 00FFAA
```

#### Phone apps from other mods

Some mods add a phone app that draws its own page over the phone, like [PandaMart](https://github.com/Leering/PandaMart).
Such a page does not say where its rows are, so there is no dot on it. The keys and the mouse work it the way a
controller does, in either mode:

| Key or mouse                                | What it does                     |
| ------------------------------------------- | -------------------------------- |
| Hold middle mouse and move                  | Move the highlight, as Trackball |
| Middle or left click, `Enter`               | Select                           |
| Wheel, arrows                               | Move the highlight               |
| Right mouse, `Backspace`                    | Back                             |
| Your menu tab keys                          | The page's tabs                  |

The camera stays still while such a page is up. This works with any app that [VISE](https://github.com/letilav0/VISE)
says is drawing over the phone.

### Phone camera and photo mode


| Key                | What it does                          |
| ------------------ | ------------------------------------- |
| Mouse              | Turn the camera                       |
| Wheel              | Zoom                                  |
| Left mouse         | Take the photo (phone camera)         |
| Left / Right arrow | Previous / next filter (phone camera) |
| `W` `A` `S` `D`    | Move the camera (photo mode)          |

Photo mode is in the pause menu. Its menu at the left goes by the arrow keys. **Save photo** saves a PNG in
`mods\native-input\photos`. The wheel and filter keys can be changed in the menu.

### Combat


| Key                                   | What it does                                                              |
| ------------------------------------- | ------------------------------------------------------------------------- |
| Right / left mouse                    | Aim / fire                                                                |
| `R`                                   | Reload                                                                    |
| Middle mouse while aiming             | Zoom through the sights or optic                                          |
| Wheel while aiming                    | Scope and binocular zoom                                                  |
| `Shift` (hold) while zoomed in        | Steady aim: 30% of the sensitivity                                        |
| Wheel                                 | Swap the items in your hands                                              |
| `Tab` (hold)                          | Weapon wheel: point with the mouse,`E` switches between weapons and items |
| `1` / `2`                             | Sidearms / long guns: press again to switch between your two              |
| `3` / `4`                             | Melee weapon / explosives                                                 |
| `X`                                   | Switch shoulder                                                           |
| `G`                                   | Detonate                                                                  |
| `H` while aiming                      | Weapon flashlight                                                         |
| Left mouse through binoculars         | Tag a target                                                              |
| `R` / `T` / `Space` in a fist fight   | Attack (hold for a heavy one) / grab / block and dodge                    |
| `R` at a door that can be broken open | Kick it open (the Attack key)                                             |

### Vehicles


| Key                                    | What it does                                                      |
| -------------------------------------- | ----------------------------------------------------------------- |
| `W` / `S`                              | Accelerate / brake and reverse                                    |
| `Space`                                | Handbrake; bunny hop on a bicycle                                 |
| `Shift` / `Ctrl`                       | Lean forward / back on a bike; arm up / down in an excavator      |
| `Shift`                                | Nitrous or KERS, in a car that has it                             |
| `E`                                    | Horn, for as long as it is held                                   |
| `H`                                    | Headlights                                                        |
| `,` / `.`                              | Left / right turn signal; both together: hazard lights            |
| `T`                                    | Hook or unhook a trailer; water cannon in a fire truck            |
| `Q` (hold)                             | Vehicle settings and radio                                        |
| Left mouse                             | Drive-by fire; the claw in an excavator                           |
| `B`                                    | Middle finger, with no weapon out                                 |
| `X` (hold)                             | Duck in the seat, in a car                                        |
| Right mouse                            | Talk to people nearby                                             |
| `W` / `S`, `A` / `D` in aircraft       | Throttle, yaw                                                     |
| Numpad`8` / `5`, `4` / `6` in aircraft | Pitch, roll (Num Lock on)                                         |
| Left mouse (hold) + mouse              | [Steer with the mouse](#steer-with-the-mouse)                     |
| `Space` in aircraft                    | Fire                                                              |
| Left mouse or`F`, then `Q` / `E`       | Open the parachute, brake left / right;`F` detaches, `X` is smoke |


### Menus


| Key                | What it does                       |
| ------------------ | ---------------------------------- |
| Mouse              | Highlight what is under the cursor |
| Left / right mouse | Select / back                      |
| `Q` / `E`          | Previous / next tab                |
| Wheel              | Scroll a list or text; zoom the map |
| Left mouse, drag   | Move the map                       |
| Right mouse, drag  | Turn the map; up or down tilts it  |

The mouse works in the pause menu and its pages (Map, Brief, Progress, Jason & Lucia), Settings, Help and the
save and load pages: rows, cards, pictures, tabs, the map's sections and the buttons at the bottom right.
In Settings, click the arrows beside a choice to change it, and click or drag a slider. On the Jason & Lucia page, click a character to
see them up close, and anywhere to go back.

## Minigames

While a minigame uses the mouse, the camera stays still.

### Gym

For the bench press, squats, deadlifts, pull-ups and kettlebell, the mouse takes the place of a
controller's triggers.

1. Hold **right mouse** to hold the weight. Letting go ends the set.
2. Move the mouse **up** to lift and **down** to lower.
3. Lower it slowly: slamming the mouse down drops the weight on you and costs stamina.

**`E`** is the tap: it pushes harder on the weights, and on the bike and treadmill you tap it to keep
the meter in its zone. **Left mouse** always does the same. It is a fixed extra that cannot be
changed, so that you can play a whole set with the mouse alone.

A pink meter beside you shows where the mouse is; the line across its middle is where it was when you
pressed right mouse.


Each exercise has its own range and feel, as on a controller.

Meditation has no meter: hold right mouse to breathe in, let go to breathe out, then keep the two marks in their
rings, the left one with WASD and the right one with the mouse.

Story scenes that use the gym mechanic, such as pulling open the door of a wrecked car, are supported
too, with the same controls and meter.


When you rev Wyatt's car early in chapter 2, a controller holds its trigger part way to keep the gas in the
pink band. Here hold **`W`** and move the mouse: up is more gas, and a pink meter shows how much. Below its
black line is the band's range; the top of the meter is full gas, which starting the car needs.

### Speed limiter and cruise control

An experiment, off until you turn it on in the F2 menu's LAB tab. It works in cars, on motorcycles and in boats:

- **Scroll** to set a speed limit, from 0 to 100% of the vehicle's top speed. `W` presses the gas only that far, `S`
  reverses only that far, and lowering the limit slows the vehicle down. A small pink bar shows the limit, then fades out.
- **`S` brakes at 90% or more**, however low the limit is, so you can stop in time. Change it with **Minimum brake**: lower
  brakes more softly at a low limit, 100% is always full.
- **Hold middle mouse and scroll up** for cruise control. The vehicle holds the speed it has, and a second bar shows it above
  the limit. Scroll to change that speed, hold `W` to go faster for a moment, and press `S` or scroll below 0% to end it.
- A vehicle you get into starts at 85%. Get back in the one you just left and your limit is still there.

While it's on, the phone opens when you let go of middle mouse in a vehicle, and WAINK opens a moment later than usual. The
starting limit, the minimum brake and the bar's place, size and opacity are in the same tab.

To change its keys, go to **Key bindings > LAB** in F2. Two more actions are there with no key until you give them one:
cruise on / off, and back to your starting limit. If you move cruise off middle mouse, the phone and WAINK open as usual
while you drive.

With Kerosene, add `keyboard_driving=0` to its `settings.ini` and reload its plugin or restart the game: otherwise it can
add its own full throttle while `W` is held, over the limit.

### Pool

Hold **right mouse** to aim. Slow moves are the fine aim, quick ones get you across the table.

There are two ways to shoot. Both start by holding **left mouse**, and moving the mouse is what
switches from the first to the second:

- **Timed shot: keep the mouse still.** The cue swings back and forth by itself and the power goes up
  and down with it. **Let go** of left mouse at the power you want, and it shoots.
- **Free cue: move the mouse back or forward.** The automatic swing stops and the cue is in your
  hand: it follows the mouse, as it follows the stick on a controller. Draw it back as far as you
  like, ease it forward again, take your time, then strike by **pushing the mouse forward fast**. The
  further back the cue is, the harder the shot. Here letting go of left mouse does not shoot, it
  calls the shot off; a slow push forward only moves the cue.

Also while you are at the table:

- **Spin:** hold `Space` while aiming and move the mouse to choose where the cue hits the ball.
- **Place the ball:** `Space`, then `W` `A` `S` `D`.
- **Camera from above:** `C`.

### Mini golf

Hold **right mouse** to grip the putter and aim. Hold **left mouse** and the power goes up and down by
itself. To strike at the power shown, either **let go** of left mouse or **push the mouse forward
fast**: both do the same.

`C` is the hole camera. Unlike the pool cue, the putter cannot be drawn back by hand, on a controller
either.

### Fishing

Hold **right mouse** and move the mouse in **small circles** to reel in. Big sweeps are not needed.

### Others

- **Lock pick, slim jim, hotwire:** the mouse is the controller's right
  stick. For the hotwire, `W` `A` `S` `D` turn the left ring and the mouse or the arrow keys the
  right one.
- **Snap gun, hotwire, prying:** `W` `A` `S` `D` aim the controller's left stick at any angle, not only eight.
  Press a direction, then tap another key to turn it a little or hold it to turn it further. It stays where you let go.
- **Cutting a container's lock with the grinder:** hold left mouse and move the mouse down to press
  harder, up to press softer. Stay in the pink band, which moves, to cut faster.
- **Barber:** the mouse turns the head, left mouse zooms in, right mouse zooms out, `Ctrl` goes back.
- **Arcade shooter:** the mouse aims.
- **Scissor lift:** `W` / `S` raise and lower it, `Ctrl` gets off.

### Stuck in a minigame? The Trigger Simulator

For a minigame that wants a controller's triggers and that the mod doesn't handle yet. **Shift+F2** (Shift and
the menu's key), or the **Stuck?** button in the F2 menu, opens a small window that works LT and RT with your
left and right mouse buttons, or any key you pick:

- **Pin** holds the trigger at a point you set. In play the wheel moves that point, faster with `Shift`.
- **Ramp** fills it slowly while you hold the key.
- **Depth** follows the mouse: up presses further, down eases off.
- **Pulse** taps it for you.

Set it up with the game paused, then play the minigame with it. The **?** button explains every setting, with
examples. While it is open its keys don't reach the game, so close it when you're done. Untick **Disabled when
window hidden** to keep it working with the window closed. It works the triggers only, not the sticks, and its
window is in English.

## Steer with the mouse

Hold the left mouse button in a vehicle you drive: the mouse steers and the camera follows behind.

- **Cars and boats:** left and right.
- **Motorcycles and bicycles:** also pull back to lean back and push forward to lean forward. The lean stays until
  you move the mouse the other way or let go.
- **Planes and helicopters:** pitch and roll. A helicopter keeps its pitch while you hold. Fire with `Space`.

The menu's **Steering** tab has settings for each kind of vehicle: whether the mouse steers without holding the key
(holding it then looks around), how fast, leaning on bikes, and for aircraft roll or yaw and inverted pitch.
The driving and flying keys still work. Another key than left mouse can be picked in the first tab, under Vehicle.


## Change the keys

**F2** opens the mod's menu, a panel beside the game. The launcher's own menu stays on its key.

- Click a key, then press the new key, mouse button or wheel direction. The + adds a second key.
  Esc cancels.
- Right click a key to remove it. The menu asks first.
- Keys look the same here as in the game's button prompts. A small grid of squares in the top right corner
  means the key is on the numpad.
- A yellow key is not the default; a yellow + is where a default key was removed.
- The two buttons at the end of a row put its defaults back or take all its keys off.
- The keyboard and mouse at the right show which keys are in use; point at one to see what it does.
- The category buttons show one category at a time, in the list and on the keyboard. **All** brings the rest back.
- Click the search box to search, by action or by key ("lmb", "reload").
- The second tab has the mouse sensitivity, one of its own for sights and scopes, how much steady aim slows it, how the mouse works the phone
  (touch or trackball, its speed, the dot's color and opacity), inverted look, toggle aim, toggle interact and the vehicle camera.
- The third tab is for [steering with the mouse](#steer-with-the-mouse).
- The Settings tab changes the menu's language: English, or one of 12 translations. No native speaker has checked
  the translations yet, so the menu stays in English until you choose one.
- Drag the title to move the panel; it stays where you leave it.
- Arrows, Enter, Tab and a controller work too.

**To open the menu with another key than F2**, change `MenuKey` in `mods\native-input\native-input.ini`
(F1 to F24) and restart the game:

```ini
MenuKey = F11
```

The same settings are files in `mods\native-input\`. The keys can be edited while the game runs.


| File                  | What is in it                                           |
| --------------------- | ------------------------------------------------------- |
| `native-bindings.ini` | The keys                                                |
| `bindings.ini`        | Mouse sensitivity, steering with the mouse and the like |
| `native-input.ini`    | The menu's key, language and place                      |
| `native-input.log`    | Send this with any report (off until you put `Log = 1` in `native-input.ini`) |

A file that is missing is made again with the defaults at the next start; one that is there is never
replaced by an update; only the lines of a new key are added to it. "Reset all key bindings" in the menu, or a row's
reset button, puts the keys back to the defaults of the version you have installed.

### Standalone Phone Touchscreen

You can run mod with only the phone touchscreen support for running with other controls mods.

1. Start the game once with the mod, so that it makes its folder.
2. In `mods\native-input\native-input.ini`, set `PhoneOnly = 1` (add the line if it is not there).
3. Start the game again.

The F2 menu will only show the phone settings. You might need to rebind it.

## Good to know

- **Your launcher's menus and shortcuts keep working**, on their usual keys. The mod only takes over
  how the keyboard and mouse play the game, so that a key does not act twice. A launcher with native
  input built in uses the mod's instead.
- If your launcher uses F2 itself, [give the mod's menu another key](#change-the-keys). A launcher that
  bundles the mod can ship its own `native-input.ini`; the mod never replaces one that is there.
- The button prompts are the mod's own in every launcher: key caps of your keys, and while you use a
  controller the game's Xbox buttons or PlayStation symbols. The controller's icons follow the
  launcher's Button icons setting (VODKA); with no setting there, PlayStation symbols show when a
  PlayStation controller is plugged in. `Prompts = playstation` (or `xbox`, `keys`, `auto`) in the
  mod's `bindings.ini` picks them instead, read when the game starts.
- Leave the game's **Aiming** and **Interact** (Settings > Controls > Accessibility) on **Hold**. On Press they
  break the controls, and the mod's menu warns about it. For press once to aim, turn on **Toggle aim** in the F2
  menu's second tab instead; **Toggle interact** does the same for locking on to someone to talk.
- Do not combine it with another keyboard and mouse mod.
- `NATIVE_INPUT=0` in the environment turns the mod off without removing it.
- The menu and the gym meter show in a window and in full screen, which is a borderless window in both
  VODKA and LARP.

## Known issues

It is played up to the middle of chapter 3, so a later minigame or menu may not work with the mouse
and keyboard yet. If one needs the triggers, try the [Trigger Simulator](#stuck-in-a-minigame-the-trigger-simulator).
Keep a controller nearby, and please report what you find.

- In the game's menus, buttons at the bottom that show two keys, a stick or a trigger cannot be clicked, nor can those of photo mode.
- The games on the in-game console do not work well yet.
- A controller connected while playing does not respond until you pause and unpause with it.
- Some actions cannot be moved to just any key.
- Some menus may still have their tabs on `Q` / `Tab`, which does not work.
- On the phone with the mouse controls the UI element like back button are all fake and non functional.
- A mod's phone app that draws its own page works by highlight only ([Phone apps from other mods](#phone-apps-from-other-mods)). Other
  apps that add to the phone may not work out of the box. Let me know about them.

## Build in Congac

From this directory run `cargo build --locked --release -p native-mod`.
Use `target/release/congac_controls.dll` in `bin/` beside the launcher.
The root build script does this for you.

## Where the code is from

- The mod itself is `apps/native-mod`. The crates under `crates` are from
  [VODKA](https://github.com/upstream/vodka) v0.7.1 (a fork of `larp`), with the mod's menu and hooks added.
- The input engine is Night6767's code from NativeKeyboardandMouse build 22p (GPL-3.0-or-later):
  `native_input.rs` and its patch, with the research in [rentry.co/native-keymouse](https://rentry.co/native-keymouse).
  Its GitHub repository (github.com/Night6767/NativeKeyboardandMouse) is gone. We added the key changes page,
  the stand-in sources, the F2 menu and the features listed above.
- How the number keys equip a weapon is from
  [truekeys](https://github.com/FiveNine/truekeys) (GPL-3.0) by FiveNine.
- The menu mouse: hover and click in the pause menu, its pages, Settings and the tab bars are from meonline42's
  [VODKA PR #3860](https://github.com/upstream/vodka/pull/3860); setting the focus at once through the game's own
  focus request is how Night6767's 22p and the Darner hover (TrustNo1, GPL-3.0) do it.
- The prompt key icons, and the minigame table's action list and modes, are from nicolasferreiraxn's work
  on LARP (larpcity/larp#1469 and #2092).
- The keyboard and mouse pictures in the prompts and in the F2 menu are from Kenney's
  [Input Prompts 1.5](https://kenney.nl/assets/input-prompts) asset pack.
- No game files, game code or game assets are included.

GPL-3.0-or-later, as the code it is built from: anyone you give the DLL to may ask for this source.
