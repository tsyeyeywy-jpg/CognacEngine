//! Clicks, focus, editing, scroll limits and list virtualization.

use crate::common::{Driver, rect_center};
use cpui::{App, Context, Edges, Key, Offscreen, Place, Rect, Style, TableColumn, Theme, Ui};

fn renderer() -> Offscreen {
    Offscreen::new(600.0, 400.0, 1.0).unwrap()
}

#[derive(Default)]
struct Form {
    clicks: u32,
    name: String,
    submitted: u32,
    button: Rect,
    input: Rect,
}

impl App for Form {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20.0).gap(10.0).w_fill()).children(|ui| {
            let r = ui.button("按钮").response();
            self.button = r.rect();
            self.clicks += u32::from(r.clicked());
            let r = ui.text_input(&mut self.name).placeholder("名字").response();
            self.input = r.rect();
            self.submitted += u32::from(r.submitted());
        });
    }
}

fn click(
    ctx: &mut Context,
    r: &mut Offscreen,
    app: &mut impl App,
    at: (f32, f32),
    release: (f32, f32),
) {
    ctx.input.pointer = Some(at);
    ctx.input.pressed = true;
    ctx.frame(r, app);
    ctx.input.pointer = Some(release);
    ctx.input.released = true;
    ctx.frame(r, app);
}

#[test]
fn click_counts_once_and_needs_release_on_target() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = rect_center(app.button);
    click(&mut ctx, &mut r, &mut app, at, at);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 1);

    click(&mut ctx, &mut r, &mut app, at, (590.0, 390.0));
    assert_eq!(app.clicks, 1);
}

#[test]
fn input_takes_focus_and_edits_by_grapheme() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = rect_center(app.input);
    click(&mut ctx, &mut r, &mut app, at, at);

    ctx.input.text.push_str("ab👍🏽c");
    let out = ctx.frame(&mut r, &mut app);
    assert!(out.ime, "ime is enabled while focused");
    assert!(out.ime_area.is_some());
    assert_eq!(app.name, "ab👍🏽c");

    // Backspace deletes a whole grapheme cluster.
    ctx.input.keys.extend([Key::Left, Key::Backspace]);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.name, "abc");
    ctx.input.text.push('中');
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.name, "ab中c");

    ctx.input.keys.push(Key::Enter);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.submitted, 1);

    ctx.input.keys.push(Key::Escape);
    ctx.frame(&mut r, &mut app);
    assert!(!ctx.frame(&mut r, &mut app).ime, "escape releases focus");
}

#[test]
fn clicking_elsewhere_drops_focus() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = rect_center(app.input);
    click(&mut ctx, &mut r, &mut app, at, at);
    assert!(ctx.frame(&mut r, &mut app).ime);
    click(&mut ctx, &mut r, &mut app, (590.0, 390.0), (590.0, 390.0));
    assert!(!ctx.frame(&mut r, &mut app).ime);
    ctx.input.text.push('x');
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.name, "", "typing is ignored without focus");
}

/// A touch tap presses and releases in one frame, then the finger leaves.
fn tap(ctx: &mut Context, r: &mut Offscreen, app: &mut impl App, at: (f32, f32)) -> bool {
    ctx.input.pointer = Some(at);
    (ctx.input.pressed, ctx.input.released) = (true, true);
    ctx.frame(r, app);
    ctx.input.pointer = None;
    ctx.frame(r, app).ime
}

#[test]
fn tapping_elsewhere_drops_focus() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = rect_center(app.input);
    assert!(tap(&mut ctx, &mut r, &mut app, at));
    assert!(!tap(&mut ctx, &mut r, &mut app, (590.0, 390.0)));
}

struct Rows {
    count: usize,
    built: Vec<usize>,
}

impl App for Rows {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        let built = &mut self.built;
        ui.list(self.count)
            .row_height(20.0)
            .style(Style::column().fill())
            .show(|ui, i| {
                built.push(i);
                ui.text(format_args!("第 {i} 行"));
            });
    }
}

