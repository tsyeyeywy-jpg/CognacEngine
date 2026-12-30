use crate::config::{ControlsConfig, default_keybinds};
use cpui::{Color, FillRule, Font, LineCap, LineJoin, Path, Rect, Sizing, StrokeStyle, Ui};
use std::time::Duration;

// Unslopped Graphite + Calibrated Signal Emerald Tokens
const C_APP: Color = Color::hex(0x141313);
const C_CARD: Color = Color::hex(0x1E1B19);
const C_WELL: Color = Color::hex(0x171513);
const C_RAISED: Color = Color::hex(0x2D2723);
const C_RAISED_HI: Color = Color::hex(0x37302B);
const C_LINE: Color = Color::hex(0x37302A);
const C_LINE_SUB: Color = Color::hex(0x2D2823);
const C_LINE_HI: Color = Color::hex(0x514238);
const C_TEXT_PRI: Color = Color::hex(0xFCF5EA);
const C_TEXT_SEC: Color = Color::hex(0xC3B7A9);
const C_TEXT_MUT: Color = Color::hex(0x9C9084);
const C_DIM_TEXT: Color = Color::hex(0x4E4E56);
const C_ACCENT: Color = Color::hex(0xFFB454);
const C_ACCENT_BG: Color = Color::hex(0x372819);
const C_ACCENT_LN: Color = Color::hex(0x87552A);
const C_BTN_PRI: Color = Color::hex(0xFCF5EA);
const C_BTN_TEXT: Color = Color::hex(0x100E0D);
const C_CLEAR: Color = Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BindCat {
    All,
    Sticks,
    DPad,
    Face,
    Shoulders,
}

impl BindCat {
    pub const LIST_TABS: &'static [(BindCat, &'static str)] = &[
        (BindCat::All, "All"),
        (BindCat::Sticks, "Sticks"),
        (BindCat::DPad, "D-Pad"),
        (BindCat::Face, "Face"),
        (BindCat::Shoulders, "Bump"),
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadMode {
    OnFoot,
    Driving,
    Boating,
    Flying,
    Menus,
}

impl PadMode {
    pub const ALL: &'static [(PadMode, &'static str)] = &[
        (PadMode::OnFoot, "On foot"),
        (PadMode::Driving, "Driving"),
        (PadMode::Boating, "Boating"),
        (PadMode::Flying, "Flying"),
        (PadMode::Menus, "Menus"),
    ];

    pub fn title(self) -> &'static str {
        match self {
            PadMode::OnFoot => "On foot",
            PadMode::Driving => "Driving",
            PadMode::Boating => "Boating",
            PadMode::Flying => "Flying",
            PadMode::Menus => "Menus",
        }
    }
}

/// All 24 individually configurable controller inputs (zero grouping!).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PadCtrl {
    Lt,
    Lb,
    Rt,
    Rb,
    View,
    Menu,
    Y,
    X,
    B,
    A,
    DPadUp,
    DPadDown,
    DPadLeft,
    DPadRight,
    LsUp,
    LsDown,
    LsLeft,
    LsRight,
    LsClick,
    RsUp,
    RsDown,
    RsLeft,
    RsRight,
    RsClick,
}

impl PadCtrl {
    pub const ALL: &'static [PadCtrl] = &[
        PadCtrl::LsUp,
        PadCtrl::LsDown,
        PadCtrl::LsLeft,
        PadCtrl::LsRight,
        PadCtrl::LsClick,
        PadCtrl::DPadUp,
        PadCtrl::DPadDown,
        PadCtrl::DPadLeft,
        PadCtrl::DPadRight,
        PadCtrl::A,
        PadCtrl::X,
        PadCtrl::B,
        PadCtrl::Y,
        PadCtrl::Lb,
        PadCtrl::Rb,
        PadCtrl::Lt,
        PadCtrl::Rt,
        PadCtrl::RsUp,
        PadCtrl::RsDown,
        PadCtrl::RsLeft,
        PadCtrl::RsRight,
        PadCtrl::RsClick,
        PadCtrl::View,
        PadCtrl::Menu,
    ];

    pub fn short(self) -> &'static str {
        match self {
            PadCtrl::Lt => "LT",
            PadCtrl::Lb => "LB",
            PadCtrl::Rt => "RT",
            PadCtrl::Rb => "RB",
            PadCtrl::View => "Back",
            PadCtrl::Menu => "Start",
            PadCtrl::Y => "Y",
            PadCtrl::X => "X",
            PadCtrl::B => "B",
            PadCtrl::A => "A",
            PadCtrl::DPadUp => "D-Up",
            PadCtrl::DPadDown => "D-Dn",
            PadCtrl::DPadLeft => "D-Lt",
            PadCtrl::DPadRight => "D-Rt",
            PadCtrl::LsUp => "LS ↑",
            PadCtrl::LsDown => "LS ↓",
            PadCtrl::LsLeft => "LS ←",
            PadCtrl::LsRight => "LS →",
            PadCtrl::LsClick => "L3",
            PadCtrl::RsUp => "RS ↑",
            PadCtrl::RsDown => "RS ↓",
            PadCtrl::RsLeft => "RS ←",
            PadCtrl::RsRight => "RS →",
            PadCtrl::RsClick => "R3",
        }
    }

    pub fn full_name(self) -> &'static str {
        match self {
            PadCtrl::Lt => "Left Trigger (LT)",
            PadCtrl::Lb => "Left Bumper (LB)",
            PadCtrl::Rt => "Right Trigger (RT)",
            PadCtrl::Rb => "Right Bumper (RB)",
            PadCtrl::View => "Back / View",
            PadCtrl::Menu => "Start / Menu",
            PadCtrl::Y => "Y Button",
            PadCtrl::X => "X Button",
            PadCtrl::B => "B Button",
            PadCtrl::A => "A Button",
            PadCtrl::DPadUp => "D-Pad Up",
            PadCtrl::DPadDown => "D-Pad Down",
            PadCtrl::DPadLeft => "D-Pad Left",
            PadCtrl::DPadRight => "D-Pad Right",
            PadCtrl::LsUp => "Left Stick Up",
            PadCtrl::LsDown => "Left Stick Down",
            PadCtrl::LsLeft => "Left Stick Left",
            PadCtrl::LsRight => "Left Stick Right",
            PadCtrl::LsClick => "Left Stick Click (L3)",
            PadCtrl::RsUp => "Right Stick Up",
            PadCtrl::RsDown => "Right Stick Down",
            PadCtrl::RsLeft => "Right Stick Left",
            PadCtrl::RsRight => "Right Stick Right",
            PadCtrl::RsClick => "Right Stick Click (R3)",
        }
    }

    pub fn category(self) -> BindCat {
        match self {
            PadCtrl::LsUp | PadCtrl::LsDown | PadCtrl::LsLeft | PadCtrl::LsRight | PadCtrl::LsClick
            | PadCtrl::RsUp | PadCtrl::RsDown | PadCtrl::RsLeft | PadCtrl::RsRight | PadCtrl::RsClick => {
                BindCat::Sticks
            }
            PadCtrl::DPadUp | PadCtrl::DPadDown | PadCtrl::DPadLeft | PadCtrl::DPadRight => BindCat::DPad,
            PadCtrl::Y | PadCtrl::X | PadCtrl::B | PadCtrl::A | PadCtrl::View | PadCtrl::Menu => BindCat::Face,
            PadCtrl::Lt | PadCtrl::Lb | PadCtrl::Rt | PadCtrl::Rb => BindCat::Shoulders,
        }
    }

    pub fn family(self) -> Option<SubFamily> {
        match self {
            PadCtrl::DPadUp | PadCtrl::DPadDown | PadCtrl::DPadLeft | PadCtrl::DPadRight => Some(SubFamily::DPad),
            PadCtrl::LsUp | PadCtrl::LsDown | PadCtrl::LsLeft | PadCtrl::LsRight | PadCtrl::LsClick => {
                Some(SubFamily::LeftStick)
            }
            PadCtrl::RsUp | PadCtrl::RsDown | PadCtrl::RsLeft | PadCtrl::RsRight | PadCtrl::RsClick => {
                Some(SubFamily::RightStick)
            }
            PadCtrl::Y | PadCtrl::X | PadCtrl::B | PadCtrl::A => Some(SubFamily::Face),
            PadCtrl::Lt | PadCtrl::Lb | PadCtrl::Rt | PadCtrl::Rb => Some(SubFamily::Shoulders),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubFamily {
    DPad,
    LeftStick,
    RightStick,
    Face,
    Shoulders,
}

impl SubFamily {
    fn label(self) -> &'static str {
        match self {
            SubFamily::DPad => "D-Pad directions",
            SubFamily::LeftStick => "Left stick axes",
            SubFamily::RightStick => "Right stick axes",
            SubFamily::Face => "Face buttons",
            SubFamily::Shoulders => "Triggers & bumpers",
        }
    }

    fn members(self) -> &'static [(PadCtrl, &'static str)] {
        match self {
            SubFamily::DPad => &[
                (PadCtrl::DPadUp, "Up"),
                (PadCtrl::DPadDown, "Down"),
                (PadCtrl::DPadLeft, "Left"),
                (PadCtrl::DPadRight, "Right"),
            ],
            SubFamily::LeftStick => &[
                (PadCtrl::LsUp, "Up"),
                (PadCtrl::LsDown, "Down"),
                (PadCtrl::LsLeft, "Left"),
                (PadCtrl::LsRight, "Right"),
                (PadCtrl::LsClick, "L3"),
            ],
            SubFamily::RightStick => &[
                (PadCtrl::RsUp, "Up"),
                (PadCtrl::RsDown, "Down"),
                (PadCtrl::RsLeft, "Left"),
                (PadCtrl::RsRight, "Right"),
                (PadCtrl::RsClick, "R3"),
            ],
            SubFamily::Face => &[
                (PadCtrl::Y, "Y"),
                (PadCtrl::X, "X"),
                (PadCtrl::B, "B"),
                (PadCtrl::A, "A"),
            ],
            SubFamily::Shoulders => &[
                (PadCtrl::Lt, "LT"),
                (PadCtrl::Lb, "LB"),
                (PadCtrl::Rt, "RT"),
                (PadCtrl::Rb, "RB"),
            ],
        }
    }
}

pub struct ControlsUiState {
    pub list_cat: BindCat,
    pub pad_mode: PadMode,
    pub hovered_ctrl: Option<PadCtrl>,
    pub selected_ctrl: PadCtrl,
    pub search: String,
    pub rebind_key: Option<String>,
    pub rebind_label: String,
    pub rebind_draft: String,
}

impl Default for ControlsUiState {
    fn default() -> Self {
        Self {
            list_cat: BindCat::All,
            pad_mode: PadMode::OnFoot,
            hovered_ctrl: None,
            selected_ctrl: PadCtrl::DPadRight,
            search: String::new(),
            rebind_key: None,
            rebind_label: String::new(),
            rebind_draft: String::new(),
        }
    }
}

struct CtrlBindingInfo {
    action: &'static str,
    bind_key: &'static str,
    pc_key: String,
}

