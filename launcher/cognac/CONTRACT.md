# Cognac Launcher: the contract

What the skeleton (owner: FOUNDATION) gives every other part, as implemented in `server.py`, `backend/common.py`
and `web/js/{app,api,ui,icons,format}.js`. Read the files themselves when in doubt; this page and they must agree.
All UI text is Russian; code, comments and this page are English.

## Running and testing

```powershell
python -I launcher\cognac\server.py --no-run --no-window --port 8791   # preview: prints the URL, starts nothing
python -I launcher\cognac\server.py                                   # the user's launcher (CognacLauncher.bat)
python -I tests\test_cognac_server.py                                 # the skeleton's tests
python -I tests\test_cognac_<area>.py                                 # your area's tests (your own file)
python -I tests\test_cognac_integration.py                            # the whole launcher: every route, every page
node --input-type=module --check < launcher\cognac\web\js\pages\<id>.js  # syntax of a page module
python -I launcher\cognac\tools\preview.py --hardware rtx4060 --port 8792   # preview: a made-up PC and package
```

Options of `server.py`: `--port N` (default: any free port on 127.0.0.1), `--no-window` (print the URL, open
nothing, never end by itself), `--no-run` (preview: `ctx.can_run` is False, nothing is ever started), `--stay` (keep
serving after the window closed), `--settings-dir DIR` (a settings folder of its own: see "isolated" below),
`--repo DIR` (the checkout whose scripts are meant; default: this one), `--hardware-fixture NAME` (only with
`--no-run`: a made-up PC of `tools/fixtures.py` stands for this PC's hardware, and the pages say that they show test
data). Without `--port`, `--no-window`,
`--settings-dir` and `--no-run` a second start opens the window of the launcher that already runs
(`%LOCALAPPDATA%\Leonida\cognac-launcher.json`). The window is Edge, else Chrome, in `--app` mode with the profile
`%LOCALAPPDATA%\Leonida\cognac-webview` (else the default browser). The server ends when no page has been
connected for 12 s and neither the game (`runner.is_running()`) nor a job runs; a game started from it is never
ended by that. However it ends (that, Ctrl+C, Ctrl+Break, or its console window closed: `server.watch_console`
hears the last one, which Python's own signals do not), `App.stop()` cancels every running job (its `on_cancel`
ends the command it runs, with its children) and stops the modules; a tool's command and the nvidia-smi sampler are
also in a Windows job object that ends with the launcher's process (`common.kill_with_launcher`), the game never.

## Files and owners

