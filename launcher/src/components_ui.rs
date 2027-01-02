use super::*;
use components::{Action, Event, Job, Row, get, manifest};
use gpu::{Bench, Card};
use std::{
    collections::HashSet,
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
fn tr(english: bool, ru: &'static str, en: &'static str) -> &'static str {
    if english { en } else { ru }
}
fn last_fsr(log: &str) -> Option<String> {
    fsr_provider(log, "FSR: made for at most ")
}
const FG_CREATED: &str = "frame generation: FSR's is made for ";
fn fsr_provider(log: &str, marker: &str) -> Option<String> {
    let line = log.lines().rev().find(|l| l.contains(marker))?;
    let v = line.rsplit_once(": ")?.1.trim();
    let nums = v.split('.').collect::<Vec<_>>();
    (nums.len() == 3 && nums.iter().all(|x| !x.is_empty() && x.len() <= 4 && x.bytes().all(|b| b.is_ascii_digit())))
        .then(|| v.to_owned())
}

pub(super) struct State {
    cards: Vec<Card>,
    probe: Option<Receiver<Vec<Card>>>,
    selected: usize,
    rows: Vec<Row>,
    channel: Option<Receiver<Event>>,
    cancel: Arc<AtomicBool>,
    status: String,
    updates: Vec<String>,
    reset_scroll: bool,
    mode: usize,
    detail: String,
    pick: String,
    confirm: String,
    bundle: Option<(PathBuf, Vec<String>)>,
    validated: bool,
    pending: Vec<String>,
    resume: bool,
    skip: bool,
    goal: usize,
    fps: u32,
    excluded: HashSet<&'static str>,
    undo: Option<Vec<gpu::Change>>,
    bench: Option<Bench>,
    previous: Option<Bench>,
    read: Option<Receiver<(Option<Bench>, String, bool)>>,
    advanced: bool,
    library_filter: usize,
    query: String,
    fsr_log: Option<Receiver<[Option<String>; 2]>>,
    fg_version: Option<String>,
    fsr_version: Option<String>,
    checked: Instant,
    ngx: String,
    history: Vec<String>,
    error: bool,
}
fn probe() -> Receiver<Vec<Card>> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(gpu::detect());
    });
    rx
}
impl State {
    pub fn open_page(&mut self, page: &str) {
        self.mode = match page {
            "--gpu" => 1,
            "--neural" => 4,
            "--gpu-settings" => 2,
            _ => 0,
        };
    }
    pub fn new() -> Self {
        Self {
            cards: vec![],
            probe: Some(probe()),
            selected: 0,
            rows: vec![],
            channel: None,
            cancel: Default::default(),
            status: String::new(),
            updates: vec![],
            reset_scroll: true,
            mode: 0,
            detail: String::new(),
            pick: String::new(),
            confirm: String::new(),
            bundle: None,
            validated: false,
            pending: vec![],
            resume: false,
            skip: false,
            goal: 1,
            fps: 30,
            excluded: HashSet::new(),
            undo: None,
            bench: None,
            previous: None,
            read: None,
            advanced: false,
            library_filter: 0,
            query: String::new(),
            fsr_log: None,
            fg_version: None,
            fsr_version: None,
            checked: Instant::now(),
            ngx: String::new(),
            history: vec![],
            error: false,
        }
    }
    fn row(&self, id: &str) -> Option<&Row> {
        manifest().iter().position(|c| c.id == id).and_then(|i| self.rows.get(i))
    }
    pub(super) fn card(&self) -> Option<&Card> {
        self.cards.get(self.selected)
    }
    fn missing(&self, cfg: &LauncherConfig, launch: bool) -> Vec<String> {
        let Some(g) = self.card() else { return vec![] };
        g.recommended(cfg, launch)
            .into_iter()
            .filter(|id| {
                let c = get(id);
                if !components::portable(c, cfg) {
                    return launch
                        && c.files.iter().any(|e| {
                            !config::resolve_path(match c.folder.as_str() {
                                "sdk/fsr" => &cfg.fsr_path,
                                "sdk/xess" => &cfg.xess_path,
                                _ => &cfg.dlss_path,
                            })
                            .join(&e.path)
                            .is_file()
                        });
                }
                let row = self.row(id);
                if launch
                    && matches!(id.as_str(), "d3d" | "sdl")
                    && row.is_some_and(|r| r.present && r.bad.is_empty() && !r.missing.iter().any(|p| p.ends_with(".dll")))
                {
                    return false;
                }
                !row.is_some_and(Row::ok)
            })
            .collect()
    }
    fn start(&mut self, cfg: &LauncherConfig, task: Action, mut ids: Vec<String>) {
        let path = resolve_path(&cfg.temp_dir).join("congac-native-last.log");
        let (tx, rx) = mpsc::channel();
        self.fsr_log = Some(rx);
        std::thread::spawn(move || {
            use std::io::{Read, Seek, SeekFrom};
            let value = (|| {
                let mut file = fs::File::open(path).ok()?;
                let n = file.metadata().ok()?.len();
                file.seek(SeekFrom::Start(n.saturating_sub(4 << 20))).ok()?;
                let mut data = Vec::new();
                file.take(4 << 20).read_to_end(&mut data).ok()?;
                let log = String::from_utf8_lossy(&data);
                Some([last_fsr(&log), fsr_provider(&log, FG_CREATED)])
            })();
            let _ = tx.send(value.unwrap_or_default());
        });
        if self.channel.is_some() {
            return;
        }
        let en = cfg.components_english;
        if matches!(task, Action::Updates) {
            self.updates.clear()
        }
        if matches!(task, Action::Install) {
            let mut i = 0;
            while i < ids.len() {
                for dep in &get(&ids[i]).dependencies {
                    if !ids.contains(dep) && !self.row(dep).is_some_and(Row::ok) {
                        ids.push(dep.clone())
                    }
                }
                i += 1
            }
            if ids.iter().any(|id| get(id).packages.is_empty()) {
                self.status = tr(
                    en,
                    "Нет проверенного пакета. Откройте источник и выберите импорт.",
                    "No verified package. Open the source and use Import.",
                )
                .into();
                self.resume = false;
                return;
            }
        }
        if ids.iter().any(|id| !components::portable(get(id), cfg)) {
            self.status = tr(
                en,
                "В System указан другой путь SDK. Проверьте его перед установкой.",
                "Custom SDK path in System. Check it before installing.",
            )
            .into();
            self.resume = false;
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.cancel = Arc::default();
        self.channel = Some(rx);
        self.error = false;
        self.status = tr(en, "Подготовка…", "Preparing…").into();
        let root = config::exe_dir();
        let mut sources = vec![
            root.join("dlss"),
            root.join("native/dlss"),
            root.join("streamline"),
            root.join("D3D12"),
            root.join("native/fsr"),
            root.join("native/xess"),
            root.join("native"),
            root.join("sdk/dlss"),
            root.join("sdk/fsr"),
            root.join("sdk/xess"),
        ];
        if let Some(game) = cfg.selected_game().and_then(|g| Path::new(&g.exe_path).parent()) {
            sources.push(game.join("dlss"));
            sources.push(game.join("sdk/dlss"))
        }
        let job = Job { root, data: resolve_path(&cfg.data_dir), sources, cancel: self.cancel.clone(), tx };
        std::thread::spawn(move || job.run(task, ids));
    }
    fn direct_key(&self) -> Option<[String; 3]> {
        let g = self.card()?;
        if !g.fits("RTX 20/30/40")
            || g.driver.is_empty()
            || g.driver == "0.0.0.0"
            || !self.row("open_nr").is_some_and(Row::ok)
            || !self.row("dlss").is_some_and(Row::ok)
        {
            return None;
        }
        Some([g.name.clone(), g.driver.clone(), get("open_nr").files[0].sha256.clone()?])
    }
    fn direct_active(&self, cfg: &LauncherConfig) -> bool {
        cfg.open_nr_binding.as_ref().is_some_and(|key| self.direct_key().as_ref() == Some(key))
            && cfg.ini_values.get("neural_rendering").is_some_and(|s| s == "on")
            && components::portable(get("dlss"), cfg)
            && cfg.native_renderer
            && matches!(cfg.upscaler.as_str(), "dlss" | "fsr")
            && !cfg.mfg_unlocker
            && !matches!(cfg.frame_generation.as_str(), "3x" | "4x")
    }
    fn restore_runs(&mut self, cfg: &LauncherConfig) {
        if cfg.frame_table.is_some() {
            return;
        }
        let saved = cfg.component_runs.as_ref().filter(|b| self.card().is_some_and(|c| c.name == b.gpu && c.driver == b.driver));
        self.bench = saved.map(|b| b.current.clone());
        self.previous = saved.and_then(|b| b.previous.clone());
    }
    fn restore_ngx(&mut self, cfg: &LauncherConfig) {
        if cfg.ngx_report.is_some() {
            return;
        }
        self.ngx.clear();
        if let Some([name, driver, hash, status]) = &cfg.last_ngx
            && self.card().is_some_and(|gpu| gpu.name == *name && gpu.driver == *driver)
            && self.row("nr").is_some_and(Row::ok)
            && components::portable(get("nr"), cfg)
            && get("nr").files[0].sha256.as_ref() == Some(hash)
            && valid_ngx(status)
        {
            self.ngx.clone_from(status);
        }
    }
    fn report(&self) -> String {
        let mut text = String::from("Congac / DX12\n");
        if let Some(g) = self.card() {
            text += &format!("{} {} MiB driver {} {}\n{:?}\n", g.name, g.mb, g.driver, g.details, g.missing)
        }
        for (c, r) in manifest().iter().zip(&self.rows) {
            text += &format!("{} {} ok={} missing={:?} bad={:?}\n", c.id, c.version, r.ok(), r.missing, r.bad)
        }
        text += &format!("NGX {:?}\n{:?}\n", self.ngx, self.bench);
        text + &self.history.join("\n")
    }
}
fn valid_ngx(status: &str) -> bool {
    matches!(status, "ok" | "unavailable" | "refused")
        || status
            .strip_prefix("driver ")
            .is_some_and(|v| !v.is_empty() && v.len() < 16 && v.chars().all(|c| c.is_ascii_digit() || c == '.'))
}
fn ngx_status(st: &State, en: bool) -> String {
    let result = match st.ngx.as_str() {
        "ok" => tr(en, "Работает", "Working"),
        "refused" => tr(en, "Не поддерживается · NGX отклонил модуль", "Unsupported · NGX refused the module"),
        "unavailable" => tr(en, "Не поддерживается картой или драйвером", "Unsupported by this GPU or driver"),
        s if s.starts_with("driver ") => tr(en, "Обновите драйвер", "Driver update required"),
        _ => return tr(en, "NGX · не проверено", "NGX · not tested").into(),
    };
    format!("{}   ·   {result} {}", tr(en, "Последний ответ NGX", "Last NGX check"), st.ngx.strip_prefix("driver ").unwrap_or(""))
}
fn message(s: &str, en: bool) -> String {
    match s {
        "cancel" => tr(en, "Отменено", "Cancelled"),
        "busy" => tr(en, "Закройте игру или дождитесь завершения установки.", "Close the game or wait for installation."),
        "temp" => tr(en, "Распакуйте лаунчер из Temp в обычную папку.", "Extract the launcher outside Temp."),
        "network" | "curl" => tr(
            en,
            "Не удалось скачать. Проверьте сеть или выберите импорт.",
            "Download failed. Check the connection or import locally.",
        ),
        "path" | "zip" => tr(en, "Архив повреждён или путь небезопасен.", "Invalid archive or unsafe path."),
        "backup" => tr(en, "Резервная копия отсутствует или не прошла проверку.", "Missing or invalid backup."),
        "recovery" => tr(
            en,
            "Файл заблокирован. Сохранена папка восстановления .components.",
            "File locked. Recovery files remain in .components.",
        ),
        "io" => tr(en, "Ошибка доступа к файлам. Проверьте место на диске.", "File access error. Check available space."),
        _ => {
            return format!(
                "{} · {}",
                tr(en, "Ошибка проверки", "Verification failed"),
                s.trim_start_matches("verify ").trim_start_matches("missing ")
            );
        }
    }
    .into()
}
fn names(ids: &[String]) -> String {
    ids.iter().map(|id| get(id).name.as_str()).collect::<Vec<_>>().join(", ")
}
fn label(ui: &mut Ui<'_>, text: impl std::fmt::Display, color: Color) {
    ui.text(text).text_size(12.).text_color(color).w_fill();
}
fn primary(ui: &mut Ui<'_>, text: &str) -> bool {
    ui.row()
        .h(31)
        .px(13)
        .bg(ACCENT)
        .rounded(7)
        .hover(|s| s.bg(ACCENT_HOVER))
        .items_center()
        .children_with_response(|ui| {
            ui.text(text).font_bold().text_size(12.).text_color(ACCENT_TEXT);
        })
        .1
        .clicked()
}
fn short(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("…{}", s.chars().skip(s.chars().count() - n).collect::<String>()) } else { s.into() }
}
fn purpose(id: &str, en: bool) -> &'static str {
    let (r, e) = match id {
        "d3d" => ("Графическая среда Native", "Native graphics runtime"),
        "sdl" => ("Геймпады и вибрация", "Gamepads and rumble"),
        "dlss" => ("Восстановление деталей при масштабировании", "Reconstruct detail at lower render resolutions"),
        "rr" => ("Убирает шум отражений и лучей", "Denoise reflections and ray tracing"),
        "nr" => ("Нейрорендеринг · подпись NVIDIA · официально RTX 50", "Neural rendering · signed by NVIDIA · officially RTX 50"),
        "open_nr" => (
            "Сторонний openNR без подписи · RTX 20/30/40 · выключен по умолчанию",
            "Unsigned third-party module · RTX 20/30/40 · off by default",
        ),
        "warp" => ("Коррекция камеры перед показом кадра", "Late camera correction"),
        "int8" => ("Стороннее ускорение для RTX 20/30", "Third-party RTX 20/30 acceleration"),
        "xess" => ("Масштабирование, кадры и снижение задержки XeLL", "Upscaling, extra frames and XeLL latency reduction"),
        "fsr" => (
            "FSR 4.1.2 на совместимых Radeon · на других GPU автоматически 3.1.6",
            "FSR 4.1.2 on supported Radeon GPUs · automatic 3.1.6 fallback",
        ),
        "sl" => ("Связь DLSS Frame Generation и Reflex", "Connect DLSS frame generation and Reflex"),
        "mfg" => ("Сторонняя генерация кадров для RTX 20/30/40", "Third-party frame generation for RTX 20/30/40"),
        "anr" => (
            "Нейросетевое масштабирование и Ray Reconstruction от Apex Compute · необязательный",
            "Neural upscaling and ray reconstruction by Apex Compute · optional",
        ),
        "f5" => (
            "OptiScaler с DLSS 5 Neural Rendering и своим меню · только GeForce RTX · выключен по умолчанию",
            "OptiScaler with DLSS 5 Neural Rendering and its own menu · GeForce RTX only · off by default",
        ),
        "layers" => ("Диагностика Direct3D для разработчиков", "Direct3D diagnostics for developers"),
        "state" => ("Дополнительный компилятор Direct3D", "Optional Direct3D compiler"),
        _ => ("Пока не используется движком", "Not used by the engine yet"),
    };
    tr(en, r, e)
}
/// How a component gets here that only its author may pass on.
fn by_hand(ui: &mut Ui<'_>, c: &components::Component, en: bool) {
    let archive = c.import_archive.as_ref().and_then(|p| p.url.rsplit('/').next()).unwrap_or_default();
    for step in if en {
        [
            format!("1. Open GitHub and download {archive}."),
            format!("2. Press Import and choose the zip. Or unpack the contents of its bin folder into the folder {} beside Congac.exe.", c.folder),
            "3. Press Check again. Apex Compute makes ANR and does not allow others to distribute it, so it is not part of Congac.".into(),
        ]
    } else {
        [
            format!("1. Откройте GitHub и скачайте {archive}."),
            format!("2. Нажмите «Импорт» и выберите zip. Или распакуйте содержимое его папки bin в папку {} рядом с Congac.exe.", c.folder),
            "3. Нажмите «Проверить снова». ANR делает Apex Compute и не разрешает другим распространять, поэтому он не входит в Congac.".into(),
        ]
    } {
        label(ui, step, TEXT_SEC);
    }
    if pill_chip(ui, tr(en, "Открыть GitHub", "Open GitHub"), false) {
        let _ = std::process::Command::new("explorer.exe").arg(&c.source).spawn();
    }
}
fn readonly_folder(path: &Path) {
    if let Some(p) = path.ancestors().find(|p| p.is_dir()) {
        let _ = std::process::Command::new("explorer.exe").arg(p).spawn();
    }
}
impl CongacApp {
    pub(super) fn poll_components(&mut self, ui: &mut Ui<'_>) {
        let en = self.cfg.components_english;
        let st = &mut self.components;
        if let Some(rx) = &st.fsr_log {
            match rx.try_recv() {
                Ok(v) => {
                    [st.fsr_version, st.fg_version] = v;
                    st.fsr_log = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => st.fsr_log = None,
                Err(_) => ui.request_repaint_after(Duration::from_millis(180)),
            }
        }
        if let Some(rx) = &st.probe
            && let Ok(cards) = rx.try_recv()
        {
            st.probe = None;
            st.cards = cards;
            st.selected = self.cfg.adapter_luid.and_then(|id| st.cards.iter().position(|c| c.luid == id)).unwrap_or(0);
            if let Some(g) = st.card() {
                self.cfg.adapter_luid = Some(g.luid);
                self.cfg.selected_rtx = Some(g.generation());
                self.cfg.selected_vendor = Some(g.vendor);
                self.cfg.selected_pack = g.pack();
                self.detected_gpu = runner::DetectedGpu { name: g.name.clone(), rtx_gen: g.generation() };
                runner::fit_frame_generation(&mut self.cfg, &self.detected_gpu);
            }
            st.restore_ngx(&self.cfg);
            st.restore_runs(&self.cfg);
        }
        if self.tab == Tab::Components && st.rows.is_empty() && st.channel.is_none() && !st.error {
            st.start(&self.cfg, Action::Scan, vec![])
        }
        while let Some(rx) = &st.channel {
            match rx.try_recv() {
                Ok(Event::Progress(id, n, total, speed)) => {
                    st.status = if speed > 0. {
                        format!(
                            "{}   {:.1} / {:.1} MiB   {:.1} MiB/s",
                            get(&id).name,
                            n as f64 / 1048576.,
                            total as f64 / 1048576.,
                            speed / 1048576.
                        )
                    } else {
                        format!("{}  {n}/{total}  {}", tr(en, "Проверка", "Checking"), get(&id).name)
                    }
                }
                Ok(Event::Found(path, ids)) => {
                    st.channel = None;
                    st.status = if ids.is_empty() {
                        tr(en, "Новых совместимых компонентов нет.", "No new matching components found.").into()
                    } else {
                        String::new()
                    };
                    st.bundle = (!ids.is_empty()).then_some((path, ids));
                    break;
                }
                Ok(Event::Done(result, rows, updates)) => {
                    st.channel = None;
                    st.error = result.is_err();
                    if rows.len() == manifest().len() {
                        st.reset_scroll = st.rows.is_empty();
                        st.rows = rows;
                        st.restore_ngx(&self.cfg);
                    }
                    if !updates.is_empty() {
                        st.updates = updates;
                    }
                    st.status = match result {
                        Ok(()) => String::new(),
                        Err(e) => message(&e, en),
                    };
                    let path = config::exe_dir().join(".components/history.txt");
                    if let Ok(s) = fs::read_to_string(path) {
                        st.history = s
                            .lines()
                            .rev()
                            .filter(|l| {
                                l.split_whitespace().count() == 4
                                    && l.split_whitespace()
                                        .nth(2)
                                        .is_some_and(|ids| ids.split(',').all(|id| manifest().iter().any(|c| c.id == id)))
                                    && l.split_whitespace().next().is_some_and(|t| t.parse::<u64>().is_ok())
                                    && matches!(l.split_whitespace().nth(1), Some("install" | "import" | "remove" | "undo"))
                                    && matches!(l.split_whitespace().last(), Some("OK" | "FAIL"))
                            })
                            .take(12)
                            .map(String::from)
                            .collect()
                    }
                    if st.resume && !st.error {
                        st.resume = false;
                        st.validated = true;
                        self.launch_now(ui);
                        return;
                    }
                    if st.resume && st.error {
                        self.tab = Tab::Components;
                    }
                    st.resume = false;
                    break;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(_) => {
                    st.channel = None;
                    st.resume = false;
                    st.error = true;
                    st.status = message("io", en);
                    break;
                }
            }
        }
        if let Some(rx) = &st.read
            && let Ok((bench, ngx, direct)) = rx.try_recv()
        {
            if let Some(b) = bench {
                if b.seconds >= 150. || self.running.is_none() {
                    self.cfg.frame_table = None;
                    if let Some(card) = st.card() {
                        self.cfg.component_runs = Some(gpu::SavedRuns {
                            gpu: card.name.clone(),
                            driver: card.driver.clone(),
                            current: b.clone(),
                            previous: st.previous.clone(),
                        });
                        let _ = self.cfg.save_config_json_only();
                    }
                }
                st.bench = Some(b)
            }
            if direct && let Some(key) = st.direct_key() {
                self.cfg.last_open_nr = Some(key);
                self.cfg.open_nr_result = None;
                let _ = self.cfg.save_config_json_only();
            }
            if self.running.is_none() {
                self.cfg.open_nr_result = None
            }
            if !ngx.is_empty() {
                if let Some(gpu) = st.card()
                    && st.row("nr").is_some_and(Row::ok)
                    && components::portable(get("nr"), &self.cfg)
                    && let Some(hash) = get("nr").files[0].sha256.clone()
                {
                    self.cfg.last_ngx = Some([gpu.name.clone(), gpu.driver.clone(), hash, ngx.clone()]);
                    let _ = self.cfg.save_config_json_only();
                }
                st.ngx = ngx;
                self.cfg.ngx_report = None;
            } else if self.running.is_none() {
                self.cfg.ngx_report = None;
                self.cfg.frame_table = None;
                st.restore_ngx(&self.cfg);
            }
            st.read = None;
        }
        if st.read.is_none()
            && st.checked.elapsed().as_secs() >= 3
            && (self.running.is_some() || self.tab == Tab::Components)
            && (self.cfg.frame_table.is_some() || self.cfg.ngx_report.is_some() || self.cfg.open_nr_result.is_some())
        {
            let path = self.cfg.frame_table.clone();
            let result = self.cfg.ngx_report.clone();
            let direct = self.cfg.open_nr_result.clone();
            let (tx, rx) = mpsc::channel();
            st.read = Some(rx);
            st.checked = Instant::now();
            std::thread::spawn(move || {
                use std::io::Read;
                let mut csv = String::new();
                if let Some(f) = path.and_then(|p| fs::File::open(p).ok()) {
                    let _ = f.take(16 << 20).read_to_string(&mut csv);
                }
                let status = result.and_then(|p| fs::read_to_string(p).ok()).filter(|s| valid_ngx(s)).unwrap_or_default();
                let evaluated = direct.and_then(|p| fs::read_to_string(p).ok()).is_some_and(|v| v == "evaluated");
                let _ = tx.send((gpu::measure(&csv), status, evaluated));
            });
        }
        if st.channel.is_some() || st.probe.is_some() || st.read.is_some() {
            ui.request_repaint_after(Duration::from_millis(110));
        }
    }
    pub(super) fn component_preflight(&mut self, ui: &mut Ui<'_>) -> bool {
        let st = &mut self.components;
        let en = self.cfg.components_english;
        if st.channel.is_some() || st.probe.is_some() {
            ui.toast(tr(en, "Дождитесь проверки", "Wait for verification"));
            return false;
        }
        if !self.cfg.native_renderer {
            return true;
        }
        if self.prebuild.running {
            ui.toast(tr(en, "Подождите завершения сборки", "Wait for shader compilation"));
            return false;
        }
        let validated = std::mem::take(&mut st.validated);
        if !st.skip && (!validated || st.rows.len() != manifest().len()) {
            st.resume = true;
            ui.toast(tr(en, "Проверка компонентов…", "Checking components…"));
            st.start(&self.cfg, Action::Scan, vec![]);
            return false;
        }
        st.fsr_version = None;
        st.fg_version = None;
        self.cfg.direct_nr = st.direct_active(&self.cfg);
        // Never silently substitute the signed NGX route after a GPU, driver or file change.
        if !self.cfg.direct_nr
            && self.cfg.open_nr_binding.is_some()
            && self.cfg.ini_values.get("neural_rendering").is_some_and(|s| s == "on")
        {
            self.tab = Tab::Components;
            st.status = tr(
                en,
                "Проверьте файлы, карту и драйвер. Заново выберите режим DLSS 5.",
                "Check files, GPU and driver. Select your DLSS 5 mode again.",
            )
            .into();
            st.error = true;
            st.skip = false;
            st.confirm.clear();
            st.pending.clear();
            st.mode = 4;
            st.reset_scroll = true;
            return false;
        }
        if !std::mem::take(&mut st.skip) {
            let missing = st.missing(&self.cfg, true);
            let incompatible = st.card().is_none_or(|c| {
                !c.missing.is_empty()
                    || !c.upload && !self.cfg.native_shared_fallback
                    || !c.rtx() && (self.cfg.upscaler == "dlss" || self.cfg.mfg_unlocker || self.cfg.beer_rr)
                    || !c.dxr && self.cfg.ray_tracing
            });
            if incompatible || !missing.is_empty() {
                self.tab = Tab::Components;
                st.pending = missing;
                st.confirm = "launch".into();
                st.mode = usize::from(incompatible);
                st.reset_scroll = true;
                return false;
            }
        }
        st.pending.clear();
        st.confirm.clear();
        st.read = None;
        self.cfg.ngx_report = st.card().is_some_and(Card::rtx).then(|| fresh("ngx", "txt"));
        self.cfg.open_nr_result = self.cfg.direct_nr.then(|| fresh("open-nr", "txt"));
        true
    }
    pub(super) fn draw_components(&mut self, ui: &mut Ui<'_>) {
        let en = self.cfg.components_english;
        let busy = self.running.is_some() || self.prebuild.running || components::temporary(&config::exe_dir());
        let st = &mut self.components;
        if let Some(files) = ui.file_dialog_result("component_file")
            && let Some(p) = files.first()
            && !st.pick.is_empty()
            && !busy
        {
            let id = std::mem::take(&mut st.pick);
            if id == "bulk" {
                let ids = manifest()
                    .iter()
                    .filter(|c| {
                        st.card().is_some_and(|g| g.fits(&c.cards))
                            && components::portable(c, &self.cfg)
                            && !st.row(&c.id).is_some_and(Row::ok)
                    })
                    .map(|c| c.id.clone())
                    .collect();
                st.start(&self.cfg, Action::Discover(p.clone()), ids);
            } else {
                st.start(&self.cfg, Action::Import(p.clone()), vec![id])
            }
        }
        let mut launch = false;
        let mut shaders = false;
        ui.column().fill().h_fill().p(20).gap(10).bg(BG_APP).children(|ui| {
            ui.row().w_fill().items_center().gap(9).children(|ui| {
                ui.text(tr(en, "Компоненты", "Components")).font_bold().text_size(22.).text_color(TEXT_PRI);
                let count = st.rows.iter().filter(|r| r.ok()).count();
                ui.text(if en {
                    format!("Verified {count} of {}", manifest().len())
                } else {
                    format!("Проверено {count} из {}", manifest().len())
                })
                .text_color(ACCENT)
                .text_size(12.);
                ui.row().fill().justify_end().gap(6).children(|ui| {
                    if pill_chip(ui, tr(en, "Папка", "Open folder"), false) {
                        readonly_folder(&config::exe_dir())
                    }
                    if pill_chip(ui, tr(en, "Скопировать отчёт", "Copy report"), false) {
                        ui.copy_text(st.report());
                        ui.toast(tr(en, "Отчёт скопирован", "Report copied"));
                    }
                    if pill_chip(ui, if en { "RU" } else { "EN" }, false) {
                        st.status.clear();
                        self.cfg.components_english = !en;
                        let _ = self.cfg.save_config_json_only();
                    }
                });
            });
            ui.text(short(&config::exe_dir().display().to_string(), 83)).text_color(TEXT_MUTED).text_size(11.).w_fill().truncate();
            ui.row().w_fill().gap(6).items_center().children(|ui| {
                for (i, text) in [
                    tr(en, "Библиотеки", "Libraries"),
                    tr(en, "Ваша карта", "Your GPU"),
                    tr(en, "Настройки", "Settings"),
                    tr(en, "Журнал", "History"),
                    "DLSS 5",
                ]
                .iter()
                .enumerate()
                {
                    if pill_chip(ui, text, i == st.mode) {
                        st.mode = i;
                        st.reset_scroll = true
                    }
                }
                if st.channel.is_some() {
                    if pill_chip(ui, tr(en, "Отмена", "Cancel"), false) {
                        st.cancel.store(true, Ordering::Relaxed)
                    }
                } else if pill_chip(ui, tr(en, "Проверить снова", "Check again"), false) {
                    st.probe = Some(probe());
                    st.start(&self.cfg, Action::Scan, vec![])
                }
            });
            if !st.status.is_empty() {
                label(ui, &st.status, if st.error { WARN } else { ACCENT_SOFT })
            }
            if busy {
                label(
                    ui,
                    if self.running.is_some() || self.prebuild.running {
                        tr(
                            en,
                            "Изменения заблокированы до выхода из игры или сборки.",
                            "Close the game or finish compilation to edit.",
                        )
                    } else {
                        tr(en, "Распакуйте лаунчер вне Temp. Установка заблокирована.", "Extract outside Temp before installing.")
                    },
                    WARN,
                )
            }
            if st.confirm == "launch" {
                label(
                    ui,
                    if st.pending.is_empty() {
                        tr(en, "Проверьте ограничения карты и настройки Native.", "Check Native requirements and GPU settings.").into()
                    } else {
                        format!("{}  {}", tr(en, "Для запуска нужны", "Needed for launch"), names(&st.pending))
                    },
                    WARN,
                );
                ui.row().gap(6).children(|ui| {
                    if let Some(id) = st.pending.iter().find(|id| get(id).packages.is_empty()).cloned() {
                        if pill_chip(ui, tr(en, "К импорту", "Show import"), false) {
                            st.mode = 0;
                            st.library_filter = 0;
                            st.query.clear();
                            st.detail = id;
                            st.confirm = "focus".into();
                            st.reset_scroll = true
                        }
                    } else if !busy
                        && !st.pending.is_empty()
                        && st.channel.is_none()
                        && primary(ui, tr(en, "Установить и запустить", "Install and launch"))
                    {
                        st.resume = true;
                        st.start(&self.cfg, Action::Install, st.pending.clone())
                    }
                    if pill_chip(ui, tr(en, "Всё равно запустить", "Launch anyway"), false) {
                        st.skip = true;
                        launch = true
                    }
                    if pill_chip(ui, tr(en, "Отмена", "Cancel"), false) {
                        st.confirm.clear();
                        self.cfg.frame_table = None
                    }
                });
            }
            let card = st.card().cloned().unwrap_or_else(|| Card {
                name: tr(en, "Видеокарта не определена", "Unknown GPU").into(),
                missing: vec!["DXGI"],
                ..Card::default()
            });
            let (_, area) = ui.scroll().fill().children_with_response(|ui| {
                ui.column().w_fill().pr(8).gap(9).children(|ui| match st.mode {
                    0 => libraries(ui, st, &card, &mut self.cfg, busy, &mut self.dirty),
                    1 => {
                        let old = st.selected;
                        gpu_panel(ui, st, &card, &mut self.cfg, busy, &mut self.dirty, &mut launch, &mut shaders);
                        if st.selected != old
                            && let Some(g) = st.card()
                        {
                            self.detected_gpu = runner::DetectedGpu { name: g.name.clone(), rtx_gen: g.generation() };
                            self.cfg.adapter_luid = Some(g.luid);
                            self.cfg.selected_rtx = Some(g.generation());
                            self.cfg.selected_vendor = Some(g.vendor);
                            self.cfg.selected_pack = g.pack();
                            runner::fit_frame_generation(&mut self.cfg, &self.detected_gpu);
                            st.ngx.clear();
                            st.bench = None;
                            st.undo = None;
                            self.cfg.ngx_report = None;
                            self.cfg.open_nr_result = None;
                            st.read = None;
                            st.restore_ngx(&self.cfg);
                            self.cfg.frame_table = None;
                            st.restore_runs(&self.cfg);
                            self.cfg.direct_nr = false;
                        }
                    }
                    2 => settings(ui, st, &card, &mut self.cfg, &mut self.dirty, busy),
                    4 => neural_panel(ui, st, &card, &mut self.cfg, &mut self.dirty, busy, &mut launch),
                    _ => {
                        if pill_chip(ui, tr(en, "Скопировать отчёт", "Copy report"), false) {
                            ui.copy_text(st.report())
                        }
                        label(
                            ui,
                            tr(en, "Время Unix · действие · пакеты · результат", "Unix time · action · packages · result"),
                            TEXT_MUTED,
                        );
                        if st.history.is_empty() {
                            label(ui, tr(en, "Нет записей", "No entries"), TEXT_SEC)
                        }
                        for h in &st.history {
                            label(ui, h, TEXT_SEC)
                        }
                        for c in manifest() {
                            label(ui, format!("{}   ·   {}", c.name, c.license), TEXT_MUTED)
                        }
                    }
                });
            });
            if st.reset_scroll {
                ui.set_scroll_offset(&area, 0);
                st.reset_scroll = false
            }
        });
        if launch {
            self.launch_now(ui)
        }
        if shaders {
            self.prebuild.start(&self.cfg, true, ui)
        }
    }
}
fn fresh(prefix: &str, ext: &str) -> PathBuf {
    config::exe_dir().join(format!(
        "{prefix}-{}-{}.{}",
        std::process::id(),
        SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos(),
        ext
    ))
}

fn libraries(ui: &mut Ui<'_>, st: &mut State, g: &Card, cfg: &mut LauncherConfig, busy: bool, dirty: &mut bool) {
    let en = cfg.components_english;
    let free = !busy && st.channel.is_none();
    let recommended = g.recommended(cfg, false);
    let verified = recommended.iter().filter(|id| st.row(id).is_some_and(Row::ok)).count();
    let need = st.missing(cfg, false);
    let downloadable = need.iter().filter(|id| !get(id).packages.is_empty()).cloned().collect::<Vec<_>>();
    ui.column().w_fill().bg(BG_ACTIVE_TINT).border(1, BORDER_ACCENT).rounded(12).p(13).gap(7).children(|ui| {
        ui.row().w_fill().items_center().justify_between().children(|ui| {
            ui.text(&g.name).font_bold().text_color(TEXT_PRI).text_size(14.);
            ui.text(format!("{} MiB  ·  {}", g.mb, g.driver)).text_size(11.).text_color(ACCENT_SOFT);
        });
        ui.row().w_fill().gap(10).items_center().children(|ui| {
            ui.text(tr(en, "Рекомендуется для вашей видеокарты", "Recommended for your GPU"))
                .text_color(TEXT_PRI)
                .text_size(13.)
                .font_bold();
            ui.text(format!("{} {verified}/{}", tr(en, "Проверено", "Verified"), recommended.len()))
                .text_color(if verified == recommended.len() { Color::hex(0x8ccda9) } else { ACCENT })
                .text_size(12.);
        });
        label(ui, names(&recommended), TEXT_SEC);
        if need.len() > downloadable.len() {
            label(ui, tr(en, "Frame Warp доступен через импорт.", "Use Import for Frame Warp."), WARN)
        }
        if !g.missing.is_empty() {
            label(
                ui,
                tr(en, "Проверьте требования Native в разделе «Ваша карта».", "Check the Native requirements under Your GPU."),
                WARN,
            )
        }
        ui.row().items_center().gap(7).children(|ui| {
            if free && !downloadable.is_empty() && st.rows.len() == manifest().len() {
                if primary(ui, tr(en, "Установить для моей карты", "Install for my GPU")) {
                    st.start(cfg, Action::Install, downloadable.clone())
                }
            }
            if free && st.rows.len() == manifest().len() && pill_chip(ui, tr(en, "Импорт набора", "Import folder"), false)
            {
                st.pick = "bulk".into();
                ui.show_file_dialog(
                    "component_file",
                    FileDialog::open_folder().title(tr(en, "Папка с компонентами", "Select a runtime folder")),
                )
            }
            if g.rtx() && pill_chip(ui, "DLSS 5  ·  openNR", st.direct_active(cfg)) {
                st.mode = 4;
                st.reset_scroll = true
            }
            if st.channel.is_none() && pill_chip(ui, tr(en, "Проверить обновления", "Check updates"), false) {
                st.start(cfg, Action::Updates, vec![])
            }
        });
    });
    if let Some((path, ids)) = st.bundle.clone() {
        label(ui, format!("{}  {}", tr(en, "Совпали хеши", "Matching hashes"), names(&ids)), ACCENT_SOFT);
        label(
            ui,
            tr(
                en,
                "Проверим подписи и скопируем библиотеки. Настройки не изменятся.",
                "Signatures will be checked before copying. Settings stay unchanged.",
            ),
            TEXT_SEC,
        );
        ui.row().gap(7).children(|ui| {
            if free && primary(ui, tr(en, "Импортировать", "Import verified")) {
                st.bundle = None;
                st.start(cfg, Action::ImportSet(path), ids)
            }
            if pill_chip(ui, tr(en, "Отмена", "Cancel"), false) {
                st.bundle = None
            }
        });
    }
    if cfg.mfg_unlocker
        && (cfg.frame_generator == "xefg_sm86" || cfg.int8_auto_opt_in || !matches!(cfg.dlss_int8_mode.as_str(), "off" | "auto" | ""))
    {
        label(
            ui,
            tr(
                en,
                "Возможен конфликт MFG и INT8. Оставьте один способ генерации.",
                "MFG and INT8 may conflict. Choose one generator.",
            ),
            WARN,
        )
    }
    if st.row("sl").is_some_and(|r| r.present && (!r.bad.is_empty() || r.older)) {
        label(
            ui,
            tr(
                en,
                "Сверьте версии Streamline и nvngx_dlssg с одним выпуском SDK.",
                "Check Streamline and nvngx_dlssg against the same SDK release.",
            ),
            WARN,
        )
    }
    ui.row().w_fill().gap(6).items_center().children(|ui| {
        if ui.text_input(&mut st.query).w_fill().placeholder(tr(en, "Название или DLL", "Name or DLL")).changed() {
            st.detail.clear();
        }
        for (i, title) in [
            tr(en, "Все", "All"),
            tr(en, "Для GPU", "For my GPU"),
            tr(en, "Установлены", "Installed"),
            tr(en, "Нет", "Missing"),
            tr(en, "Проблемы", "Issues"),
        ]
        .iter()
        .enumerate()
        {
            if pill_chip(ui, title, st.library_filter == i) {
                st.library_filter = i;
                st.detail.clear()
            }
        }
    });
    let query = st.query.trim().to_lowercase();
    let mut any = false;
    let mut groups: [(&str, &[&str]); 6] = [
        (tr(en, "Обязательные", "Core"), &["d3d", "sdl"]),
        ("NVIDIA", &["dlss", "rr", "nr", "warp", "int8"]),
        ("AMD", &["fsr"]),
        ("Intel", &["xess"]),
        (tr(en, "Генерация кадров", "Frame generation"), &["sl", "mfg"]),
        (tr(en, "Экспериментальные", "Experimental"), &["open_nr", "f5", "anr", "opti", "bridge", "layers", "state"]),
    ];
    if !st.detail.is_empty() && st.confirm == "focus" {
        groups.sort_by_key(|(_, ids)| !ids.contains(&st.detail.as_str()));
    }
    for (title, ids) in groups {
        let mut visible = ids
            .iter()
            .copied()
            .filter(|id| {
                let c = get(id);
                let r = st.row(id);
                let matches = match st.library_filter {
                    1 => recommended.iter().any(|s| s == id),
                    2 => r.is_some_and(Row::ok),
                    3 => r.is_some_and(|r| !r.present || !r.missing.is_empty()),
                    4 => {
                        r.is_some_and(|r| !r.bad.is_empty() || r.older || r.present && !r.missing.is_empty())
                            || st.updates.iter().any(|i| i == id)
                    }
                    _ => true,
                };
                matches
                    && (query.is_empty()
                        || c.name.to_lowercase().contains(&query)
                        || c.id.contains(&query)
                        || c.folder.to_lowercase().contains(&query)
                        || c.files.iter().any(|f| f.path.to_lowercase().contains(&query)))
            })
            .collect::<Vec<_>>();
        any |= !visible.is_empty();
        if visible.is_empty() {
            continue;
        }
        if st.confirm == "focus" {
            visible.sort_by_key(|id| *id != st.detail)
        }
        section_label(ui, title);
        for id in visible {
            let c = get(id);
            let r = st.row(id).cloned().unwrap_or_default();
            let fits = g.fits(&c.cards);
            let (status, color) = if !fits {
                (tr(en, "Не для вашей карты", "Other GPU"), TEXT_MUTED)
            } else if !r.bad.is_empty() {
                (tr(en, "Повреждён", "Damaged"), WARN)
            } else if st.row(id).is_none() {
                ("…", TEXT_MUTED)
            } else if !r.missing.is_empty() {
                (tr(en, "Отсутствует", "Missing"), TEXT_SEC)
            } else if r.older || st.updates.iter().any(|i| i == id) {
                (tr(en, "Есть обновление", "Update available"), ACCENT)
            } else {
                (tr(en, "Установлен", "Installed"), Color::hex(0x8ccda9))
            };
            let open = st.detail == id;
            ui.column().w_fill().p(12).gap(5).bg(BG_CARD).border(1, if open { BORDER_ACCENT } else { BORDER }).rounded(11).children(
                |ui| {
                    ui.row().w_fill().gap(8).items_center().children(|ui| {
                        ui.text(&c.name).text_size(14.).font_bold().text_color(TEXT_PRI);
                        ui.text(&c.version).text_size(11.5).text_color(TEXT_MUTED);
                        ui.row().fill().justify_end().items_center().gap(10).children(|ui| {
                            ui.text(status).text_size(11.5).text_color(color);
                            if free
                                && fits
                                && !r.ok()
                                && c.packages.is_empty()
                                && !open
                                && pill_chip(ui, tr(en, "Импорт", "Import"), true)
                            {
                                st.detail = id.into();
                                if c.files.iter().all(|e| e.sha256.is_some()) {
                                    st.pick = id.into();
                                    ui.show_file_dialog("component_file", FileDialog::open_file().title(&c.name))
                                }
                            }
                            if free
                                && fits
                                && !r.ok()
                                && !c.packages.is_empty()
                                && pill_chip(ui, tr(en, "Установить", "Install"), true)
                            {
                                st.start(cfg, Action::Install, vec![id.into()])
                            }
                            if pill_chip(ui, if open { tr(en, "Свернуть", "Close") } else { tr(en, "Действия", "Manage") }, open)
                            {
                                st.detail = if open { String::new() } else { id.into() };
                                st.confirm.clear()
                            }
                        });
                    });
                    label(ui, format!("{}   ·   {}", purpose(id, en), c.folder), TEXT_SEC);
                    let issues = r.bad.iter().chain(&r.missing).cloned().collect::<Vec<_>>();
                    if !issues.is_empty() {
                        let list = if open || issues.len() <= 2 {
                            issues.join(", ")
                        } else {
                            format!("{}, {}  +{}", issues[0], issues[1], issues.len() - 2)
                        };
                        ui.text(list).text_size(11.).text_color(if fits { WARN } else { TEXT_MUTED }).w_fill().line_clamp(if open {
                            12
                        } else {
                            1
                        });
                    }
                    if id == "nr" {
                        label(ui, ngx_status(st, en), ACCENT_SOFT);
                    }
                    if id == "anr" && !r.ok() && r.bad.is_empty() {
                        by_hand(ui, c, en)
                    }
                    if open {
                        label(
                            ui,
                            format!(
                                "{}   ·   {}  {}   {}",
                                c.license,
                                c.cards,
                                r.version,
                                if c.dependencies.is_empty() { String::new() } else { format!("+ {}", names(&c.dependencies)) }
                            ),
                            TEXT_MUTED,
                        );
                        if c.packages.is_empty() {
                            if c.files.iter().any(|e| e.sha256.is_none()) {
                                label(
                                    ui,
                                    tr(
                                        en,
                                        "Нет подтверждённого SHA-256. Импорт только из доверенного источника.",
                                        "No verified hash. Import only from a trusted source.",
                                    ),
                                    WARN,
                                )
                            } else {
                                label(
                                    ui,
                                    tr(en, "Только локальный импорт · проверка SHA-256", "Local import only · SHA-256 checked"),
                                    TEXT_MUTED,
                                )
                            }
                        }
                        if !components::portable(c, cfg) {
                            label(
                                ui,
                                tr(
                                    en,
                                    "В System изменён путь. Показана переносная папка.",
                                    "Custom path set in System. Showing portable folder.",
                                ),
                                WARN,
                            )
                        }
                        if st.updates.contains(&c.id) {
                            label(
                                ui,
                                tr(
                                    en,
                                    "Новый выпуск у автора. Установка использует только проверенную версию выше.",
                                    "New release upstream. Install uses only the pinned version above.",
                                ),
                                WARN,
                            )
                        }
                        ui.row().gap(6).items_center().children(|ui| {
                            if pill_chip(ui, tr(en, "Источник", "Source"), false) {
                                let _ = std::process::Command::new("explorer.exe").arg(&c.source).spawn();
                            }
                            if pill_chip(ui, tr(en, "Папка", "Folder"), false) {
                                readonly_folder(&config::exe_dir().join(&c.folder))
                            }
                            if free {
                                for (title, dialog) in [
                                    (tr(en, "Импорт", "Import"), FileDialog::open_file()),
                                    (tr(en, "Из папки", "From folder"), FileDialog::open_folder()),
                                ] {
                                    if pill_chip(ui, title, false) {
                                        st.pick = id.into();
                                        ui.show_file_dialog("component_file", dialog.title(&c.name))
                                    }
                                }
                                if r.present && pill_chip(ui, tr(en, "Удалить", "Remove"), false) {
                                    st.confirm = format!("remove{id}")
                                }
                                if r.backup && pill_chip(ui, tr(en, "Откатить", "Undo"), false) {
                                    st.confirm = format!("undo{id}")
                                }
                            }
                        });
                        if free && (st.confirm == format!("remove{id}") || st.confirm == format!("undo{id}")) {
                            label(
                                ui,
                                tr(
                                    en,
                                    "Изменятся только файлы компонента. Текущая версия уйдёт в резервную копию.",
                                    "Only component files will change. Current files will be backed up.",
                                ),
                                WARN,
                            );
                            if pill_chip(ui, tr(en, "Подтвердить", "Confirm"), true) {
                                let undo = st.confirm.starts_with("undo");
                                st.confirm.clear();
                                st.start(cfg, if undo { Action::Undo } else { Action::Remove }, vec![id.into()])
                            }
                        }
                        if id == "mfg" && fits && free && r.ok() {
                            label(
                                ui,
                                tr(
                                    en,
                                    "Сторонний модуль. Не сочетайте с INT8 и openNR.",
                                    "Third-party plugin. Do not combine with INT8 or openNR.",
                                ),
                                WARN,
                            );
                            setting_switch(ui, "MFG Unlocker", &mut cfg.mfg_unlocker, dirty);
                        }
                        if id == "anr" && free && r.ok() {
                            let mut chosen = cfg.upscaler == "anr";
                            if ui.switch(&mut chosen, tr(en, "ANR вместо обычного апскейлера", "ANR in place of the usual upscaler")).changed() {
                                cfg.upscaler = if chosen { "anr" } else { g.own_upscaler() }.into();
                                *dirty = true
                            }
                            label(
                                ui,
                                tr(
                                    en,
                                    "Работает только с рендерером Native. Генерация кадров ANR здесь не используется.",
                                    "Works with the Native renderer only. ANR frame generation is not used here.",
                                ),
                                TEXT_MUTED,
                            );
                        }
                        if id == "f5" && fits && free && (r.ok() || cfg.optiscaler_f5) {
                            setting_switch(ui, tr(en, "Запускать игру с OptiScaler-F5", "Start the game with OptiScaler-F5"), &mut cfg.optiscaler_f5, dirty);
                            let model = crate::f5::model_for(g.generation()).map(get);
                            if let Some(model) = model.filter(|m| !st.row(&m.id).is_some_and(Row::ok)) {
                                label(
                                    ui,
                                    format!("{}: {}", tr(en, "Нужен ещё компонент для вашей карты", "Also needs this component for your card"), model.name),
                                    WARN,
                                );
                            }
                            label(
                                ui,
                                tr(
                                    en,
                                    "Сторонний модуль. Встроенный DLSS 5 на этот запуск выключается. Генерация кадров выключена. Файлы рядом с игрой убираются, когда переключатель выключен.",
                                    "Third-party module. The engine's own DLSS 5 is off for that start. Frame generation is off. Its files beside the game are removed once the switch is off.",
                                ),
                                WARN,
                            );
                        }
                        if id == "int8" && fits && free {
                            let mut enabled = cfg.int8_auto_opt_in && cfg.dlss_int8_mode == "auto";
                            if ui.switch(&mut enabled, tr(en, "Автоматический INT8 для RR", "Auto INT8 for RR")).changed()
                            {
                                cfg.dlss_int8_mode = if enabled { "auto" } else { "off" }.into();
                                cfg.int8_auto_opt_in = enabled;
                                *dirty = true
                            }
                        }
                        if id == "warp" && g.rtx() && free && r.ok() {
                            setting_switch(ui, "Reflex 2 Frame Warp · NGX", &mut cfg.frame_warp, dirty)
                        }
                        if matches!(id, "nr" | "open_nr") && pill_chip(ui, tr(en, "Настроить DLSS 5", "Configure DLSS 5"), false)
                        {
                            st.mode = 4;
                            st.reset_scroll = true
                        }
                    }
                },
            );
        }
    }
    if !any {
        ui.row().gap(10).items_center().children(|ui| {
            label(ui, tr(en, "Нет совпадений", "No matching libraries"), TEXT_SEC);
            if pill_chip(ui, tr(en, "Сбросить фильтры", "Clear filters"), false) {
                st.query.clear();
                st.library_filter = 0;
            }
        });
    }
}
fn gpu_panel(
    ui: &mut Ui<'_>,
    st: &mut State,
    g: &Card,
    cfg: &mut LauncherConfig,
    busy: bool,
    dirty: &mut bool,
    launch: &mut bool,
    shaders: &mut bool,
) {
    let en = cfg.components_english;
    if st.cards.len() > 1 && !busy {
        for (i, c) in st.cards.iter().enumerate() {
            if pill_chip(ui, &c.name, st.selected == i) {
                st.selected = i
            }
        }
    }
    ui.column().w_fill().p(15).gap(7).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
        ui.text(&g.name).font_bold().text_size(18.).text_color(TEXT_PRI);
        let kind = if g.uma { tr(en, "Встроенная", "Integrated") } else { tr(en, "Дискретная", "Discrete") };
        label(ui, format!("{kind}   ·   {} MiB   ·   {} {}", g.mb, tr(en, "Драйвер", "Driver"), g.driver), ACCENT);
        label(ui, &g.details, TEXT_SEC);
        label(
            ui,
            if g.upload {
                tr(en, "ReBAR · доступна запись в видеопамять", "ReBAR · CPU-visible VRAM available")
            } else {
                tr(
                    en,
                    "ReBAR не подтверждён. Доступен резервный путь через общую память.",
                    "ReBAR unconfirmed. Shared staging is an option.",
                )
            },
            TEXT_SEC,
        );
        if !g.missing.is_empty() {
            let issues = g
                .missing
                .iter()
                .map(|v| {
                    if en {
                        *v
                    } else {
                        match *v {
                            "mesh shaders" => "Mesh Shaders",
                            "programs of shader model 6.6" => "Shader Model 6.6",
                            "room for a million views at once (resource binding tier 3)" => "Binding Tier 3",
                            "memory filled in piece by piece (tiled resources tier 2)" => "Tiled Resources Tier 2",
                            "enhanced barriers" => "Enhanced Barriers",
                            _ => *v,
                        }
                    }
                })
                .collect::<Vec<_>>();
            label(
                ui,
                format!("{}  {}", tr(en, "Native недоступен. Требуется", "Native unavailable. Requires"), issues.join(", ")),
                WARN,
            )
        }
        if !g.rtx() && cfg.upscaler == "dlss" {
            label(
                ui,
                tr(
                    en,
                    "Выбран DLSS. Для этой карты выберите FSR или XeSS в настройках.",
                    "DLSS selected. Choose FSR or XeSS in Settings.",
                ),
                WARN,
            )
        }
        if !g.dxr {
            label(ui, tr(en, "DXR 1.1 отсутствует. Отключите лучи.", "DXR 1.1 missing. Disable ray tracing."), WARN)
        }
        if g.mb < 6144 || g.uma {
            label(
                ui,
                tr(en, "Памяти может не хватить. Начните с текстур и разрешения.", "Low memory. Lower textures and resolution first."),
                WARN,
            )
        }
        label(
            ui,
            format!(
                "{}   {:.2} GiB  ·  {}",
                tr(en, "Советник", "Advisor"),
                gpu::estimate(cfg),
                tr(en, "расчёт, не проверено", "estimate, not measured")
            ),
            TEXT_MUTED,
        );
    });
    section_label(ui, tr(en, "Возможности движка", "Runtime options"));
    ui.column().w_fill().p(14).gap(8).bg(BG_CARD).border(1, BORDER).rounded(12).children(|ui| {
        if g.vendor == 0x1002 {
            label(
                ui,
                tr(
                    en,
                    "FSR → XeSS → TAAU. Версию FSR выбирает библиотека с учётом драйвера.",
                    "FSR → XeSS → TAAU. Driver and provider select the FSR version.",
                ),
                TEXT_SEC,
            );
            if !busy {
                setting_switch(
                    ui,
                    tr(en, "AMD Anti-Lag 2 · Native без генерации кадров", "AMD Anti-Lag 2 · Native / FG off"),
                    &mut cfg.amd_antilag,
                    dirty,
                );
                setting_switch(
                    ui,
                    tr(en, "RDNA · защита компилятора и стекла", "RDNA · guard compiler and glass pass"),
                    &mut cfg.rdna_compat,
                    dirty,
                );
                let own = cfg.settings_ini_path().with_file_name("fsr4-int8").join("amd_fidelityfx_upscaler_dx12.dll");
                let mut exp = cfg.ini_values.get("fsr4_int8").is_some_and(|v| v == "on");
                if own.is_file() || exp {
                    if ui.switch(&mut exp, tr(en, "FSR 4 INT8 · эксперимент", "FSR 4 INT8 · experimental")).changed() {
                        cfg.ini_values.insert("fsr4_int8".into(), if exp { "on" } else { "off" }.into());
                        *dirty = true
                    }
                } else {
                    label(
                        ui,
                        tr(
                            en,
                            "FSR 4 INT8 требует ваш файл в fsr4-int8 рядом с settings.ini.",
                            "FSR 4 INT8 needs your file in fsr4-int8 beside settings.ini.",
                        ),
                        TEXT_MUTED,
                    )
                }
            }
        } else if g.rtx() {
            label(
                ui,
                tr(
                    en,
                    "DLSS и RR · поддержка нейрорендеринга отдельно через NGX",
                    "DLSS and RR · neural rendering checked separately via NGX",
                ),
                TEXT_SEC,
            );
            if !busy {
                let mut dlaa = cfg.upscaler == "dlss" && cfg.upscaler_scale == 1.;
                if ui.switch(&mut dlaa, "DLAA · 1:1").changed() {
                    cfg.upscaler = "dlss".into();
                    cfg.upscaler_scale = if dlaa { 1. } else { 0.67 };
                    *dirty = true
                }
                let mut reflex = matches!(cfg.reflex.as_str(), "on" | "boost");
                if ui.switch(&mut reflex, "NVIDIA Reflex").changed() {
                    cfg.reflex = if reflex { "on" } else { "off" }.into();
                    *dirty = true
                }
                if g.fits("RTX 20/30") {
                    label(ui, tr(en, "INT8 доступен отдельно во вкладке библиотек.", "INT8 is optional in Libraries."), TEXT_MUTED)
                }
            }
        } else {
            label(
                ui,
                tr(
                    en,
                    "XeSS и FSR доступны отдельно. DLSS и Reflex требуют RTX.",
                    "XeSS and FSR are separate options. DLSS and Reflex require RTX.",
                ),
                TEXT_SEC,
            )
        }
        label(
            ui,
            if g.vendor == 0x1002 {
                tr(
                    en,
                    "FSR 4.1.2 Auto · совместимость определяет AMD. Резервный режим 3.1.6.",
                    "FSR 4.1.2 Auto · AMD checks support and can fall back to 3.1.6.",
                )
            } else {
                tr(
                    en,
                    "На этой карте AMD SDK использует FSR 3.1.6. Для 4.1.2 нужна совместимая Radeon.",
                    "AMD SDK uses FSR 3.1.6 on this GPU. 4.1.2 requires a supported Radeon.",
                )
            },
            TEXT_SEC,
        );
        label(
            ui,
            tr(
                en,
                "FSR FG 4.0.2 · ML на RX 9000, на других GPU — совместимый режим.",
                "FSR FG 4.0.2 · ML on RX 9000, compatibility mode on other GPUs.",
            ),
            TEXT_SEC,
        );
        // (AMD's documents know of one picture between two; its drivers' entries for more do nothing yet, by what was seen of them in July 2026.)
        label(
            ui,
            tr(
                en,
                "FSR FG даёт 2x: AMD пока не выпустила режимы 3x–6x. XeSS даёт 3x и 4x только на Intel Arc.",
                "FSR FG makes 2x: AMD has not released 3x to 6x. XeSS makes 3x and 4x on Intel Arc only.",
            ),
            TEXT_MUTED,
        );
        if let Some(v) = &st.fg_version {
            label(ui, format!("{}  FSR FG {v}", tr(en, "Последний запуск Native ·", "Last Native run ·")), ACCENT_SOFT);
        }
        if let Some(v) = &st.fsr_version {
            label(ui, format!("{}  FSR {v}", tr(en, "Последний запуск Native ·", "Last Native run ·")), ACCENT_SOFT);
        } else {
            label(ui, tr(en, "Версия FSR пока не подтверждена журналом.", "FSR version not confirmed in the latest log."), TEXT_MUTED);
        }
        if !busy {
            ui.row().gap(7).children(|ui| {
                for (id, title) in [("fsr", "FSR 4.1.2 Auto"), ("xess", "XeSS"), ("dlss", "DLSS")] {
                    if (id != "dlss" || g.rtx()) && pill_chip(ui, title, cfg.upscaler == id) {
                        if st.row(id).is_some_and(Row::ok) {
                            if id != "dlss" && cfg.beer_rr {
                                st.status = tr(en, "Сначала отключите Beer RR.", "Turn off Beer RR first.").into()
                            } else {
                                if id == "fsr" {
                                    cfg.ini_values.insert("fsr4_int8".into(), "off".into());
                                }
                                cfg.upscaler = id.into();
                                cfg.mark_custom_graphics_edit();
                                *dirty = true
                            }
                        } else {
                            st.mode = 0;
                            st.library_filter = 0;
                            st.query.clear();
                            st.detail = id.into();
                            st.confirm = "focus".into();
                            st.reset_scroll = true
                        }
                    }
                }
                if pill_chip(ui, tr(en, "Без генерации", "FG off"), cfg.frame_generation == "off") {
                    cfg.frame_generation = "off".into();
                    *dirty = true
                }
            });
            ui.row().gap(7).children(|ui| {
                for (id, title) in [("fsr", "FSR FG 4.0.2 Auto"), ("xess", "XeSS FG + XeLL")] {
                    if pill_chip(ui, title, cfg.frame_generator == id && cfg.frame_generation == "2x") {
                        if st.row(id).is_some_and(Row::ok) {
                            cfg.frame_generator = id.into();
                            cfg.frame_generation = "2x".into();
                            *dirty = true
                        } else {
                            st.mode = 0;
                            st.library_filter = 0;
                            st.query.clear();
                            st.detail = id.into();
                            st.confirm = "focus".into();
                            st.reset_scroll = true;
                            st.status = tr(en, "Сначала установите библиотеку.", "Install the runtime first.").into()
                        }
                    }
                }
                if cfg.native_renderer
                    && g.missing.is_empty()
                    && st.channel.is_none()
                    && pill_chip(ui, tr(en, "Подготовить шейдеры", "Prepare shaders"), false)
                {
                    *shaders = true
                }
            });
        }
    });
    section_label(ui, tr(en, "Проверить мою карту", "Benchmark my GPU"));
    label(
        ui,
        tr(
            en,
            "Играйте 2–3 минуты в Native. Для сравнения повторите маршрут.",
            "Play 2–3 minutes in Native. Repeat the route to compare.",
        ),
        TEXT_SEC,
    );
    if !busy && st.channel.is_none() && primary(ui, tr(en, "Проверить мою карту", "Benchmark my GPU")) {
        if cfg.native_renderer && cfg.selected_game().is_some() {
            cfg.frame_table = Some(fresh("frames", "csv"));
            st.previous = st.bench.take();
            *launch = true
        } else {
            st.status = tr(en, "Выберите игру и Native.", "Select a game and Native.").into()
        }
    }
    if let Some(b) = &st.bench {
        label(
            ui,
            format!(
                "{:.0}s   {:.1} FPS   P95 {:.1} ms   P99 {:.1} ms   1% low {:.1}   >100 ms ×{}",
                b.seconds, b.fps, b.p95, b.p99, b.low, b.stalls
            ),
            ACCENT,
        );
        label(
            ui,
            if en {
                ["Insufficient data", "Possible VRAM pressure", "Shader waits", "Likely GPU bound", "CPU or frame pacing"][b.cause]
            } else {
                [
                    "Недостаточно данных",
                    "Возможно, не хватает памяти",
                    "Ожидание шейдеров",
                    "Вероятно, ограничивает GPU",
                    "CPU или ограничитель кадров",
                ][b.cause]
            },
            TEXT_SEC,
        );
        if b.vram_peak > 0 {
            label(
                ui,
                format!(
                    "{:.2} ms    ·    VRAM  {} MiB    ·    {} {} MiB",
                    1000. / b.fps,
                    b.vram_median,
                    tr(en, "пик", "peak"),
                    b.vram_peak
                ),
                TEXT_SEC,
            );
        }
        if st.previous.as_ref().is_some_and(|p| b.seconds >= 120. && p.seconds >= 120. && b.fps <= p.fps * 1.02) {
            label(
                ui,
                tr(
                    en,
                    "Прироста почти нет. На том же маршруте стоит вернуть качество.",
                    "Little gain. Restore quality if the route was the same.",
                ),
                WARN,
            )
        }
    }
}
/// The ready profiles for this one card, the one drawn at its full size first. Nothing is chosen until it is clicked.
fn steady_profile(ui: &mut Ui<'_>, st: &mut State, cfg: &mut LauncherConfig, dirty: &mut bool, busy: bool) {
    let en = cfg.components_english;
    ui.column().w_fill().p(13).gap(7).bg(BG_CARD).rounded(12).children(|ui| {
        ui.text(tr(en, "Готовые профили", "Ready profiles")).font_bold().text_color(TEXT_PRI).text_size(14.);
        for (name, says) in [
            (
                config::STEADY_NATIVE,
                tr(
                    en,
                    "Чистые 1600×900 без уменьшения кадра, настройки не ниже Series X, лучи и RR. openNR на 75% (1200×676) включается, только если вы уже разрешили его здесь. Предел 22 FPS, но с обеими моделями в городе заметно меньше 20.",
                    "A clean 1600×900, never drawn smaller, Series X settings or better, RT and RR. openNR at 75% (1200×676) comes on only if you have allowed it here. 22 FPS cap, but well below 20 in the city with both models on.",
                ),
            ),
            (
                config::STEADY_3060,
                tr(
                    en,
                    "Рисует меньше: 1072×608, до 1600×900 достраивает DLSS Quality. Лучи и RR, предел 25 FPS. openNR остаётся, только если уже был включён: 50% и один проход.",
                    "Draws less: 1072×608, and DLSS Quality makes 1600×900 of it. RT and RR, 25 FPS cap. openNR stays only if it was on already: 50%, one pass.",
                ),
            ),
        ] {
            let active = cfg.active_profile == name;
            if !busy && pill_chip(ui, name, active) && !active && cfg.apply_graphics_preset(name) {
                st.undo = None;
                *dirty = true
            }
            label(ui, says, TEXT_SEC);
        }
        label(
            ui,
            tr(
                en,
                "Качество фиксировано, MFG и Frame Warp выключены. Прежние настройки лежат в Saved. В долгой игре не проверено.",
                "Fixed quality, MFG and Frame Warp off. Your previous settings are kept under Saved. Not proven in long play.",
            ),
            WARN,
        );
    });
}
fn settings(ui: &mut Ui<'_>, st: &mut State, g: &Card, cfg: &mut LauncherConfig, dirty: &mut bool, busy: bool) {
    let en = cfg.components_english;
    if g.steady_3060() && cfg.native_renderer {
        steady_profile(ui, st, cfg, dirty, busy);
    }
    ui.row().gap(6).children(|ui| {
        for (i, k) in (if en { ["Quality", "Balance", "Smooth"] } else { ["Картинка", "Баланс", "Плавность"] }).iter().enumerate()
        {
            if pill_chip(ui, k, st.goal == i) {
                st.goal = i
            }
        }
        for f in [30, 40, 60] {
            if pill_chip(ui, &format!("{f} FPS"), st.fps == f) {
                st.fps = f
            }
        }
    });
    let rows = g.advice(cfg, st.goal, st.fps);
    let mut planned = cfg.clone();
    for c in &rows {
        if !st.excluded.contains(c.key) {
            c.apply(&mut planned, false)
        }
    }
    label(
        ui,
        format!(
            "{:.2} → {:.2} GiB  ·  {}",
            gpu::estimate(cfg),
            gpu::estimate(&planned),
            tr(en, "Расчёт, не проверено. FPS не гарантирован.", "Estimate only. FPS not guaranteed.")
        ),
        TEXT_MUTED,
    );
    if !busy {
        ui.row().gap(7).children(|ui| {
            if primary(ui, tr(en, "Применить", "Apply")) {
                let changes = g
                    .advice(cfg, st.goal, st.fps)
                    .into_iter()
                    .filter(|c| !st.excluded.contains(c.key) && c.value != c.old)
                    .collect::<Vec<_>>();
                if !changes.is_empty() {
                    for c in &changes {
                        c.apply(cfg, false)
                    }
                    st.undo = Some(changes);
                    cfg.mark_custom_graphics_edit();
                    *dirty = true
                }
            }
            if st.undo.is_some() && pill_chip(ui, tr(en, "Вернуть как было", "Restore previous"), false) {
                for c in st.undo.take().unwrap() {
                    c.apply(cfg, true)
                }
                cfg.mark_custom_graphics_edit();
                *dirty = true
            }
        });
    }
    section_label(ui, tr(en, "Сейчас    →    Советую    ·    Почему", "Current    →    Suggested    ·    Reason"));
    let labels = if en {
        [
            "Resolution",
            "Upscaling",
            "Render scale",
            "DLSS model",
            "Textures",
            "Ray tracing",
            "Ray reconstruction",
            "Reflex",
            "Frame Warp",
            "FPS limit",
            "Frame generation",
            "Generator",
            "Shared staging",
            "Shadows",
            "Lighting",
            "Reflections",
            "Water",
            "Grass",
            "Distance",
            "Beer RR",
        ]
    } else {
        [
            "Разрешение",
            "Апскейлер",
            "Масштаб",
            "Модель DLSS",
            "Текстуры",
            "Трассировка",
            "Реконструкция",
            "Reflex",
            "Frame Warp",
            "Предел FPS",
            "Генерация кадров",
            "Метод",
            "Общая память",
            "Тени",
            "Свет",
            "Отражения",
            "Вода",
            "Трава",
            "Дальность",
            "Beer RR",
        ]
    };
    let keys = [
        "resolution",
        "upscaler",
        "upscaler_scale",
        "dlss_preset",
        "texture_detail",
        "ray_tracing",
        "ray_reconstruction",
        "reflex",
        "frame_warp",
        "frame_rate",
        "frame_generation",
        "frame_generator",
        "native_shared_fallback",
        "directional_shadow_quality",
        "lighting_quality",
        "reflection_quality",
        "water_quality",
        "grass_lod",
        "lod_scale",
        "beer_rr",
    ];
    let reasons = if en {
        ["Frame time", "GPU family", "VRAM", "DXR / cost", "Frame pacing", "GPU upload"]
    } else {
        ["Время кадра", "Модель GPU", "Видеопамять", "Нагрузка DXR", "Ровность", "GPU Upload"]
    };
    for c in rows {
        ui.row().w_fill().px(12).h(37).gap(9).items_center().bg(BG_CARD).rounded(7).children(|ui| {
            let mut chosen = !st.excluded.contains(c.key);
            if ui.switch(&mut chosen, "").changed() {
                if chosen {
                    st.excluded.remove(c.key);
                } else {
                    st.excluded.insert(c.key);
                }
            }
            ui.text(labels[keys.iter().position(|k| *k == c.key).unwrap()]).w(135).text_size(12.).text_color(TEXT_PRI);
            let pretty = |v: &str| {
                if en {
                    v.to_owned()
                } else {
                    match v {
                        "on" => "вкл.",
                        "off" => "выкл.",
                        "1 level down" => "на уровень ниже",
                        "2 levels down" => "на два ниже",
                        "full" => "полные",
                        "default" => "стандарт",
                        "high" => "высоко",
                        "low" => "низко",
                        "medium" => "средне",
                        "dlss" => "DLSS",
                        "fsr" => "FSR",
                        "xess" => "XeSS",
                        _ => v,
                    }
                    .to_owned()
                }
            };
            ui.text(format!("{}  →  {}", pretty(&c.old), pretty(&c.value)))
                .w(226)
                .text_color(if c.old == c.value { TEXT_MUTED } else { ACCENT_SOFT })
                .text_size(12.);
            ui.text(reasons[c.why]).text_color(TEXT_SEC).text_size(11.);
        });
    }
}