fn ctrl_info(mode: PadMode, ctrl: PadCtrl, c: &ControlsConfig) -> CtrlBindingInfo {
    let get = |k: &str, fallback: &str| -> String {
        c.keybinds
            .get(k)
            .cloned()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| fallback.to_string())
    };
    let (action, bind_key, fallback) = match (mode, ctrl) {
        // Left stick (5 individual inputs)
        (PadMode::Driving, PadCtrl::LsUp) => ("Lean Forward (Bike)", "MoveUp", "W"),
        (PadMode::Boating, PadCtrl::LsUp) => ("Trim Bow Down", "MoveUp", "W"),
        (PadMode::Flying, PadCtrl::LsUp) => ("Pitch Down", "MoveUp", "W"),
        (PadMode::Menus, PadCtrl::LsUp) => ("Navigate Up", "MoveUp", "W"),
        (PadMode::OnFoot, PadCtrl::LsUp) => ("Move Forward", "MoveUp", "W"),

        (PadMode::Driving, PadCtrl::LsDown) => ("Lean Back / Wheelie", "MoveDown", "S"),
        (PadMode::Boating, PadCtrl::LsDown) => ("Trim Bow Up", "MoveDown", "S"),
        (PadMode::Flying, PadCtrl::LsDown) => ("Pitch Up", "MoveDown", "S"),
        (PadMode::Menus, PadCtrl::LsDown) => ("Navigate Down", "MoveDown", "S"),
        (PadMode::OnFoot, PadCtrl::LsDown) => ("Move Backward", "MoveDown", "S"),

        (PadMode::Driving | PadMode::Boating, PadCtrl::LsLeft) => ("Steer Left", "MoveLeft", "A"),
        (PadMode::Flying, PadCtrl::LsLeft) => ("Roll Left", "MoveLeft", "A"),
        (PadMode::Menus, PadCtrl::LsLeft) => ("Navigate Left", "MoveLeft", "A"),
        (PadMode::OnFoot, PadCtrl::LsLeft) => ("Strafe Left", "MoveLeft", "A"),

        (PadMode::Driving | PadMode::Boating, PadCtrl::LsRight) => ("Steer Right", "MoveRight", "D"),
        (PadMode::Flying, PadCtrl::LsRight) => ("Roll Right", "MoveRight", "D"),
        (PadMode::Menus, PadCtrl::LsRight) => ("Navigate Right", "MoveRight", "D"),
        (PadMode::OnFoot, PadCtrl::LsRight) => ("Strafe Right", "MoveRight", "D"),

        (PadMode::Driving, PadCtrl::LsClick) => ("Horn / Siren", "LS", "Ctrl"),
        (PadMode::Boating, PadCtrl::LsClick) => ("Boat Horn", "LS", "Ctrl"),
        (PadMode::Flying, PadCtrl::LsClick) => ("Landing Gear", "LS", "Ctrl"),
        (PadMode::Menus, PadCtrl::LsClick) => ("Reset / Default", "LS", "Ctrl"),
        (PadMode::OnFoot, PadCtrl::LsClick) => ("Crouch / Stealth", "LS", "Ctrl"),

        // Right stick (5 individual inputs)
        (PadMode::Menus, PadCtrl::RsUp) => ("Scroll Up", "LookUp", "Num8, I"),
        (PadMode::Flying, PadCtrl::RsUp) => ("Pitch / Look Up", "LookUp", "Num8, I"),
        (_, PadCtrl::RsUp) => ("Look Up (Mouse / Keys)", "LookUp", "Num8, I"),
        (PadMode::Menus, PadCtrl::RsDown) => ("Scroll Down", "LookDown", "Num5, K"),
        (PadMode::Flying, PadCtrl::RsDown) => ("Pitch / Look Down", "LookDown", "Num5, K"),
        (_, PadCtrl::RsDown) => ("Look Down (Mouse / Keys)", "LookDown", "Num5, K"),
        (PadMode::Menus, PadCtrl::RsLeft) => ("Pan Left", "LookLeft", "Num4, J"),
        (PadMode::Flying, PadCtrl::RsLeft) => ("Roll / Look Left", "LookLeft", "Num4, J"),
        (_, PadCtrl::RsLeft) => ("Look Left (Mouse / Keys)", "LookLeft", "Num4, J"),
        (PadMode::Menus, PadCtrl::RsRight) => ("Pan Right", "LookRight", "Num6, L"),
        (PadMode::Flying, PadCtrl::RsRight) => ("Roll / Look Right", "LookRight", "Num6, L"),
        (_, PadCtrl::RsRight) => ("Look Right (Mouse / Keys)", "LookRight", "Num6, L"),
        (PadMode::Menus, PadCtrl::RsClick) => ("Zoom / Focus", "RS", "C, Mouse3"),
        (PadMode::OnFoot, PadCtrl::RsClick) => ("Look Behind / Zoom", "RS", "C, Mouse3"),
        (_, PadCtrl::RsClick) => ("Look Behind", "RS", "C, Mouse3"),

        // D-Pad (4 individual arms)
        (PadMode::Menus, PadCtrl::DPadUp) => ("Menu Up", "DpadUp", "Up"),
        (_, PadCtrl::DPadUp) => ("Phone / Menu Up", "DpadUp", "Up"),
        (PadMode::Menus, PadCtrl::DPadDown) => ("Menu Down", "DpadDown", "Down, Z"),
        (_, PadCtrl::DPadDown) => ("Minimap / Character", "DpadDown", "Down, Z"),
        (PadMode::Menus, PadCtrl::DPadLeft) => ("Menu Left", "DpadLeft", "Left"),
        (PadMode::OnFoot, PadCtrl::DPadLeft) => ("Quick Slot / Left", "DpadLeft", "Left"),
        (_, PadCtrl::DPadLeft) => ("Radio Wheel", "DpadLeft", "Left"),
        (PadMode::Menus, PadCtrl::DPadRight) => ("Menu Right", "DpadRight", "E, Right"),
        (PadMode::Driving, PadCtrl::DPadRight) => ("Headlights", "Headlights", "H"),
        (PadMode::Flying, PadCtrl::DPadRight) => ("Countermeasures / Context", "DpadRight", "E, Right"),
        (_, PadCtrl::DPadRight) => ("Interact / Context", "DpadRight", "E, Right"),

        // Triggers & Bumpers (Driving/Boating map W/S -> Gas/Brake when KeyboardDriving=1)
        (PadMode::Driving | PadMode::Boating, PadCtrl::Lt) if c.keyboard_driving => {
            ("Brake / Reverse", "MoveDown", "S")
        }
        (PadMode::Driving | PadMode::Boating, PadCtrl::Lt) => ("Brake / Reverse", "LT", "Mouse2"),
        (PadMode::Flying, PadCtrl::Lt) => ("Throttle Down / Descend", "LT", "Mouse2"),
        (PadMode::Menus, PadCtrl::Lt) => ("Page / Tab Left", "LT", "Mouse2"),
        (PadMode::OnFoot, PadCtrl::Lt) => ("Aim / Lock-On", "LT", "Mouse2"),

        (PadMode::Driving, PadCtrl::Rt) if c.keyboard_driving => ("Accelerate / Gas", "MoveUp", "W"),
        (PadMode::Boating, PadCtrl::Rt) if c.keyboard_driving => ("Throttle Forward", "MoveUp", "W"),
        (PadMode::Driving, PadCtrl::Rt) => ("Accelerate / Gas", "RT", "Mouse1"),
        (PadMode::Boating, PadCtrl::Rt) => ("Throttle Forward", "RT", "Mouse1"),
        (PadMode::Flying, PadCtrl::Rt) => ("Throttle Up / Ascend", "RT", "Mouse1"),
        (PadMode::Menus, PadCtrl::Rt) => ("Page / Tab Right", "RT", "Mouse1"),
        (PadMode::OnFoot, PadCtrl::Rt) => ("Fire / Shoot", "RT", "Mouse1"),

        (PadMode::Driving | PadMode::Boating, PadCtrl::Lb) => ("Drive-By Aim", "VehicleAim", "Mouse2"),
        (PadMode::Flying, PadCtrl::Lb) => ("Yaw Left (Rudder)", "AircraftYawLeft", "Q"),
        (PadMode::Menus, PadCtrl::Lb) => ("Prev Category", "LB", "Tab"),
        (PadMode::OnFoot, PadCtrl::Lb) => ("Weapon Wheel", "LB", "Tab"),

        (PadMode::Driving, PadCtrl::Rb) => ("Handbrake / Drift", "Handbrake", "Space"),
        (PadMode::Boating, PadCtrl::Rb) => ("Brake / Trim", "Handbrake", "Space"),
        (PadMode::Flying, PadCtrl::Rb) => ("Yaw Right (Rudder)", "AircraftYawRight", "E"),
        (PadMode::Menus, PadCtrl::Rb) => ("Next Category", "RB", "Q, Mouse5"),
        (PadMode::OnFoot, PadCtrl::Rb) => ("Take Cover", "RB", "Q, Mouse5"),

        // Face buttons (A, B, X, Y)
        (PadMode::Menus, PadCtrl::A) => ("Confirm / Select", "A", "Shift, Enter"),
        (PadMode::Driving | PadMode::Boating, PadCtrl::A) => ("Duck in Vehicle", "A", "Shift, Enter"),
        (PadMode::Flying, PadCtrl::A) => ("Target / Confirm", "A", "Shift, Enter"),
        (PadMode::OnFoot, PadCtrl::A) => ("Sprint / Swim Fast", "A", "Shift, Enter"),

        (PadMode::Menus, PadCtrl::B) => ("Back / Cancel", "B", "R, Backspace"),
        (PadMode::Driving | PadMode::Boating | PadMode::Flying, PadCtrl::B) => ("Cinematic Camera", "B", "R, Backspace"),
        (PadMode::OnFoot, PadCtrl::B) => ("Reload / Melee", "B", "R, Backspace"),

        (PadMode::Menus, PadCtrl::X) => ("Option / Action", "X", "Space"),
        (PadMode::Driving | PadMode::Boating | PadMode::Flying, PadCtrl::X) => ("Cycle Weapon", "X", "Space"),
        (PadMode::OnFoot, PadCtrl::X) => ("Jump / Climb / Vault", "X", "Space"),

        (PadMode::Menus, PadCtrl::Y) => ("Secondary Action", "Y", "F"),
        (PadMode::Driving, PadCtrl::Y) => ("Exit Vehicle", "Y", "F"),
        (PadMode::Boating, PadCtrl::Y) => ("Exit Boat", "Y", "F"),
        (PadMode::Flying, PadCtrl::Y) => ("Exit Aircraft", "Y", "F"),
        (PadMode::OnFoot, PadCtrl::Y) => ("Enter Vehicle", "Y", "F"),

        // Center Back (View) & Start (Menu)
        (PadMode::Menus, PadCtrl::View) => ("Toggle Map / View", "View", "V"),
        (_, PadCtrl::View) => ("Change Camera", "View", "V"),
        (PadMode::Menus, PadCtrl::Menu) => ("Close / Pause Menu", "Menu", "Esc, P"),
        (_, PadCtrl::Menu) => ("Pause Menu", "Menu", "Esc, P"),
    };
    CtrlBindingInfo {
        action,
        bind_key,
        pc_key: get(bind_key, fallback),
    }
}

pub fn apply_control_preset(c: &mut ControlsConfig, preset: &str) {
    c.preset = preset.to_string();
    match preset {
        "PC Keyboard & Mouse" => {
            c.mode = "mnk".into();
            c.prompts = "keys".into();
            c.keyboard_driving = true;
            c.vehicle_auto_center = false;
        }
        "Xbox Controller" => {
            c.mode = "pad".into();
            c.prompts = "xbox".into();
            c.keyboard_driving = false;
            c.vehicle_auto_center = true;
        }
        "PlayStation / DualSense" => {
            c.mode = "pad".into();
            c.prompts = "playstation".into();
            c.keyboard_driving = false;
            c.vehicle_auto_center = true;
            c.ds_triggers = true;
            c.ds_lightbar = true;
        }
        _ => {
            c.mode = "auto".into();
            c.prompts = "auto".into();
            c.keyboard_driving = true;
            c.vehicle_auto_center = true;
        }
    }
}

/// Shared exact geometry used by BOTH painter and hit-tester so hover never desyncs!
#[derive(Clone, Copy)]
struct PadLayout {
    ox: f32,
    oy: f32,
    s: f32,
}

impl PadLayout {
    fn compute(cw: f32, ch: f32) -> Self {
        // Normalized controller space is 400 x 260, leaving room above for keycaps and below for tooltip
        let s = ((cw - 36.0) / 400.0).min((ch - 82.0) / 260.0).clamp(0.65, 1.12);
        let ox = (cw - 400.0 * s) * 0.5;
        let oy = 24.0;
        Self { ox, oy, s }
    }