| Path | Owner |
| --- | --- |
| `server.py`, `backend/common.py`, `CONTRACT.md`, `web/index.html`, `web/favicon.svg`, `web/css/{tokens,base,components}.css`, `web/js/{app,api,ui,icons,format}.js`, `../../CognacLauncher.bat`, `tests/test_cognac_server.py` | FOUNDATION |
| `backend/config.py`, `web/js/pages/graphics.js`, `web/css/pages/graphics.css` | GRAPHICS |
| `backend/runner.py`, `pages/home.*` | HOME |
| `backend/hardware.py`, `backend/gpu_probe.py`, `pages/monitor.*`, `pages/system.*` | MONITOR |
| `backend/controls.py`, `pages/controls.*` | CONTROLS |
| `backend/library.py`, `pages/mods.*`, `pages/saves.*` | LIBRARY |
| `backend/maintenance.py`, `pages/tools.*`, `pages/storage.*`, `pages/logs.*` | TOOLS |
| `backend/install.py`, `pages/install.*`, `tests/test_cognac_install.py` | INSTALL |
| `backend/shaders.py`, `pages/shaders.*`, `tests/test_cognac_shaders.py`, `tests/fixtures/shader_center/*` | SHADERS |
| `backend/appearance.py`, `pages/settings.*`, `pages/about.*`, `docs/cognac_launcher.md` | SETTINGS |
| `web/img/*`, `tools/make_icon.py` | ART |
| `tests/test_cognac_integration.py` (the whole launcher in preview mode: every route, every page file) | INTEGRATION |
| `backend/machine.py` (this PC as ONE account: adapters, the adapter the runtime used, checks, alerts, the one recommendation; a helper, not a module), `backend/features.py` (the Cognac runtime's switches in ONE table; a helper), `backend/tuning.py`, `pages/tuning.*`, `web/js/cognac.js` (the Cognac package's panels on the Graphics, Settings and Hardware pages), `tools/fixtures.py` (TEST DATA: made-up PCs and packages, the stand-in for a runtime), `tools/preview.py`, `tests/test_cognac_{machine,features,launch,package,pairs,tuning}.py`, `../../runtime-src/package/**` (the package's `bin\launch.ps1`, `cognac-features.json`, option files) | TUNING |
| `backend/runtimes.py`, `backend/starters.py` (reads a package's starters, never runs them), `pages/runtimes-section.js`, `tests/test_cognac_runtimes.py`, `docs/cognac_runtimes.md` | RUNTIMES |
| `backend/components.py`, `backend/components.json`, `backend/authenticode.py` (a file's Authenticode signature as Windows judges it, offline; nothing is loaded or run), `pages/components.*`, `tests/test_cognac_components.py` | COMPONENTS |

Every backend module and page started as a stub (one `GET /api/<module>/ping` route, `state()` returning `{}`; a
page with the empty state "Раздел в разработке"). Replace the body, keep the shape. A file only you need goes under
`launcher\cognac` with a name that says whose it is.

## The server

Binds 127.0.0.1 only. Every request must name the loopback address in `Host` (`viewer/serve.py` `host_allowed`:
`127.0.0.1`, `localhost`, `[::1]`, with or without the port), and is refused (403) when its `Origin` is anything but
`http://127.0.0.1:<port>` or `http://localhost:<port>` (`"null"` too) or its `Sec-Fetch-Site` is `cross-site`.

| Request | Who may | Answer |
| --- | --- | --- |
| `GET /`, `GET /index.html` | anyone local | `web/index.html` with `<meta name="cognac-token" content="">` filled with this run's token; sets the cookie `cognac_<port>=<token>; HttpOnly; SameSite=Strict; Path=/` |
| `GET /hello` | anyone local | `{"ok": true, "data": {"app": "cognac-launcher", "version": "1.0.0"}}` (how a second start finds the first) |
| `GET /api/state` | token | `{"app": {...}, "<module>": state(ctx), ...}` (below) |
| `GET /api/log?limit=N` | token | `{"lines": [...], "seq": n}`: the launcher's output kept so far (`ctx.log`), and the number of the last "log" event in it |
| `GET /api/jobs` | token | `{"jobs": [job, ...]}`, newest first |
| `GET /api/jobs/<id>` | token | the job (shape below); 404 when unknown |
| `POST /api/jobs/<id>/cancel` | token | asks the job to stop; answers the job; 404 when unknown |
| `GET /api/events` | cookie | server-sent events (below) |
| `GET\|POST /api/<module>/<action>` | token | the module's handler, in the JSON envelope |
| `GET /media/<module>/<action>` | cookie | a file or bytes the handler hands out (for `<img src>`, a download): never JSON |
| `GET /fonts/<name>` | anyone local | only `IBMPlexSans-Regular.ttf`, `ChakraPetch-SemiBold.ttf`, `ChakraPetch-Bold.ttf`, `JetBrainsMono-Regular.ttf` from `launcher\native\fonts` (OFL) |
| `GET /<path>` | anyone local | a file under `web\`: extensions `.html .css .js .json .svg .png .jpg .jpeg .webp .ico`, segments of `[A-Za-z0-9_][A-Za-z0-9_.-]*`, no `..`, no percent signs, no drive, no device names; 404 otherwise |

"token" means the header `X-Cognac-Token: <token>` (the page's `api.js` sends it); "cookie" means the cookie set
with the page. Every answer carries `Cache-Control: no-store`, `X-Content-Type-Options: nosniff` and
`Content-Security-Policy: default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src
'self'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'` (SVG files: `default-src 'none'; style-src
'unsafe-inline'`; `/media`: that plus `sandbox`). So: no inline `<script>`, no `<style>`, no `style="..."`
attributes, no `on...=` attributes, nothing from another site. Setting `el.style.x` from a script is fine.

**The envelope.** A handler's dict comes back as `{"ok": true, "data": {...}}` (status 200; `None` becomes `{}`).
`raise common.ApiError("Русский текст для пользователя.", status=409, key=value)` comes back as
`{"ok": false, "message": "...", "details": {"key": value}}` with that status (400 by default). Any other exception
is 500 `"Внутренняя ошибка лаунчера: <Type>: <text>"` and its traceback goes to the console. Other statuses: 403
(token, Host, Origin), 404 (no such route or file), 405 (the route exists with the other method), 411/413 (a POST
without a length, or over 64 KiB), 503 (`/api/<module>/...` of a module that did not load). NaN and infinities in an
answer become `null`.

**Requests.** A POST body is one JSON object (64 KiB at the most; empty = `{}`), handed to the handler as a dict. A
GET handler gets the query string as a dict of **text** (`?n=3` gives `{"n": "3"}`; the last of a repeated name; 64
fields at the most): read it with `common.arg_int(query, "n", 0, lo=0)` and friends. Paths never come from the page:
name things by id, index or name and look them up in your own lists.

**`GET /api/state`.** `{"app": {"name", "version", "repo_commit" (git short hash or null), "platform"
("windows"|"linux"), "can_run", "isolated", "modules": {name: "ok" | "error: <why>"}, "state_errors": {name:
"<Type>: <text>"}, "python", "started" (Unix seconds)}, "config": {...}, "hardware": {...}, ...}`: every module of
`common.MODULES` has a key, `{}` when it has no `state()`, did not load, or its `state()` failed (then
`app.state_errors` says why). The page asks for it at the start, after a `changed` or `lost` event, and when a page
calls `ctx.refresh()`: keep `state()` cheap (no PowerShell, no hashing, no walking a cache folder); put slow things in
a route or a job.

## A backend module

`backend/<name>.py`, loaded by path in this order: `install, runtimes, config, hardware, runner, controls, library,
maintenance, shaders, appearance, components, tuning, updates` (`common.MODULES`; install first, so its `start` brings the settings' format up to
date before any other module reads a file; runtimes next, so that `ctx.repo` names the active runtime before any
other module looks for its scripts or builds), under the name `cognac_<name>`; then each `start(ctx)` in that order, and at the end
each `stop(ctx)` in reverse. A module that raises while loading, in `routes(ctx)` or in `start(ctx)` is named in
`app.modules` with the reason; the others work. It starts with the stub's header, which loads `common.py` under the
one shared name (so there is one `ApiError` class) and also works when a test loads the module alone:

```python
def _common():
    module = sys.modules.get("cognac_common")
    if module is None:
        path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "common.py")
        spec = importlib.util.spec_from_file_location("cognac_common", path)
        module = importlib.util.module_from_spec(spec)
        sys.modules["cognac_common"] = module
        try:
            spec.loader.exec_module(module)
        except BaseException:
            sys.modules.pop("cognac_common", None)
            raise
    return module

common = _common()
ApiError = common.ApiError
```

It exposes:

- `routes(ctx) -> dict`: `{("GET", "/api/<name>/<action>"): handler, ("POST", "/api/<name>/<action>"): handler,
  ("GET", "/media/<name>/<action>"): handler}`. `<action>` matches `[a-z0-9][a-z0-9_/-]*`; methods are GET or POST
  (`/media` GET only). `handler(body_or_query: dict) -> dict | None`, or for `/media` a `common.File(path,
  content_type, download_name=None)` / `common.Bytes(data, content_type, download_name=None)`.
- `state(ctx) -> dict` (optional): its slice of `/api/state`, under its name.
- `start(ctx)`, `stop(ctx)` (optional): threads. Make them daemon threads and end them in `stop`.
- the cross-module functions below, with exactly these names and shapes.

Handlers run on the server's request threads, several at once: guard shared state with a lock. A handler that waits
(a dialog, a short command) blocks only its own request. Anything over a second or two is a job.

A route that deletes, moves, restores or wipes something takes `confirm: true` in its body, sent by the page after
its `ctx.confirm`, and refuses (400) without it: the saves' restore, delete and import, the clean-ups, the cache
quarantine, the old cache's quarantine, the data folder's move, its copy to CognacData, the choice after that copy's
conflict and its rollback (`/api/install/old-cache`, `/move-data`, `/migrate-data`, `/migrate-choose`,
`/migrate-rollback`), the
resets (`/api/config/reset`, `/api/controls/reset` of `keys`, `keyboard` and `all`,
`/api/appearance/reset`, `/api/maintenance/reset/*`), the builds, the DLSS download and the removal of an imported
component (`/api/components/remove`: the file is moved into the runtime's `backup\components-<time>`, never erased).
`/api/components/install` and `/api/components/import` take no `confirm`: the page asks before a download, and an
import starts with the system's file dialog, where the player picks the file himself. So do the settings picked for
this PC (`/api/tuning/apply`, `/undo`, `/profile/apply`, `/profile/delete`) and the reset of a settings file that does
not read (`/api/runtimes/cognac/reset`). A Cognac package's `cognac-settings.json` is never written in preview or
with `--settings-dir` (409).

### Cross-module functions

| Function | Answer |
| --- | --- |
| `config.play_command(ctx, prepare_only=False) -> list[str]` | the full argv: `powershell -NoProfile -ExecutionPolicy Bypass -File <repo>\scripts\play-d3d12.ps1 -Game ... <switches>` (with `-PrepareOnly` when asked); `ApiError` when the game folder is not set |
| `config.profile_command(ctx, profile_id, game=None) -> list[str]` | the argv a start of `profile_id` with its own values would run (no module's `-MoreText` words): what the install page compares with the owner's `Play-VIctory.cmd`; `ApiError` 404 for an unknown profile or `custom`, 409 when the profile cannot start here (the RTX-optimized one without a play build or a script that knows its preset) |
| `config.describe(ctx) -> dict` | `{console, profile_id, profile_name, upscaler ("dlss-quality"\|"dlss-balanced"\|"dlss-performance"\|"stretch"\|"title"), output [w,h], render [w,h], render_scale, dynamic_resolution, fps_cap (0 = none), sharpen, title_graphics, anisotropy, ray_tracing, fullscreen, warnings [str]}`; `anisotropy` is what a start writes into the title's file (the `-Anisotropy` passed, else the named set's 16; `null` when the file keeps its own), `anisotropy_arg` the `-Anisotropy` passed (`null`: none), `anisotropy_text` it in words |
| `hardware.facts(ctx) -> dict \| None` | this PC (cached; the shape of `core.read_facts`) |
| `hardware.warnings(ctx, console) -> list[str]` | what stands in the way of a start, in Russian |
| `hardware.latest() -> dict \| None` | the last once-a-second sample (below) |
| `hardware.recommend(ctx) -> str` | the profile id for this PC's card: on an RTX 3060 with 11 GB or more `"rtx3060-next"` (the RTX-optimized profile) when `d3d12\target\play\leonida.exe` exists, else `"rtx3060"`; `"performance"` otherwise (with the probe's answer, `hardware.explain_for` decides instead: below); `state.hardware.recommended` is `{profile, name, reason}` (the Play page shows it). The one recommendation: config's first profile, its reset and the Graphics page's badge use it too (`config.recommendation`, through `hardware.recommend_for`). "An RTX 3060" here is the measured card and no other: a desktop RTX 3060 (not Ti, not a laptop's) with its 12 GB (`machine.is_reference`); `state.config.hidden_profiles` names the two profiles made for it on any other card (not shown there unless already chosen) |
| `hardware.pc(ctx, refresh=False, target=None) -> dict` | THIS PC AS ONE ACCOUNT, the same on every page (`backend/machine.py` `build`; `GET /api/hardware/pc[?refresh=1&target=1440p]`): `{adapters [{id, luid, index, name, model, vendor, vendor_id, device_id, subsys_id, kind ("discrete"\|"integrated"\|"unknown"), class ("rtx50".."rtx20"\|"rtx"\|"nvidia"\|"radeon"\|"arc"\|"integrated"\|"unknown"), dedicated_mb, shared_mb, vram_mb, vram_gb (its OWN memory; the shared memory of the system is never counted as video memory), driver, laptop, source}], selected, selected_by ("player"\|"auto"), adapter, used {known, name, model, matches [ids]} (the adapter the runtime's last log names; `known: false` is shown as «неизвестно»), cpu, ram, display, displays, drives {game, cache}, checks [{id: gpu\|d3d12\|dlss\|fsr\|xess\|reflex\|fg, state: "yes"\|"no"\|"unknown", text}], alerts [{id, level, when: "before"\|"after", text, action}], recommendation {label, basis ("reference"\|"memory"\|"general"), measured, values, reasons, warnings, prompt, fps_cap}, runtime (`runtimes.cognac_info`), log {path, when, build, resolution, console, switches, upscalers, frame_generation, features, feature_states, upscaler} (the head of the active runtime's newest log), source, fixture}`. An adapter's `id` is `pci-<vendor>-<device>-<subsystem>-<n>`, never its name. `POST /api/hardware/pc/select {adapter, display}` keeps the player's choice (`<settings>\tuning.json`). The recommendation is made for the output and the frame cap the settings hold now, unless `target` names another output; only a desktop RTX 3060 12 GB gets the measured reference, an unknown adapter the general careful profile with a prompt to name the configuration by hand |
| `hardware.adapter(ctx) -> dict \| None`, `hardware.reference_card(ctx) -> bool \| None` | the adapter the pages calculate for (cheap), and whether it is the measured card |
| `hardware.capabilities(ctx) -> dict \| None` | what `backend/gpu_probe.py` read (DXGI, D3D12 `CheckFeatureSupport`, NVML, the drives' bus and seek penalty, the screens, the battery, AVX2), summarized: `{gpu, gpus, cpu, ram, drives, displays, power, requirements, errors, read_at}`; `null` before the probe answered. Cheap: the probe runs in a process of its own at the start and with each reading of the facts, never in a test's preview |
| `hardware.explain_for(facts, caps, play_build=None) -> dict` | Auto Detect & Optimize: `{profile, tier, name, reason, measured, factors: [{label, value, effect, tone}], blockers, warnings, suggest}` from the capabilities (never from the card's name alone); `POST /api/hardware/optimize {apply}` applies it through `config.choose_profile` |
| `hardware.process_rows() -> (rows, source)` | every process `{name, pid, private_mb, ws_mb}` by one system call (`source` `"ntquery"`, `"tasklist"` or `"none"`) |
| `runtimes.cognac_info(ctx) -> dict` | what the active Cognac package has: `{active, root, cache, label, experimental, version, features (what its `cognac-features.json` declares), upscalers, profiles, outputs, fg, choices {key: [values this package takes]}, files, files_state {dlss, fsr: "ok"\|"missing"\|"changed"}, reflex, values, settings_file}`; `{"active": False}` for any other runtime. Reads files only |
| `runtimes.notices(ctx) -> dict`, `runtimes.safe_offer(ctx) -> dict \| None` | `GET /api/runtimes/notices`: `{alerts, safe_offer}`: what every page must say before a start (the chosen upscaler's library missing or failing its check: the game would start with the title's own scaling and no sharpening) and after a run (the runtime's own log: the upscaler not found or never dispatched, Frame Warp or Neural Rendering asked for and refused); the shell draws them above every page, `web/js/cognac.js` `notices(el, api, ui, go)` draws them in place. `safe_offer`: a start that failed with an experimental feature on (kept in `<settings>\safe-start.json` until a start goes well or the feature is switched off) |
| `runtimes.launch_plan(ctx, prepare=False, safe=False, label=None) -> dict` | (a Cognac package's plan also has `set`, the `-Set` words, and `expected`, what the start gives the runtime: `features.predict`; `safe`: «Безопасный запуск», the experimental features off for this one start and nothing written; `label`: the session's name under the package's `logs\runs`; `POST /api/runner/play {safe, label}` hands both on) the command of a start through the active runtime: `{argv, cwd, env, adapter, runtime, dropped, notes}` (`dropped`: switches the runtime's script does not take, left out; `env`: variables to add, a `None` value takes that variable out of the inherited environment, as a package's starter clears it, `core.spawn` honours it; `notes`: texts the runner writes to the launch log; a fork package's plan also has `starter`, the chain it follows); `ApiError` 409 with `stage` (`runtime`, `game`) and `problems` [{stage, text, fix, path}] when something stops it. `runner.play` uses it whenever the module loaded |
| `runtimes.preflight(ctx, prepare=False) -> list[dict]` | what stops a start, each `{stage, text, fix, path}`; `[]` when it can go. Reads files only |
| `runtimes.preflight_notes(ctx) -> list[dict]` | what a start should know but that does not stop it, each `{stage, text, path}`: the package's `game-dir.txt` (or `*_GAME_DIR`) naming another folder than the launcher's game folder (the launcher's is used; the file is left as it is). `GET /api/runtimes/preflight` answers `{problems, notes}` |
| `runtimes.listing(ctx) -> dict`, `runtimes.active(ctx) -> dict \| None` | the remembered runtimes (`{runtimes: [view], active, statuses, kinds, families}`) and the active record; `state.runtimes.active` is the active one's view (`{id, adapter, kind, family, family_name, prefix, path, exe, label, status, status_text, version, build, branch, sha256, commit, builds, settings_file, starter, starters, consoles: {console: chain}, settings: {name: value}, settings_cleared, mapped, notes, problems, limits, source, active, features}`). `adapter` is one of `leonida-script`, `victory-script`, `victory-cli`, `leonida-cli`, `fork-package` or `<family>-cli` (`larp-cli`, `acme-cli`, `fork-cli`); `family` comes from the executable's settings prefix (`LARP_CACHE_DIR` → `larp`), never from a file name |
| `starters.read_starter(root, starter, exe, prefix, game_dir=None) -> dict` | what a package's `.cmd`/`.bat` (and the PowerShell scripts it calls) would run, read statically: `{file, chain, runs, args, env, env_clear, cwd, how, script, output, dirs, reads, options, option_source, params, declared, unknown, fails, others, game_dir}`; a value it cannot know is a `starters.Unknown` with the reason, never a guess. Nothing is run, nothing is written |
| `install.launch_problems(ctx, skip_disk=False) -> list[str]` | what stands in the way of a start, in the words the page shows: no game folder, no `game_scarlett_master.exe` in it, a data folder that cannot be made or written, under 1 GB free for the caches (`skip_disk`: the start passes `-SkipMemoryCheck`, which lets the script go on too), the data folder being copied to CognacData right now (job `install-migrate-data`); `[]` when nothing does. Cheap: `runner.play` refuses a start with them (400, `details.problems`), `runner.preflight` shows them as its refusal |
| `runner.is_running() -> bool` | a start of this launcher runs: the game, or its shader preparation (`-PrepareOnly`) |
| `runner.busy_kind() -> "play" \| "prepare" \| None` | what that start is |
| `runner.last_run(ctx) -> dict \| None` | the newest entry of the run history |
| `runner.history(ctx) -> list[dict]` | the run history, oldest first (the last 50 game runs: `profile_id`, `when`, `ended`, `describe`, the status file's `scene` and `all` blocks, `picture`, ...) |
| `shaders.gate(ctx) -> dict` | `{ready, needed, percent, checked_unix, stale: [str], profile}`, from the last readiness check: of the pipelines the next start of the chosen profile needs (`needed`), how many the runtime loads by name without compiling (`ready`), `percent` 0..100 of that; `checked_unix` when that check ran. The four are `null` when no check has run (never 0). `stale`: why that check may no longer hold, as words: `driver` (another graphics driver now), `runtime` (leonida.exe changed), `profile` (console or ray tracing changed), `settings` (the start's command changed); `[]` when none. `profile`: the profile the check was made for (`{console, ray_tracing}`), `null` without one. Cheap (no PowerShell, no walk of the cache): the Play page and the runner ask it before a start |
| `shaders.control(ctx, request, jobs=None) -> dict` | asks the running shader preparation to `pause`, `resume`, `cancel` (a drain: each build process finishes its pipeline, writes its part and exits; a play start then goes on to the game) or to run with `jobs` processes (1..14), through `<cache>\status\warm-control.json`; answers what it wrote. `ApiError` 400 for another request or `jobs`, 409 when no preparation runs (neither this launcher's `-PrepareOnly` start nor a play start at its pipelines stage), 503 while the launcher or the runtime cannot do it yet |
| `<module>.more_text(ctx) -> list[str]` | optional, any module: `"LEONIDA_X=value"` words that `config.play_command` merges into its one `-MoreText` (`config.MORE_TEXT_HOOKS`; a value with `;` is dropped). `controls` gives the mouse, keyboard, prompt and key-remap variables that differ from the runtime's defaults; `library` gives `LEONIDA_MODS=<mods folder>` when leonida.exe would not find that folder by itself |

A sample (`hardware.latest()`, topic `sample`): `{t, cpu_percent, cpu_busiest, cpu_cores (latest only), cpu_temp_c
(always null: Windows has no standard sensor), ram_total_mb, ram_used_mb, commit_limit_mb, commit_used_mb,
gpu_percent, vram_used_mb, vram_total_mb, gpu_temp_c, gpu_power_w, gpu_fan_percent, gpu_clock_mhz (nvidia-smi; null
without it), game (null, or {scene, fps, frame_ms, menu_fps, thread_ms, card_busy_percent, queued, draws, card_used_mb,
card_budget_mb, commit_left_mb, run, long_by_cause, ...}: frame numbers are the scene's only), why {field: reason}}`.

Call another module through `ctx.module("config")`, which is `None` when it did not load: say so to the user
(`ApiError("Раздел «Графика» не загрузился: ...", status=503)`) rather than failing with an AttributeError. Only the
runner starts the game; only the runner stops it (gently first: `common.find_windows` + `common.close_window`, then
after 20 s `core.stop_tree`).

**The Cognac package (`backend/runtimes.py`, `backend/features.py`, `backend/tuning.py`).** A package is one folder:
`cognac-runtime.json` (exactly `{"format": 1, "runtime": "Cognac"}`: released launchers compare it byte for byte),
`bin\Cognac.exe`, `bin\launch.ps1`, `cognac-settings.json`, `tools\presets\settings-*.ini`, and optionally
`cognac-features.json` = `{"format": 1, "features": [ids], "label": "...", "experimental": true}`: what the runtime
says it can do (a missing or broken file declares nothing), its own name and the experimental mark. Rules:
- ONE TABLE (`features.OPTIONAL`): settings key -> feature id -> environment variable or line of the title's options
  file. Every such key is OPTIONAL in the settings file and off by default; a switch whose feature the active
  runtime does not declare is shown unavailable with the reason, is never saved (409) and never passed. The table
  is printed as PowerShell by `python -I launcher\cognac\backend\features.py`; the shipped `bin\launch.ps1` holds
  exactly that text between its `cognac-features` marks (a test keeps the two together). `features.table()` is the
  table for a report.
- THE SETTINGS FILE IS NEVER REPLACED SILENTLY. A byte order mark is read over; a key the launcher does not know and
  a value it does not list stay in the file until the player changes that very key; a file that does not read is
  not written until the player resets it (`POST /api/runtimes/cognac/reset {confirm}`; the old file stays beside
  the new as `.unreadable-<time>`). The file holds the 22 keys every package has, and an optional key only while it
  is not at its default (or while its profile would set it otherwise): a file of before the optional switches gains
  none by being saved.
- ONLY WHAT THE PACKAGE'S OWN SCRIPT TAKES (`runtimes._ve_choices`, `features.base_choices`): the values of the 22
  keys are cut to the `$allowed` table of that package's `bin\launch.ps1` (the 1.4.0.0 package stops at sharpness
  0.8 or 1, at the profile metro-plus and at frame generation above 2x); a line of the options file is offered only
  where that script writes lines. A value of a newer package found in the file is shown as refused and stops the
  start with the reason (`runtimes.preflight`).
- A START IS ALWAYS IN THE SCRIPT'S PROFILE MODE (`-CognacMode clear`): the script reads the settings file itself,
  and those settings win over the package's `user.env`. `-Set` carries only what an older script would not do (the
  optional variables it does not know; City Detail taken away where it forces it for Metro). A safe start is
  `-SafeMode` where the script has it, else `-Set COGNAC_SAFE_MODE=1,<each experimental variable>=`.
- SHARPNESS: the two filters read the number differently (RCAS 1 is about NIS 0.4: `features.SHARP_NOTE`). Metro+
  takes 1 with its RCAS filter; Metro and the fixed 2K mode stay at 0.4. When the number held was made for the
  other filter the page OFFERS the matching one (`sharp_offer` of `GET /api/runtimes/cognac`); nothing changes it
  by itself.
- `GET /api/tuning/state`, `POST /api/tuning/{wish,manual,select,apply,undo,save-profile,profile/apply,
  profile/delete}`, `GET /api/tuning/launch-check`: the page «Подбор настроек». A plan never turns frame
  generation, Frame Warp or Neural Rendering on and never changes the output by itself; the frame cap is a target,
  kept apart from what was measured. The launch check puts side by side what the page shows, what the file holds
  and what the start gives the runtime (`features.predict`), and compares it with the runtime's last log.
- TWO PACKAGES BESIDE THE LAUNCHER: `<launcher>\runtime` (first, the active one while none is chosen) and
  `<launcher>\runtime-next` are both listed (`runtimes.own_places`); the choice is kept in `runtimes.json` and
  never changed by a later start. Each package has its own settings, data, cache and logs.

**The probe of this PC (`backend/hardware.py` `run_probe`).** When the native window named itself in
`COGNAC_NATIVE_HOST` and that path is an existing file called `CognacLauncher.exe`, `[that file, "--probe"]` is run
first (no window, the probe's time limit); when it fails, does not answer in time or does not print a JSON object
whose `probe_version` is the one read here, `backend/gpu_probe.py` is run exactly as before. Which of the two
answered is `state.hardware.probe` = `{source: "native"|"python"|"fixture"|null, native_error}`. Neither is run for
a made-up PC (`--hardware-fixture`), nor in a test's preview; the native program is not run in any preview.

**Components (`backend/components.py`).** `GET /api/components/list` answers the nine downloads of
`backend/components.json`, each pinned by SHA-256. `GET /api/components/experimental[?refresh=1]` answers the cards
of the two experimental features and writes nothing: `{root, pc: {error, adapter, fixture}, frame_warp: {title,
download (always false), declared, ready, state ("ok"|"warn"|"note"), state_text, facts [str], files, checks [{id,
label, text, state}], enable, credit}, neural: {title, declared, ready, current
("rtx50"|"rtx40"|"rtx30"|"rtx20"|"other"|null), backend ("nr"|"nr-compat"|null), state, state_text, facts, signature,
files, checks, matrix [{id, label, backend, first, backend_text, driver, verified, state_text, current}], cost,
enable}}`; a file of `files` is `{id, title, description, note, version, path, sha, size, spec, tag, mine, state
("ok"|"missing"|"changed"|"link"|"unknown"), found (its SHA-256), why, named, lines [str]}`. It reads
`hardware.pc(ctx)` (the selected adapter's class, class_source, architecture and driver, the active runtime's
declared features, the runtime's own lines in its last log, the fixture); without that answer the cards say
"unknown" (`pc.error`). Of the runtime's line about a feature only its first words are read: "not there: refused"
(or "not there" in a line of another shape) is a refusal, "not there: switched off" and "available: ..." are not;
the line itself is shown as written. `refresh` hashes the files and judges their signatures anew. The files are
import-only (`components.json` "import-only"): Cognac may not redistribute them and has no address to download them
from. `nr` (NVIDIA's nvngx_dlssnr.dll 310.9.16.0, `bin\dlss`) and `nr-compat` (the openNR compat-fp16-310.9.16 build,
`bin\dlss-nr-compat`) are accepted by their pinned SHA-256 (and size) alone; the signature of `nr` is shown beside it.
`latewarp` (NVIDIA's nvngx_latewarp.dll for Reflex 2 Frame Warp, `bin\dlss`), of which no hash is known, is accepted
by its Authenticode signature: a 64-bit DLL with a valid embedded signature of NVIDIA Corporation
(`backend/authenticode.py`: WinVerifyTrust with no window, no revocation check and nothing fetched) that is not
another library of NVIDIA (one picked under another nvngx_*.dll name, or one whose version resource names DLSS, Ray
Reconstruction, DLSS-G or Streamline). NVIDIA's libraries need not name themselves in that resource, so one that
does not say Frame Warp, latewarp or Reflex is still taken, with `named` false: its row shows what the resource
says, and the card says that it cannot confirm what the file is. The SHA-256 of what was imported is kept in the
runtime's `backup\components-imports.json`, so that a check can say whether the file is still that one. The card also
reads (never writes) the other places the runtime finds that library in, in its order: `bin\dlss`, `bin`,
`bin\streamline`, then `C:\ProgramData\NVIDIA\NGX\models\latewarp` (three folders deep). `POST
/api/components/import {id}` opens the system's file dialog, copies the chosen file into a staging folder beside
`bin`, judges the copy (400 with the reason when it is refused) and puts it in place with a backup of what it
replaces; it answers the cards plus `imported` or `cancelled`. `POST /api/components/remove {id, confirm: true}` moves
the file into the runtime's `backup\components-<time>` and answers the cards plus `removed` and `moved_to`. Both are
refused with 409 in preview, while the game runs and while another installation runs; an id that is no import-only
component is 404. A row of the matrix reads «проверено» only when `components.json` lists it in that backend's
`verified`; today no row is listed. Nothing here switches a feature on.

### `ctx` (a `common.Context`)

| Member | What |
| --- | --- |
| `ctx.core` | `tools/leonida_launcher.py`, loaded by path: `load_settings`, `save_settings`, `normalise`, `game_exe_present`, `data_root`, `cache_dir`, `parse_mark`, `progress_of`, `read_status`, `verdict_text`, `describe_exit`, `read_facts`, `parse_facts`, `facts_warnings`, `main_card`, `nvidia_driver`, `damaged_cache_files`, `quarantine`, `newest_log`, `logs_dir`, `captures_dir`, `screenshot_dirs`, `list_mods`, `set_mod_enabled`, `_saves_module`, `spawn`, `stop_tree`, `open_folder`, `remember_good`, `with_last_good`, `EXIT_*`, `VERDICTS`... Reuse them; never edit that file (report what it lacks). |
| `ctx.repo` | where the runtime's scripts, builds and DLSS files are looked for: the active runtime's checkout when it is a Leonida one (`runtimes.apply`), else `ctx.app_root` |
| `ctx.app_root` | the folder the launcher itself sits in (its `runtime` folder may hold a bundled runtime) |
| `ctx.runtime_argument` | the `--runtime` / `--repo` path given at start, or `None` |
| `ctx.can_run` | False with `--no-run` and in tests: start nothing (no game, no script, no dialog, no Explorer); answer `common.preview(command)` = `{"preview": true, "would_run": [...]}` instead |
| `ctx.isolated` | True with `--settings-dir` (tests): then `launcher.json` lives in that folder and starts with `data_dir` = `<dir>\data` and `mods_dir` = `<dir>\mods`, so nothing of the user's saves, caches or mods is listed, moved or deleted; `ctx.game_running()` does not look at the PC's processes; the install module adopts no CognacData folder there and offers nothing of the PC's drives by itself; a reset of the data folder gives `<dir>\data` back (`appearance.default_folder`) |
| `ctx.settings_dir` | where `read_json`/`write_json` keep files: `%APPDATA%\Leonida\cognac` (or the `--settings-dir`) |
| `ctx.settings() -> dict` | the core's `launcher.json` (`game_dir`, `data_dir`, `mods_dir`, the first launcher's options), shared with the old launcher |
| `ctx.save_settings(d) -> dict`, `ctx.update_settings(**changes) -> dict` | write it (the core keeps the keys it knows) and return it as kept |
| `ctx.game_dir()`, `ctx.data_root()`, `ctx.mods_dir()` | the folders in use (the data folder is launcher.json's `data_dir`; a new install is given `%LOCALAPPDATA%\CognacData` by `install.start`, which writes `data_dir` once when it is empty and no older data folder exists; with no `data_dir` the core falls back to the old default `%LOCALAPPDATA%\Leonida\d3d12`; mods fall back to `<repo>\mods`) |
| `install.default_data_dir(local=None) -> str` | the data folder of a new install: `%LOCALAPPDATA%\CognacData` (`""` when `local` is `""`); also what the Settings page's reset of the data folder gives back (`appearance.default_folder`) |
| `ctx.read_json(name, default)` | `<settings_dir>\<name>.json`; a copy of `default` when missing, unreadable, not JSON (kept as `<name>.json.corrupt`) or not the type of `default`. `name`: letters, digits, `-`, `_` |
| `ctx.write_json(name, data)` | written whole or not at all (a `.part` file, then one rename), UTF-8, `\n` |
| `ctx.update_json(name, default, change)` | read, `change(data)` (returns the new data or changes it in place), write, under one lock |
| `ctx.bus.publish(topic, data) -> seq` | an event to every open page (never blocks; `TypeError` when `data` is not JSON) |
| `ctx.log(*lines)` | lines of the launcher's output: kept (4000) for `GET /api/log` and sent as topic `log` |
| `ctx.toast(text, kind="info")` | a toast on every open page (`info`, `ok`, `warn`, `bad`) |
| `ctx.changed(module=None)` | tells the pages that `/api/state` changed: they ask for it again |
| `ctx.jobs` | the background jobs (below) |
| `ctx.module(name)` | another backend module, or `None` |
| `ctx.modules`, `ctx.module_errors` | the loaded modules and why the others did not load |
| `ctx.game_running() -> bool` | `runner.is_running()`, or (not isolated) another run of the PC: a fresh `run-status.json` whose process lives, else a `leonida.exe` in `hardware.process_rows()` (`core.game_running`, which runs tasklist, only when that cannot be asked) |
| `ctx.require_no_game(what)` | `ApiError(409, "Игра запущена: закройте её, чтобы <what>.")` while it runs (`"Идёт подготовка шейдеров: ..."` during this launcher's `-PrepareOnly`): call it first in every destructive handler the old launcher refuses during a run |
| `ctx.pick_folder(title, initial)`, `ctx.pick_file(title, initial, kinds, save=False, name="")` | the system's dialog on this PC (a Tk process of its own); `""` when closed; `ApiError` in preview mode or while one is open. The only way a path may come from the user |
| `ctx.open_folder(path)`, `ctx.open_file(path)` | Explorer / the file's program; in preview `{"preview": true, "would_open": path}` |

### `common` helpers

- `ApiError(message, status=400, **details)`; `File`, `Bytes`; `preview(command)`; `to_json(data, indent=None)`.
- `arg_str(body, key, default=<required>, max_len=1000)`, `arg_bool`, `arg_int(..., lo, hi)`, `arg_float(..., lo, hi)`
  (a decimal comma is read), `arg_choice(body, key, choices)`: the value or `ApiError(400, Russian text)`.
- `read_json_file(path, default)`, `write_json_file(path, data)`: the same for any path.
- `quiet_run(command, timeout=10, cwd=None) -> (code | None, stdout)`: a short look-up command with no console window
  (git, where). `run_process(ctx, command, cwd=None, on_line=None, progress=None) -> code`: a long command whose
  output lines go to `on_line` (default `ctx.log`); with a job's `progress`, cancelling ends it with its children;
  refused in preview. Never for the game.
- `memory_status() -> {ram_total_mb, ram_free_mb, commit_limit_mb, commit_free_mb} | None` (GlobalMemoryStatusEx,
  cheap); `disk_usage(path) -> {path, total_mb, free_mb, used_mb} | None` (the nearest folder that exists);
  `process_alive(pid)`; `find_windows(pid, visible_only=True) -> [hwnd]`; `window_title(hwnd)`;
  `close_window(hwnd) -> bool` (PostMessageW WM_SYSCOMMAND/SC_CLOSE: the program closes as from its close button).
- `open_process(pid) -> ProcessHandle | None`: a handle that pins a process (`.alive()`, `.close()`): while it is
  open Windows gives that pid to no other process (the runner's stop holds the game's).
  `kill_with_launcher(popen) -> bool`: puts a helper child into the job object that ends with the launcher
  (`run_process` does it for every command; the nvidia-smi sampler too). Never for the game.
- `VERSION`, `APP_NAME`, `MODULES`, `WINDOWS`, `NO_WINDOW` (creationflags), `load_by_path(name, path)`.

### Jobs

```python
def work(progress):
    for i, name in enumerate(names):
        progress(i, len(names), name)       # raises JobCancelled once the job was cancelled
        ...
    return {"bad": bad}                      # a JSON dict or None: the job's result
job_id = ctx.jobs.start("verify", work, title="Проверка файлов игры")   # -> "j0123456789ab"
return {"job": job_id}
```

`ctx.jobs.start(name, fn, title=None, unique=True, quiet=False) -> id`: `fn(progress)` on a thread of its own; with
`unique` a second job of that name is refused (409) while the first runs; a `quiet` job is not shown in the page's
floating job list. `progress(done=None, total=None, text=None)` reports (at most ten "job" events a second);
`progress.cancelled`, `progress.check()`, `progress.wait(seconds) -> cancelled?`, `progress.on_cancel(fn)` (to end a
child process), `progress.job_id`. A job ends as `done` (its result kept), `failed` (an `ApiError`'s message, else
"Внутренняя ошибка: ...") or `cancelled`. `ctx.jobs.get(id)`, `list()`, `running(name=None)`, `cancel(id)`,
`wait(id, timeout)`. The last 60 ended jobs are kept. A job as the page sees it: `{id, name, title, quiet, state
("running"|"done"|"failed"|"cancelled"), done, total, text, result, error, started, ended, cancel_requested}`.

### Events (`GET /api/events`)

Each event is one `data:` line of `{"topic": ..., "data": ..., "seq": n}`; an idle stream gets a `: keep-alive`
comment every 10 s. A page that stops reading loses the oldest events (2000 are kept per page) and gets `lost`.

| Topic | Data | Sent by |
| --- | --- | --- |
| `hello` | `{version, started}` | the server, first on every connection |
| `log` | `[line, ...]` | `ctx.log` |
| `run` | the runner's run state; the shell reads `data.running` (bool) for the rail | runner |
| `status` | the live status (`run-status.json`, as `core.read_status` reads it) | runner |
| `sample` | one hardware sample | hardware |
| `job` | a job (shape above) | `ctx.jobs` |
| `toast` | `{text, kind}` | `ctx.toast` |
| `changed` | `{module}`: the page asks for `/api/state` again | `ctx.changed` |
| `lost` | `{events}`: events were dropped; the page asks for `/api/state` again | the server |
| `shaders` | `{state, why, jobs_allowed}`: the shader preparation's state as the Shader Center's governor sees it, sent when it changes or the governor acts (fewer build processes, pause, resume, cancel; `why` in Russian) | shaders |
| `appearance-notify` | `{title, text, seconds}`: a long shader compile ended (only while `notify_shaders` is on); the shell shows it as a Windows notification when its window is in the background and the window's browser has the permission (asked on the Settings page) | appearance |

A module may publish topics of its own (`[a-z][a-z0-9_-]{0,31}`); name them after the module (`library-scan`).

### What the shell reads from `/api/state`

- `app` (above): the banners (preview mode, modules that failed, state errors) and the rail's version.
- `runner.running` (bool) and `runner.other_game` (a game started elsewhere, or null): the rail's "Игра запущена"
  (with "(не из этого окна)" for the second) / "Игра не запущена" (else "Лаунчер на связи"). A `sample` whose `game`
  appears or goes makes the shell ask for the state again, so a game started elsewhere reaches the rail.
- `appearance` (optional; tolerated when absent): `{accent: "violet"|"pink"|"cyan"|"green"|"orange"|"gold"|"red"|"blue",
  motion: "on"|"off", background: "glow"|"dusk"|"plain"|"image", background_url: "/media/appearance/<action>..." |
  null, ui_scale: 0.8..1.5, compact: bool, notify_shaders: bool}`. Each key is applied when present and valid:
  `<html data-accent data-motion data-background data-rail="compact"|"full">` and `--ui-scale`; `background: "image"`
  without a `background_url` shows `glow`; `compact` keeps the rail at its icons at any width.

When a page is left, the shell closes every dialog still open (a dialog lives on `<body>`, outside the page): its
promise resolves as with Esc.

## The page

`web/index.html` (no inline script or style) loads `css/tokens.css`, `base.css`, `components.css`, the sixteen
`css/pages/<id>.css` and `js/app.js` as a module. `app.js` asks for `/api/state`, imports `js/pages/<id>.js` for
`home, install, components, system, tuning, graphics, shaders, controls, mods, saves, monitor, logs, tools, storage, settings, about` (each by itself: one that fails is
shown as an error on its own page and in a banner), builds the rail (pages of `order` >= 90 stand at its foot), routes
by hash (`#/graphics`, `#/controls/foot`), opens the event stream, and shows the banners, toasts, jobs and dialogs.

### A page module

```js
// web/js/pages/graphics.js
export default {
  id: "graphics", title: "Графика", icon: "sliders", order: 20,
  mount(el, ctx) {                       // el: <div class="page page-graphics">, empty
    const { ui, fmt, api } = ctx;
    el.append(ui.pageHeader({ title: "Графика", subtitle: "..." }), ...);
    const off = ctx.on("status", (status) => { ... });   // removed by itself when the page is left
    return () => { /* stop timers, charts (chart.destroy()) */ };
  },
};
```

Ids, titles, icons and orders: home "Играть" `play` 10, install "Установка" `package` 14, components "Компоненты" `package` 15, system "Оборудование" `cpu` 16, tuning "Подбор настроек" `target` 18, graphics "Графика" `sliders` 20, shaders "Шейдеры"
(its header: «Центр шейдеров») `layers` 25, controls "Управление" `gamepad` 30, mods "Моды" `puzzle` 40, saves "Сохранения" `save` 50, monitor "Мониторинг" `activity` 60, logs "Журналы" `list` 65, tools
"Инструменты" `tools` 70, storage "Хранилище" `hard-drive` 80, settings "Настройки" `settings` 90, about "О
лаунчере" `info` 100. `mount` may be async (return a promise of the cleanup). A page imports nothing: everything
comes in `ctx`. Its CSS lives in `web/css/pages/<id>.css` and styles only inside `.page-<id>`, with the tokens of
`tokens.css` (never a raw colour or pixel font size).

### `ctx` of a page

| Member | What |
| --- | --- |
| `ctx.page` | the page's id |
| `ctx.api.get(path, query) -> data`, `ctx.api.post(path, body) -> data` | the server's `data`; throws `ApiError` (`.message` the server's Russian text, `.status`, `.details`; `.status` 0 when the launcher did not answer). `ctx.api.media(path, query)` is the address of a `/media` route for `<img src>` / a download |
| `ctx.on(topic, fn) -> off` | `fn(data, event)` for each event of that topic (`"*"`: every topic); removed when the page is left. Local topics as well: `state` (the new `/api/state` after each refresh), `route` (`{page, rest}` when the hash changes within the page), `connection` (`{state: "open"\|"lost"\|"refused"}`) |
| `ctx.state()` | the last `/api/state` |
| `ctx.refresh() -> Promise<state>` | ask for it again (every page hears `state`) |
| `ctx.toast(text, kind = "info", { timeout })` | a toast (`info`, `ok`, `warn`, `bad`); returns a function that removes it |
| `ctx.confirm({ title, text, items, danger, confirmLabel, cancelLabel, icon }) -> Promise<bool>` | the confirm dialog (`ui.confirm`): use it before anything destructive or long |
| `ctx.go(pageId, rest = [])` | open a page (`go("controls", ["foot"])`: the Controls page's tabs are `mouse`, `foot`, `vehicle`, `gamepad`, `prompts`; the folders are picked on `settings`) |
| `ctx.route() -> [..]`, `ctx.setRoute(rest)` | the part of the hash after the page id; set it without reloading the page (for tabs) |
| `ctx.badge(pageId, value, tone)` | a small number or word on a rail item (`null` removes it); tone `ok`, `warn`, `bad` |
| `ctx.trackJob(id, onUpdate) -> Promise<job>` | follow a job to its end (`state` `done`, `failed`, `cancelled`, or `unknown`) |
| `ctx.every(ms, fn) -> stop` | a timer (at least 250 ms) cleared when the page is left |
| `ctx.signal` | an `AbortSignal` aborted when the page is left (`signal.aborted`) |
| `ctx.applyAppearance(look)` | apply a look at once (Settings' live preview), same keys as `state.appearance` |
| `ctx.connected() -> bool` | whether the event stream is up |
| `ctx.ui`, `ctx.fmt`, `ctx.icon` | the components, the formatters, `icon(name, options)` |

Errors of an `onClick` / `onChange` that throws or rejects are shown as a red toast with their message (the
components call `ui.report`). A page that shows an error in place uses `ui.banner({ kind: "bad", text: err.message })`.

## `ui.js` components

All return a DOM element unless said otherwise; options are one object. Text is always text (no HTML parsing).
Controls take `onChange(value)`; when it returns a promise that rejects (or throws), the control goes back to its
old value and the error is reported. Controls carry `getValue()`, `setValue(v)` (no onChange) and
`setDisabled(bool)`; `el.control` is the focusable element where the root is a wrapper.

- **`h(tag, attrs, ...children)`**: an element. `class` (text or array), `text`, `style` (an object; `"--x"` keys set
  custom properties), `dataset`, `onClick`/`onInput`/... listeners, `aria-*`, any attribute (`true` = empty, `false`
  / `null` = left out). Children: nodes, text, numbers, arrays; `null`/`false` skipped. `append(el, ...children)`,
  `clear(el)`, `uid(prefix)` too.
  `h("p", { class: "muted" }, "Текст ", h("strong", {}, "важно"))`
- **`pageHeader({ title, subtitle, actions })`**: the page's h1, lead line and actions (its one primary button).
  `ui.pageHeader({ title: "Графика", subtitle: "Профили и картинка", actions: ui.button({ label: "Играть", kind: "primary" }) })`
- **`section({ title, description, actions, id }, ...children)`**: an h2 group; `el.body`.
  `ui.section({ title: "Профили" }, ui.grid({ min: "16rem" }, ...cards))`
- **`card({ title, subtitle, icon, actions, footer, tone, tile, flush, class, id }, ...children)`**: level 1 glass
  card, `tile: true` the flat level 2 inside one; `tone` `ok|warn|bad|accent` colours the border; `el.body`,
  `el.setTone(t)`.
  `ui.card({ title: "Экран", icon: "monitor", actions: ui.badge("экспериментально", "warn") }, field1, field2)`
- **`grid({ min = "18rem", cols, gap }, ...children)`**, **`row(...children)`**, **`stack(...children)`**: layout.
  `ui.grid({ cols: 4 }, stat1, stat2, stat3, stat4)`
- **`button({ label, icon, iconRight, kind = "secondary", size = "m", block, disabled, title, ariaLabel, onClick })`**:
  `kind` `primary` (one a page) `secondary` `ghost` `danger` `danger-solid`; `size` `s m l xl`. An async `onClick`
  spins the button until it settles. `el.setLoading(b)`, `el.setDisabled(b)`, `el.setLabel(t)`.
  `ui.button({ label: "Играть", icon: "play", kind: "primary", size: "xl", onClick: () => ctx.api.post("/api/runner/start") })`
- **`iconButton({ icon, label, kind = "ghost", size, onClick, disabled, pressed })`**: `label` is required (name and
  tooltip).
  `ui.iconButton({ icon: "folder", label: "Открыть папку", onClick: () => ctx.api.post("/api/maintenance/open", { what: "logs" }) })`
- **`toggle({ checked, onChange, label, ariaLabel, disabled })`**: a switch; with `label` a clickable row.
  `ui.toggle({ checked: opts.fullscreen, onChange: (on) => ctx.api.post("/api/config/set", { fullscreen: on }) })`
- **`select({ options: [{ value, label, hint, disabled }], value, onChange, placeholder, ariaLabel, block, disabled })`**:
  a drop-down (keyboard: arrows, Home/End, letters, Enter, Esc); `el.setOptions(options)`.
  `ui.select({ value: "16", options: [{ value: "16", label: "16×" }, { value: "8", label: "8×" }], onChange: save })`
- **`slider({ min, max, step, value, onInput, onChange, format, ariaLabel, disabled })`**: `format(v)` writes the
  value beside it (default: up to two decimals, Russian comma); `onChange` when let go.
  `ui.slider({ min: 0, max: 1, step: 0.05, value: 0.4, format: (v) => fmt.num(v, 2), onChange: (v) => save({ sharpen: v }) })`
- **`segmented({ options: [{ value, label, icon, disabled, title }], value, onChange, ariaLabel, size: "s", block })`**:
  radio buttons in a row; a disabled option's `title` says why.
  `ui.segmented({ value: "series-s", options: [{ value: "series-s", label: "Series S" }, { value: "series-x", label: "Series X" }], onChange })`
- **`input({ value, placeholder, icon, type, mono, block, ariaLabel, maxLength, onInput, onChange, onEnter })`**:
  a text box (`onChange` on Enter and on leaving it).
  `ui.input({ value: "", placeholder: "Поиск", icon: "search", onInput: filter })`
- **`field({ label, hint, note: { text, tone, icon }, badges: [..], control, stack, disabled })`**: a setting's row;
  the control is labelled by the label and described by the hint. `el.setNote(note|null)`, `el.setHint(text)`.
  `ui.field({ label: "Резкость", hint: "0,4 подходит DLSS.", badges: [ui.badge("измеряется", "info")], control: slider })`
- **`unavailable(reason, { title = "Недоступно", icon = "lock" })`**: in place of a control the runtime does not
  have, with the true reason.
  `ui.field({ label: "HDR", control: ui.unavailable("слой выводит SDR") })`
- **`stat({ label, value, unit, hint, why, icon, tone, size, plain, digits })`**: a measured number (`value` text
  already formatted, or a number). No value (null, "", NaN, "—") shows the em dash greyed with `why` under it. `tone`
  `ok|warn|bad|accent|gradient`, `size` `s m l xl`. `el.set({ value, unit, hint, why, tone })`.
  `const fps = ui.stat({ label: "FPS сцены", unit: "кадр/с", value: null, why: "Игра не запущена", size: "xl", tone: "gradient" });`
  `ctx.on("status", (s) => fps.set({ value: fmt.fps(s.now && s.now.fps) }));`
- **`progress({ label, value, done, total, text, tone, size })`**: `value` 0..1, or `done`/`total`; neither = indeterminate.
  `el.set({...})`.
  `ui.progress({ label: "Компиляция шейдеров", done: 281, total: 472, text: "281 из 472, осталось 1 мин" })`
- **`chip({ label, icon, tone, pressed, onClick, onRemove, title })`**, **`badge(text, tone)`**, **`kbd(text)`**,
  **`num(text)`** (a number with steady digit cells).
  `ui.row(ui.chip({ label: "Series S", icon: "monitor", tone: "accent" }), ui.badge("ok", "ok"), ui.kbd("Alt"))`
- **`banner({ kind = "info", title, text, icon, actions, onClose })`**: an inline message; `kind` `info ok warn bad`
  (`bad` is announced at once).
  `ui.banner({ kind: "bad", title: "Не удалось сохранить", text: err.message })`
- **`emptyState({ icon, title, text, action, compact })`**: an icon, a title, one sentence, maybe one action.
  `ui.emptyState({ icon: "puzzle", title: "Модов нет", text: "Положите папку мода в mods." })`
- **`skeleton({ lines = 3, height })`**: a placeholder while loading. `ui.skeleton({ height: "12rem" })`
- **`spinner({ size, label })`**. `ui.spinner({ label: "Проверка…" })`
- **`kv([[label, value, hint], ...], { stack })`**: label/value rows (`value` may be a node; empty shows "—").
  `ui.kv([["Видеокарта", facts.gpu], ["Драйвер", fmt.orDash(driver)]])`
- **`table({ columns: [{ key, label, align, mono, nowrap, width, sortable, sortValue, render }], rows, empty, dense, onRowClick, sort, caption })`**:
  `render(row, index)` returns a node or text; empty cells show "—". `el.setRows(rows)`.
  `ui.table({ columns: [{ key: "name", label: "Мод", sortable: true }, { key: "size", label: "Размер", align: "right", render: (r) => fmt.bytes(r.size) }], rows })`
- **`logView({ lines, nowrap, empty, tone, max = 4000, label })`**: a log box that follows its end; lines that look
  like errors are red. `el.append(lines)`, `el.setLines(lines)`, `el.clear()`.
  `const log = ui.logView(); ctx.on("log", (lines) => log.append(lines));`
- **`modal({ title, icon, tone, body, actions: [{ label, kind, icon, value, onClick, autofocus }], size, dismissible, class })`**
  -> `{ el, body, open() -> Promise<value>, close(value) }`: an action's `onClick` returning `false` keeps it open.
  The `<dialog>` is put on `<body>`, outside `.page-<id>`: a page that styles its dialogs gives them a class named
  after the page (`class: "page-mods-dialog"`) and scopes those rules by it (the one exception to "only inside
  `.page-<id>`").
  `const v = await ui.modal({ title: "Порядок модов", body: list, actions: [{ label: "Готово", kind: "primary", value: true }] }).open();`
- **`confirm({ title, text, items, danger, confirmLabel, cancelLabel, icon }) -> Promise<bool>`** (= `ctx.confirm`).
  `if (await ctx.confirm({ title: "Удалить сохранение?", text: "Папка будет перемещена в save-backups\\deleted.", danger: true, confirmLabel: "Удалить" })) { ... }`
- **`tabs({ items: [{ id, label, icon, badge, render(panel) }], value, onChange, ariaLabel })`**: a panel is rendered
  the first time it is shown. `el.select(id)`, `el.getValue()`, `el.panel(id)`.
  `ui.tabs({ items: [{ id: "foot", label: "Пешком", icon: "walk", render: (p) => p.append(table) }], value: ctx.route()[0], onChange: (id) => ctx.setRoute([id]) })`
- **`lineChart(canvas, { series: [{ name, color, points: [[t, v]], fill, width }], yMin, yMax, unit, xMin, xMax, xSpan, formatX, formatY, label, emptyText })`**
  -> `{ update(options), draw(), destroy() }`: lines over time, high-DPI, a hover readout; `v` null is a gap; `t` in
  Unix seconds shows times of day. `color`: a token name (`accent ok warn bad info grad-a grad-b grad-c text-2`), a
  `--custom-property` or any CSS colour.
  **`chart({ height, legend = true, ...same options })`** is the same with its legend: `el.update(options)`, `el.destroy()`.
  `const c = ui.chart({ height: "14rem", unit: "кадр/с", xSpan: 120, series: [{ name: "FPS сцены", color: "accent", points: [] }] });`
  `c.update({ series: [{ name: "FPS сцены", color: "accent", points }] });  // and c.destroy() in the cleanup`
