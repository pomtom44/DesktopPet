//! The Settings window: plain Windows controls for the values in `settings.toml`.
//!
//! Only one window exists at a time. The main message loop passes messages through
//! [`handle_dialog_message`], so Tab, Enter and Esc work as in a normal dialog.

use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::rc::Rc;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, CreateFontIndirectW, DeleteObject, GetMonitorInfoW, HBRUSH, HFONT,
    MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{BST_CHECKED, BST_UNCHECKED};
use windows::Win32::UI::HiDpi::{
    AdjustWindowRectExForDpi, GetDpiForWindow, SystemParametersInfoForDpi,
};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_GROUPBOX, BS_PUSHBUTTON,
    CB_ADDSTRING, CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CBS_DROPDOWNLIST, CreateWindowExW,
    DefWindowProcW, DestroyWindow, ES_AUTOHSCROLL, ES_NUMBER, GetCursorPos, GetWindowTextLengthW,
    GetWindowTextW, HMENU, IDC_ARROW, IDCANCEL, IDOK, IsDialogMessageW, LoadCursorW,
    MB_ICONWARNING, MB_OK, MSG, MessageBoxW, NONCLIENTMETRICSW, RegisterClassW,
    SPI_GETNONCLIENTMETRICS, SW_SHOW, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SendMessageW, SetForegroundWindow, SetWindowPos, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT, WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD,
    WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME, WS_OVERLAPPED, WS_SYSMENU,
    WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::monitor_map;
use crate::monitors::Monitor;
use crate::pet::JumpMode;
use crate::settings::{FormInput, Settings, StartSpot};

/// Called with the new settings when the user presses Save. An error is shown to the user
/// and the window stays open.
pub type SaveHandler = Rc<dyn Fn(Settings) -> Result<(), String>>;
pub type ActionHandler = Rc<dyn Fn()>;
/// Re-reads the pets folder. Returns the new `(folder name, menu name)` list.
pub type ReloadHandler = Rc<dyn Fn() -> Vec<(String, String)>>;

/// What the window shows when it opens.
pub struct Form {
    pub settings: Settings,
    /// `(folder name, menu name)` of each pet.
    pub pets: Vec<(String, String)>,
    /// Folder name of the pet on screen now.
    pub current_pet: String,
    /// Connected monitors, with whether the pet may use each.
    pub monitors: Vec<Monitor>,
    /// Point on the floor under the pet, in screen pixels.
    pub pet_point: Option<(i32, i32)>,
}

const CLASS_NAME: PCWSTR = w!("DesktopPetSettings");

const ID_PET: i32 = 101;
const ID_JUMP: i32 = 102;
const ID_TURN_MIN: i32 = 103;
const ID_TURN_MAX: i32 = 104;
const ID_OPEN_FOLDER: i32 = 105;
const ID_RELOAD: i32 = 106;
const ID_AUTO_UPDATE: i32 = 107;
const ID_UPDATE_HOURS: i32 = 108;
const ID_CHECK_NOW: i32 = 109;
const ID_GITHUB: i32 = 110;
const ID_JUMP_MODE: i32 = 111;
const ID_DOUBLE_JUMP: i32 = 112;
const ID_MAP: i32 = 113;
const ID_START: i32 = 114;
const ID_IDENTIFY: i32 = 115;
const ID_BOUNCE: i32 = 116;
const ID_FALL: i32 = 117;
const ID_CLIMB: i32 = 118;
const ID_TURN_CHANCE: i32 = 119;
const ID_THROW: i32 = 120;
const ID_AUTOSTART: i32 = 121;
const ID_CLICK_THROUGH: i32 = 122;
const ID_GRAVITY: i32 = 123;
const ID_BASE_JUMP: i32 = 124;
const ID_ABOUT: i32 = 125;
const ID_HOLD_LAUNCH: i32 = 126;
const ID_DIZZY: i32 = 127;
const ID_SQUASH: i32 = 128;
const ID_PETTING: i32 = 129;
const ID_MEET_PETS: i32 = 130;
const ID_CHASE_PETS: i32 = 131;
const ID_TREATS: i32 = 132;
const ID_CHASE_CURSOR: i32 = 133;
const ID_SLEEP: i32 = 134;

/// Start spot dropdown entries, in order.
const START_SPOTS: [(StartSpot, &str); 2] = [
    (StartSpot::Primary, "Primary monitor"),
    (StartSpot::Last, "Where it was last"),
];

/// Jump mode dropdown entries, in order.
const JUMP_MODES: [(JumpMode, &str); 2] = [
    (JumpMode::Static, "Always this high"),
    (JumpMode::Dynamic, "Random, up to this"),
];