#[test]
fn virtual_list_builds_only_visible_rows_and_clamps_scroll() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Rows {
        count: 100_000,
        built: Vec::new(),
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    // 20 rows fit; one more is partly visible.
    assert_eq!(app.built.first(), Some(&0));
    assert!(app.built.len() <= 22, "built {} rows", app.built.len());

    ctx.input.pointer = Some((100.0, 100.0));
    ctx.input.scroll = 20.0 * 50_000.0;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.first(), Some(&50_000));

    ctx.input.scroll = 1.0e9;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.last(), Some(&99_999));
    assert!(app.built.len() <= 22);

    ctx.input.scroll = -1.0e9;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.first(), Some(&0));
}

/// A list of buttons that scrolls to `jump` when set, every pass while `keep` is.
struct Jump {
    built: Vec<usize>,
    jump: Option<usize>,
    keep: bool,
}

impl App for Jump {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        self.built.clear();
        let built = &mut self.built;
        let list = ui.list(100_000).row_height(32.0).style(Style::column().fill()).show(|ui, i| {
            built.push(i);
            ui.button(format_args!("Row {i}"));
        });
        if let Some(row) = self.jump {
            ui.scroll_to_row(&list, row);
            self.jump = self.jump.filter(|_| self.keep);
        }
    }
}

/// The vertical extent of the button labelled `label`, if it was built.
fn extent(ctx: &mut Context, label: &str) -> Option<(f64, f64)> {
    let tree = ctx.accessibility();
    let (_, node) = tree.nodes.iter().find(|(_, n)| n.label() == Some(label))?;
    node.bounds().map(|b| (b.y0, b.y1))
}

#[test]
fn scroll_to_row_shows_a_far_row_and_builds_only_rows_near_it() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Jump {
        built: Vec::new(),
        jump: None,
        keep: false,
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);

    // Below the view: the row ends at the bottom, in the same frame.
    app.jump = Some(90_000);
    ctx.frame(&mut r, &mut app);
    assert!(app.built.contains(&90_000), "built {:?}", app.built);
    assert!(app.built.len() <= 15, "built {} rows", app.built.len());
    let (top, bottom) = extent(&mut ctx, "Row 90000").unwrap();
    assert!(
        top >= 0.0 && (bottom - 400.0).abs() < 0.5,
        "{top}..{bottom}"
    );

    // Already in view: nothing moves. Kept in view every pass, the window idles.
    let first = app.built[0];
    (app.jump, app.keep) = (Some(89_995), true);
    ctx.frame(&mut r, &mut app);
    assert!(!ctx.frame(&mut r, &mut app).repaint);
    assert_eq!(app.built[0], first);
    (app.jump, app.keep) = (None, false);

    // Above the view: the row starts at the top.
    app.jump = Some(10);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.first(), Some(&10));
    assert_eq!(extent(&mut ctx, "Row 10").map(|e| e.0), Some(0.0));

    // Past the end: the last row.
    app.jump = Some(usize::MAX);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.built.last(), Some(&99_999));
    let (_, bottom) = extent(&mut ctx, "Row 99999").unwrap();
    assert!((bottom - 400.0).abs() < 0.5, "{bottom}");
}

#[test]
fn a_row_taller_than_the_view_shows_its_top_when_revealed() {
    /// Rows 32 high in a view less than that, as a table with a row selected or a list scrolled
    /// to a row.
    struct Tall {
        table: bool,
        row: Option<usize>,
    }
    impl App for Tall {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.table {
                let columns = [TableColumn::new("Name")];
                let table = ui.table(&columns, 5).row_height(32).h(56);
                table.selected(&mut self.row).show(|row, i| {
                    row.text(format_args!("Row {i}"));
                });
            } else {
                let list = ui.list(5).row_height(32).h(24).show(|ui, i| {
                    ui.text(format_args!("Row {i}"));
                });
                if let Some(row) = self.row.take() {
                    ui.scroll_to_row(&list, row);
                }
            }
        }
    }
    for table in [true, false] {
        let mut d = Driver::new(Tall { table, row: None });
        let top = |d: &Driver<Tall>, label: &str| {
            (d.nodes().into_iter())
                .find(|(_, n)| n.label() == Some(label) || n.value() == Some(label))
                .and_then(|(_, n)| n.bounds())
                .map(|b| b.y0)
        };
        let start = top(&d, "Row 0").unwrap();
        d.app.row = Some(2);
        d.frame();
        d.frame();
        assert_eq!(top(&d, "Row 2"), Some(start), "table: {table}");
    }
}
#[test]
fn scroll_into_view_shows_a_widget_without_focusing_it() {
    struct Items {
        reveal: Option<usize>,
    }
    impl App for Items {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.scroll().w_fill().h(100).children(|ui| {
                for n in 0..20 {
                    let item = ui.button(format_args!("Item {n}")).response();
                    if self.reveal == Some(n) {
                        ui.scroll_into_view(&item);
                    }
                }
            });
            self.reveal = None;
        }
    }
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Items { reveal: None };
    ctx.frame(&mut r, &mut app);
    let (top, _) = extent(&mut ctx, "Item 15").unwrap();
    assert!(top > 100.0, "starts below the area: {top}");

    app.reveal = Some(15);
    ctx.frame(&mut r, &mut app);
    let (top, bottom) = extent(&mut ctx, "Item 15").unwrap();
    assert!(top >= 0.0 && bottom <= 100.0, "{top}..{bottom}");
    let tree = ctx.accessibility();
    let item = tree.nodes.iter().find(|(_, n)| n.label() == Some("Item 15")).unwrap();
    assert_ne!(item.0, tree.focus, "the item is not focused");
}