- `setErrorHandler(fn)`, `report(err)`, `cssColor(name)`, `icon(name, { size, class, title })`.

## `format.js` (`ctx.fmt`)

Russian conventions; every function answers "—" (`fmt.DASH`) for a value that is not there (null, undefined, NaN,
infinity): a number that was not measured is never shown as 0. `num(v, digits, { trim, sign })` "1 234,5";
`int`; `percent(86.4)` "86 %"; `share(0.667)` "67 %"; `fps(21.37)` "21,4"; `ms(43.2)` "43 мс" (from 1000 "4,4 с");
`duration(185)` "3 мин 05 с"; `durationMs`; `clock(3725)` "1:02:05"; `bytes(n)` "9,1 ГБ"; `mb(30720)` "30 ГБ";
`gb(27648)` "27 ГБ"; `temperature`; `date(unix)` "01.12.2026 21:40"; `day`; `dateLong`; `time`; `ago`;
`plural(n, "файл", "файла", "файлов")`; `count(n, ...)` "5 файлов"; `resolution([1920, 1080])` "1920×1080";
`list(["а", "б", "в"])` "а, б и в"; `path(p, max)` (the middle left out); `orDash(v)`; `toDate(v)`. The words of a
start's picture, one set for every page: `upscaler("dlss-quality")` "DLSS «Качество»", `titleSet("lite")` "Лёгкая",
`consoleName("series-s")` "Series S", `picture(key, value)` a value of the script's `@leonida picture` line in words
(`picture("cap", "30")` "30 кадров/с", `picture("cushion_mb", "30720")` "30 ГБ").