/// Layout at 96 DPI. Sections are labelled boxes in two columns. Inside them, fields sit
/// on a two-column grid: label, number field, unit. Positions are for the left column; the
/// right column is the same shifted by `COLUMN_DX`.
const COLUMN_W: i32 = 440;
const COLUMN_DX: i32 = COLUMN_W - 12;
const CLIENT_WIDTH: i32 = COLUMN_DX + COLUMN_W;
const GROUP_X: i32 = 12;
const GROUP_W: i32 = COLUMN_W - 2 * GROUP_X;
/// Left and right edges of the controls inside a box.
const COL0: i32 = 24;
const INNER_RIGHT: i32 = COLUMN_W - 24;
const COL1: i32 = 232;
const LABEL_W: i32 = 104;
const FIELD_W: i32 = 52;
const UNIT_W: i32 = 20;
/// Where the first field of a row starts: after column 0's label.
const FIELD0: i32 = COL0 + LABEL_W + 4;
const BUTTON_W: i32 = 100;
/// Distance between rows, and from a box's top edge to its first row.
const ROW: i32 = 30;
const GROUP_PAD_TOP: i32 = 22;
const GAP: i32 = 6;
const MAP_H: i32 = 120;
/// Heights of the boxes.
const PET_H: i32 = GROUP_PAD_TOP + ROW + 38;
const JUMP_H: i32 = GROUP_PAD_TOP + 3 * ROW + 34;
const FUN_H: i32 = GROUP_PAD_TOP + 3 * ROW + 34;
const MONITOR_H: i32 = GROUP_PAD_TOP + MAP_H + 30 + 38;
const WANDER_H: i32 = GROUP_PAD_TOP + 2 * ROW + 34;
const APP_H: i32 = GROUP_PAD_TOP + 2 * ROW + 36;
/// Top of each box. Left column: pets, jumping, fun. Right column: monitors, wandering, app.
const PET_TOP: i32 = 8;
const JUMP_TOP: i32 = PET_TOP + PET_H + GAP;
const FUN_TOP: i32 = JUMP_TOP + JUMP_H + GAP;
const MONITOR_TOP: i32 = 8;
const WANDER_TOP: i32 = MONITOR_TOP + MONITOR_H + GAP;
const APP_TOP: i32 = WANDER_TOP + WANDER_H + GAP;
const LEFT_BOTTOM: i32 = FUN_TOP + FUN_H;
const RIGHT_BOTTOM: i32 = APP_TOP + APP_H;
const CLIENT_HEIGHT: i32 = if LEFT_BOTTOM > RIGHT_BOTTOM {
    LEFT_BOTTOM
} else {
    RIGHT_BOTTOM
} + 48;

struct State {
    hwnd: HWND,
    pet: HWND,
    jump: HWND,
    jump_mode: HWND,
    double_jump: HWND,
    bounce: HWND,
    hold_launch: HWND,
    dizzy: HWND,
    squash: HWND,
    petting: HWND,
    meet_pets: HWND,
    chase_pets: HWND,
    treats: HWND,
    chase_cursor: HWND,
    sleep: HWND,
    turn_min: HWND,
    turn_max: HWND,
    fall: HWND,
    climb: HWND,
    turn_chance: HWND,
    throw: HWND,
    gravity: HWND,
    base_jump: HWND,
    autostart: HWND,
    click_through: HWND,
    auto_update: HWND,
    update_hours: HWND,
    start: HWND,
    font: HFONT,
    /// Folder names in dropdown order, after the "Random" entry.
    pet_ids: Vec<String>,
    /// Settings when the window opened: the base for values the window does not show,
    /// and the pet kept when Random is chosen.
    base: Settings,
    on_save: SaveHandler,
    on_open_folder: ActionHandler,
    on_reload: ReloadHandler,
    on_check_now: ActionHandler,
    on_open_github: ActionHandler,
    on_identify: ActionHandler,
    on_about: ActionHandler,
}

/// Handlers for the window's buttons.
pub struct Handlers {
    pub save: SaveHandler,
    pub open_folder: ActionHandler,
    pub reload: ReloadHandler,
    pub check_now: ActionHandler,
    pub open_github: ActionHandler,
    pub identify: ActionHandler,
    pub about: ActionHandler,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Opens the Settings window, or brings it to the front if it is already open.
pub fn open(form: &Form, handlers: Handlers) {
    if let Some(hwnd) = STATE.with_borrow(|s| s.as_ref().map(|s| s.hwnd)) {
        // SAFETY: the window is alive while the state exists.
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    if let Err(e) = create(form, handlers) {
        crate::logfile::write(&format!("Could not open the Settings window: {e}"));
    }
}

/// Lets the Settings window handle keyboard navigation. Returns `true` when the message
/// was used and must not be dispatched again.
pub fn handle_dialog_message(msg: &MSG) -> bool {
    let Some(hwnd) = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(|s| s.hwnd)))
    else {
        return false;
    };
    // SAFETY: `hwnd` is the live Settings window; `msg` is a valid message.
    unsafe { IsDialogMessageW(hwnd, msg).as_bool() }
}

/// Window styles, shared by creation and sizing.
const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0);
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_CONTROLPARENT.0 | WS_EX_DLGMODALFRAME.0);

