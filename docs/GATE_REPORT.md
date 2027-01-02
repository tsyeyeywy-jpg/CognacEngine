# Gate report for 2.4.5 (G0–G6)

2 January 2027. This report answers the findings of a Gate Rubric v4 audit of Congac. The questioned lines all came in with commit `b411cbd`. The audit document itself is not in this repository, so the findings are taken from the task that quoted them.

"Fixed" means that the cause is removed in code, a test covers it and the release build passes. One short run in the game exists, described under [Speed and sharpness](#speed-and-sharpness-at-1600x900-11). It does not replace the evidence listed for the OPEN receipts. Only an auditor can set a gate to PASS.

| Gate | Status |
| --- | --- |
| G1/G2, complete world and ray tracing | Fixed in code, needs a run in the game |
| G3/G5, waits and Present | Fixed in code, receipts need outside evidence |
| G4, shader loops and mesh dispatch | Partly fixed, the rest is listed below |
| G6, clean configuration | Fixed |

## G1/G2. Complete world and ray tracing

**Cause.** Failed preparation and deliberate skips shared one counter. A ray tracing structure that did not get memory was replaced by an empty one without a second try.

**Changes**

- [programs.rs](../native/crates/tequila-pc/src/render/programs.rs): a missing pipeline now has a reason: `Chosen` (switched off by the player), `Refused` (by the driver) or `Late` (not ready after the longest wait).
- [recorder.rs](../native/crates/tequila-pc/src/render/recorder.rs): `Left` separates legitimate skips from lost work. Lost work has its own count and is logged with the program names.
- [structures.rs](../native/crates/tequila-pc/src/render/structures.rs): when memory runs out, finished work is completed, free scratch memory is returned and the structure is prepared again. If that fails too, the previous structure stays. An empty one is used only where none existed, because rays would otherwise read memory nothing was built in.
- [figures.rs](../native/crates/tequila-pc/src/render/figures.rs): losses appear as DROPPED in the F9 overlay and as `late_draws` in the frame table.

`Inputs::of_nothing()` remains as an explicit safeguard, and every use is counted. Video memory control and device loss handling are kept. Ray counts, ray distance and the resolution of effects are unchanged.

**Tests:** `what_cannot_be_built_is_counted_and_costs_nothing_else`, `work_that_is_lost_is_not_counted_as_left_out`, `a_structure_goes_as_it_is_where_it_cannot_be_made_smaller`.

**Remaining.** If memory runs out twice, rays see the previous structure or nothing at that place. This is recorded, but the frame is still shown.

## G3/G5. Waits, Present and frame generation

**Finding.** Waiting for the GPU without a time limit is valid. A short limit would free memory the card still reads. The defect was elsewhere: D3D12 completes every fence when a device is lost, and such a wait looked successful.

**Changes**

- [until.rs](../native/crates/tequila-pc/src/render/until.rs): the thread sleeps on an event, checks the device every 500 ms and logs what it waits for after 3 s. A lost device returns an error. There is no busy spin.
- It is used in `screen.rs`, `even.rs`, `mapper.rs` and `files_card.rs`.

**Queue.** The swap chain has three buffers with `FLIP_DISCARD`. At most eight command lists are in flight (`IN_THE_AIR`), so old frames do not pile up.

**Frame generation** is off by default in both the renderer and the launcher.

**Tests:** `a_wait_lasts_as_long_as_the_card_takes_and_says_so`, `a_lost_device_ends_every_wait_with_an_error`, `presents_do_not_pile_up_and_nobody_waits_for_a_signal_that_never_went`, `no_frames_are_made_until_somebody_asks_for_them`.

**`POST_REARM_GRACE`** occurs nowhere in the renderer or the launcher. Nothing was added, because its intended meaning is not known without the audit text.

### Evidence needed to close the OPEN receipts

None of these is complete yet.

1. A game log of this build with its hash, driver version and card.
2. A frame table of one route of at least 60 s in which `late_draws` is zero.
3. A PresentMon capture of the same run: display latency does not grow, and as many frames are shown as the engine made.
4. A log of a deliberate device removal (`dxcap -forcetdr`): the game ends with a message and does not hang.
5. F9 screenshots at the start and the end of the run with video memory and temperature.
6. Pictures of the same place with ray tracing before and after: geometry, light, shadows and reflections.
7. The same runs on Radeon and Arc if the gate is claimed for them.

## G4. Shader loops and mesh dispatch

**What the limits meant.** `LOOP_LIMIT = 1 << 20` stands for "by the stage". The limits in effect are 128 passes for pixel programs, 256 for vertex and mesh programs and 4,096 for compute programs. A lane that reached its limit left the program with the rest of its work undone.

**Changes**

- [told_loops.rs](../native/crates/larp-shader/src/emit/bitcode/opt/told_loops.rs): a loop that states its number of passes runs all of them, up to 4,096 in graphics stages and 65,536 in compute. An implausible number keeps the old limit, so the guard against GPU hangs is always there.
- [parts.rs](../native/crates/tequila-pc/src/render/parts.rs) and `mesh_row` in [recorder.rs](../native/crates/tequila-pc/src/render/recorder.rs): `count.min(PART)` is replaced by parts of at most 65,535 groups. The shader is told the first group of its part, so no group is skipped or run twice.
- Y and Z stay at 1, because the title's programs read their group number in X alone.

**Coverage.** The 25,904 programs contain 118,942 loops. About 10,655 of them, in 4,388 programs, state their bound.

**Tests:** cases in `told_loops.rs` for the limit, implausible numbers and steps that miss their end. Cases in `parts.rs` cover zero, the values around the limit, incomplete parts and several parts. `a_long_mesh_draw_runs_in_parts` covers the recorder. Of 500 affected programs translated again, Microsoft's validator refused none.

**Remaining**

- Loops without a known bound, such as list walks or waits for a value, keep their limit.
- Indirect mesh draws whose count is written by the GPU and exceeds 65,535 are not split.
- With an older `render.pack`, only the first part of such a draw runs. This is counted and logged. The launcher rebuilds the pack once after the update.

**Switches:** `LARP_TOLD_LOOPS=0` and `LARP_MESH_GROUP_BASE=0` while the pack is made.

### Programs left out of the pack

The complete pack has 198 programs fewer than the title, the same 198 as before this change. 195 are geometry shaders, and 3 contain no machine code. None of them is in the recorded lists of pipelines the title created or drew on the test PC. Places that were never visited are not covered by this check. An object with such a pipeline would be counted as DROPPED.

## G6. Clean configuration and migration

- [config.rs](../launcher/src/config.rs): a new install picks its profile by the card. An RTX card from the RTX 3060 up, with DXR 1.1 and at least 10 GB, gets the Enhanced profile: 1600x900 at 1:1 with hardware ray tracing and Ray Reconstruction. The Series X settings are used from 24 GB of RAM.
- [gpu.rs](../launcher/src/gpu.rs): other cards get Medium, Balanced or Low, and the launcher names what is missing for Enhanced.
- The "Now: …" line says what is really drawn.
- The optional **PS5 Pro** preset is never a default. Its description names what differs from the console, and leaving it restores the earlier settings. It has not been run in the game yet.
- An older file keeps every value. Values it does not name are read as the old defaults. The new start is only offered, and the previous settings are saved as a profile first.
- An unreadable file is copied to `*.json.unreadable`.
- Enhanced no longer lowers `bvh_quality` and `rt_dynamic_shadows`. The cost of this in the game is not measured.

**Tests:** `a_new_player_starts_with_what_the_card_can_do_and_is_told_so`, `an_older_file_keeps_every_value_of_its_player`, `reading_the_games_file_is_no_edit_of_the_players`, `the_ps5_pro_is_what_it_says_and_gives_everything_back` and the profile tests.

## Speed and sharpness at 1600x900, 1:1

Ray Reconstruction alone on an RTX 3060, outside the game. The picture columns are PSNR against a reference.

| Model | Time, ms | Memory, MiB | Moving cloth, dB | Wet road, dB | Sharpness (1.0 is right) |
| --- | ---: | ---: | ---: | ---: | ---: |
| E, used by Auto before | 14.85 | 370 | 34.6 | 33.0 | 0.88 |
| F, used by Auto now | 13.33 | 287 | 35.7 | 34.4 | 1.01 |

Model F was measured with sharpening 0.1 and texture bias -0.5, model E with 0.3 and -0.25. On distant house fronts by day, F is 0.2 to 0.3 dB behind.

**Run in the game.** RTX 3060, native 1600x900, Series X settings, ray tracing, Ray Reconstruction model F, openNR at 75%, traffic and crowds at 25%, no frame generation, complete new shader pack. The player played freely.

| Figure | Value |
| --- | ---: |
| Time in the world | 28 s, 375 frames |
| Average | 13.4 FPS |
| Median frame | 73.6 ms |
| P95 / P99 | 86.1 / 104.1 ms |
| Longest frame, near the start | 604.5 ms |
| GPU time, median | 72.8 ms |
| Most video memory | 7,981 MiB |
| `late_draws` | 0 |

The renderer logged no errors. The run is too short to judge stability and was not compared with an older build on the same route. It used the same renderer source before the version number was raised.

**20 FPS or more at native 1600x900 with Ray Reconstruction and openNR at 75% is not reached.** Earlier builds ran at 11.2 to 13.0 FPS in this mode on an RTX 3060 at 84 to 87 °C. 20 FPS would need about 27 ms less per frame. The two gains measured here add up to about 3 ms and were measured separately.

## Checks

| Check | Result |
| --- | --- |
| Renderer, `tequila-pc` | 1 failure under load, all others passed |
| Shader translator, `larp-shader` | 897 passed, 7 ignored |
| Settings, `larp-game` | 91 passed |
| Launcher | 68 passed, 5 ignored |
| Controls, `larp-hle` | 543 passed, 1 failed, 5 ignored |
| 500 title programs through the validator | 0 refused |
| `build_all.py --check` | 5 errors, all older than this change |

- `settings::tests::external_edits_are_queued_and_f10_wins_over_an_older_snapshot` depends on file times. Run alone, it passed 5 times out of 5.
- `every_language_fits` fails because a Korean warning title is too long for its place. Menus and translations were not changed here.
- The shader check misses the sources of `208e39fafbdf639d`, `47608b6c13152cd1`, `b53dd5baea7ac7da` and `e6ac855a4cddb16d`, and reports `BUILD.md` as out of date.
- Run the launcher tests with the game closed. While it runs, `rejects_missing_backup_file` fails with `busy`, because components may not be changed then.
- Ignored tests need the title's files or are measurements.

## How to reproduce

Set `RC` and `DXC` to the Windows SDK tools as described in [Build.md](Build.md).

```powershell
cd native; cargo test --locked --offline -p tequila-pc -p larp-shader -p larp-game --lib
```

```powershell
cd launcher; cargo test --locked --offline
```

To validate translated programs: `congac-pack.exe <game folder> <out.pack> --only <hash,hash> --check`.
