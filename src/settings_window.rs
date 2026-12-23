//! The Settings window: plain Windows controls for the values in `settings.toml`.
//!
//! Only one window exists at a time. The main message loop passes messages through
//! [`handle_dialog_message`], so Tab, Enter and Esc work as in a normal dialog.

use std::cell::RefCell;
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
    BM_GETCHECK, BM_SETCHECK, BS_AUTOCHECKBOX, BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CB_ADDSTRING,
    CB_GETCURSEL, CB_RESETCONTENT, CB_SETCURSEL, CBS_DROPDOWNLIST, CreateWindowExW, DefWindowProcW,
    DestroyWindow, ES_AUTOHSCROLL, ES_NUMBER, GetCursorPos, GetWindowTextLengthW, GetWindowTextW,
    HMENU, IDC_ARROW, IDCANCEL, IDOK, IsDialogMessageW, LoadCursorW, MB_ICONWARNING, MB_OK, MSG,
    MessageBoxW, NONCLIENTMETRICSW, RegisterClassW, SPI_GETNONCLIENTMETRICS, SW_SHOW, SWP_NOZORDER,
    SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetForegroundWindow, SetWindowPos,
    ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_SETFONT,
    WNDCLASSW, WS_BORDER, WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT,
    WS_EX_DLGMODALFRAME, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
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

/// Client area size at 96 DPI.
const CLIENT_WIDTH: i32 = 360;
const CLIENT_HEIGHT: i32 = 570;

struct State {
    hwnd: HWND,
    pet: HWND,
    jump: HWND,
    jump_mode: HWND,
    double_jump: HWND,
    bounce: HWND,
    turn_min: HWND,
    turn_max: HWND,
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
}

/// Handlers for the window's buttons.
pub struct Handlers {
    pub save: SaveHandler,
    pub open_folder: ActionHandler,
    pub reload: ReloadHandler,
    pub check_now: ActionHandler,
    pub open_github: ActionHandler,
    pub identify: ActionHandler,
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
    turn_min: HWND,
    turn_max: HWND,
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
            turn_min: controls.turn_min,
            turn_max: controls.turn_max,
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
                self.scale(x),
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

    /// The monitor picture, its detail line, the start spot and Identify.
    /// Returns the start spot dropdown.
    fn add_monitor_section(&self, form: &Form) -> HWND {
        let settings = &form.settings;
        self.label("Monitors the pet may use", 16, 198, 328);
        let map = self.control(
            monitor_map::CLASS_NAME,
            "",
            WS_TABSTOP,
            WINDOW_EX_STYLE(0),
            ID_MAP,
            (16, 222, 328, 150),
        );
        let status = self.control(
            w!("STATIC"),
            "",
            WINDOW_STYLE(0),
            WINDOW_EX_STYLE(0),
            -1,
            (16, 376, 328, 20),
        );
        monitor_map::init(
            map,
            form.monitors.clone(),
            form.pet_point,
            status,
            self.font,
        );

        self.label("Start on", 16, 404, 130);
        let start = self.control(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            ID_START,
            (150, 404, 112, 120),
        );
        fill_combo(
            start,
            &START_SPOTS.map(|(_, text)| text),
            START_SPOTS
                .iter()
                .position(|(spot, _)| *spot == settings.start)
                .unwrap_or(0),
        );
        self.button("Identify", BS_PUSHBUTTON as u32, ID_IDENTIFY, 268, 402, 76);
        start
    }