/// The input controls the window reads back.
struct Controls {
    pet: HWND,
    jump: HWND,
    jump_mode: HWND,
    double_jump: HWND,
    bounce: HWND,
    hold_launch: HWND,
    dizzy: HWND,
    squash: HWND,
    petting: HWND,
    meet_pets: HWND,
    chase_pets: HWND,
    treats: HWND,
    chase_cursor: HWND,
    sleep: HWND,
    turn_min: HWND,
    turn_max: HWND,
    fall: HWND,
    climb: HWND,
    turn_chance: HWND,
    throw: HWND,
    gravity: HWND,
    base_jump: HWND,
    autostart: HWND,
    click_through: HWND,
    auto_update: HWND,
    update_hours: HWND,
    start: HWND,
}

fn create(form: &Form, handlers: Handlers) -> windows::core::Result<()> {
    // SAFETY: Win32 window creation on the UI thread with static strings.
    let (hwnd, instance) = unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH((COLOR_BTNFACE.0 + 1) as usize as *mut c_void),
            lpszClassName: CLASS_NAME,
            ..Default::default()
        };
        // Fails harmlessly when the class is already registered from an earlier opening.
        RegisterClassW(&raw const class);
        let hwnd = CreateWindowExW(
            EX_STYLE,
            CLASS_NAME,
            w!("DesktopPet Settings"),
            STYLE,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance),
            None,
        )?;
        (hwnd, instance)
    };

    // SAFETY: reads the DPI of our own window.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    monitor_map::register(instance);
    let builder = Builder {
        hwnd,
        instance,
        font: message_font(dpi),
        dpi,
        dx: Cell::new(0),
    };
    let controls = builder.add_controls(form);
    place_window(hwnd, dpi);

    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            hwnd,
            pet: controls.pet,
            jump: controls.jump,
            jump_mode: controls.jump_mode,
            double_jump: controls.double_jump,
            bounce: controls.bounce,
            hold_launch: controls.hold_launch,
            dizzy: controls.dizzy,
            squash: controls.squash,
            petting: controls.petting,
            meet_pets: controls.meet_pets,
            chase_pets: controls.chase_pets,
            treats: controls.treats,
            chase_cursor: controls.chase_cursor,
            sleep: controls.sleep,
            turn_min: controls.turn_min,
            turn_max: controls.turn_max,
            fall: controls.fall,
            climb: controls.climb,
            turn_chance: controls.turn_chance,
            throw: controls.throw,
            gravity: controls.gravity,
            base_jump: controls.base_jump,
            autostart: controls.autostart,
            click_through: controls.click_through,
            auto_update: controls.auto_update,
            update_hours: controls.update_hours,
            start: controls.start,
            font: builder.font,
            pet_ids: form.pets.iter().map(|(id, _)| id.clone()).collect(),
            base: form.settings.clone(),
            on_save: handlers.save,
            on_open_folder: handlers.open_folder,
            on_reload: handlers.reload,
            on_check_now: handlers.check_now,
            on_open_github: handlers.open_github,
            on_identify: handlers.identify,
            on_about: handlers.about,
        });
    });

    // SAFETY: shows our own window and focuses its first control.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(controls.pet));
    }
    Ok(())
}

/// Creates child controls. Positions and sizes are given at 96 DPI and scaled.
struct Builder {
    hwnd: HWND,
    instance: HINSTANCE,
    font: HFONT,
    dpi: u32,
    /// Shift added to every x: 0 for the left column, `COLUMN_DX` for the right.
    dx: Cell<i32>,
}

impl Builder {
    fn scale(&self, v: i32) -> i32 {
        v * self.dpi as i32 / 96
    }