    #[inline]
    fn x(&self, u: f32) -> f32 {
        self.ox + u * self.s
    }

    #[inline]
    fn y(&self, v: f32) -> f32 {
        self.oy + v * self.s
    }

    #[inline]
    fn sc(&self, d: f32) -> f32 {
        d * self.s
    }

    fn rect(&self, u: f32, v: f32, w: f32, h: f32) -> Rect {
        Rect::new(self.x(u), self.y(v), self.sc(w), self.sc(h))
    }

    fn hit_test(&self, mx: f32, my: f32) -> Option<PadCtrl> {
        let in_r = |r: Rect| mx >= r.x && mx <= r.x + r.w && my >= r.y && my <= r.y + r.h;
        let in_c = |cu: f32, cv: f32, rad: f32| {
            let dx = mx - self.x(cu);
            let dy = my - self.y(cv);
            let r = self.sc(rad);
            dx * dx + dy * dy <= r * r
        };

        // 1. Triggers (LT / RT) + their inline keycap badges right above
        if in_r(self.rect(72.0, -22.0, 44.0, 64.0)) {
            return Some(PadCtrl::Lt);
        }
        if in_r(self.rect(284.0, -22.0, 44.0, 64.0)) {
            return Some(PadCtrl::Rt);
        }

        // 2. Bumpers (LB / RB) + inline badges beside them
        if in_r(self.rect(4.0, 32.0, 120.0, 48.0)) {
            return Some(PadCtrl::Lb);
        }
        if in_r(self.rect(276.0, 32.0, 120.0, 48.0)) {
            return Some(PadCtrl::Rb);
        }

        // 3. Individual ABXY Face Buttons (exact circles matching domed caps)
        if in_c(318.0, 100.0, 16.0) {
            return Some(PadCtrl::Y);
        }
        if in_c(286.0, 126.0, 16.0) {
            return Some(PadCtrl::X);
        }
        if in_c(348.0, 124.0, 16.0) {
            return Some(PadCtrl::B);
        }
        if in_c(316.0, 150.0, 16.0) {
            return Some(PadCtrl::A);
        }

        // 4. Individual Back (View) & Start (Menu) pills
        if in_r(self.rect(140.0, 114.0, 32.0, 28.0)) {
            return Some(PadCtrl::View);
        }
        if in_r(self.rect(228.0, 114.0, 32.0, 28.0)) {
            return Some(PadCtrl::Menu);
        }

        // 5. Individual 4-way D-Pad Arms (Up, Down, Left, Right)
        let (dpx, dpy) = (142.0, 188.0);
        if in_r(self.rect(dpx - 10.0, dpy - 30.0, 20.0, 23.0)) {
            return Some(PadCtrl::DPadUp);
        }
        if in_r(self.rect(dpx - 10.0, dpy + 7.0, 20.0, 23.0)) {
            return Some(PadCtrl::DPadDown);
        }
        if in_r(self.rect(dpx - 30.0, dpy - 10.0, 23.0, 20.0)) {
            return Some(PadCtrl::DPadLeft);
        }
        if in_r(self.rect(dpx + 7.0, dpy - 10.0, 23.0, 20.0)) {
            return Some(PadCtrl::DPadRight);
        }

        // 6. Left Thumbstick - 5 individual zones (Center Click + 4 directional wedges)
        let (lsx, lsy) = (82.0, 144.0);
        let ldx = (mx - self.x(lsx)) / self.s;
        let ldy = (my - self.y(lsy)) / self.s;
        let ldist = (ldx * ldx + ldy * ldy).sqrt();
        if ldist <= 13.0 {
            return Some(PadCtrl::LsClick);
        } else if ldist <= 44.0 {
            return Some(if ldx.abs() >= ldy.abs() {
                if ldx < 0.0 { PadCtrl::LsLeft } else { PadCtrl::LsRight }
            } else if ldy < 0.0 {
                PadCtrl::LsUp
            } else {
                PadCtrl::LsDown
            });
        }

        // 7. Right Thumbstick - 5 individual zones (Center Click + 4 directional wedges)
        let (rsx, rsy) = (256.0, 198.0);
        let rdx = (mx - self.x(rsx)) / self.s;
        let rdy = (my - self.y(rsy)) / self.s;
        let rdist = (rdx * rdx + rdy * rdy).sqrt();
        if rdist <= 13.0 {
            return Some(PadCtrl::RsClick);
        } else if rdist <= 44.0 {
            return Some(if rdx.abs() >= rdy.abs() {
                if rdx < 0.0 { PadCtrl::RsLeft } else { PadCtrl::RsRight }
            } else if rdy < 0.0 {
                PadCtrl::RsUp
            } else {
                PadCtrl::RsDown
            });
        }

        None
    }
}

fn build_trigger_path(l: PadLayout, right: bool) -> Path {
    let mut p = Path::new();
    let u = |v: f32| if right { 400.0 - v } else { v };
    p.move_to(l.x(u(78.0)), l.y(44.0));
    p.line_to(l.x(u(82.0)), l.y(11.0));
    p.cubic_to(l.x(u(83.0)), l.y(5.0), l.x(u(90.0)), l.y(3.0), l.x(u(98.0)), l.y(4.0));
    p.cubic_to(l.x(u(105.0)), l.y(5.0), l.x(u(108.0)), l.y(9.0), l.x(u(109.0)), l.y(17.0));
    p.line_to(l.x(u(108.0)), l.y(44.0));
    p.close();
    p
}

fn build_upper_deck_path(l: PadLayout) -> Path {
    let mut p = Path::new();
    p.move_to(l.x(38.0), l.y(82.0));
    p.cubic_to(l.x(46.0), l.y(46.0), l.x(64.0), l.y(28.0), l.x(92.0), l.y(26.0));
    p.cubic_to(l.x(116.0), l.y(26.0), l.x(126.0), l.y(50.0), l.x(158.0), l.y(52.0));
    p.line_to(l.x(242.0), l.y(52.0));
    p.cubic_to(l.x(274.0), l.y(50.0), l.x(284.0), l.y(26.0), l.x(308.0), l.y(26.0));
    p.cubic_to(l.x(336.0), l.y(28.0), l.x(354.0), l.y(46.0), l.x(362.0), l.y(82.0));
    p.line_to(l.x(344.0), l.y(104.0));
    p.line_to(l.x(56.0), l.y(104.0));
    p.close();
    p
}

fn build_bumper_path(l: PadLayout, right: bool) -> Path {
    let mut p = Path::new();
    let u = |v: f32| if right { 400.0 - v } else { v };
    p.move_to(l.x(u(40.0)), l.y(76.0));
    p.cubic_to(l.x(u(48.0)), l.y(50.0), l.x(u(72.0)), l.y(38.0), l.x(u(110.0)), l.y(40.0));
    p.cubic_to(l.x(u(120.0)), l.y(41.0), l.x(u(124.0)), l.y(47.0), l.x(u(122.0)), l.y(57.0));
    p.line_to(l.x(u(116.0)), l.y(64.0));
    p.cubic_to(l.x(u(88.0)), l.y(58.0), l.x(u(62.0)), l.y(67.0), l.x(u(40.0)), l.y(82.0));
    p.close();
    p
}

fn build_body_path(l: PadLayout) -> Path {
    let mut p = Path::new();
    p.move_to(l.x(96.0), l.y(68.0));
    p.cubic_to(l.x(124.0), l.y(68.0), l.x(142.0), l.y(86.0), l.x(170.0), l.y(86.0));
    p.line_to(l.x(230.0), l.y(86.0));
    p.cubic_to(l.x(258.0), l.y(86.0), l.x(276.0), l.y(68.0), l.x(304.0), l.y(68.0));
    p.cubic_to(l.x(340.0), l.y(68.0), l.x(364.0), l.y(84.0), l.x(374.0), l.y(116.0));
    p.cubic_to(l.x(386.0), l.y(154.0), l.x(394.0), l.y(196.0), l.x(386.0), l.y(222.0));
    p.cubic_to(l.x(378.0), l.y(246.0), l.x(354.0), l.y(256.0), l.x(326.0), l.y(246.0));
    p.cubic_to(l.x(300.0), l.y(236.0), l.x(274.0), l.y(218.0), l.x(248.0), l.y(214.0));
    p.cubic_to(l.x(228.0), l.y(210.0), l.x(216.0), l.y(204.0), l.x(200.0), l.y(204.0));
    p.cubic_to(l.x(184.0), l.y(204.0), l.x(172.0), l.y(210.0), l.x(152.0), l.y(214.0));
    p.cubic_to(l.x(126.0), l.y(218.0), l.x(100.0), l.y(236.0), l.x(74.0), l.y(246.0));
    p.cubic_to(l.x(46.0), l.y(256.0), l.x(22.0), l.y(246.0), l.x(14.0), l.y(222.0));
    p.cubic_to(l.x(6.0), l.y(196.0), l.x(14.0), l.y(154.0), l.x(26.0), l.y(116.0));
    p.cubic_to(l.x(36.0), l.y(84.0), l.x(60.0), l.y(68.0), l.x(96.0), l.y(68.0));
    p.close();
    p
}

fn build_j_mark_path(l: PadLayout, gx: f32, gy: f32) -> Path {
    let mut p = Path::new();
    p.move_to(l.x(gx - 8.0), l.y(gy - 8.0));
    p.line_to(l.x(gx + 9.0), l.y(gy - 11.0));
    p.line_to(l.x(gx + 5.0), l.y(gy - 6.0));
    p.line_to(l.x(gx + 5.0), l.y(gy + 4.0));
    p.cubic_to(
        l.x(gx + 5.0),
        l.y(gy + 10.0),
        l.x(gx - 1.0),
        l.y(gy + 12.0),
        l.x(gx - 7.0),
        l.y(gy + 9.5),
    );
    p.line_to(l.x(gx - 10.0), l.y(gy + 5.0));
    p.line_to(l.x(gx - 4.5), l.y(gy + 6.5));
    p.cubic_to(
        l.x(gx - 1.0),
        l.y(gy + 6.5),
        l.x(gx + 0.8),
        l.y(gy + 4.8),
        l.x(gx + 0.8),
        l.y(gy + 2.0),
    );
    p.line_to(l.x(gx + 0.8), l.y(gy - 5.8));
    p.line_to(l.x(gx - 8.0), l.y(gy - 5.8));
    p.close();
    p
}

fn seg_btn(ui: &mut Ui<'_>, label: &str, active: bool, enabled: bool) -> bool {
    let (_, resp) = if active {
        ui.row()
            .px(10)
            .py(5)
            .bg(if enabled { C_RAISED_HI } else { C_RAISED })
            .border(1, if enabled { C_LINE_HI } else { C_LINE })
            .rounded(6)
            .justify_center()
            .items_center()
            .children_with_response(|ui| {
                ui.text(label)
                    .font_bold()
                    .text_size(11.5)
                    .text_color(if enabled { C_TEXT_PRI } else { C_DIM_TEXT });
            })
    } else {
        ui.row()
            .px(10)
            .py(5)
            .rounded(6)
            .justify_center()
            .items_center()
            .children_with_response(|ui| {
                ui.text(label)
                    .text_size(11.5)
                    .text_color(if enabled { C_TEXT_SEC } else { C_DIM_TEXT });
            })
    };
    enabled && resp.clicked()
}