/// Drags the list `step` per 16 ms frame for `steps` frames, then releases.
struct Flick {
    r: Offscreen,
    ctx: Context,
    app: Rows,
    start: std::time::Instant,
    ms: u64,
}

impl Flick {
    fn new() -> Flick {
        let mut f = Flick {
            r: renderer(),
            ctx: Context::new(Theme::light()),
            app: Rows {
                count: 1000,
                built: Vec::new(),
            },
            start: std::time::Instant::now(),
            ms: 0,
        };
        f.frame();
        f.frame();
        f.ctx.input.pointer = Some((100.0, 100.0));
        f
    }

    /// Draws a frame; returns whether more are needed.
    fn frame(&mut self) -> bool {
        self.ms += 16;
        self.ctx.input.time = Some(self.start + std::time::Duration::from_millis(self.ms));
        self.ctx.frame(&mut self.r, &mut self.app).repaint
    }

    fn flick(&mut self, step: f32, steps: usize) {
        self.ctx.input.down = true;
        for _ in 0..steps {
            (self.ctx.input.scroll, self.ctx.input.touch_scroll) = (step, true);
            self.frame();
        }
        (self.ctx.input.released, self.ctx.input.down) = (true, false);
    }

    fn first_row(&self) -> usize {
        self.app.built[0]
    }
}

#[test]
fn flick_keeps_scrolling_then_stops() {
    let mut f = Flick::new();
    f.flick(16.0, 10);
    assert!(f.frame());
    let released_at = f.first_row();
    let mut frames = 0;
    while f.frame() {
        frames += 1;
        assert!(frames < 300, "the fling never stopped");
    }
    f.frame();
    // Released at about 1000 px/s after 160 px, it glides about 475 px more (20 px rows).
    assert!(released_at < 10, "{released_at}");
    assert!((25..40).contains(&f.first_row()), "{}", f.first_row());
}

#[test]
fn touching_again_catches_the_fling() {
    let mut f = Flick::new();
    f.flick(16.0, 10);
    for _ in 0..5 {
        f.frame();
    }
    f.ctx.input.pressed = true;
    assert!(!f.frame(), "no fling after a press");
    let caught_at = f.first_row();
    f.frame();
    assert_eq!(f.first_row(), caught_at);
}