    #[allow(clippy::too_many_arguments)]
    fn control(
        &self,
        class: PCWSTR,
        text: &str,
        style: WINDOW_STYLE,
        ex: WINDOW_EX_STYLE,
        id: i32,
        (x, y, w, h): (i32, i32, i32, i32),
    ) -> HWND {
        // SAFETY: creates a child of our own window; the text outlives the call.
        unsafe {
            let child = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | style,
                self.scale(x + self.dx.get()),
                self.scale(y),
                self.scale(w),
                self.scale(h),
                Some(self.hwnd),
                Some(HMENU(id as isize as *mut c_void)),
                Some(self.instance),
                None,
            )
            .unwrap_or_default();
            SendMessageW(
                child,
                WM_SETFONT,
                Some(WPARAM(self.font.0 as usize)),
                Some(LPARAM(1)),
            );
            child
        }
    }

    fn label(&self, text: &str, x: i32, y: i32, w: i32) {
        self.control(
            w!("STATIC"),
            text,
            WINDOW_STYLE(0),
            WINDOW_EX_STYLE(0),
            -1,
            (x, y + 3, w, 20),
        );
    }

    fn number(&self, id: i32, value: &str, x: i32, y: i32, w: i32) -> HWND {
        self.control(
            w!("EDIT"),
            value,
            WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_NUMBER as u32 | ES_AUTOHSCROLL as u32),
            WS_EX_CLIENTEDGE,
            id,
            (x, y, w, 24),
        )
    }

    fn checkbox(&self, text: &str, id: i32, checked: bool, (x, y, w): (i32, i32, i32)) -> HWND {
        let checkbox = self.control(
            w!("BUTTON"),
            text,
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            WINDOW_EX_STYLE(0),
            id,
            (x, y, w, 24),
        );
        let state = if checked { BST_CHECKED } else { BST_UNCHECKED };
        // SAFETY: sets the state of our own checkbox.
        unsafe {
            SendMessageW(checkbox, BM_SETCHECK, Some(WPARAM(state.0 as usize)), None);
        }
        checkbox
    }

    fn button(&self, text: &str, style: u32, id: i32, x: i32, y: i32, w: i32) {
        self.control(
            w!("BUTTON"),
            text,
            WS_TABSTOP | WINDOW_STYLE(style),
            WINDOW_EX_STYLE(0),
            id,
            (x, y, w, 28),
        );
    }

    /// A labelled box around a group of controls. Created after the controls it surrounds,
    /// so it sits below them and never takes the focus.
    fn group(&self, text: &str, (x, y, w, h): (i32, i32, i32, i32)) {
        self.control(
            w!("BUTTON"),
            text,
            WINDOW_STYLE(BS_GROUPBOX as u32),
            WINDOW_EX_STYLE(0),
            -1,
            (x, y, w, h),
        );
    }

    /// A number field in grid column 0 or 1 of a row, with its label before it and its unit
    /// after it.
    fn field(&self, column: i32, row: i32, label: &str, unit: &str, id: i32, value: &str) -> HWND {
        let x = if column == 0 { COL0 } else { COL1 };
        self.label(label, x, row, LABEL_W);
        let field = self.number(id, value, x + LABEL_W + 4, row, FIELD_W);
        self.label(unit, x + LABEL_W + 8 + FIELD_W, row, UNIT_W);
        field
    }

    /// Pet dropdown and the pets folder buttons. Returns the dropdown.
    fn add_pet_section(&self, form: &Form, top: i32) -> HWND {
        let row = top + GROUP_PAD_TOP;
        self.label("Pet", COL0, row, LABEL_W);
        let pet = self.control(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            ID_PET,
            (FIELD0, row, INNER_RIGHT - FIELD0, 240),
        );
        let selected = (!form.settings.random).then_some(form.current_pet.as_str());
        fill_pets(pet, &form.pets, selected);
        let push = BS_PUSHBUTTON as u32;
        let half = (INNER_RIGHT - FIELD0 - 8) / 2;
        self.button(
            "Open pets folder",
            push,
            ID_OPEN_FOLDER,
            FIELD0,
            row + ROW,
            half,
        );
        self.button(
            "Reload pets",
            push,
            ID_RELOAD,
            INNER_RIGHT - half,
            row + ROW,
            half,
        );
        self.group("Pets", (GROUP_X, top, GROUP_W, PET_H));
        pet
    }

    /// Jump height and mode, double jump, bounce, throw strength, gravity and hold to launch.
    /// Returns `[jump, jump_mode, double_jump, bounce, throw, gravity, hold_launch]`.
    fn add_jump_section(&self, settings: &Settings, top: i32) -> [HWND; 7] {
        let row = top + GROUP_PAD_TOP;
        let jump_text = (settings.jump_height.round() as u32).to_string();
        let jump = self.field(0, row, "Jump (0 = off)", "px", ID_JUMP, &jump_text);
        let jump_mode = self.control(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            ID_JUMP_MODE,
            (COL1, row, INNER_RIGHT - COL1, 120),
        );
        fill_jump_modes(jump_mode, settings.jump_mode);
        let double_jump = self.checkbox(
            "Double jump (click in mid-air)",
            ID_DOUBLE_JUMP,
            settings.double_jump,
            (COL0, row + ROW, COL1 - COL0 - 8),
        );
        let bounce = self.checkbox(
            "Bounce when it lands",
            ID_BOUNCE,
            settings.bounce,
            (COL1, row + ROW, INNER_RIGHT - COL1),
        );
        let throw = self.field(
            0,
            row + 2 * ROW,
            "Throw strength",
            "%",
            ID_THROW,
            &settings.throw_strength.to_string(),
        );
        let gravity = self.field(
            1,
            row + 2 * ROW,
            "Gravity",
            "%",
            ID_GRAVITY,
            &settings.gravity.to_string(),
        );
        let hold_launch = self.checkbox(
            "Hold still to launch: shakes, then up to 5x the jump",
            ID_HOLD_LAUNCH,
            settings.hold_launch,
            (COL0, row + 3 * ROW, INNER_RIGHT - COL0),
        );
        self.group("Jumping and throwing", (GROUP_X, top, GROUP_W, JUMP_H));
        [
            jump,
            jump_mode,
            double_jump,
            bounce,
            throw,
            gravity,
            hold_launch,
        ]
    }

    /// Turn timing and the turn, base jump, fall and climb chances.
    /// Returns `[turn_min, turn_max, turn_chance, base_jump, fall, climb]`.
    fn add_wander_section(&self, settings: &Settings, top: i32) -> [HWND; 6] {
        let row = top + GROUP_PAD_TOP;
        let turn_min = self.field(
            0,
            row,
            "Turn every",
            "to",
            ID_TURN_MIN,
            &settings.turn_min_secs.to_string(),
        );
        let max_x = FIELD0 + FIELD_W + 8 + UNIT_W;
        let turn_max = self.number(
            ID_TURN_MAX,
            &settings.turn_max_secs.to_string(),
            max_x,
            row,
            FIELD_W,
        );
        self.label("seconds", max_x + FIELD_W + 4, row, 80);
        let turn_chance = self.field(
            0,
            row + ROW,
            "Turn chance",
            "%",
            ID_TURN_CHANCE,
            &settings.turn_chance.to_string(),
        );
        let base_jump = self.field(
            1,
            row + ROW,
            "Base jump",
            "%",
            ID_BASE_JUMP,
            &settings.base_jump_chance.to_string(),
        );
        let fall = self.field(
            0,
            row + 2 * ROW,
            "Fall chance",
            "%",
            ID_FALL,
            &settings.fall_chance.to_string(),
        );
        let climb = self.field(
            1,
            row + 2 * ROW,
            "Climb chance",
            "%",
            ID_CLIMB,
            &settings.climb_chance.to_string(),
        );
        self.group("Wandering", (GROUP_X, top, GROUP_W, WANDER_H));
        [turn_min, turn_max, turn_chance, base_jump, fall, climb]
    }

    /// Dizzy, squash, petting, meeting and chasing pets, treats, chasing the mouse, sleep.
    /// Returns `[dizzy, squash, petting, meet_pets, chase_pets, treats, chase_cursor, sleep]`.
    fn add_fun_section(&self, settings: &Settings, top: i32) -> [HWND; 8] {
        let row = top + GROUP_PAD_TOP;
        let left = (COL0, COL1 - COL0 - 8);
        let right = (COL1, INNER_RIGHT - COL1);
        let dizzy = self.checkbox(
            "Dizzy after big falls",
            ID_DIZZY,
            settings.dizzy,
            (left.0, row, left.1),
        );
        let squash = self.checkbox(
            "Squash and stretch",
            ID_SQUASH,
            settings.squash,
            (right.0, row, right.1),
        );
        let petting = self.checkbox(
            "Petting (wiggle the mouse)",
            ID_PETTING,
            settings.petting,
            (left.0, row + ROW, left.1),
        );
        let meet_pets = self.checkbox(
            "Pets meet each other",
            ID_MEET_PETS,
            settings.meet_pets,
            (right.0, row + ROW, right.1),
        );
        let chase_cursor = self.field(
            0,
            row + 2 * ROW,
            "Chase the mouse",
            "%",
            ID_CHASE_CURSOR,
            &settings.chase_cursor_chance.to_string(),
        );
        let chase_pets = self.field(
            1,
            row + 2 * ROW,
            "Chase pets",
            "%",
            ID_CHASE_PETS,
            &settings.chase_pets_chance.to_string(),
        );
        let sleep = self.field(
            0,
            row + 3 * ROW,
            "Sleep after",
            "min",
            ID_SLEEP,
            &settings.sleep_minutes.to_string(),
        );
        let treats = self.checkbox(
            "Treats in the menu",
            ID_TREATS,
            settings.treats,
            (right.0, row + 3 * ROW, right.1),
        );
        self.group("Fun", (GROUP_X, top, GROUP_W, FUN_H));
        [
            dizzy,
            squash,
            petting,
            meet_pets,
            chase_pets,
            treats,
            chase_cursor,
            sleep,
        ]
    }

    /// The monitor picture, its detail line, the start spot and Identify.
    /// Returns the start spot dropdown.
    fn add_monitor_section(&self, form: &Form, top: i32) -> HWND {
        let settings = &form.settings;
        let map_top = top + GROUP_PAD_TOP;
        let map = self.control(
            monitor_map::CLASS_NAME,
            "",
            WS_TABSTOP,
            WINDOW_EX_STYLE(0),
            ID_MAP,
            (COL0, map_top, INNER_RIGHT - COL0, MAP_H),
        );
        let status = self.control(
            w!("STATIC"),
            "",
            WINDOW_STYLE(0),
            WINDOW_EX_STYLE(0),
            -1,
            (COL0, map_top + MAP_H + 4, INNER_RIGHT - COL0, 20),
        );
        monitor_map::init(
            map,
            form.monitors.clone(),
            form.pet_point,
            status,
            self.font,
        );

        let row = map_top + MAP_H + 30;
        self.label("Start on", COL0, row, LABEL_W);
        let start = self.control(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            ID_START,
            (FIELD0, row, 150, 120),
        );
        fill_combo(
            start,
            &START_SPOTS.map(|(_, text)| text),
            START_SPOTS
                .iter()
                .position(|(spot, _)| *spot == settings.start)
                .unwrap_or(0),
        );
        self.button(
            "Identify",
            BS_PUSHBUTTON as u32,
            ID_IDENTIFY,
            INNER_RIGHT - BUTTON_W,
            row - 2,
            BUTTON_W,
        );
        self.group(
            "Monitors the pet may use",
            (GROUP_X, top, GROUP_W, MONITOR_H),
        );
        start
    }

    /// Start with Windows, click-through, update checks, version and GitHub.
    /// Returns `[autostart, click_through, auto_update, update_hours]`.
    fn add_app_section(&self, settings: &Settings, top: i32) -> [HWND; 4] {
        let row = top + GROUP_PAD_TOP;
        let autostart = self.checkbox(
            "Start with Windows",
            ID_AUTOSTART,
            settings.start_with_windows,
            (COL0, row, COL1 - COL0 - 8),
        );
        let click_through = self.checkbox(
            "Click-through (tray menu)",
            ID_CLICK_THROUGH,
            settings.click_through,
            (COL1, row, INNER_RIGHT - COL1),
        );
        let auto_update = self.checkbox(
            "Updates every",
            ID_AUTO_UPDATE,
            settings.auto_update,
            (COL0, row + ROW, LABEL_W),
        );
        let update_hours = self.number(
            ID_UPDATE_HOURS,
            &settings.update_hours.to_string(),
            FIELD0,
            row + ROW,
            FIELD_W,
        );
        self.label("hours", FIELD0 + FIELD_W + 4, row + ROW, 60);
        let push = BS_PUSHBUTTON as u32;
        let button_x = INNER_RIGHT - BUTTON_W;
        self.button(
            "Check now",
            push,
            ID_CHECK_NOW,
            button_x,
            row + ROW - 2,
            BUTTON_W,
        );
        let version = format!("Version {}", crate::updater::CURRENT_VERSION);
        self.label(&version, COL0, row + 2 * ROW, 160);
        self.button(
            "About / help",
            push,
            ID_ABOUT,
            button_x - BUTTON_W - 8,
            row + 2 * ROW - 2,
            BUTTON_W,
        );
        self.button(
            "GitHub page",
            push,
            ID_GITHUB,
            button_x,
            row + 2 * ROW - 2,
            BUTTON_W,
        );
        self.group("App", (GROUP_X, top, GROUP_W, APP_H));
        [autostart, click_through, auto_update, update_hours]
    }

    /// Lays out the whole form. Creation order is the Tab order.
    fn add_controls(&self, form: &Form) -> Controls {
        let settings = &form.settings;
        let pet = self.add_pet_section(form, PET_TOP);
        let [
            jump,
            jump_mode,
            double_jump,
            bounce,
            throw,
            gravity,
            hold_launch,
        ] = self.add_jump_section(settings, JUMP_TOP);
        let [
            dizzy,
            squash,
            petting,
            meet_pets,
            chase_pets,
            treats,
            chase_cursor,
            sleep,
        ] = self.add_fun_section(settings, FUN_TOP);
        self.dx.set(COLUMN_DX);
        let start = self.add_monitor_section(form, MONITOR_TOP);
        let [turn_min, turn_max, turn_chance, base_jump, fall, climb] =
            self.add_wander_section(settings, WANDER_TOP);
        let [autostart, click_through, auto_update, update_hours] =
            self.add_app_section(settings, APP_TOP);

        let button_y = CLIENT_HEIGHT - 40;
        self.button(
            "Save",
            BS_DEFPUSHBUTTON as u32,
            IDOK.0,
            INNER_RIGHT - 2 * 80 - 8,
            button_y,
            80,
        );
        self.button(
            "Cancel",
            BS_PUSHBUTTON as u32,
            IDCANCEL.0,
            INNER_RIGHT - 80,
            button_y,
            80,
        );

        Controls {
            pet,
            jump,
            jump_mode,
            double_jump,
            bounce,
            hold_launch,
            dizzy,
            squash,
            petting,
            meet_pets,
            chase_pets,
            treats,
            chase_cursor,
            sleep,
            turn_min,
            turn_max,
            fall,
            climb,
            turn_chance,
            throw,
            gravity,
            base_jump,
            autostart,
            click_through,
            auto_update,
            update_hours,
            start,
        }
    }
}