pub fn draw_controls_tab(
    ui: &mut Ui<'_>,
    c: &mut ControlsConfig,
    st: &mut ControlsUiState,
    dirty: &mut bool,
) {
    // Rebind Key Dialog
    let dialog_title = format!("Rebind: {}", st.rebind_label);
    let active_bind_key = st.rebind_key.clone().unwrap_or_default();
    ui.dialog("rebind_key").title(&dialog_title).children(|ui| {
        ui.column().gap(10).w(380).children(|ui| {
            ui.text(format!(
                "bindings.ini key: {} (examples: W, Space, Shift, Ctrl, Tab, F, E, Mouse1..5, Num8, Up, Esc, or none)",
                if active_bind_key.is_empty() { "-" } else { &active_bind_key }
            ))
            .muted()
            .text_sm();
            ui.text_input(&mut st.rebind_draft)
                .w_fill()
                .placeholder("Key name (comma-separated for dual bind)...");
            ui.row().w_fill().gap(8).justify_end().children(|ui| {
                if ui.button("Cancel").outline().clicked() {
                    st.rebind_key = None;
                    ui.close_dialog("rebind_key");
                }
                if ui.button("Save keybind").primary().clicked() {
                    if let Some(k) = st.rebind_key.clone() {
                        match crate::config::validate_bind_value(&k, &st.rebind_draft) {
                            Ok(val) => {
                                c.keybinds.insert(k, val.clone());
                                *dirty = true;
                                st.rebind_key = None;
                                ui.toast(format!("Bound {} -> {}", st.rebind_label, val));
                                ui.close_dialog("rebind_key");
                            }
                            Err(msg) => {
                                ui.toast(msg);
                            }
                        }
                    } else {
                        ui.close_dialog("rebind_key");
                    }
                }
            });
        });
    });

    let mut open_rebind: Option<(String, String, String)> = None;
    if !INPUT_BACKENDS.iter().any(|(id, _)| *id == c.input_backend) {
        c.input_backend = "jf_native".into();
    }
    let jf_mode = c.input_backend == "jf_native";
    let kbm_on = c.kbm_support;

    ui.column().fill().h_fill().p(24).gap(12).bg(C_APP).children(|ui| {
        // =====================================================================
        // HEADER + MASTER KEYBOARD & MOUSE SUPPORT SUPER-TOGGLE
        // =====================================================================
        ui.row().w_fill().justify_between().items_center().gap(12).children(|ui| {
            ui.column().gap(2).children(|ui| {
                ui.text("Controls").font_bold().text_size(22.0).text_color(C_TEXT_PRI);
                ui.text(if jf_mode {
                    "Congac Native PC Controls (Built-in) drive keyboard & mouse natively - tune aim, phone and vehicle steering below"
                } else if kbm_on {
                    "Hover or click any individual button, D-pad arm, or stick direction to rebind"
                } else {
                    "Keyboard & Mouse support is OFF - congac.exe decouples all KBM hooks for controller-only play"
                })
                .text_size(12.0)
                .text_color(C_TEXT_MUT);
            });

            ui.row().gap(8).items_center().children(|ui| {
                draw_backend_selector(ui, c, st, dirty);
                if jf_mode {
                    return;
                }
                // Master Super-Toggle Pill Card
                ui.row()
                    .px(12)
                    .py(6)
                    .gap(10)
                    .bg(C_CARD)
                    .border(1, if kbm_on { C_LINE_HI } else { C_LINE })
                    .rounded(8)
                    .items_center()
                    .children(|ui| {
                        ui.text("●")
                            .text_size(9.0)
                            .text_color(if kbm_on { C_ACCENT } else { C_DIM_TEXT });
                        ui.text("Keyboard & Mouse support")
                            .font_bold()
                            .text_size(12.0)
                            .text_color(if kbm_on { C_TEXT_PRI } else { C_TEXT_SEC });
                        if ui.switch(&mut c.kbm_support, "").changed() {
                            *dirty = true;
                            c.input_backend = if c.kbm_support { "builtin" } else { "controller" }.into();
                            if !c.kbm_support {
                                st.hovered_ctrl = None;
                            }
                            ui.toast(if c.kbm_support {
                                "Keyboard & Mouse support ON"
                            } else {
                                "Keyboard & Mouse support OFF - fully decoupled in congac.exe"
                            });
                        }
                    });

                if kbm_on {
                    ui.text_input(&mut st.search).w(150).placeholder("Search...");
                    let (_, rst) = ui
                        .row()
                        .px(12)
                        .py(6)
                        .bg(C_RAISED)
                        .border(1, C_LINE_HI)
                        .rounded(8)
                        .items_center()
                        .children_with_response(|ui| {
                            ui.text("Reset").text_size(12.0).text_color(C_TEXT_PRI);
                        });
                    if rst.clicked() {
                        c.keybinds = default_keybinds();
                        *dirty = true;
                        ui.toast("Keybinds reset to defaults");
                    }
                }
            });
        });

        if jf_mode {
            draw_jf_native_view(ui, c, dirty);
            return;
        }

        // =====================================================================
        // COMPACT INPUT BAR (Greyed out when KBM support is OFF)
        // =====================================================================
        ui.row()
            .w_fill()
            .px(10)
            .py(7)
            .gap(12)
            .bg(if kbm_on { C_CARD } else { C_WELL })
            .border(1, if kbm_on { C_LINE } else { C_LINE_SUB })
            .rounded(10)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.row()
                    .p(3)
                    .gap(2)
                    .bg(C_WELL)
                    .border(1, C_LINE_SUB)
                    .rounded(8)
                    .items_center()
                    .children(|ui| {
                        for &(label, mode_match, preset_name) in &[
                            ("M&K", "mnk", "PC Keyboard & Mouse"),
                            ("Auto", "auto", "Hybrid (Auto)"),
                            ("Xbox", "xbox", "Xbox Controller"),
                            ("DualSense", "playstation", "PlayStation / DualSense"),
                        ] {
                            let active = (mode_match == "mnk" && c.mode == "mnk")
                                || (mode_match == "auto" && c.mode == "auto")
                                || (mode_match == "xbox" && c.mode == "pad" && c.prompts != "playstation")
                                || (mode_match == "playstation" && c.mode == "pad" && c.prompts == "playstation");
                            if seg_btn(ui, label, active, kbm_on) {
                                apply_control_preset(c, preset_name);
                                *dirty = true;
                            }
                        }
                    });

                ui.row().gap(8).items_center().children(|ui| {
                    ui.text("Sens")
                        .text_size(12.0)
                        .text_color(if kbm_on { C_TEXT_SEC } else { C_DIM_TEXT });
                    if kbm_on {
                        if ui.slider(&mut c.mouse_sensitivity, 0.1..=4.0).w(108).changed() {
                            *dirty = true;
                        }
                    } else {
                        ui.row().w(108).h(4).bg(C_LINE).rounded(2).children(|_| {});
                    }
                    ui.text(format!("{:.2}×", c.mouse_sensitivity))
                        .text_size(12.0)
                        .text_color(if kbm_on { C_TEXT_PRI } else { C_DIM_TEXT });
                });

                ui.row().gap(14).items_center().children(|ui| {
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.text("WASD drive")
                            .text_size(12.0)
                            .text_color(if kbm_on { C_TEXT_PRI } else { C_DIM_TEXT });
                        if kbm_on {
                            if ui.switch(&mut c.keyboard_driving, "").changed() {
                                *dirty = true;
                            }
                        } else {
                            ui.row().w(32).h(18).bg(C_LINE).rounded(9).children(|_| {});
                        }
                    });
                    ui.row().gap(6).items_center().children(|ui| {
                        ui.text("Invert Y")
                            .text_size(12.0)
                            .text_color(if kbm_on { C_TEXT_SEC } else { C_DIM_TEXT });
                        if kbm_on {
                            if ui.switch(&mut c.invert_y, "").changed() {
                                *dirty = true;
                            }
                        } else {
                            ui.row().w(32).h(18).bg(C_LINE).rounded(9).children(|_| {});
                        }
                    });
                });
            });

        // =====================================================================
        // MAIN 2-COLUMN SPLIT WORKSPACE: LEFT 1:1 PAD + RIGHT 24-INPUT LIST
        // =====================================================================
        ui.row().w_fill().fill().gap(12).children(|ui| {
            // -----------------------------------------------------------------
            // LEFT CARD: 1:1 REFERENCE CONTROLLER + SUB-DIRECTION INSPECTOR
            // -----------------------------------------------------------------
            ui.column()
                .w(474)
                .h_fill()
                .p(12)
                .gap(8)
                .bg(if kbm_on { C_CARD } else { C_WELL })
                .border(1, if kbm_on { C_LINE } else { C_LINE_SUB })
                .rounded(12)
                .children(|ui| {
                    // Top Mode Tabs inside controller card
                    ui.row().w_fill().justify_between().items_center().children(|ui| {
                        ui.row()
                            .p(3)
                            .gap(2)
                            .bg(C_WELL)
                            .border(1, C_LINE_SUB)
                            .rounded(8)
                            .children(|ui| {
                                for &(m, lbl) in PadMode::ALL {
                                    if seg_btn(ui, lbl, st.pad_mode == m, kbm_on) {
                                        st.pad_mode = m;
                                    }
                                }
                            });
                        ui.row().gap(5).items_center().children(|ui| {
                            ui.text("●")
                                .text_size(8.0)
                                .text_color(if kbm_on { C_ACCENT } else { C_DIM_TEXT });
                            ui.text(if kbm_on { "bindings.ini" } else { "decoupled" })
                                .text_size(10.5)
                                .text_color(if kbm_on { C_TEXT_MUT } else { C_DIM_TEXT });
                        });
                    });

                    ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});

                    // 1:1 Sculpted Controller Canvas with exact shared hit geometry
                    let pointer = ui.pointer();
                    let hovered_now = if kbm_on { st.hovered_ctrl } else { None };
                    let selected_now = st.selected_ctrl;
                    let mode_now = st.pad_mode;
                    let cfg_snap = c.clone();

                    let resp = ui.canvas(Sizing::FILL, 326).paint(move |p| {
                        let (cw, ch) = p.size();
                        if cw < 120.0 {
                            return;
                        }
                        let l = PadLayout::compute(cw, ch);
                        let dim = !kbm_on;
                        let is_hl = |ctrl: PadCtrl| !dim && (hovered_now == Some(ctrl) || selected_now == ctrl);

                        // 1. Rear Trigger Housing Wells + LT / RT Triggers
                        let lt_hl = is_hl(PadCtrl::Lt);
                        let rt_hl = is_hl(PadCtrl::Rt);
                        let lt_path = build_trigger_path(l, false);
                        let rt_path = build_trigger_path(l, true);
                        let trig_fill = |hl: bool| {
                            if dim {
                                Color::hex(0x1C1C1F)
                            } else if hl {
                                C_ACCENT_BG
                            } else {
                                Color::hex(0x36363E)
                            }
                        };
                        let trig_brd = |hl: bool| {
                            if dim {
                                Color::hex(0x28282D)
                            } else if hl {
                                C_ACCENT
                            } else {
                                Color::hex(0x565662)
                            }
                        };
                        p.fill_path(&lt_path, FillRule::NonZero, trig_fill(lt_hl));
                        p.stroke_path(&lt_path, StrokeStyle::new(if lt_hl { 1.8 } else { 1.3 }), trig_brd(lt_hl));
                        p.text(
                            Font::ui(9.5),
                            (l.x(87.0), l.y(14.0)),
                            "LT",
                            if dim { C_DIM_TEXT } else if lt_hl { C_ACCENT } else { C_TEXT_PRI },
                        );

                        p.fill_path(&rt_path, FillRule::NonZero, trig_fill(rt_hl));
                        p.stroke_path(&rt_path, StrokeStyle::new(if rt_hl { 1.8 } else { 1.3 }), trig_brd(rt_hl));
                        p.text(
                            Font::ui(9.5),
                            (l.x(300.0), l.y(14.0)),
                            "RT",
                            if dim { C_DIM_TEXT } else if rt_hl { C_ACCENT } else { C_TEXT_PRI },
                        );

                        // 2. Upper Rear Deck Bridge
                        let deck = build_upper_deck_path(l);
                        p.fill_path(&deck, FillRule::NonZero, if dim { Color::hex(0x19191C) } else { Color::hex(0x3D332B) });
                        p.stroke_path(
                            &deck,
                            StrokeStyle::new(1.2).cap(LineCap::Round).join(LineJoin::Round),
                            if dim { Color::hex(0x242429) } else { Color::hex(0x404049) },
                        );

                        // 3. Wide Sculpted LB / RB Bumpers
                        let lb_hl = is_hl(PadCtrl::Lb);
                        let rb_hl = is_hl(PadCtrl::Rb);
                        let lb_p = build_bumper_path(l, false);
                        let rb_p = build_bumper_path(l, true);
                        p.fill_path(&lb_p, FillRule::NonZero, if dim { Color::hex(0x1E1E22) } else if lb_hl { C_ACCENT_BG } else { Color::hex(0x3D3D46) });
                        p.stroke_path(&lb_p, StrokeStyle::new(if lb_hl { 1.8 } else { 1.3 }), if dim { Color::hex(0x2B2B31) } else if lb_hl { C_ACCENT } else { Color::hex(0x60606C) });
                        p.text(Font::ui(9.5), (l.x(80.0), l.y(44.0)), "LB", if dim { C_DIM_TEXT } else if lb_hl { C_ACCENT } else { C_TEXT_PRI });

                        p.fill_path(&rb_p, FillRule::NonZero, if dim { Color::hex(0x1E1E22) } else if rb_hl { C_ACCENT_BG } else { Color::hex(0x3D3D46) });
                        p.stroke_path(&rb_p, StrokeStyle::new(if rb_hl { 1.8 } else { 1.3 }), if dim { Color::hex(0x2B2B31) } else if rb_hl { C_ACCENT } else { Color::hex(0x60606C) });
                        p.text(Font::ui(9.5), (l.x(305.0), l.y(44.0)), "RB", if dim { C_DIM_TEXT } else if rb_hl { C_ACCENT } else { C_TEXT_PRI });

                        // 4. Main 1:1 Sculpted Controller Body
                        let body = build_body_path(l);
                        p.fill_path(&body, FillRule::NonZero, if dim { Color::hex(0x1A1A1E) } else { Color::hex(0x24242A) });
                        p.stroke_path(
                            &body,
                            StrokeStyle::new(1.5).cap(LineCap::Round).join(LineJoin::Round),
                            if dim { Color::hex(0x2A2A30) } else { Color::hex(0x4A4A54) },
                        );

                        // 5. Left Thumbstick (5 individual zones: Up/Down/Left/Right + Center Click)
                        let (lsx, lsy) = (82.0, 144.0);
                        let ls_any = matches!(hovered_now, Some(PadCtrl::LsUp | PadCtrl::LsDown | PadCtrl::LsLeft | PadCtrl::LsRight | PadCtrl::LsClick))
                            || matches!(selected_now, PadCtrl::LsUp | PadCtrl::LsDown | PadCtrl::LsLeft | PadCtrl::LsRight | PadCtrl::LsClick);
                        p.rounded(l.rect(lsx - 36.0, lsy - 33.0, 72.0, 66.0), l.sc(33.0), if dim { Color::hex(0x17171A) } else { Color::hex(0x28282F) });
                        p.circle((l.x(lsx), l.y(lsy)), l.sc(33.0), 1.1, if dim { Color::hex(0x26262C) } else if ls_any { C_ACCENT_LN } else { Color::hex(0x3D3D46) });
                        p.rounded(l.rect(lsx - 25.0, lsy - 25.0, 50.0, 50.0), l.sc(25.0), Color::hex(0x111114));
                        let l3_hl = is_hl(PadCtrl::LsClick);
                        p.rounded(l.rect(lsx - 21.0, lsy - 21.0, 42.0, 42.0), l.sc(21.0), if dim { Color::hex(0x1C1C20) } else if l3_hl { C_ACCENT_BG } else { Color::hex(0x303038) });
                        p.circle((l.x(lsx), l.y(lsy)), l.sc(21.0), if l3_hl { 1.8 } else { 1.2 }, if dim { Color::hex(0x2B2B31) } else if l3_hl { C_ACCENT } else { Color::hex(0x52525D) });
                        // 4 cardinal micro-dots on stick cap
                        for (du, dv, ctrl) in [
                            (0.0, -12.0, PadCtrl::LsUp),
                            (0.0, 12.0, PadCtrl::LsDown),
                            (-12.0, 0.0, PadCtrl::LsLeft),
                            (12.0, 0.0, PadCtrl::LsRight),
                        ] {
                            let dhl = is_hl(ctrl);
                            p.rounded(
                                l.rect(lsx + du - 2.2, lsy + dv - 2.2, 4.4, 4.4),
                                l.sc(2.2),
                                if dhl { C_ACCENT } else { Color::hex(0x1E1B19) },
                            );
                        }
                        // Individual W/A/S/D direction hints around bezel
                        for (du, dv, ctrl, fallback) in [
                            (-4.0, -40.0, PadCtrl::LsUp, "W"),
                            (-4.0, 31.0, PadCtrl::LsDown, "S"),
                            (-42.0, -5.0, PadCtrl::LsLeft, "A"),
                            (35.0, -5.0, PadCtrl::LsRight, "D"),
                        ] {
                            let info = ctrl_info(mode_now, ctrl, &cfg_snap);
                            let short_k = if info.pc_key.len() > 2 { fallback } else { info.pc_key.as_str() };
                            let dhl = is_hl(ctrl);
                            p.text(
                                Font::ui(8.5),
                                (l.x(lsx + du), l.y(lsy + dv)),
                                short_k,
                                if dim { C_DIM_TEXT } else if dhl { C_ACCENT } else { C_TEXT_SEC },
                            );
                        }

                        // 6. Recessed 4-Way D-Pad (4 individual clickable arms!)
                        let (dpx, dpy) = (142.0, 188.0);
                        p.rounded(l.rect(dpx - 35.0, dpy - 35.0, 70.0, 70.0), l.sc(35.0), if dim { Color::hex(0x1E1B19) } else { Color::hex(0x26262C) });
                        p.circle((l.x(dpx), l.y(dpy)), l.sc(35.0), 1.1, if dim { Color::hex(0x25252B) } else { Color::hex(0x3F3F48) });
                        p.rounded(l.rect(dpx - 28.0, dpy - 28.0, 56.0, 56.0), l.sc(28.0), Color::hex(0x121215));
                        p.rounded(l.rect(dpx - 9.0, dpy - 8.5, 18.0, 17.0), 2.0, if dim { Color::hex(0x222227) } else { Color::hex(0x313138) });

                        for (ctrl, r) in [
                            (PadCtrl::DPadUp, l.rect(dpx - 8.5, dpy - 25.0, 17.0, 17.0)),
                            (PadCtrl::DPadDown, l.rect(dpx - 8.5, dpy + 8.0, 17.0, 17.0)),
                            (PadCtrl::DPadLeft, l.rect(dpx - 25.0, dpy - 8.5, 17.0, 17.0)),
                            (PadCtrl::DPadRight, l.rect(dpx + 8.0, dpy - 8.5, 17.0, 17.0)),
                        ] {
                            let hl = is_hl(ctrl);
                            p.rounded(r, 3.5, if dim { Color::hex(0x3D332B) } else if hl { C_ACCENT } else { Color::hex(0x4E4E59) });
                            p.rounded(
                                Rect::new(r.x + 1.2, r.y + 1.2, r.w - 2.4, r.h - 2.4),
                                2.5,
                                if dim { Color::hex(0x1E1E22) } else if hl { C_ACCENT_BG } else { Color::hex(0x35353D) },
                            );
                        }

                        // 7. Center Cluster: BACK · FACETED GREEN J JEWEL (1-2-3-4) · START
                        let (gx, gy) = (200.0, 128.0);
                        for (du, dv, num, lit) in [
                            (-27.0, -24.0, "1", !dim),
                            (21.0, -24.0, "2", false),
                            (-27.0, 15.0, "3", false),
                            (21.0, 15.0, "4", false),
                        ] {
                            p.text(Font::ui(8.0), (l.x(gx + du), l.y(gy + dv)), num, if lit { C_TEXT_SEC } else { C_DIM_TEXT });
                        }
                        p.rounded(l.rect(gx - 21.0, gy - 21.0, 42.0, 42.0), l.sc(21.0), Color::hex(0x141417));
                        p.circle((l.x(gx), l.y(gy)), l.sc(21.0), 1.4, if dim { Color::hex(0x2B2B31) } else { Color::hex(0x44444E) });
                        p.rounded(l.rect(gx - 16.0, gy - 16.0, 32.0, 32.0), l.sc(16.0), if dim { Color::hex(0x1F1F24) } else { Color::hex(0x32323A) });
                        let j_path = build_j_mark_path(l, gx, gy);
                        p.fill_path(&j_path, FillRule::NonZero, if dim { Color::hex(0x3B4B38) } else { Color::hex(0x74EC4C) });
                        p.stroke_path(&j_path, StrokeStyle::new(0.8), if dim { Color::hex(0x252B24) } else { Color::hex(0x1D5214) });

                        // Back (View) & Start (Menu) pill buttons
                        for (ctrl, cx, cy, lbl, sym) in [
                            (PadCtrl::View, 156.0, 129.0, "BACK", "◁"),
                            (PadCtrl::Menu, 244.0, 129.0, "START", "▷"),
                        ] {
                            let hl = is_hl(ctrl);
                            p.text(Font::ui(7.5), (l.x(cx - 12.0), l.y(cy - 19.0)), lbl, if dim { C_DIM_TEXT } else { C_TEXT_MUT });
                            let r = l.rect(cx - 11.5, cy - 7.5, 23.0, 15.0);
                            p.rounded(r, l.sc(7.5), if dim { Color::hex(0x2A2A30) } else if hl { C_ACCENT } else { Color::hex(0x52525D) });
                            p.rounded(
                                Rect::new(r.x + 1.2, r.y + 1.2, r.w - 2.4, r.h - 2.4),
                                l.sc(6.5),
                                if dim { Color::hex(0x28221E) } else if hl { C_ACCENT_BG } else { Color::hex(0x32323A) },
                            );
                            p.text(Font::ui(9.0), (l.x(cx - 4.0), l.y(cy - 6.0)), sym, if dim { C_DIM_TEXT } else if hl { C_ACCENT } else { C_TEXT_PRI });
                        }

                        // 8. Right Thumbstick (5 individual zones: Up/Down/Left/Right + Center Click)
                        let (rsx, rsy) = (256.0, 198.0);
                        let rs_any = matches!(hovered_now, Some(PadCtrl::RsUp | PadCtrl::RsDown | PadCtrl::RsLeft | PadCtrl::RsRight | PadCtrl::RsClick))
                            || matches!(selected_now, PadCtrl::RsUp | PadCtrl::RsDown | PadCtrl::RsLeft | PadCtrl::RsRight | PadCtrl::RsClick);
                        p.rounded(l.rect(rsx - 36.0, rsy - 33.0, 72.0, 66.0), l.sc(33.0), if dim { Color::hex(0x17171A) } else { Color::hex(0x28282F) });
                        p.circle((l.x(rsx), l.y(rsy)), l.sc(33.0), 1.1, if dim { Color::hex(0x26262C) } else if rs_any { C_ACCENT_LN } else { Color::hex(0x3D3D46) });
                        p.rounded(l.rect(rsx - 25.0, rsy - 25.0, 50.0, 50.0), l.sc(25.0), Color::hex(0x111114));
                        let r3_hl = is_hl(PadCtrl::RsClick);
                        p.rounded(l.rect(rsx - 21.0, rsy - 21.0, 42.0, 42.0), l.sc(21.0), if dim { Color::hex(0x1C1C20) } else if r3_hl { C_ACCENT_BG } else { Color::hex(0x303038) });
                        p.circle((l.x(rsx), l.y(rsy)), l.sc(21.0), if r3_hl { 1.8 } else { 1.2 }, if dim { Color::hex(0x2B2B31) } else if r3_hl { C_ACCENT } else { Color::hex(0x52525D) });
                        for (du, dv, ctrl) in [
                            (0.0, -12.0, PadCtrl::RsUp),
                            (0.0, 12.0, PadCtrl::RsDown),
                            (-12.0, 0.0, PadCtrl::RsLeft),
                            (12.0, 0.0, PadCtrl::RsRight),
                        ] {
                            let dhl = is_hl(ctrl);
                            p.rounded(
                                l.rect(rsx + du - 2.2, rsy + dv - 2.2, 4.4, 4.4),
                                l.sc(2.2),
                                if dhl { C_ACCENT } else { Color::hex(0x1E1B19) },
                            );
                        }
                        for (du, dv, ctrl, arrow) in [
                            (-3.5, -40.0, PadCtrl::RsUp, "↑"),
                            (-3.5, 31.0, PadCtrl::RsDown, "↓"),
                            (-42.0, -5.0, PadCtrl::RsLeft, "←"),
                            (35.0, -5.0, PadCtrl::RsRight, "→"),
                        ] {
                            let dhl = is_hl(ctrl);
                            p.text(
                                Font::ui(8.5),
                                (l.x(rsx + du), l.y(rsy + dv)),
                                arrow,
                                if dim { C_DIM_TEXT } else if dhl { C_ACCENT } else { C_TEXT_MUT },
                            );
                        }

                        // 9. ABXY 3D Domed Face Buttons (each individually clickable!)
                        for (ctrl, bx, by, lbl, top_c, base_c, txt_c) in [
                            (PadCtrl::Y, 318.0, 102.0, "Y", Color::hex(0xD8AA2E), Color::hex(0x8C6B14), Color::hex(0x1A1405)),
                            (PadCtrl::X, 286.0, 128.0, "X", Color::hex(0x3B7DDD), Color::hex(0x1E4C91), Color::hex(0xF2F6FF)),
                            (PadCtrl::B, 348.0, 126.0, "B", Color::hex(0xD94444), Color::hex(0x8A2222), Color::hex(0xFFF2F2)),
                            (PadCtrl::A, 316.0, 152.0, "A", Color::hex(0x34B368), Color::hex(0x1B6B3B), Color::hex(0x081C10)),
                        ] {
                            let hl = is_hl(ctrl);
                            if hl {
                                p.circle((l.x(bx), l.y(by - 2.0)), l.sc(16.5), 2.2, C_ACCENT);
                            }
                            p.rounded(l.rect(bx - 13.5, by - 10.5, 27.0, 24.0), l.sc(12.0), if dim { Color::hex(0x222227) } else { base_c });
                            p.rounded(l.rect(bx - 13.0, by - 13.5, 26.0, 23.0), l.sc(11.5), if dim { Color::hex(0x2B2B31) } else { top_c });
                            p.text(Font::ui(12.0), (l.x(bx - 4.0), l.y(by - 9.0)), lbl, if dim { C_DIM_TEXT } else { txt_c });
                        }

                        // 10. Direct inline shoulder keycaps (no spaghetti lines!)
                        if !dim {
                            for (ctrl, ku, kv) in [
                                (PadCtrl::Lt, 78.0, -18.0),
                                (PadCtrl::Rt, 290.0, -18.0),
                                (PadCtrl::Lb, 6.0, 34.0),
                                (PadCtrl::Rb, 362.0, 34.0),
                            ] {
                                let info = ctrl_info(mode_now, ctrl, &cfg_snap);
                                let hl = is_hl(ctrl);
                                let disp = if info.pc_key.len() > 5 { &info.pc_key[..5] } else { &info.pc_key };
                                let kw = ((disp.len() as f32) * 6.5 + 12.0).clamp(24.0, 44.0);
                                let kr = Rect::new(l.x(ku), l.y(kv), kw, 18.0);
                                p.rounded(kr, 5.0, if hl { C_ACCENT } else { C_LINE_HI });
                                p.rounded(Rect::new(kr.x + 1.0, kr.y + 1.0, kr.w - 2.0, kr.h - 2.0), 4.0, if hl { C_ACCENT_BG } else { C_RAISED });
                                p.text(Font::ui(9.5), (kr.x + 5.0, kr.y + 3.0), disp, if hl { C_ACCENT } else { C_TEXT_PRI });
                            }
                        }

                        // 11. Rock-solid Hover Tooltip in the open arch below controller (zero overlap!)
                        let tt_w = 248.0_f32.min(cw - 24.0);
                        let tt_r = Rect::new((cw - tt_w) * 0.5, ch - 48.0, tt_w, 44.0);
                        if dim {
                            p.rounded(tt_r, 8.0, C_LINE_SUB);
                            p.rounded(Rect::new(tt_r.x + 1.0, tt_r.y + 1.0, tt_r.w - 2.0, tt_r.h - 2.0), 7.0, C_WELL);
                            p.text(Font::ui(11.0), (tt_r.x + 16.0, tt_r.y + 14.0), "Keyboard & Mouse support is disabled", C_DIM_TEXT);
                        } else if let Some(ctrl) = hovered_now {
                            let info = ctrl_info(mode_now, ctrl, &cfg_snap);
                            p.rounded(tt_r, 8.0, C_ACCENT);
                            p.rounded(Rect::new(tt_r.x + 1.2, tt_r.y + 1.2, tt_r.w - 2.4, tt_r.h - 2.4), 7.0, Color::hex(0x0F0F11));
                            p.text(Font::ui(11.5), (tt_r.x + 12.0, tt_r.y + 6.0), ctrl.full_name(), C_ACCENT);
                            p.text(
                                Font::ui(10.5),
                                (tt_r.x + 12.0, tt_r.y + 23.0),
                                format!("{} · Key: {} · Click to rebind", info.action, info.pc_key),
                                C_TEXT_SEC,
                            );
                        } else {
                            p.rounded(tt_r, 8.0, C_LINE);
                            p.rounded(Rect::new(tt_r.x + 1.0, tt_r.y + 1.0, tt_r.w - 2.0, tt_r.h - 2.0), 7.0, C_WELL);
                            p.text(
                                Font::ui(10.5),
                                (tt_r.x + 14.0, tt_r.y + 14.0),
                                "24 individual inputs · Hover or click any button",
                                C_TEXT_MUT,
                            );
                        }
                    });

                    // Instant shared-geometry hover & click detection (zero lag!)
                    if kbm_on {
                        let rect = resp.rect();
                        if resp.hovered() {
                            if let Some((mx, my)) = pointer {
                                let layout = PadLayout::compute(rect.w, rect.h);
                                let next_hl = layout.hit_test(mx - rect.x, my - rect.y);
                                if next_hl != st.hovered_ctrl {
                                    st.hovered_ctrl = next_hl;
                                }
                            }
                            ui.request_repaint_after(Duration::from_millis(16));
                        } else if st.hovered_ctrl.is_some() {
                            st.hovered_ctrl = None;
                        }
                        if resp.clicked() {
                            if let Some(ctrl) = st.hovered_ctrl {
                                st.selected_ctrl = ctrl;
                                let info = ctrl_info(st.pad_mode, ctrl, c);
                                let cur = c.keybinds.get(info.bind_key).cloned().unwrap_or(info.pc_key);
                                open_rebind = Some((
                                    info.bind_key.to_string(),
                                    format!("{} ({})", info.action, ctrl.full_name()),
                                    cur,
                                ));
                            }
                        }
                    }

                    // Bottom Selected Control Inspector + Sub-Direction Quick Picker
                    let active_ctrl = st.hovered_ctrl.unwrap_or(st.selected_ctrl);
                    let sel_info = ctrl_info(st.pad_mode, active_ctrl, c);
                    ui.column()
                        .w_fill()
                        .p(12)
                        .gap(8)
                        .bg(C_WELL)
                        .border(1, if kbm_on { C_LINE_HI } else { C_LINE_SUB })
                        .rounded(10)
                        .children(|ui| {
                            ui.row().w_fill().justify_between().items_center().gap(8).children(|ui| {
                                ui.row().gap(10).items_center().children(|ui| {
                                    ui.row()
                                        .px(10)
                                        .py(5)
                                        .bg(if kbm_on { C_ACCENT_BG } else { C_CARD })
                                        .border(1, if kbm_on { C_ACCENT_LN } else { C_LINE_SUB })
                                        .rounded(6)
                                        .children(|ui| {
                                            ui.text(active_ctrl.short())
                                                .font_bold()
                                                .text_size(11.5)
                                                .text_color(if kbm_on { C_ACCENT } else { C_DIM_TEXT });
                                        });
                                    ui.column().gap(1).children(|ui| {
                                        ui.text(format!("{} · {}", active_ctrl.full_name(), sel_info.action))
                                            .font_bold()
                                            .text_size(12.5)
                                            .text_color(if kbm_on { C_TEXT_PRI } else { C_DIM_TEXT });
                                        ui.text(format!("{} · Individual input", st.pad_mode.title()))
                                            .text_size(10.5)
                                            .text_color(if kbm_on { C_TEXT_MUT } else { C_DIM_TEXT });
                                    });
                                });

                                ui.row().gap(6).items_center().children(|ui| {
                                    ui.row()
                                        .px(9)
                                        .py(4)
                                        .bg(if kbm_on { C_ACCENT_BG } else { C_CARD })
                                        .border(1, if kbm_on { C_ACCENT } else { C_LINE_SUB })
                                        .rounded(5)
                                        .children(|ui| {
                                            ui.text(&sel_info.pc_key)
                                                .font_bold()
                                                .text_size(11.0)
                                                .text_color(if kbm_on { C_ACCENT } else { C_DIM_TEXT });
                                        });
                                    let (_, rb_btn) = ui
                                        .row()
                                        .px(12)
                                        .py(5)
                                        .bg(if kbm_on { C_BTN_PRI } else { C_RAISED })
                                        .rounded(6)
                                        .children_with_response(|ui| {
                                            ui.text("Rebind")
                                                .font_bold()
                                                .text_size(11.5)
                                                .text_color(if kbm_on { C_BTN_TEXT } else { C_DIM_TEXT });
                                        });
                                    if kbm_on && rb_btn.clicked() {
                                        open_rebind = Some((
                                            sel_info.bind_key.to_string(),
                                            format!("{} ({})", sel_info.action, active_ctrl.full_name()),
                                            sel_info.pc_key.clone(),
                                        ));
                                    }
                                });
                            });

                            if let Some(fam) = active_ctrl.family() {
                                ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});
                                ui.row().w_fill().gap(6).items_center().justify_between().children(|ui| {
                                    ui.text(fam.label())
                                        .text_size(10.5)
                                        .text_color(if kbm_on { C_TEXT_MUT } else { C_DIM_TEXT });
                                    ui.row().gap(5).children(|ui| {
                                        for &(m_ctrl, m_lbl) in fam.members() {
                                            let is_sel = active_ctrl == m_ctrl;
                                            let mi = ctrl_info(st.pad_mode, m_ctrl, c);
                                            let (_, pr) = ui
                                                .row()
                                                .px(8)
                                                .py(4)
                                                .gap(5)
                                                .bg(if !kbm_on { C_CARD } else if is_sel { C_ACCENT_BG } else { C_CARD })
                                                .border(1, if !kbm_on { C_LINE_SUB } else if is_sel { C_ACCENT } else { C_LINE })
                                                .rounded(6)
                                                .items_center()
                                                .children_with_response(|ui| {
                                                    ui.text(m_lbl)
                                                        .text_size(10.5)
                                                        .text_color(if !kbm_on { C_DIM_TEXT } else if is_sel { C_ACCENT } else { C_TEXT_SEC });
                                                    ui.text(&mi.pc_key)
                                                        .font_bold()
                                                        .text_size(10.0)
                                                        .text_color(if !kbm_on { C_DIM_TEXT } else if is_sel { C_TEXT_PRI } else { C_TEXT_MUT });
                                                });
                                            if kbm_on && pr.clicked() {
                                                st.selected_ctrl = m_ctrl;
                                            }
                                        }
                                    });
                                });
                            }
                        });
                });

            // -----------------------------------------------------------------
            // RIGHT CARD: ALL 24 INDIVIDUAL INPUTS LIST (SYNCED WITH PAD)
            // -----------------------------------------------------------------
            ui.column()
                .fill()
                .h_fill()
                .bg(if kbm_on { C_CARD } else { C_WELL })
                .border(1, if kbm_on { C_LINE } else { C_LINE_SUB })
                .rounded(12)
                .children(|ui| {
                    // Category Filter Strip
                    ui.row().w_fill().p(10).children(|ui| {
                        ui.row()
                            .w_fill()
                            .p(3)
                            .gap(2)
                            .bg(C_WELL)
                            .border(1, C_LINE_SUB)
                            .rounded(8)
                            .justify_between()
                            .children(|ui| {
                                for &(cat, lbl) in BindCat::LIST_TABS {
                                    if seg_btn(ui, lbl, st.list_cat == cat, kbm_on) {
                                        st.list_cat = cat;
                                    }
                                }
                            });
                    });
                    ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});

                    let q = st.search.trim().to_ascii_lowercase();
                    let filtered: Vec<PadCtrl> = PadCtrl::ALL
                        .iter()
                        .copied()
                        .filter(|&ctrl| {
                            if st.list_cat != BindCat::All && ctrl.category() != st.list_cat {
                                return false;
                            }
                            if q.is_empty() {
                                return true;
                            }
                            let info = ctrl_info(st.pad_mode, ctrl, c);
                            info.action.to_ascii_lowercase().contains(&q)
                                || ctrl.full_name().to_ascii_lowercase().contains(&q)
                                || info.pc_key.to_ascii_lowercase().contains(&q)
                        })
                        .collect();
                    let count = filtered.len();

                    ui.scroll().fill().children(|ui| {
                        ui.column().w_fill().px(8).py(4).gap(2).children(|ui| {
                            for ctrl in filtered {
                                let info = ctrl_info(st.pad_mode, ctrl, c);
                                let is_sel = kbm_on && (st.hovered_ctrl == Some(ctrl) || st.selected_ctrl == ctrl);
                                let (_, rresp) = ui
                                    .row()
                                    .w_fill()
                                    .px(10)
                                    .py(7)
                                    .gap(8)
                                    .bg(if is_sel { C_RAISED } else { C_CLEAR })
                                    .border(1, if is_sel { C_LINE_HI } else { C_CLEAR })
                                    .rounded(6)
                                    .items_center()
                                    .justify_between()
                                    .children_with_response(|ui| {
                                        ui.row().gap(6).items_center().children(|ui| {
                                            if is_sel {
                                                ui.row().w(2).h(14).bg(C_ACCENT).rounded(1).children(|_| {});
                                            }
                                            ui.text(info.action)
                                                .text_size(12.0)
                                                .text_color(if !kbm_on { C_DIM_TEXT } else if is_sel { C_TEXT_PRI } else { C_TEXT_SEC });
                                        });
                                        ui.row().gap(8).items_center().children(|ui| {
                                            ui.text(ctrl.short())
                                                .text_size(10.5)
                                                .text_color(if !kbm_on { C_DIM_TEXT } else if is_sel { C_ACCENT } else { C_TEXT_MUT });
                                            ui.row()
                                                .px(7)
                                                .py(3)
                                                .bg(if !kbm_on { C_CARD } else if is_sel { C_ACCENT_BG } else { C_RAISED })
                                                .border(1, if !kbm_on { C_LINE_SUB } else if is_sel { C_ACCENT } else { C_LINE_HI })
                                                .rounded(5)
                                                .children(|ui| {
                                                    ui.text(&info.pc_key)
                                                        .font_bold()
                                                        .text_size(10.5)
                                                        .text_color(if !kbm_on { C_DIM_TEXT } else if is_sel { C_ACCENT } else { C_TEXT_PRI });
                                                });
                                        });
                                    });
                                if kbm_on {
                                    if rresp.hovered() {
                                        st.selected_ctrl = ctrl;
                                    }
                                        if rresp.clicked() {
                                            st.selected_ctrl = ctrl;
                                            open_rebind = Some((
                                                info.bind_key.to_string(),
                                                format!("{} ({})", info.action, ctrl.full_name()),
                                                info.pc_key,
                                            ));
                                        }
                                    }
                                }
                                // Native PC Actions (always accessible below the 24 pad inputs)
                                ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});
                                ui.row().w_fill().px(10).py(5).children(|ui| {
                                    ui.text("NATIVE PC ACTIONS")
                                        .font_bold()
                                        .text_size(10.0)
                                        .text_color(if kbm_on { C_TEXT_MUT } else { C_DIM_TEXT });
                                });
                                for &(bind_key, label, fallback) in &[
                                    ("QuickThrow", "Quick Throw / Detonate", "G"),
                                    ("SwitchShoulder", "Switch Shoulder (Aiming)", "X"),
                                    ("Dive", "Swim Dive Underwater", "Ctrl"),
                                    ("Focus", "Focus / Special (LS+RS)", "CapsLock, Mouse4"),
                                    ("Headlights", "Vehicle Headlights", "H"),
                                    ("Handbrake", "Driving Handbrake", "Space"),
                                    ("VehicleAim", "Vehicle Drive-By Aim", "Mouse2"),
                                    ("AircraftYawLeft", "Aircraft Yaw Left", "Q"),
                                    ("AircraftYawRight", "Aircraft Yaw Right", "E"),
                                    ("RightStickMouse", "Mouse -> Right Stick Hold", "Alt"),
                                ] {
                                    let cur = c
                                        .keybinds
                                        .get(bind_key)
                                        .cloned()
                                        .filter(|s| !s.trim().is_empty())
                                        .unwrap_or_else(|| fallback.to_string());
                                    if !q.is_empty()
                                        && !label.to_ascii_lowercase().contains(&q)
                                        && !bind_key.to_ascii_lowercase().contains(&q)
                                        && !cur.to_ascii_lowercase().contains(&q)
                                    {
                                        continue;
                                    }
                                    let (_, aresp) = ui
                                        .row()
                                        .w_fill()
                                        .px(10)
                                        .py(6)
                                        .gap(8)
                                        .rounded(6)
                                        .items_center()
                                        .justify_between()
                                        .children_with_response(|ui| {
                                            ui.text(label)
                                                .text_size(11.5)
                                                .text_color(if kbm_on { C_TEXT_SEC } else { C_DIM_TEXT });
                                            ui.row()
                                                .px(7)
                                                .py(3)
                                                .bg(if kbm_on { C_RAISED } else { C_CARD })
                                                .border(1, if kbm_on { C_LINE_HI } else { C_LINE_SUB })
                                                .rounded(5)
                                                .children(|ui| {
                                                    ui.text(&cur)
                                                        .font_bold()
                                                        .text_size(10.5)
                                                        .text_color(if kbm_on { C_TEXT_PRI } else { C_DIM_TEXT });
                                                });
                                        });
                                    if kbm_on && aresp.clicked() {
                                        open_rebind = Some((bind_key.to_string(), label.to_string(), cur));
                                    }
                                }
                            });
                        });

                    // Quiet Footer Count
                    ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});
                    ui.row().w_fill().px(12).py(7).bg(C_WELL).justify_between().items_center().children(|ui| {
                        ui.text(format!("{count} of 24 inputs"))
                            .text_size(10.5)
                            .text_color(if kbm_on { C_TEXT_MUT } else { C_DIM_TEXT });
                        ui.text("Click row to rebind")
                            .text_size(10.5)
                            .text_color(if kbm_on { C_TEXT_MUT } else { C_DIM_TEXT });
                    });
                });
        });

        if let Some((k, lbl, cur)) = open_rebind {
            st.rebind_key = Some(k);
            st.rebind_label = lbl;
            st.rebind_draft = cur;
            ui.open_dialog("rebind_key");
        }
    });
}