#[test]
fn wheel_notches_glide_and_a_press_stops_them_where_they_are() {
    let mut f = Flick::new();
    let notches = |f: &mut Flick, count: f32| {
        (f.ctx.input.scroll, f.ctx.input.scroll_notches) = (count * 40.0, true);
        f.frame()
    };
    let settle = |f: &mut Flick| {
        let mut frames = 0;
        while f.frame() {
            frames += 1;
            assert!(frames < 120, "the glide never stopped");
        }
    };
    // Five notches of 40 px over 20 px rows: part of the way at once, then all of it.
    assert!(notches(&mut f, 5.0), "frames follow");
    assert!((1..10).contains(&f.first_row()), "{}", f.first_row());
    settle(&mut f);
    assert_eq!(f.first_row(), 10);
    // Notches the same way while gliding add up.
    notches(&mut f, 5.0);
    notches(&mut f, 5.0);
    settle(&mut f);
    assert_eq!(f.first_row(), 30);
    // A press stops the glide where it is.
    notches(&mut f, 5.0);
    f.ctx.input.pressed = true;
    f.frame();
    let pressed_at = f.first_row();
    f.ctx.input.released = true;
    settle(&mut f);
    assert!(
        pressed_at < 40 && f.first_row() == pressed_at,
        "{pressed_at}"
    );
    // With motion off, a notch scrolls at once.
    f.ctx.set_theme(Theme {
        motion: 0.0,
        ..Theme::light()
    });
    let before = f.first_row();
    notches(&mut f, 5.0);
    assert_eq!(f.first_row(), before + 10);
}

#[test]
fn fling_stops_at_the_edge() {
    let mut f = Flick::new();
    f.flick(-16.0, 10);
    f.frame();
    assert!(!f.frame(), "nothing to fling past the top");
    assert_eq!(f.first_row(), 0);
}

/// A page with a scroll area in it, as offsets (page, inner) after the last layout.
#[derive(Default)]
struct Nested {
    offsets: (f32, f32),
}

impl App for Nested {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut inner = None;
        let (_, page) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
            let area = ui.scroll().w_fill().h(100).children_with_response(|ui| {
                for i in 0..20 {
                    ui.text(format_args!("Inner {i}"));
                }
            });
            inner = Some(area.1);
            for i in 0..30 {
                ui.text(format_args!("Page {i}"));
            }
        });
        self.offsets = (ui.scroll_offset(&page), ui.scroll_offset(&inner.unwrap()));
    }
}

#[test]
fn a_gesture_keeps_to_its_area_and_the_next_one_at_its_edge_moves_the_area_around() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Nested::default());
    let start = std::time::Instant::now();
    let mut at = |ms: u64, scroll: f32, touch: bool, app: &mut Nested| {
        ctx.input.time = Some(start + std::time::Duration::from_millis(ms));
        ctx.input.pointer = Some((50.0, 30.0));
        (ctx.input.scroll, ctx.input.touch_scroll, ctx.input.down) = (scroll, touch, touch);
        // The finger lifts in the frame after it moved, and later touches the trackpad again.
        ctx.input.released = !touch && ms == 64;
        ctx.input.scroll_began = ms == 864;
        ctx.frame(&mut r, app);
        app.offsets
    };
    at(0, 0.0, false, &mut app);
    // A drag past the inner area's end stops there, and its fling does not carry on outside.
    for ms in [16, 32, 48] {
        at(ms, 150.0, true, &mut app);
    }
    at(64, 0.0, false, &mut app);
    let (page, inner) = at(400, 0.0, false, &mut app);
    assert!(page == 0.0 && inner > 200.0, "{page} {inner}");
    // After a pause, a new gesture moves the page, and keeps to it even back past where it
    // started.
    at(800, 50.0, false, &mut app);
    assert_eq!(at(816, 0.0, false, &mut app), (50.0, inner));
    at(832, -400.0, false, &mut app);
    assert_eq!(at(848, 0.0, false, &mut app), (0.0, inner));
    // A finger touching the trackpad starts the next one at once, in the innermost area with
    // room again.
    at(864, -50.0, false, &mut app);
    assert_eq!(at(880, 0.0, false, &mut app), (0.0, inner - 50.0));
}

/// A sheet larger than its area both ways, as offsets (across, down) after the last layout.
#[derive(Default)]
struct Sheet {
    offsets: (f32, f32),
}

impl App for Sheet {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let (_, sheet) = ui.scroll().both_axes().w(200).h(100).children_with_response(|ui| {
            for row in 0..30 {
                ui.row().children(|ui| {
                    for column in 0..10 {
                        ui.text(format_args!("{row}:{column}")).w(60);
                    }
                });
            }
        });
        self.offsets = (ui.scroll_offset_x(&sheet), ui.scroll_offset(&sheet));
    }
}