/// Sizes the window for its DPI and centers it on the monitor under the cursor.
fn place_window(hwnd: HWND, dpi: u32) {
    center_window(hwnd, dpi, (CLIENT_WIDTH, CLIENT_HEIGHT), STYLE, EX_STYLE);
}

/// Gives a window a client area of `client` pixels at 96 DPI, scaled for `dpi`, and centers
/// it on the monitor under the cursor.
pub(crate) fn center_window(
    hwnd: HWND,
    dpi: u32,
    (client_width, client_height): (i32, i32),
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
) {
    let scale = |v: i32| v * dpi as i32 / 96;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(client_width),
        bottom: scale(client_height),
    };
    // SAFETY: plain Win32 queries and a move of our own window; pointers are to locals.
    unsafe {
        let _ = AdjustWindowRectExForDpi(&raw mut rect, style, false, ex_style, dpi);
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&raw mut cursor);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let _ = GetMonitorInfoW(
            MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST),
            &raw mut info,
        );
        let work = info.rcWork;
        let x = work.left + (work.right - work.left - width) / 2;
        let y = work.top + (work.bottom - work.top - height).max(0) / 2;
        let _ = SetWindowPos(hwnd, None, x, y, width, height, SWP_NOZORDER);
    }
}

/// Fills the pet dropdown: "Random" first, then each pet. Selects the pet with folder name
/// `selected`, or "Random" when `None` or not found.
fn fill_pets(combo: HWND, pets: &[(String, String)], selected: Option<&str>) {
    // SAFETY: messages to our own combo box; Windows copies each string.
    unsafe {
        SendMessageW(combo, CB_RESETCONTENT, None, None);
        let add = |text: &str| {
            let text = HSTRING::from(text);
            SendMessageW(
                combo,
                CB_ADDSTRING,
                None,
                Some(LPARAM(text.as_ptr() as isize)),
            );
        };
        add("Random (changes on each turn)");
        for (_, name) in pets {
            add(name);
        }
        let index = selected
            .and_then(|id| pets.iter().position(|(pet_id, _)| pet_id == id))
            .map_or(0, |i| i + 1);
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(index)), None);
    }
}