// =========================================================================
// Congac NATIVE PC CONTROLS (BUILT-IN, bin\congac_controls.dll) CONFIGURATION VIEW
// =========================================================================

const C_WARN: Color = Color::hex(0xE2A336);
const C_WARN_BG: Color = Color::hex(0x2B2213);
const C_WARN_LN: Color = Color::hex(0x5E4A22);

/// The three input stacks the launcher can hand the title.
const INPUT_BACKENDS: &[(&str, &str)] = &[
    ("jf_native", "Congac Native PC Controls (Built-in)"),
    ("builtin", "Built-in KB+M"),
    ("controller", "Controller Only"),
];

/// Whether Congac Native PC Controls is installed (`bin\congac_controls.dll`, or a legacy copy).
fn jf_dll_present() -> bool {
    crate::config::jf_controls_dll().is_some()
}

/// Opens a file with its default app, or its folder when the file does not exist yet.
fn open_path(path: &std::path::Path) {
    if path.is_file() {
        let _ = std::process::Command::new("explorer.exe").arg(path).spawn();
    } else {
        let dir = if path.extension().is_some() {
            path.parent().map(std::path::Path::to_path_buf).unwrap_or_else(|| path.to_path_buf())
        } else {
            path.to_path_buf()
        };
        let _ = std::fs::create_dir_all(&dir);
        let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
    }
}