/// This also controls the ordinary game setting. A file alone never opts a player in.
fn choose_neural(cfg: &mut LauncherConfig, enabled: bool, key: Option<[String; 3]>) {
    cfg.direct_nr = enabled && key.is_some();
    cfg.open_nr_binding = if enabled { key } else { None };
    cfg.ini_values.insert("neural_rendering".into(), if enabled { "on" } else { "off" }.into());
}
fn nr_metric(ui: &mut Ui<'_>, name: &str, val: String, accent: bool) {
    ui.column().fill().gap(3).p(10).bg(BG_CARD_ALT).rounded(8).children(|ui| {
        ui.text(name).text_size(11.).text_color(TEXT_SEC);
        ui.text(val).font_bold().text_size(16.).text_color(if accent { ACCENT } else { TEXT_PRI });
    });
}
fn neural_panel(ui: &mut Ui<'_>, st: &mut State, g: &Card, cfg: &mut LauncherConfig, dirty: &mut bool, busy: bool, launch: &mut bool) {
    let en = cfg.components_english;
    let free = !busy && st.channel.is_none() && st.probe.is_none();
    let ready = |id: &str| st.row(id).is_some_and(Row::ok);
    let signed = ready("nr");
    let compat = ready("open_nr");
    let dlss = ready("dlss");
    let key = st.direct_key();
    let tested = key.as_ref().is_some_and(|k| cfg.last_open_nr.as_ref() == Some(k));
    let capable = g.fits("RTX 20/30/40");
    let usable = cfg.native_renderer && matches!(cfg.upscaler.as_str(), "dlss" | "fsr") && g.rtx();
    let conflict = matches!(cfg.frame_generation.as_str(), "3x" | "4x") || cfg.mfg_unlocker;
    let on = cfg.ini_values.get("neural_rendering").is_some_and(|v| v == "on");
    let direct = st.direct_active(cfg);
    let route = if !on {
        tr(en, "Выкл.", "Off")
    } else if direct {
        "openNR"
    } else if cfg.open_nr_binding.is_some() {
        tr(en, "Проверить", "Review")
    } else {
        "NGX"
    };
    let scale = cfg.ini_values.get("neural_rendering_scale").cloned().unwrap_or_else(|| "100%".to_owned());
    let dims = cfg.resolution.split_once('x').and_then(|(w, h)| Some([w.parse::<u32>().ok()?, h.parse::<u32>().ok()?]));
    let model = if let (Some([w, h]), Ok(part)) = (dims, scale.trim_end_matches('%').parse::<f32>())
        && !cfg.native_output_for_screen
    {
        let scaled = |i: u32| ((i as f32 * part / 200.).round() as u32).saturating_mul(2).clamp(64.min(i), i);
        format!("{}×{}", scaled(w), scaled(h))
    } else {
        scale.clone()
    };
    ui.column().w_fill().bg(BG_ACTIVE_TINT).border(1, BORDER_ACCENT).rounded(12).p(14).gap(9).children(|ui| {
        ui.row().w_fill().justify_between().items_center().children(|ui| {
            ui.text("DLSS 5 Neural Rendering").font_bold().text_size(17.).text_color(TEXT_PRI);
            ui.text(&g.name).text_size(12.).text_color(ACCENT_SOFT);
        });
        ui.row().w_fill().gap(8).children(|ui| {
            nr_metric(ui, tr(en, "Выбран режим", "Selected mode"), route.into(), on);
            nr_metric(ui, tr(en, "Модель", "Model size"), model, false);
            nr_metric(ui, tr(en, "Проходы", "Passes"), cfg.ini_values.get("nr_passes").cloned().unwrap_or_else(|| "1".into()), false);
            nr_metric(
                ui,
                tr(en, "Интенсивность", "Intensity"),
                cfg.ini_values.get("nr_intensity").cloned().unwrap_or_else(|| "100%".into()),
                false,
            );
        });
        if capable {
            label(
                ui,
                if tested {
                    tr(
                        en,
                        "openNR  ·  Модель обработала кадр на этом GPU и драйвере.",
                        "openNR  ·  Frame evaluation confirmed on this GPU and driver.",
                    )
                } else {
                    tr(en, "openNR  ·  Обработка кадров пока не подтверждена.", "openNR  ·  Frame evaluation not confirmed yet.")
                },
                if tested { Color::hex(0x93D5B0) } else { TEXT_SEC },
            );
        }
        label(ui, format!("{}    ·    {}", ngx_status(st, en), tr(en, "Официально RTX 50", "Official support on RTX 50")), TEXT_SEC);
    });
    ui.column().w_fill().p(13).gap(8).bg(BG_CARD).rounded(12).children(|ui| {
        if capable {
            label(
                ui,
                tr(
                    en,
                    "openNR без подписи. Возможен сбой драйвера. Выбор сохранится для этой карты и драйвера.",
                    "Unsigned openNR can cause device loss. Your choice is saved for this GPU and driver.",
                ),
                WARN,
            );
            if conflict {
                label(ui, tr(en, "Для openNR отключите MFG и генерацию 3×/4×.", "Turn off MFG and 3×/4× generation for openNR."), WARN)
            }
        }
        if !g.rtx() {
            label(ui, tr(en, "Нужна видеокарта NVIDIA RTX.", "Requires an NVIDIA RTX GPU."), WARN)
        } else if !usable {
            label(ui, tr(en, "Выберите Native и DLSS или FSR.", "Select Native with DLSS or FSR."), WARN)
        } else if !dlss {
            label(ui, tr(en, "Установите DLSS в разделе библиотек.", "Install DLSS in Libraries."), TEXT_SEC)
        }
        if free {
            ui.row().w_fill().gap(7).items_center().children(|ui| {
                ui.text(tr(en, "Режим", "Mode")).w(114).text_color(TEXT_SEC).text_size(12.5);
                if pill_chip(ui, tr(en, "Выкл.", "Off"), !on) {
                    choose_neural(cfg, false, None);
                    *dirty = true
                }
                if usable && signed && dlss && pill_chip(ui, "NVIDIA NGX", on && cfg.open_nr_binding.is_none()) {
                    choose_neural(cfg, true, None);
                    *dirty = true
                }
                if usable
                    && key.is_some()
                    && !conflict
                    && components::portable(get("dlss"), cfg)
                    && pill_chip(ui, "openNR  ·  RTX 20/30/40", direct)
                {
                    choose_neural(cfg, true, key.clone());
                    *dirty = true
                }
                if g.rtx() && !signed && pill_chip(ui, tr(en, "Импорт NGX", "Import NGX"), false) {
                    st.pick = "nr".into();
                    ui.show_file_dialog("component_file", FileDialog::open_file().title("NVIDIA NGX"))
                }
                if capable && !compat && pill_chip(ui, tr(en, "Импорт openNR", "Import openNR"), false) {
                    st.pick = "open_nr".into();
                    ui.show_file_dialog("component_file", FileDialog::open_file().title("openNR"))
                }
            });
            if g.rtx() {
                ui.row().w_fill().gap(7).items_center().children(|ui| {
                    ui.text(tr(en, "Масштаб", "Model scale")).w(114).text_color(TEXT_SEC).text_size(12.5);
                    for part in ["25%", "50%", "75%", "100%"] {
                        if pill_chip(ui, part, scale == part) {
                            cfg.ini_values.insert("neural_rendering_scale".into(), part.into());
                            *dirty = true
                        }
                    }
                    ui.row().fill().justify_end().children(|ui| {
                        if pill_chip(ui, tr(en, "Тонкая настройка", "Advanced"), st.advanced) {
                            st.advanced = !st.advanced
                        }
                    });
                });
            }
        }
        if st.advanced && free && g.rtx() {
            for (key, ru, title, default) in [
                ("nr_intensity", "Интенсивность", "Intensity", 100),
                ("nr_structure", "Детализация", "Local structure", 100),
                ("nr_tone", "Свет и тени", "Local tone", 0),
                ("nr_skin", "Детализация кожи", "Skin structure", -5),
                ("nr_color_tone", "Цвет", "Color tone", 100),
                ("nr_passes", "Число проходов", "Passes", 1),
            ] {
                let mut val =
                    cfg.ini_values.get(key).and_then(|v| v.trim_end_matches('%').parse::<i32>().ok()).unwrap_or(default) as f32;
                let passes = key == "nr_passes";
                let pretty = |n: f32| {
                    if n < 0. {
                        "Auto".into()
                    } else if passes {
                        format!("{n:.0}")
                    } else {
                        format!("{n:.0}%")
                    }
                };
                ui.row().w_fill().gap(8).items_center().justify_between().children(|ui| {
                    ui.text(format!("{}   {}", tr(en, ru, title), pretty(val))).text_color(TEXT_PRI).text_size(12.);
                    let range = if passes {
                        1.0..=10.0
                    } else if key == "nr_skin" {
                        -5.0..=100.0
                    } else {
                        0.0..=100.0
                    };
                    if ui.slider(&mut val, range).step(if passes { 1. } else { 5. }).w(280).changed() {
                        cfg.ini_values.insert(key.into(), pretty(val).to_lowercase());
                        *dirty = true
                    }
                });
            }
            ui.row().w_fill().gap(8).items_center().children(|ui| {
                if pill_chip(ui, tr(en, "Сбросить настройки", "Reset tuning"), false) {
                    for (key, v) in [
                        ("nr_intensity", "100%"),
                        ("nr_structure", "100%"),
                        ("nr_tone", "0%"),
                        ("nr_skin", "auto"),
                        ("nr_color_tone", "100%"),
                        ("nr_passes", "1"),
                        ("neural_rendering_scale", "50%"),
                    ] {
                        cfg.ini_values.insert(key.into(), v.into());
                    }
                    *dirty = true
                }
                label(
                    ui,
                    tr(en, "Каждый проход требует времени GPU и памяти.", "Each extra pass costs GPU time and memory."),
                    TEXT_SEC,
                );
            });
        }
    });
    ui.column().w_fill().p(13).gap(7).bg(BG_CARD).rounded(12).children(|ui| {
        ui.row().w_fill().items_center().justify_between().children(|ui| {
            ui.text(tr(en, "Сравнение в игре", "In-game comparison")).font_bold().text_color(TEXT_PRI).text_size(14.);
            if free && usable && primary(ui, tr(en, "Запустить замер", "Run benchmark")) {
                if cfg.selected_game().is_some() {
                    cfg.frame_table = Some(fresh("frames", "csv"));
                    st.previous = st.bench.take();
                    *launch = true;
                } else {
                    st.status = tr(en, "Сначала выберите игру.", "Select a game first.").into()
                }
            }
        });
        if st.bench.is_some() || st.previous.is_some() {
            if let (Some(latest), Some(prev)) = (&st.bench, &st.previous)
                && latest.knows_nr
                && prev.knows_nr
                && latest.official == 0
                && prev.official == 0
                && (latest.direct > 0) != (prev.direct > 0)
                && latest.seconds >= 10.
                && prev.seconds >= 10.
                && latest.fps > 0.
                && prev.fps > 0.
            {
                let (on, off) = if latest.direct > 0 { (latest, prev) } else { (prev, latest) };
                label(
                    ui,
                    format!(
                        "{}    {:+.1} FPS    {:+.2} ms    {:+} MiB",
                        tr(en, "С openNR", "With openNR"),
                        on.fps - off.fps,
                        1000. / on.fps - 1000. / off.fps,
                        i128::from(on.vram_median) - i128::from(off.vram_median)
                    ),
                    TEXT_PRI,
                );
            }
            for (name, b) in [(tr(en, "Последний", "Latest"), st.bench.as_ref()), (tr(en, "Ранее", "Previous"), st.previous.as_ref())]
            {
                if let Some(b) = b {
                    let backend = if !b.knows_nr {
                        "—"
                    } else if b.direct > 0 {
                        "openNR"
                    } else if b.official > 0 {
                        "NGX"
                    } else {
                        tr(en, "Выкл.", "Off")
                    };
                    label(
                        ui,
                        format!(
                            "{name}   ·   {backend}   ·   {:.1} FPS    {:.2} ms    P95 {:.1} ms    {} MiB    {:.0} s",
                            b.fps,
                            1000. / b.fps,
                            b.p95,
                            b.vram_median,
                            b.seconds
                        ),
                        ACCENT_SOFT,
                    );
                    if b.direct > 0 {
                        label(ui, format!("openNR     {} / {} {}", b.direct, b.frames, tr(en, "кадров", "frames")), TEXT_SEC)
                    }
                }
            }
        } else {
            label(
                ui,
                tr(
                    en,
                    "Повторите одинаковый маршрут с эффектом и без него. Учитываются первые 150 секунд игры.",
                    "Run the same route with the effect on and off. Counts the first 150 seconds of gameplay.",
                ),
                TEXT_SEC,
            );
            label(
                ui,
                tr(en, "Сравнение покажет FPS, время кадра, P95 и видеопамять.", "Compare FPS, frame time, P95 and VRAM usage."),
                TEXT_MUTED,
            );
        }
    });
    ui.row().w_fill().items_center().gap(8).children(|ui| {
        for (id, ok) in [("nr", signed), ("open_nr", compat)] {
            let c = get(id);
            let state = if ok { tr(en, "проверен", "verified") } else { tr(en, "нет проверки", "unverified") };
            if pill_chip(ui, &format!("{}   {}   ·   {state}", c.name, c.version), false) {
                st.mode = 0;
                st.detail = id.into();
                st.library_filter = 0;
                st.query.clear();
                st.confirm = "focus".into();
                st.reset_scroll = true;
            }
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direct_needs_opt_in_and_matching_verified_files_and_gpu() {
        let mut st = State::new();
        st.cards =
            vec![Card { vendor: 0x10de, name: "NVIDIA GeForce RTX 3060".into(), driver: "610.88".into(), ..Default::default() }];
        st.rows = manifest().iter().map(|_| Row { present: true, ..Default::default() }).collect();
        let mut cfg =
            LauncherConfig { native_renderer: true, upscaler: "dlss".into(), dlss_path: "sdk/dlss".into(), ..Default::default() };
        assert!(!st.direct_active(&cfg));
        let key = st.direct_key().unwrap();
        choose_neural(&mut cfg, true, Some(key));
        assert!(st.direct_active(&cfg));
        cfg.mfg_unlocker = true;
        assert!(!st.direct_active(&cfg));
        cfg.mfg_unlocker = false;
        st.cards[0].driver = "610.90".into();
        assert!(!st.direct_active(&cfg));
        st.cards[0].driver = "610.88".into();
        let i = manifest().iter().position(|c| c.id == "open_nr").unwrap();
        st.rows[i].bad.push("nvngx_dlssnr.dll".into());
        assert!(!st.direct_active(&cfg));
        st.rows[i].bad.clear();
        assert!(st.direct_active(&cfg));
        choose_neural(&mut cfg, true, None);
        assert!(!st.direct_active(&cfg));
        choose_neural(&mut cfg, false, None);
        assert!(cfg.open_nr_binding.is_none() && cfg.ini_values["neural_rendering"] == "off");
    }
    #[test]
    fn fsr_reports_only_created_contexts() {
        assert!(last_fsr("FSR: ready (versions: 4.1.2, 3.1.6)").is_none());
        let a = "FSR: made for at most [1072, 608] to [1600, 900], marks 0x29: 3.1.6";
        assert_eq!(last_fsr(a).as_deref(), Some("3.1.6"));
        let both = format!("{a}\n{FG_CREATED}display: 4.0.2");
        assert_eq!(last_fsr(&both).as_deref(), Some("3.1.6"));
        assert_eq!(fsr_provider(&both, FG_CREATED).as_deref(), Some("4.0.2"));
        assert!(fsr_provider(a, FG_CREATED).is_none());
        assert_eq!(
            last_fsr(&format!("{a}\nFSR: made for at most [1080, 720] to [1920, 1080], marks 1: 4.1.2")).as_deref(),
            Some("4.1.2")
        );
        assert!(last_fsr("FSR: made for at most x: invalid").is_none());
    }
    #[test]
    fn comparison_survives_restart_on_the_same_driver() {
        let mut st = State::new();
        st.cards = vec![Card { name: "RTX".into(), driver: "1.2".into(), ..Default::default() }];
        let cfg = LauncherConfig {
            component_runs: Some(gpu::SavedRuns {
                gpu: "RTX".into(),
                driver: "1.2".into(),
                current: Bench { direct: 100, ..Default::default() },
                previous: Some(Bench::default()),
            }),
            ..Default::default()
        };
        let cfg: LauncherConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        st.restore_runs(&cfg);
        assert_eq!(st.bench.as_ref().unwrap().direct, 100);
        assert!(st.previous.is_some());
        st.cards[0].driver = "1.3".into();
        st.restore_runs(&cfg);
        assert!(st.bench.is_none() && st.previous.is_none());
    }
    #[test]
    fn last_ngx_check_requires_the_same_card_driver_and_model() {
        let mut st = State::new();
        st.cards = vec![Card { name: "RTX".into(), driver: "610.88".into(), ..Default::default() }];
        st.rows = manifest().iter().map(|c| Row { present: c.id == "nr", ..Default::default() }).collect();
        let mut cfg = LauncherConfig {
            last_ngx: Some(["RTX".into(), "610.88".into(), get("nr").files[0].sha256.clone().unwrap(), "refused".into()]),
            ..Default::default()
        };
        st.restore_ngx(&cfg);
        assert_eq!(st.ngx, "refused");
        assert!(ngx_status(&st, true).contains("refused"));
        st.cards[0].driver = "changed".into();
        st.restore_ngx(&cfg);
        assert!(st.ngx.is_empty());
        st.cards[0].driver = "610.88".into();
        cfg.last_ngx.as_mut().unwrap()[2].clear();
        st.restore_ngx(&cfg);
        assert!(st.ngx.is_empty());
        assert!(!valid_ngx("driver C:/Users/"));
        assert!(valid_ngx("driver 611.11"));
    }
}