/// Fills a dropdown with `items` and selects `selected`.
fn fill_combo(combo: HWND, items: &[&str], selected: usize) {
    // SAFETY: messages to our own combo box; Windows copies each string.
    unsafe {
        for text in items {
            let text = HSTRING::from(*text);
            SendMessageW(
                combo,
                CB_ADDSTRING,
                None,
                Some(LPARAM(text.as_ptr() as isize)),
            );
        }
        SendMessageW(combo, CB_SETCURSEL, Some(WPARAM(selected)), None);
    }
}

fn fill_jump_modes(combo: HWND, mode: JumpMode) {
    let index = JUMP_MODES.iter().position(|(m, _)| *m == mode).unwrap_or(0);
    fill_combo(combo, &JUMP_MODES.map(|(_, text)| text), index);
}

/// The value of the entry selected in a dropdown filled from `entries`, or the first.
fn selected_value<T: Copy>(combo: HWND, entries: &[(T, &str)]) -> T {
    // SAFETY: reads the selection of our own combo box.
    let selected = unsafe { SendMessageW(combo, CB_GETCURSEL, None, None).0 };
    usize::try_from(selected)
        .ok()
        .and_then(|i| entries.get(i))
        .map_or(entries[0].0, |(value, _)| *value)
}

fn is_checked(checkbox: HWND) -> bool {
    // SAFETY: reads the state of our own checkbox.
    unsafe { SendMessageW(checkbox, BM_GETCHECK, None, None).0 == BST_CHECKED.0 as isize }
}

