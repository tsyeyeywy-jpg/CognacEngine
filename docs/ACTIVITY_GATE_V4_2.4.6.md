# Congac 2.4.6: answer to the Gate Rubric v4 re-audit (NATIVE)

This report answers the re-audit of 2.4.5, which ended in REJECT (3 of 5). Only the independent auditor can assign a gate verdict. "Fixed" means the cause is gone from the source and a check listed here covers it.

| Gate | Previous status | Issue | Fix | Files | Evidence | Remaining limitations |
| --- | --- | --- | --- | --- | --- | --- |
| G0 | HOLD | VODKA and larp-more-better not named; four shaders only as compiled files | Both named with repositories and revisions; the four programs are made from source; packing fails without the documents | `CREDITS.md`, `THIRD-PARTY-NOTICES.md`, `shadow_mask_pairs.rs`, `build_all.py`, `scripts/release.py` | [G0](#g0-provenance) | The repository link of one upstream base commit cannot be resolved locally |
| G1/G2 | FAIL | An empty structure stood in for one that was not built yet | Rays always get the real address; losses are counted | `structures.rs`, `rays.rs` | [G1/G2](#g1g2-ray-tracing-structures) | The order on the card decides, as on the console |
| G3/G5 | Previously conditional | none | Unchanged | `until.rs`, `screen.rs`, `xefg.rs` | not touched | Outside receipts are still missing |
| G4 | FAIL | Loop limits; dispatches cut at 1,048,576 groups and six parts | No limit and no counter; full one-dimensional dispatches | `lower.rs`, `mod.rs`, `parts.rs`, `parts.hlsl` | [G4](#g4-loops-and-dispatches) | Two cases named below |
| G6 | FAIL | The first start depended on the card and the memory | Fixed Series S start, Series X by choice | `config.rs`, `gpu.rs`, `main.rs` | [G6](#g6-first-start-and-migration) | See the receipts |

## G0. Provenance

**Cause.** `CREDITS.md` did not name every project the source takes parts from, and was not in the ZIP. Four checkerboard shadow mask programs had been made by editing the listing of a translated program, and only the result was kept.

**Credits**

| Project | Where it is named |
| --- | --- |
| Tequila, J-BOX, LARP / LARP City | `CREDITS.md`, `THIRD-PARTY-NOTICES.md` |
| VODKA (skuza and contributors) | the same, with the repository, a read-only copy and what was taken |
| larp-more-better (r3d, Beer and contributors) | the same |
| Darner, PengVIn, LarpSandwich Native, EngineHook, CNF Larp Launcher, weather and rain fixes, RenoDX | `CREDITS.md` |

**Restored shader sources**

| Program | Before | Now |
| --- | --- | --- |
| `208e39fafbdf639d`, `47608b6c13152cd1`, `b53dd5baea7ac7da` | DXIL only | Translated from the title's own program, then changed by the pass in [shadow_mask_pairs.rs](../native/crates/larp-shader/src/emit/bitcode/shadow_mask_pairs.rs) |
| `e6ac855a4cddb16d` | DXIL only | The same pass, which only puts the order of the two pixels right |
| `5cf00dc39042edaf` | The HLSL lacked an edit its DXIL had | The edit is in [the HLSL](../native/shaders/native/5cf00dc39042edaf.compute.hlsl) |
| `481d8caa494c661c`, `7c1419b5888b6d38`, `90f66a7ce8cd6085` | An include was missing | [gather_classified.hlsli](../native/shaders/native-replace/gather_classified.hlsli), from Tequila (GPL-3.0) |

In an earlier project check, the pass was compared with the DXIL that 2.4.5 shipped. `e6ac855a4cddb16d` has the same operation counts. The other three differ by the removed loop counter only.

**Carried over from Tequila v2.0.0 (`415e0594`).** [CREDITS.md](../CREDITS.md#tequila) lists each part with its authors. Its shader programs came with their HLSL. Five of them (`light`, `raw_layers`, `raw_distance`, `seen_keep`, `seen_show`) did not compile to the bytes Tequila ships, so they were compiled again from that HLSL with the command in the build list.

The disassembly of a compiled file is not offered as source anywhere.

**Shader inventory.** `python native/shaders/native/build_all.py --check` reports 0 errors for 347 programs and 445 DXIL files. Its one warning is that the base commit `207a096c` is not in the local clone. `--verify-compile overrides` compiles the overrides again and reproduces the tracked bytes for 294 directly and 53 after the documented assembly step.

**Packing.** [scripts/release.py](../scripts/release.py) compares the version in every place that states one. It refuses to pack if a version differs, if an upstream project is not in `CREDITS.md`, or if a document is missing or empty. `build.ps1` uses it.

## G1/G2. Ray tracing structures

**Cause.** When a list named a structure that no list had recorded a build of yet, rays got an empty structure. Lists are recorded in parallel, so the build could still come first on the card. Objects then disappeared from rays without a sign.

**Fix**

- [structures.rs](../native/crates/tequila-pc/src/render/structures.rs): a structure that has memory is always given by its own address.
- The code that built an empty structure in place of a failed one is removed.
- The second try after freeing scratch memory stays.
- An empty structure is used only where the title names none, or an address that is not ours.

**Errors.** Every failed build or copy is counted as LOST, split into "none was before" and "what was there before". The log names the structure and the reason. Structures named before a build was recorded have a count of their own.

**Remaining.** If memory runs out twice and no structure existed before, rays read an address nothing was built at. Direct3D does not define what happens then, up to the loss of the device. The empty structure prevented that, at the price of a silently incomplete picture. This is a deliberate trade, and the counters show whether it ever happens.

## G4. Loops and dispatches

### No loop counters

**Cause.** The translator gave loops a limit by stage: 128 passes in pixel programs, 256 in vertex and mesh programs and 4,096 in compute programs.

**Fix.** `LOOP_LIMIT` is 0 in [lower.rs](../native/crates/larp-shader/src/emit/lower.rs), and with 0 no counter is generated. `told_loops.rs`, which raised the limit for some loops, is removed because nothing is left to raise. The limits copied into handwritten programs are removed too. A limit can be set for diagnosis only.

**Proof.** Tests in [loop_tests.rs](../native/crates/larp-shader/src/emit/buffer_tests/loop_tests.rs) translate loops of 127, 128, 129, 255, 256, 257, 4,095, 4,096, 4,097, 65,535, 65,536, 65,537 and 3,000,000 passes, plus nested and divergent ones. A counter in the translator notes each place a limit would be put, and it has to stay at 0. A second test turns the diagnostic limit on and has to see it, so the first one cannot pass by accident.

**Remaining**

- Some of the title's loops have no way out at all: they are traps. DXIL does not allow such a loop, so a lane ends at its back edge. This is not a limit on passes.
- Without a limit, a loop fed with broken data can run until Windows resets the card.

### Whole dispatches

**Cause.** An indirect dispatch was cut at 1,048,576 groups and ran in at most six parts of 65,535.

**Fix.** [parts.hlsl](../native/crates/tequila-pc/shaders/parts.hlsl) writes the number of whole parts and the remainder, and [parts.rs](../native/crates/tequila-pc/src/render/parts.rs) runs them with two `ExecuteIndirect` calls. A table has a row for every whole part that 32 bits can name. Direct mesh draws are split as in 2.4.5.

**Earlier project measurement.** [native/tools/dispatch](../native/tools/dispatch) runs the same program on a real card and counts how often each group ran. On an RTX 3060 every group ran exactly once, and none was lost, for 0, 1, 65,534, 65,535, 65,536, 131,070, 131,071, 393,210, 393,211, 1,048,575, 1,048,576, 1,048,577, 2,097,152, 16,777,217 and 100,000,000 groups. The largest 32-bit count was not executed.

The earlier run reported about 12 to 20 µs per split. This is not an FPS measurement for the final build.

**Remaining**

- A dispatch with more than 65,535 groups in X and more than one in Y or Z runs in up to seven parts. What does not fit is counted as LOST in F9 and the log. None was seen.
- The bundled Classic renderer, which this audit does not cover, keeps its own bounds on indirect arguments.

## G6. First start and migration

**Cause.** A new install chose its profile by the card and the memory, so two players did not start with the same game.

**Fix.** A new install starts with **Console Series S — Original** on every PC. **Console Series X — Original** is a choice. Profiles for a card are offered and never applied by themselves.

| Setting | Series S | Series X |
| --- | --- | --- |
| Output | 1920x1080 | 3840x2160 |
| Graphics settings | the title's own for Series S | the title's own for Series X |
| Upscaler | the title's own | the title's own |
| Motion blur, depth of field, heat haze | the title's own | the title's own |
| Ray tracing | on | on |
| Ray Reconstruction, openNR | off | off |
| Frame generation | off | off |
| Frame cap | 30 | 30 |
| Sun shadows on coast roads and motorways | the title's checkerboard | the title's checkerboard |

**What Tequila 2.0 adds to the first start.** Nothing of its picture options is on in these two profiles. Sun shadows for every pixel, which other profiles have, are left to the title here. Repairs of crashes and faults in the title run in every profile, and so do the width of power cables, objects that stay in reflections and the time limit for preparing textures. ANR and OptiScaler-F5 are off until a player installs and chooses them.

**One meaning everywhere.** `a_new_player_starts_with_the_console_as_it_is` follows both profiles from the launcher through the saved file and `settings.ini` and back, and checks that stale values from another profile are overwritten.

**Migration.** Files of 2.4.3 to 2.4.5 keep every value. Nothing is replaced without the player asking, and the earlier settings are saved as a profile first.

## Receipts

- The launcher test `a_new_player_starts_with_the_console_as_it_is` completed successfully for both console profiles. This covers settings and serialization. No new in-game capture was made.
- The local rel246b pack log recorded 26,422 entries processed, 25,904 containers and 198 entries without a supported renderer stage. For `db875f50a166bd91`, the custom replacement was rejected because the bindings differed. The local pack and game data are excluded from distribution.
- The previously reported RTX 3060 dispatch measurements above were not repeated for this release.

## Checks

- `python scripts/release.py --check` found consistent version numbers and the required documents.
- `python native/shaders/native/build_all.py --check` reported 347 programs, 445 DXIL files, zero errors and one warning. The base revision `207a096c` is absent. All 347 overrides were also recompiled and compared as described above.
- Rust workspaces used `cargo test --workspace --locked --offline --no-fail-fast -j 6`. The initial Native summaries recorded 1,801 passed, 5 failed and 36 ignored. These counts exclude the interrupted tequila-pc target, which exited with `0xc0000005` (access violation). The serial retry was stopped before completion. All three Native loop tests completed successfully.
- Two source-tree protection failures were addressed by adding the Native root marker. The pack fingerprint changed after a test edit and a switch to a preserved no-ray source snapshot. The snapshot matches the previous ours.rs line for line. After updating LOOKED_AT, a separate locked, offline rerun of larp-core and larp-pack recorded 61 passed, zero failed and zero ignored. These overlap the initial counts.
- Outstanding Native failures are `bcpack::parity::cache_identity_matches_the_reference` (source fingerprint mismatch) and `keys::tests::a_round_asks_about_every_key_of_the_games_and_no_other` (key set mismatch).
- Launcher results were 74 passed, 2 failed and 5 ignored. Failures were `components::tests::rejects_missing_backup_file` and `f5::tests::it_comes_with_its_settings_and_goes_without_a_trace_but_them`.
- Translator compilation was stopped. The controls workspace did not run. The complete suite was not rerun.

## Not verified

- Final in-game behavior of the Tequila v2.0.0 changes, visual quality, stability, FPS and frame times — not verified.
- ANR, OptiScaler-F5, optional vendor libraries, physical GPU coverage and migration on existing player installations — not verified.
- Full-range 32-bit dispatch execution, recovery under GPU memory exhaustion, G3/G5 external evidence and the change list against 207a096c — not verified.
- Final tequila-pc, Translator and controls suite completion and a full pack comparison against the previous release — not verified.