## `icons.js`

`icon(name, { size, class, title })` -> `<svg class="icon">` (24 box, stroke 1.75, round caps; `class:
"icon--gradient"` strokes it with the gradient). Names: play stop pause power bolt gauge target home settings
sliders gamepad keyboard mouse puzzle save tools activity chart hard-drive folder folder-open info help book palette
check check-circle x x-circle alert shield shield-check lock bell star sparkles wifi-off cpu gpu memory thermometer
monitor window maximize terminal package archive file file-text image code key eye eye-off sun moon droplet layers
car walk refresh download upload search filter external link trash copy edit undo swap history clock plus minus
list menu more user heart chevron-right chevron-left chevron-down chevron-up arrow-right arrow-left arrow-up
arrow-down. Need another? Ask FOUNDATION (or add it in your page as an original drawing in the same style, built with
`ui.h` and `document.createElementNS`, never as HTML text).

## Design rules (tokens.css, components.css)

Dark "Vice City at dusk": the background glow and grain are the shell's; pages put content in cards. Level 1 is
`card`, level 2 is `card({ tile: true })` or `stat`; nothing deeper. The gradient (`--gradient`) is for the primary
button, the active nav item, progress and key numbers only. One primary action a page. Space with `--s-1`..`--s-8`
(an 8px scale in rem), radii `--r-s` `--r-m` `--r-l`, text sizes `--text-xs`..`--text-l`, `--title-*`, `--num-*`,
faces `--font-display` (headings, labels), `--font-body`, `--font-num` (numbers: use `ui.num` / `stat`),
`--font-mono` (logs, paths). Signals `--ok`, `--warn`, `--bad`, `--info` (and `--*-rgb` for alpha). The accent
(`--accent`, `--accent-rgb`, `--accent-text`, `--on-accent`) follows `<html data-accent>`: test your page in more
than violet. Motion: transitions of `--t-1`..`--t-3` with `--ease`; `html[data-motion="off"]` and
`prefers-reduced-motion` stop all of them. Layout works from 1100x700 to 2560x1440 (the rail shrinks to icons under
1100px) and at Windows scaling 100-175 %: no fixed heights on text containers, rem units, let Russian words wrap.
Every number shown comes from a real measurement or file; where there is none, the em dash and why.