/// The folder name selected in the dropdown, or `None` for "Random".
fn selected_pet(combo: HWND, pet_ids: &[String]) -> Option<String> {
    // SAFETY: reads the selection of our own combo box.
    let selected = unsafe { SendMessageW(combo, CB_GETCURSEL, None, None).0 };
    usize::try_from(selected)
        .ok()
        .filter(|&i| i >= 1)
        .and_then(|i| pet_ids.get(i - 1).cloned())
}

/// Re-reads the pets folder and refills the dropdown, keeping the selected pet if it
/// still exists.
fn reload() {
    let Some((reload, combo, previous)) = STATE.with_borrow(|s| {
        s.as_ref()
            .map(|s| (s.on_reload.clone(), s.pet, selected_pet(s.pet, &s.pet_ids)))
    }) else {
        return;
    };
    // The state is not borrowed here, so the handler can show message boxes.
    let pets = reload();
    fill_pets(combo, &pets, previous.as_deref());
    STATE.with_borrow_mut(|s| {
        if let Some(s) = s.as_mut() {
            s.pet_ids = pets.into_iter().map(|(id, _)| id).collect();
        }
    });
}

/// The font Windows uses for dialogs and message boxes, at this DPI.
pub(crate) fn message_font(dpi: u32) -> HFONT {
    let mut metrics = NONCLIENTMETRICSW {
        cbSize: size_of::<NONCLIENTMETRICSW>() as u32,
        ..Default::default()
    };
    // SAFETY: `metrics` is a valid NONCLIENTMETRICSW with `cbSize` set.
    unsafe {
        let _ = SystemParametersInfoForDpi(
            SPI_GETNONCLIENTMETRICS.0,
            metrics.cbSize,
            Some(std::ptr::from_mut(&mut metrics).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0).0,
            dpi,
        );
        CreateFontIndirectW(&raw const metrics.lfMessageFont)
    }
}

