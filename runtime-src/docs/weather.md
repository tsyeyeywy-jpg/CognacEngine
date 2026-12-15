# Weather fix (game build 1.0.2.1)

The title's weather can stay on one preset (usually clear and sunny), and its season on the first chapter's
winter, for a whole playthrough. It is the title's own behaviour, on the consoles as here, and the layer does not
cause it. The `weather_fix` option puts three things right. It is **off by default** and experimental.

To choose the weather or the time of day yourself, see
[A weather and a time of day of your own](#a-weather-and-a-time-of-day-of-your-own).

## Turning it on

- `F10` → *Weather fix* → on (Classic: the Picture page; New Look: Display → Weather), then restart the game, or
- `weather_fix = on` in `data\7952987A\settings.ini`, or
- `COGNAC_WEATHER_FIX=1` (`COGNAC_WEATHER_FIX=0` forces it off, whatever the file says).

It is read once at start. `play.log` then has one line: `weather fix: on for build 1.0.2.1 ...`, or why it was left
out. On any other game build nothing is read or changed.

## What it does

| The title's fault | What the fix does |
|---|---|
| A timed weather hold is only cleared after its end time on a path the weather update skips while a weather type is forced or frozen, so the hold stays. | Clears a hold the title's own test says is past, as the title does. |
| Scripts force a weather type (missions and activities do, on purpose) and some never let go. | Lets go of it through the title's own release (which also ends a freeze) when it is still on ten in-game minutes after a save (the title does not save during a mission), or has been on for a whole in-game day. Never while a timed transition or hold runs. |
| The season stays the first chapter's winter whatever the story's progress, and saves keep it. | Asks the title, through its own function, for the season of the furthest story chapter reached: only forward, only at start, after a load or a time skip, or at a new chapter, and never over a season a script has picked since. |

Which weather a day gets stays the title's schedule: four seasons of two cycles each, every cycle dozens of
authored 24-hour patterns. An in-game day is about 48 minutes. Winter is mostly clear by design; the later seasons
bring the showers and storms. So after turning the fix on, expect the sky to start changing within an in-game day
or two, not at once.

Not covered: rain falling under a clear sky, or a rainy sky with no rain. That is a different report and nothing
here changes how weather is drawn.

## What it touches

- One hook at the entry of the title's weather update. Before it is placed, 23 instructions of the title that use
  the addresses involved, and the first bytes of the four functions hooked or called, are compared with build
  1.0.2.1's. One difference places nothing.
- No file is written and no save is edited. The season and the released lock are set through the title's own
  functions, so a save made afterwards holds them as it holds any season the title sets itself. Turning the fix off
  does not take a season back.
- The title's tables behind pointers are copied before they are looked at, with their sizes capped; a table that is
  not as expected leaves the weather alone.

Lines in `play.log` when it acts: `weather fix: cleared an expired weather hold`, `weather fix: let go of a weather
lock a script left behind`, `weather fix: season set to <season>, as the story stands`.

## A weather and a time of day of your own

Two more options, each by itself or both. They are **off by default** and experimental: their logic is tested and
every address is checked against the program, but nothing of it has been seen in the game yet. Game build 1.0.2.1 only.

| Option | Values | Variable |
|---|---|---|
| `weather` | `default`, `clear`, `rain`, `thunder`, `fog`, `overcast` | `COGNAC_WEATHER` |
| `time_of_day` | `default`, `morning`, `day`, `evening`, `night`, `cycle` | `COGNAC_TIME_OF_DAY` |

They are rows of `F10` (Classic: the Picture page; New Look: Display → Weather), lines of
`data\7952987A\settings.ini`, and the two variables. A variable wins over the file and fixes its row; `default` in it
is the title's own, whatever the file says. With both at `default` nothing is hooked, and nothing of the title's is
read or written.

The title is hooked at its start only, so the first choice takes effect from the next start. Once one of the two was
chosen at the start, both change in the menu at once.

### The weather

It is asked for as the title's own scripts ask: a type by its name, over 15 seconds, and kept. So it comes as any
weather of a mission's, without a cut, and stays until you choose another or `default`. After `default` the title goes
back to its own schedule, at once where the schedule has this weather, else over 45 seconds.

The names of the title's types are not in its program. Each choice is a short list of names; the first one the title
knows, with the rain and the fog the choice says, is taken, and `play.log` names it with its numbers:

| Choice | Names, in this order | Must have |
|---|---|---|
| `clear` | sunny, clear, extrasunny, highpressure | no rain, no thick fog |
| `rain` | rain, heavyrain, shower, drizzle | rain |
| `thunder` | thunderstorm, thunderlightning, thunder | rain |
| `fog` | fog, misty | thick fog |
| `overcast` | overcast, overcastdark, clouds | no rain, no thick fog |

If none of a list has what it must have, the first name the title knows is taken all the same. If it knows none, the
title's own weather stays, and the menu and the log say so.

### The time of day

| Choice | Is on from | The clock is taken to |
|---|---|---|
| `morning` | 06:00 to 10:00 | 07:00 |
| `day` | 11:00 to 17:00 | 12:00 |
| `evening` | 18:00 to 21:00 | 18:30 |
| `night` | 22:00 to 05:00 | 23:00 |
| `cycle` | always | - |

- The clock is not set, it **runs on**, and never back: where that part of the day is on already, with an hour or more
  to go, it stays where it is; else it goes round to the hour above. A frame gets two game minutes at most, because the
  title takes more for a jump and starts smoothing its light anew. That makes 4 to 10 seconds for three hours and 16 to
  60 for almost a whole day (worked out for 30 to 60 frames a second and a factor of the title's day of 1 to 2.5, which
  is in its data and was not read).
- Then a game minute takes a **real minute**. The clock almost stands, and the part of the day lasts for hours. When it
  is over the clock goes round to its beginning.
- `cycle`: the clock runs by itself, a day in 24 minutes, every hour as long as the others.
- After `default` the clock goes on from where it is, at the title's own pace.

### When the title keeps its own

Nothing is begun while the title's mission flag is set, one of its atmosphere presets (the light of missions and
cutscenes) is up, another camera than the game's is on, the game is paused or in its map, or a script has the weather
or the clock, nor for **half a minute** after. When a mission begins, the weather is given back and the clock has its
own pace again; your choice returns half a minute after it. A weather or a pace that somebody else has changed is let
alone, and what a script or a scene lays over your weather (a blend of its own, a freeze, a change that passes) is
waited for. `default`, chosen in a cutscene, gives the weather back after it.