#[test]
fn an_area_scrolling_both_ways_moves_and_flings_diagonally() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Sheet::default());
    let start = std::time::Instant::now();
    let mut at = |ms: u64, (dx, dy): (f32, f32), touch: bool, app: &mut Sheet| {
        ctx.input.time = Some(start + std::time::Duration::from_millis(ms));
        ctx.input.pointer = Some((100.0, 50.0));
        (ctx.input.scroll_x, ctx.input.scroll) = (dx, dy);
        (ctx.input.touch_scroll, ctx.input.down) = (touch, touch);
        ctx.input.released = !touch && ms == 112;
        ctx.frame(&mut r, app);
        app.offsets
    };
    at(0, (0.0, 0.0), false, &mut app);
    at(16, (40.0, 30.0), false, &mut app);
    assert_eq!(at(32, (0.0, 0.0), false, &mut app), (40.0, 30.0));
    // A finger moves it both ways at once, and it glides on both ways after the lift.
    for ms in [48, 64, 80, 96] {
        at(ms, (8.0, 6.0), true, &mut app);
    }
    let lifted = at(112, (0.0, 0.0), false, &mut app);
    let (x, y) = at(200, (0.0, 0.0), false, &mut app);
    assert!(
        lifted.0 >= 72.0 && x > lifted.0 && y > lifted.1,
        "{lifted:?} {x} {y}"
    );
}

/// A page that scrolls, with a canvas taking pinches at its top left.
#[derive(Default)]
struct Zoomable {
    pinch: Option<cpui::Pinch>,
    page: f32,
}

impl App for Zoomable {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        let mut canvas = None;
        let (_, page) = ui.scroll().w_fill().h(200).children_with_response(|ui| {
            canvas = Some(ui.canvas(100, 100).paint(|_| {}));
            for i in 0..30 {
                ui.text(format_args!("Line {i}"));
            }
        });
        self.pinch = ui.pinch_on(&canvas.unwrap());
        self.page = ui.scroll_offset(&page);
    }
}

#[test]
fn command_with_the_wheel_pinches_a_widget_taking_pinches_and_scrolls_elsewhere() {
    let (mut r, mut ctx, mut app) = (
        renderer(),
        Context::new(Theme::light()),
        Zoomable::default(),
    );
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let mut wheel = |at: (f32, f32), scroll: f32, app: &mut Zoomable| {
        (ctx.input.pointer, ctx.input.command, ctx.input.scroll) = (Some(at), true, scroll);
        ctx.frame(&mut r, app);
    };
    // Down over the canvas zooms out about the pointer, from the canvas's top left, and does not
    // scroll.
    wheel((50.0, 40.0), 40.0, &mut app);
    let pinch = app.pinch.unwrap();
    assert!(
        (pinch.factor - (-0.2f32).exp()).abs() < 1e-5,
        "{}",
        pinch.factor
    );
    assert_eq!((pinch.center, app.page), ((50.0, 40.0), 0.0));
    // Away from it, the page scrolls.
    wheel((300.0, 40.0), 40.0, &mut app);
    assert_eq!((app.pinch, app.page), (None, 40.0));
}

#[derive(Default)]
struct Layers {
    menu_open: bool,
    scrim: bool,
    menu_clicks: u32,
    base_clicks: u32,
    menu: Rect,
}

impl App for Layers {
    fn ui(&mut self, ui: &mut Ui<'_>) {
        ui.container(Style::column().p(20.0).w_fill()).children(|ui| {
            let anchor = Rect::new(20.0, 20.0, 100.0, 30.0);
            if self.menu_open {
                ui.overlay(Place::Below(anchor)).style(Style::column()).children(|ui| {
                    let r = ui.button("浮层按钮").response();
                    self.menu = r.rect();
                    self.menu_clicks += u32::from(r.clicked());
                });
            }
            // The overlay is above, though the button below is declared later.
            ui.container(Style::column().padding(Edges::xy(0.0, 34.0))).children(|ui| {
                self.base_clicks += u32::from(ui.button("底层按钮").clicked());
            });
            if self.scrim {
                ui.overlay(Place::Fill).style(Style::default()).children(|_| {});
            }
        });
    }
}