/// Crisp 3-way segmented Input Backend selector. Keeps `kbm_support` consistent with the choice.
fn draw_backend_selector(ui: &mut Ui<'_>, c: &mut ControlsConfig, st: &mut ControlsUiState, dirty: &mut bool) {
    ui.row()
        .p(3)
        .gap(2)
        .bg(C_WELL)
        .border(1, C_LINE_SUB)
        .rounded(8)
        .items_center()
        .children(|ui| {
            for &(id, label) in INPUT_BACKENDS {
                let active = c.input_backend == id;
                let (_, resp) = if active {
                    ui.row()
                        .px(12)
                        .py(5)
                        .bg(C_ACCENT_BG)
                        .border(1, C_ACCENT)
                        .rounded(6)
                        .items_center()
                        .justify_center()
                        .children_with_response(|ui| {
                            ui.text(label).font_bold().text_size(11.5).text_color(C_TEXT_PRI);
                        })
                } else {
                    ui.row()
                        .px(12)
                        .py(5)
                        .rounded(6)
                        .hover(|s| s.bg(C_RAISED))
                        .items_center()
                        .justify_center()
                        .children_with_response(|ui| {
                            ui.text(label).text_size(11.5).text_color(C_TEXT_SEC);
                        })
                };
                if resp.clicked() && !active {
                    c.input_backend = id.to_string();
                    match id {
                        "builtin" => c.kbm_support = true,
                        "controller" => {
                            c.kbm_support = false;
                            st.hovered_ctrl = None;
                        }
                        _ => {}
                    }
                    *dirty = true;
                    ui.toast(match id {
                        "jf_native" => "Input: Congac Native PC Controls (Built-in)",
                        "builtin" => "Input: built-in Congac keyboard & mouse",
                        _ => "Input: controller only (keyboard & mouse decoupled)",
                    });
                }
            }
        });
}