A weather that a script has left on for good is a script's too, as far as can be told: both choices wait behind it. If
yours never come and `play.log` says so (below), turn on `weather_fix` as well, which lets go of such a weather.

What cannot be told:

- An activity whose script neither sets the mission flag nor asks for a weather of its own looks like free roam, and has
  your weather and your clock. Which activities set the flag is not in the program.
- A mission that asks for the very weather you chose, within three seconds or while the change to it is still under way:
  it is taken for yours.
- Where the season does not have your weather, the title takes 45 seconds to go back when a mission begins. A scene with
  a weather of its own in that time can leave yours on. By then it could be the mission's, so it is let alone;
  `weather_fix` lets go of it in time, and so does a new start.

There are no online sessions to spoil: the layer answers the title as a console that is offline.

### What follows from it

- **Saves** hold the clock, the date, the season and the schedule of the weather. The weather chosen here, a change
  that is under way and the pace of the clock are not in them, so a save made meanwhile is like any other, and nothing
  has to be taken back before one. The hour and the date the clock has reached are saved, as ever, and each return to
  an hour that is past moves the date on by a day.
- Scripts that wait for an hour (a shop that opens, an event at night) wait for the title's clock, so longer while it
  almost stands and shorter with `cycle`. A pause that a script measures in game time, begun before the clock was
  slowed, lasts longer too.
- The title's own weather goes by the clock: it changes more slowly while the clock almost stands, faster with
  `cycle`, and several weathers of its schedule can pass by while the clock runs on. Choose a weather too if you want
  none of that.
- A weather you have not had yet can bring short pauses, when things are drawn for the first time. In rain, for one,
  the title draws a picture of the ground from above that it does not draw otherwise. The layer keeps what was drawn
  once ready for the next start.
- The weather fix pauses while a weather chosen here is on: it is not a lock that a script left behind. The ten minutes
  and the day it waits before it lets go of another are the game's, so they too are longer while the clock almost
  stands and shorter with `cycle`.

### Lines in `play.log`

`weather and time of day: chosen by the player, for build 1.0.2.1 ...` at the start, or why nothing was placed. Then
`weather: changing to the title's `rain` (type 8, rain ..., fog ...) over 15 seconds`, `weather: given back to the
title's schedule`, `weather: a mission, a script or the title has changed it ...`, `time of day: the clock runs on from
...`, `time of day: at ...; a game minute takes 60000 ms from here ...`, `time of day: at ... the clock has the title's
own pace again`. If nothing comes for a minute, `weather and time of day: a choice has been waiting for a minute ...`
says what it waits for.

Before the hook is placed, 41 instructions of the title that use the addresses involved, and 15 more pieces of its
code, are compared with build 1.0.2.1's. One difference places nothing.

## Credits

- [lowbit/ps5-gta6-weather](https://github.com/lowbit/ps5-gta6-weather) (GPL-3.0): the analysis of the three
  faults, and the logic for the expired hold, the locks left behind and when a season is asked for, ported from it.
- [VI-Patch](https://github.com/ZiZc3/VI-Patch) "Weather fix" by ZiZc3, TaPiOn- and idarius: the story flags and
  the season each stands for.
- [sov87/larp-weather-fix](https://github.com/sov87/larp-weather-fix) (GPL-3.0-or-later): the forward-only season
  and the release through the title's own function follow it.
- Ports to this build: boludoz (PR 4458, from lowbit's), FIocker (PR 3744: the hook, the address checks, the season
  through the title's own function), maxdoorman (PR 3715, from sov87's).
- The weather and the time of day of your own: Cognac's. Where a weather type has its rain, and the flag and the
  presets that say a mission or a cutscene is on, are from the rain fix of VODKA v0.7.4 (GPL-3.0-or-later; after
  kGierek's rebase of Enlil's rain fix and KetcappDev's Larp Universal Rain Fix, MIT).