fn window_text(hwnd: HWND) -> String {
    // SAFETY: reads a control's text into a buffer of the reported length.
    unsafe {
        let len = GetWindowTextLengthW(hwnd).max(0) as usize;
        let mut buffer = vec![0u16; len + 1];
        let copied = GetWindowTextW(hwnd, &mut buffer).max(0) as usize;
        String::from_utf16_lossy(&buffer[..copied])
    }
}

/// Reads the fields. Returns the settings to save, or a message saying what to fix.
fn read_form() -> Option<(HWND, Result<Settings, String>, SaveHandler)> {
    STATE.with_borrow(|s| {
        let s = s.as_ref()?;
        let (pet, random) = match selected_pet(s.pet, &s.pet_ids) {
            Some(id) => (Some(id), false),
            None => (s.base.pet.clone(), true),
        };
        let (jump, turn_min, turn_max, hours) = (
            window_text(s.jump),
            window_text(s.turn_min),
            window_text(s.turn_max),
            window_text(s.update_hours),
        );
        let (fall, climb) = (window_text(s.fall), window_text(s.climb));
        let (turn_chance, throw) = (window_text(s.turn_chance), window_text(s.throw));
        let (gravity, base_jump) = (window_text(s.gravity), window_text(s.base_jump));
        let (chase_pets, chase_cursor) = (window_text(s.chase_pets), window_text(s.chase_cursor));
        let sleep = window_text(s.sleep);
        let monitors = monitor_map::choices();
        let settings = s.base.with_form(&FormInput {
            pet,
            random,
            jump_height: &jump,
            jump_mode: selected_value(s.jump_mode, &JUMP_MODES),
            double_jump: is_checked(s.double_jump),
            bounce: is_checked(s.bounce),
            hold_launch: is_checked(s.hold_launch),
            turn_min_secs: &turn_min,
            turn_max_secs: &turn_max,
            turn_chance: &turn_chance,
            throw_strength: &throw,
            gravity: &gravity,
            base_jump_chance: &base_jump,
            fall_chance: &fall,
            climb_chance: &climb,
            dizzy: is_checked(s.dizzy),
            squash: is_checked(s.squash),
            petting: is_checked(s.petting),
            meet_pets: is_checked(s.meet_pets),
            chase_pets_chance: &chase_pets,
            treats: is_checked(s.treats),
            chase_cursor_chance: &chase_cursor,
            sleep_minutes: &sleep,
            start_with_windows: is_checked(s.autostart),
            click_through: is_checked(s.click_through),
            auto_update: is_checked(s.auto_update),
            update_hours: &hours,
            monitors: &monitors,
            start: selected_value(s.start, &START_SPOTS),
        });
        Some((s.hwnd, settings, s.on_save.clone()))
    })
}

fn save() {
    let Some((hwnd, settings, on_save)) = read_form() else {
        return;
    };
    // The state is not borrowed here, so the handler and message boxes can run freely.
    match settings.and_then(|settings| on_save(settings)) {
        Ok(()) => {
            // SAFETY: closes our own window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        Err(message) => {
            // SAFETY: modal message box owned by the Settings window.
            unsafe {
                MessageBoxW(
                    Some(hwnd),
                    &HSTRING::from(message),
                    w!("DesktopPet Settings"),
                    MB_OK | MB_ICONWARNING,
                );
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = (wparam.0 & 0xFFFF) as i32;
            match id {
                id if id == IDOK.0 => save(),
                id if id == IDCANCEL.0 => {
                    // SAFETY: closes our own window.
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                ID_RELOAD => reload(),
                ID_CHECK_NOW | ID_GITHUB | ID_IDENTIFY | ID_ABOUT => {
                    let action = STATE.with_borrow(|s| {
                        s.as_ref().map(|s| match id {
                            ID_CHECK_NOW => s.on_check_now.clone(),
                            ID_GITHUB => s.on_open_github.clone(),
                            ID_ABOUT => s.on_about.clone(),
                            _ => s.on_identify.clone(),
                        })
                    });
                    if let Some(action) = action {
                        action();
                    }
                }
                ID_OPEN_FOLDER => {
                    if let Some(open) =
                        STATE.with_borrow(|s| s.as_ref().map(|s| s.on_open_folder.clone()))
                    {
                        open();
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            // SAFETY: closes our own window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            if let Some(state) = STATE.with_borrow_mut(Option::take) {
                // SAFETY: the controls using the font are destroyed with the window.
                unsafe {
                    let _ = DeleteObject(state.font.into());
                }
            }
            LRESULT(0)
        }
        // SAFETY: default handling for everything else.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}