fn jf_section(ui: &mut Ui<'_>, title: &str, body: impl FnOnce(&mut Ui<'_>)) {
    ui.column()
        .w_fill()
        .p(12)
        .gap(8)
        .bg(C_CARD)
        .border(1, C_LINE)
        .rounded(10)
        .children(|ui| {
            ui.text(title).font_bold().text_size(11.0).text_color(C_TEXT_MUT);
            ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});
            body(ui);
        });
}

fn jf_switch(ui: &mut Ui<'_>, label: &str, tip: &str, val: &mut bool, dirty: &mut bool) {
    let (_, resp) = ui
        .row()
        .w_fill()
        .justify_between()
        .items_center()
        .children_with_response(|ui| {
            ui.text(label).text_size(12.0).text_color(C_TEXT_PRI);
            if ui.switch(val, "").changed() {
                *dirty = true;
            }
        });
    ui.tooltip(&resp, tip);
}

fn jf_select(ui: &mut Ui<'_>, label: &str, tip: &str, val: &mut String, options: &[(&str, &str)], dirty: &mut bool) {
    let items: Vec<(usize, &str)> = options.iter().enumerate().map(|(i, (_, l))| (i, *l)).collect();
    let mut idx = options.iter().position(|(v, _)| *v == val.as_str()).unwrap_or(0);
    let (_, resp) = ui
        .row()
        .w_fill()
        .justify_between()
        .items_center()
        .gap(8)
        .children_with_response(|ui| {
            ui.text(label).text_size(12.0).text_color(C_TEXT_PRI);
            if ui.select(&mut idx, &items).w(150).changed() {
                if let Some((v, _)) = options.get(idx) {
                    *val = (*v).to_string();
                    *dirty = true;
                }
            }
        });
    ui.tooltip(&resp, tip);
}