#[test]
fn overlays_receive_the_pointer_before_the_base_layer() {
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Layers {
        menu_open: true,
        ..Layers::default()
    };
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let at = rect_center(app.menu);
    click(&mut ctx, &mut r, &mut app, at, at);
    assert_eq!((app.menu_clicks, app.base_clicks), (1, 0));

    // An empty full-window overlay blocks everything below, like a dialog scrim.
    app.scrim = true;
    ctx.frame(&mut r, &mut app);
    click(&mut ctx, &mut r, &mut app, at, at);
    assert_eq!((app.menu_clicks, app.base_clicks), (1, 0));
}

#[test]
fn a_release_and_the_next_press_in_one_frame_count_as_two_clicks() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    let at = rect_center(app.button);
    ctx.input.pointer = Some(at);
    (ctx.input.pressed, ctx.input.down) = (true, true);
    ctx.frame(&mut r, &mut app);
    (ctx.input.released, ctx.input.pressed, ctx.input.down) = (true, true, true);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 1);
    (ctx.input.released, ctx.input.down) = (true, false);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 2);
}

#[test]
fn a_press_and_release_in_one_frame_is_one_click() {
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Form::default());
    ctx.frame(&mut r, &mut app);
    ctx.input.pointer = Some(rect_center(app.button));
    (ctx.input.pressed, ctx.input.released) = (true, true);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.clicks, 1);
}

#[test]
fn focusing_the_focused_widget_every_frame_lets_the_window_idle() {
    #[derive(Default)]
    struct Palette {
        query: String,
        passes: u32,
    }
    impl App for Palette {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.passes += 1;
            let search = ui.text_input(&mut self.query).response();
            ui.focus(&search);
        }
    }
    // Focus ring motion would request redraws itself.
    let theme = Theme {
        motion: 0.0,
        ..Theme::light()
    };
    let (mut r, mut ctx, mut app) = (renderer(), Context::new(theme), Palette::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let before = app.passes;
    let output = ctx.frame(&mut r, &mut app);
    assert_eq!(app.passes, before + 1, "an idle frame builds once");
    assert!(!output.repaint);
}

/// A later area with the same id starts at the top.
#[test]
fn a_scroll_area_that_disappears_forgets_its_offset() {
    struct Pages {
        shown: bool,
        first: Rect,
    }
    impl App for Pages {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            if self.shown {
                ui.scroll().h(100).children(|ui| {
                    for i in 0..40 {
                        let r = ui.button(format_args!("第 {i} 项")).response();
                        if i == 0 {
                            self.first = r.rect();
                        }
                    }
                });
            }
        }
    }
    let (mut r, mut ctx) = (renderer(), Context::new(Theme::light()));
    let mut app = Pages {
        shown: true,
        first: Rect::default(),
    };
    ctx.frame(&mut r, &mut app);
    let top = app.first.y;
    ctx.input.pointer = Some((20.0, 50.0));
    ctx.input.scroll = 300.0;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert!(app.first.y < top, "has scrolled");
    app.shown = false;
    ctx.frame(&mut r, &mut app);
    app.shown = true;
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    assert_eq!(app.first.y, top, "starts from the top when it reappears");
}

#[test]
fn scrolling_a_page_with_a_nested_scroll_area_builds_once_per_frame() {
    #[derive(Default)]
    struct Page {
        passes: u32,
        inner_y: f32,
    }
    impl App for Page {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.passes += 1;
            ui.scroll().fill().children(|ui| {
                ui.column().w_fill().gap(12).children(|ui| {
                    ui.scroll().w_fill().h(120).children(|ui| {
                        self.inner_y = ui.button("Inner").response().rect().y;
                        for i in 0..20 {
                            ui.text(format_args!("Inner {i}"));
                        }
                    });
                    for i in 0..30 {
                        ui.text(format_args!("Row {i}"));
                    }
                });
            });
        }
    }

    let (mut r, mut ctx, mut app) = (renderer(), Context::new(Theme::light()), Page::default());
    ctx.frame(&mut r, &mut app);
    ctx.frame(&mut r, &mut app);
    let top = app.inner_y;
    // Moving the inner area is no layout change.
    for step in 0..3 {
        let passes = app.passes;
        (ctx.input.pointer, ctx.input.scroll) = (Some((20.0, 300.0)), 25.0);
        ctx.frame(&mut r, &mut app);
        assert_eq!(app.passes, passes + 1, "step {step}");
    }
    assert!(app.inner_y < top, "the page scrolled");
}