    /// Lays out the whole form. Creation order is the Tab order.
    fn add_controls(&self, form: &Form) -> Controls {
        let settings = &form.settings;

        self.label("Pet", 16, 16, 120);
        let pet = self.control(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            ID_PET,
            (150, 16, 194, 240),
        );
        let selected = (!settings.random).then_some(form.current_pet.as_str());
        fill_pets(pet, &form.pets, selected);
        let push = BS_PUSHBUTTON as u32;
        self.button("Open pets folder", push, ID_OPEN_FOLDER, 150, 48, 112);
        self.button("Reload pets", push, ID_RELOAD, 268, 48, 76);

        self.label("Jump height (0 = off)", 16, 92, 130);
        let jump_text = (settings.jump_height.round() as u32).to_string();
        let jump = self.number(ID_JUMP, &jump_text, 150, 92, 70);
        let jump_mode = self.control(
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            WINDOW_EX_STYLE(0),
            ID_JUMP_MODE,
            (228, 92, 116, 120),
        );
        fill_jump_modes(jump_mode, settings.jump_mode);
        let double_jump = self.checkbox(
            "Double jump (click in mid-air)",
            ID_DOUBLE_JUMP,
            settings.double_jump,
            (16, 122, 186),
        );
        let bounce = self.checkbox(
            "Bounce when thrown",
            ID_BOUNCE,
            settings.bounce,
            (210, 122, 134),
        );

        self.label("Turn chance every", 16, 162, 130);
        let turn_min = self.number(
            ID_TURN_MIN,
            &settings.turn_min_secs.to_string(),
            150,
            162,
            60,
        );
        self.label("to", 218, 162, 20);
        let turn_max = self.number(
            ID_TURN_MAX,
            &settings.turn_max_secs.to_string(),
            242,
            162,
            60,
        );
        self.label("seconds", 308, 162, 50);

        let start = self.add_monitor_section(form);

        let auto_update = self.checkbox(
            "Check for updates",
            ID_AUTO_UPDATE,
            settings.auto_update,
            (16, 444, 130),
        );
        let update_hours = self.number(
            ID_UPDATE_HOURS,
            &settings.update_hours.to_string(),
            150,
            444,
            60,
        );
        self.label("hours between checks", 218, 444, 130);

        let version = format!("Version {}", crate::updater::CURRENT_VERSION);
        self.label(&version, 16, 482, 130);
        self.button("Check now", push, ID_CHECK_NOW, 150, 482, 90);
        self.button("GitHub page", push, ID_GITHUB, 246, 482, 98);

        self.button("Save", BS_DEFPUSHBUTTON as u32, IDOK.0, 190, 528, 74);
        self.button("Cancel", push, IDCANCEL.0, 270, 528, 74);

        Controls {
            pet,
            jump,
            jump_mode,
            double_jump,
            bounce,
            turn_min,
            turn_max,
            auto_update,
            update_hours,
            start,
        }
    }
}

/// Sizes the window for its DPI and centers it on the monitor under the cursor.
fn place_window(hwnd: HWND, dpi: u32) {
    let scale = |v: i32| v * dpi as i32 / 96;
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: scale(CLIENT_WIDTH),
        bottom: scale(CLIENT_HEIGHT),
    };
    // SAFETY: plain Win32 queries and a move of our own window; pointers are to locals.
    unsafe {
        let _ = AdjustWindowRectExForDpi(&raw mut rect, STYLE, false, EX_STYLE, dpi);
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
        let y = work.top + (work.bottom - work.top - height) / 2;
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
fn message_font(dpi: u32) -> HFONT {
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
        let monitors = monitor_map::choices();
        let settings = s.base.with_form(&FormInput {
            pet,
            random,
            jump_height: &jump,
            jump_mode: selected_value(s.jump_mode, &JUMP_MODES),
            double_jump: is_checked(s.double_jump),
            bounce: is_checked(s.bounce),
            turn_min_secs: &turn_min,
            turn_max_secs: &turn_max,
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
                ID_CHECK_NOW | ID_GITHUB | ID_IDENTIFY => {
                    let action = STATE.with_borrow(|s| {
                        s.as_ref().map(|s| match id {
                            ID_CHECK_NOW => s.on_check_now.clone(),
                            ID_GITHUB => s.on_open_github.clone(),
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