/// Two-way Camera / Vehicle (or similar) mini segmented control on one row.
fn jf_pair(ui: &mut Ui<'_>, label: &str, val: &mut String, a: (&str, &str), b: (&str, &str), dirty: &mut bool) {
    ui.row().w_fill().justify_between().items_center().gap(8).children(|ui| {
        ui.text(label).text_size(12.0).text_color(C_TEXT_PRI);
        ui.row()
            .p(2)
            .gap(2)
            .bg(C_WELL)
            .border(1, C_LINE_SUB)
            .rounded(7)
            .children(|ui| {
                for (id, lbl) in [a, b] {
                    if seg_btn(ui, lbl, val.as_str() == id, true) && val.as_str() != id {
                        *val = id.to_string();
                        *dirty = true;
                    }
                }
            });
    });
}

#[allow(clippy::too_many_arguments)]
fn jf_slider(
    ui: &mut Ui<'_>,
    label: &str,
    tip: &str,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f32,
    fmt: impl Fn(f32) -> String,
    dirty: &mut bool,
) {
    let (_, resp) = ui.column().w_fill().gap(4).children_with_response(|ui| {
        ui.row().w_fill().justify_between().items_center().children(|ui| {
            ui.text(label).text_size(12.0).text_color(C_TEXT_PRI);
            ui.text(fmt(*val)).font_bold().text_size(11.5).text_color(C_TEXT_SEC);
        });
        if ui.slider(val, range).step(step).w_fill().changed() {
            *dirty = true;
        }
    });
    ui.tooltip(&resp, tip);
}

fn jf_key_ref(ui: &mut Ui<'_>, key: &str, action: &str) {
    ui.row().w_fill().gap(8).items_center().children(|ui| {
        ui.row()
            .w(62)
            .py(3)
            .bg(C_RAISED)
            .border(1, C_LINE_HI)
            .rounded(5)
            .justify_center()
            .items_center()
            .children(|ui| {
                ui.text(key).font_bold().text_size(10.5).text_color(C_TEXT_PRI);
            });
        ui.text(action).text_size(11.5).text_color(C_TEXT_SEC);
    });
}

fn draw_jf_native_view(ui: &mut Ui<'_>, c: &mut ControlsConfig, dirty: &mut bool) {
    let dll_ok = jf_dll_present();
    let jf_dir = crate::config::LauncherConfig::jf_dir();

    // Status pill + quick buttons
    ui.row()
        .w_fill()
        .px(12)
        .py(8)
        .gap(12)
        .bg(if dll_ok { C_CARD } else { C_WARN_BG })
        .border(1, if dll_ok { C_LINE } else { C_WARN_LN })
        .rounded(10)
        .items_center()
        .justify_between()
        .children(|ui| {
            ui.row().gap(10).items_center().children(|ui| {
                ui.row()
                    .px(9)
                    .py(3)
                    .gap(6)
                    .bg(if dll_ok { C_ACCENT_BG } else { C_WELL })
                    .border(1, if dll_ok { C_ACCENT_LN } else { C_WARN_LN })
                    .rounded(12)
                    .items_center()
                    .children(|ui| {
                        ui.text("●").text_size(8.0).text_color(if dll_ok { C_ACCENT } else { C_WARN });
                        ui.text(if dll_ok { "Congac Native PC Controls (Built-in) ready" } else { "Congac Native PC Controls (Built-in) not found" })
                            .font_bold()
                            .text_size(11.0)
                            .text_color(if dll_ok { C_TEXT_PRI } else { C_WARN });
                    });
                ui.text(if dll_ok {
                    "Built-in KB+M is silenced at launch so Congac Native PC Controls take full native control."
                } else {
                    "Update or reinstall Congac to restore its built-in PC Controls. Until then, launches fall back to built-in KB+M."
                })
                .text_size(11.5)
                .text_color(C_TEXT_MUT);
            });
            ui.row().gap(6).items_center().children(|ui| {
                for (label, target) in [
                    ("Open native-bindings.ini", jf_dir.join("native-bindings.ini")),
                    ("Open bindings folder", jf_dir.clone()),
                ] {
                    let (_, resp) = ui
                        .row()
                        .px(10)
                        .py(5)
                        .bg(C_RAISED)
                        .border(1, C_LINE_HI)
                        .rounded(7)
                        .hover(|s| s.bg(C_RAISED_HI))
                        .items_center()
                        .children_with_response(|ui| {
                            ui.text(label).text_size(11.0).text_color(C_TEXT_PRI);
                        });
                    if resp.clicked() {
                        open_path(&target);
                    }
                }
            });
        });

    ui.scroll().fill().children(|ui| {
        ui.row().w_fill().gap(12).pr(6).children(|ui| {
            // LEFT COLUMN
            ui.column().fill().gap(12).children(|ui| {
                jf_section(ui, "AIM & CAMERA", |ui| {
                    jf_slider(
                        ui,
                        "Aim Sensitivity",
                        "Mouse look speed on foot (AimSensitivity, 0.0003 to 0.0060). Default 0.0015.",
                        &mut c.jf.aim_sensitivity,
                        0.0003..=0.0060,
                        0.0001,
                        |v| format!("{v:.4}"),
                        dirty,
                    );
                    jf_select(
                        ui,
                        "Scope Sensitivity",
                        "Mouse speed while zoomed through a scope. Same reuses Aim Sensitivity.",
                        &mut c.jf.scope_sensitivity,
                        &[
                            ("same", "Same as aim"),
                            ("0.0005", "0.0005 (slow)"),
                            ("0.0010", "0.0010"),
                            ("0.0015", "0.0015"),
                            ("0.0020", "0.0020"),
                            ("0.0030", "0.0030 (fast)"),
                        ],
                        dirty,
                    );
                    jf_slider(
                        ui,
                        "Steady Aim Sensitivity",
                        "Multiplier while holding breath / steady aim (0.05 to 1.0). Default 0.30.",
                        &mut c.jf.steady_aim_sensitivity,
                        0.05..=1.0,
                        0.05,
                        |v| format!("{:.0}%", v * 100.0),
                        dirty,
                    );
                    jf_switch(ui, "Invert Y", "Inverts vertical mouse look (InvertY).", &mut c.invert_y, dirty);
                    jf_switch(ui, "Toggle Aim", "Right mouse toggles aim instead of hold (AimToggle).", &mut c.jf.aim_toggle, dirty);
                    jf_switch(
                        ui,
                        "Toggle Interact",
                        "Interact key toggles instead of hold (InteractToggle).",
                        &mut c.jf.interact_toggle,
                        dirty,
                    );
                    jf_switch(
                        ui,
                        "Vehicle Auto-Center",
                        "Recenters the vehicle camera after you stop moving the mouse (VehicleAutoCenter).",
                        &mut c.vehicle_auto_center,
                        dirty,
                    );
                });
                jf_section(ui, "PHONE TOUCHSCREEN", |ui| {
                    jf_pair(ui, "Phone Mouse Mode", &mut c.jf.phone_mouse_mode, ("touch", "Touch"), ("trackball", "Trackball"), dirty);
                    let mut step = c.jf.phone_mouse_step as f32;
                    jf_slider(
                        ui,
                        "Phone Step",
                        "Cursor step per mouse movement on the phone screen (5 to 120). Default 70.",
                        &mut step,
                        5.0..=120.0,
                        1.0,
                        |v| format!("{v:.0}"),
                        dirty,
                    );
                    c.jf.phone_mouse_step = (step.round() as u32).clamp(5, 120);
                    jf_switch(
                        ui,
                        "Phone Only Mode",
                        "Only the phone uses the mouse cursor; everything else stays native (PhoneOnly).",
                        &mut c.jf.phone_only,
                        dirty,
                    );
                });
                jf_section(ui, "GENERAL", |ui| {
                    let keys: Vec<(String, String)> = (1..=12).map(|n| (format!("F{n}"), format!("F{n}"))).collect();
                    let opts: Vec<(&str, &str)> = keys.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
                    jf_select(
                        ui,
                        "Menu Key",
                        "Opens the live in-game rebind overlay (MenuKey). Default F2.",
                        &mut c.jf.menu_key,
                        &opts,
                        dirty,
                    );
                    jf_select(
                        ui,
                        "Language",
                        "Overlay language (Language). Auto follows the system language.",
                        &mut c.jf.language,
                        &[
                            ("auto", "Auto"),
                            ("en", "English"),
                            ("de", "Deutsch"),
                            ("es", "Español"),
                            ("fr", "Français"),
                            ("it", "Italiano"),
                            ("pt", "Português"),
                            ("ru", "Русский"),
                            ("pl", "Polski"),
                            ("ja", "日本語"),
                            ("zh", "中文"),
                        ],
                        dirty,
                    );
                    jf_switch(ui, "Debug Log", "Writes a PC Controls log beside your bindings (Log).", &mut c.jf.log, dirty);
                });
            });

            // RIGHT COLUMN
            ui.column().fill().gap(12).children(|ui| {
                jf_section(ui, "MOUSE STEERING PER VEHICLE", |ui| {
                    ui.text("Camera: mouse looks around. Vehicle: mouse steers.")
                        .text_size(11.0)
                        .text_color(C_TEXT_MUT);
                    let cam = ("camera", "Camera");
                    let veh = ("vehicle", "Vehicle");
                    jf_pair(ui, "Car", &mut c.jf.mouse_car, cam, veh, dirty);
                    jf_pair(ui, "Bike", &mut c.jf.mouse_bike, cam, veh, dirty);
                    jf_pair(ui, "Boat", &mut c.jf.mouse_boat, cam, veh, dirty);
                    jf_pair(ui, "Plane", &mut c.jf.mouse_plane, cam, veh, dirty);
                    jf_pair(ui, "Helicopter", &mut c.jf.mouse_helicopter, cam, veh, dirty);
                    ui.row().w_fill().h(1).bg(C_LINE_SUB).children(|_| {});
                    jf_pair(ui, "Plane Axes", &mut c.jf.mouse_plane_axes, ("roll", "Roll"), ("yaw", "Yaw"), dirty);
                    jf_switch(
                        ui,
                        "Invert Plane Pitch",
                        "Inverts mouse pitch when steering planes (MousePlaneInvert).",
                        &mut c.jf.mouse_plane_invert,
                        dirty,
                    );
                });
                let menu_key = c.jf.menu_key.clone();
                jf_section(ui, "PC DEFAULTS", |ui| {
                    jf_key_ref(ui, "WASD", "Move / drive");
                    jf_key_ref(ui, "Space", "Jump / handbrake");
                    jf_key_ref(ui, "Shift", "Sprint");
                    jf_key_ref(ui, "Ctrl", "Crouch");
                    jf_key_ref(ui, "F", "Enter / exit vehicle");
                    jf_key_ref(ui, "E", "Interact / horn");
                    jf_key_ref(ui, "Tab", "Weapon wheel");
                    jf_key_ref(ui, "M", "Map");
                    jf_key_ref(ui, "V", "Camera");
                    jf_key_ref(ui, &menu_key, "Live in-game rebind overlay");
                });
            });
        });
    });
}
