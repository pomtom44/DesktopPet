//! The About window: what the pet does, how to play with it, and what each setting means.
//!
//! Only one window exists at a time. The main message loop passes messages through
//! [`handle_dialog_message`], so Tab, Enter and Esc work as in a normal dialog.

use std::cell::RefCell;
use std::ffi::c_void;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    COLOR_BTNFACE, COLOR_WINDOW, COLOR_WINDOWTEXT, DeleteObject, GetSysColor, GetSysColorBrush,
    HBRUSH, HDC, HFONT, SetBkColor, SetTextColor,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    BS_DEFPUSHBUTTON, BS_PUSHBUTTON, CreateWindowExW, DefWindowProcW, DestroyWindow, ES_MULTILINE,
    ES_READONLY, HMENU, IDC_ARROW, IDCANCEL, IDOK, IsDialogMessageW, LoadCursorW, MSG,
    RegisterClassW, SW_SHOW, SendMessageW, SetForegroundWindow, ShowWindow, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_CLOSE, WM_COMMAND, WM_CTLCOLORSTATIC, WM_DESTROY, WM_SETFONT, WNDCLASSW,
    WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_EX_CONTROLPARENT, WS_EX_DLGMODALFRAME,
    WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::settings_window::{center_window, message_font};

const CLASS_NAME: PCWSTR = w!("DesktopPetAbout");
const ID_GITHUB: i32 = 201;

/// Layout at 96 DPI.
const CLIENT_WIDTH: i32 = 560;
const CLIENT_HEIGHT: i32 = 520;
const MARGIN: i32 = 12;
const BUTTON_W: i32 = 100;
const BUTTON_H: i32 = 28;

const STYLE: WINDOW_STYLE = WINDOW_STYLE(WS_OVERLAPPED.0 | WS_CAPTION.0 | WS_SYSMENU.0);
const EX_STYLE: WINDOW_EX_STYLE = WINDOW_EX_STYLE(WS_EX_CONTROLPARENT.0 | WS_EX_DLGMODALFRAME.0);

/// The help text, after the version line. Lines end in `\n`; the text box needs `\r\n`.
const HELP: &str = "\
A small animated pet that walks along the bottom of your screens, on top of the taskbar.

PLAYING WITH THE PET
- Click the pet: it jumps when you let go of the button.
- Click it again while it is in the air: a double jump, from where it is (if Double jump is on).
- Hold the button down on the pet: it holds still. Keep holding without moving and after a second it starts to shake, harder and harder up to five seconds. Let go and it launches itself: held 1 second, as high as a full jump; 2 seconds, twice as high; up to 5 times as high at 5 seconds. Hold it for 6 seconds and it launches by itself (if Hold still to launch is on).
- Drag the pet and let go: it drops onto any monitor it may use and falls to the floor. Let go over a gap, off the screen or over a blocked monitor, and it goes back to where you picked it up.
- Throw it: drag it and let go while the mouse is still moving. It flies off at the speed of your flick, bounces off the sides of the screens, and lands on whatever floor it comes down on, even a higher monitor than the one it started on.
- Pet it: wiggle the mouse back and forth over it. It stops and shows hearts.
- Hold the mouse just above its head for a moment: it jumps to catch it.
- Right-click the pet: the menu.
- Add another pet from the menu, or run DesktopPet.exe again. Each pet is its own copy of the app; \"Quit all\" in the menu closes them all.

WHAT IT DOES ON ITS OWN
- Walks, and turns around now and then.
- Walks across to a neighbouring monitor when the floors line up (within 64 pixels). Otherwise it turns around at the edge.
- Falling: at the edge of a floor with a lower monitor below or beside it, it sometimes steps off and falls onto it. It never falls from the middle of a floor.
- Climbing: at a wall with a higher floor above or beside it, it sometimes climbs up. If the higher screen is across a gap, it climbs out of sight, waits a moment, then walks in from the side.
- Base jump: at a wall or where two monitors meet, it sometimes climbs part of the way up and leaps off.
- In Random mode it changes into a different pet each time it turns around at random.
- After a big fall, throw or launch it is dizzy for a few seconds: it wobbles and staggers slowly.
- It squashes when it lands and stretches when it jumps.
- Sometimes it chases the mouse pointer when the pointer is near the floor.
- With other pets running, they bump into each other and turn around, hop over each other, bounce off a pet dropped on their head, and sometimes chase each other.
- When you leave the computer alone for a while it lies down and sleeps. Use the mouse or keyboard to wake it.

THE MENU
- Random: change pet at random as it wanders. Or pick one pet from the list.
- Click-through: the pet ignores the mouse, so clicks go to the windows behind it. While this is on, use the pet icon in the notification area (next to the clock) to open the menu and turn it off.
- Add another pet: start another pet, a random one or the one you pick.
- Drop a treat: a cookie falls onto the floor and the pet runs over to eat it.
- Settings...: change the options below.
- About: this window.
- Quit closes this pet. Quit all closes every pet.

SETTINGS: PETS
- Pet: which pet to show, or Random.
- Open pets folder: where the pets live. Reload pets: read the folder again after changing it.

SETTINGS: JUMPING AND THROWING
- Jump: how high a click makes it jump, in pixels. 0 turns jumping off.
- Always this high: every jump is the full height. Random, up to this: each jump is a random height up to it.
- Double jump: click in mid-air to jump again.
- Bounce when it lands: a thrown or dropped pet bounces before it walks on.
- Hold still to launch: hold the button on the pet without moving to charge a launch of up to 5 times the jump height.
- Throw strength: how much of your flick's speed the pet takes, in percent (10 to 200).
- Gravity: in percent of normal (25 to 400). Lower is floatier, higher is snappier. Jumps keep their height.

SETTINGS: FUN
- Dizzy after big falls: wobbles and staggers for a few seconds after a fall of about 400 pixels or more.
- Squash and stretch: squashes on landing, stretches on take-off.
- Petting: wiggling the mouse over the pet pets it.
- Pets meet each other: bumping, hopping over and bouncing off other pets.
- Chase the mouse: how likely, every few seconds, it is to chase a pointer near the floor. Also turns on jumping at a pointer above its head. 0 turns both off.
- Chase pets: how likely, every few seconds, it is to chase another pet on the same floor. 0 turns it off.
- Sleep after: minutes with no mouse or keyboard use before it sleeps. 0 means it never sleeps.
- Treats in the menu: shows Drop a treat.

SETTINGS: WANDERING
- Turn every ... to ... seconds: how often it thinks about turning around.
- Turn chance: how likely it is to turn each time. 0 means it never turns at random.
- Base jump, Fall chance, Climb chance: how likely each one is at each edge it reaches. 0 turns it off.

SETTINGS: MONITORS
- Click a monitor in the picture to let the pet use it or keep it off. A blocked monitor acts as a wall. One monitor always stays on.
- Identify: shows each monitor's number on the real screens.
- Start on: the primary monitor, or where the pet was when the app last closed.

SETTINGS: APP
- Start with Windows: start the pet when you sign in.
- Click-through: the same as in the menu.
- Updates every ... hours: check GitHub for a new version. It always asks before it installs anything. Check now checks at once.
- GitHub page: the project's home, with downloads and release notes.

YOUR OWN PETS
Make a folder inside the pets folder and put a walking animation in it called walk.gif. Then choose Reload pets in Settings. An optional pet.toml file sets its name, which way it faces, its speed, size, how high it stands and background removal. The starter pets' pet.toml files explain each option.

FILES
settings.toml, DesktopPet.log and the pets folder are kept next to DesktopPet.exe. You can edit settings.toml by hand while the app is closed.
";

struct State {
    hwnd: HWND,
    font: HFONT,
    on_github: fn(),
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// The full text shown in the window, with Windows line endings.
fn text() -> String {
    let version = crate::updater::CURRENT_VERSION;
    format!("DesktopPet {version}\n\n{HELP}").replace('\n', "\r\n")
}

/// Opens the About window, or brings it to the front if it is already open.
/// `on_github` opens the project page.
pub fn open(on_github: fn()) {
    if let Some(hwnd) = STATE.with_borrow(|s| s.as_ref().map(|s| s.hwnd)) {
        // SAFETY: the window is alive while the state exists.
        unsafe {
            let _ = SetForegroundWindow(hwnd);
        }
        return;
    }
    if let Err(e) = create(on_github) {
        crate::logfile::write(&format!("Could not open the About window: {e}"));
    }
}

/// Lets the About window handle keyboard navigation. Returns `true` when the message
/// was used and must not be dispatched again.
pub fn handle_dialog_message(msg: &MSG) -> bool {
    let Some(hwnd) = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(|s| s.hwnd)))
    else {
        return false;
    };
    // SAFETY: `hwnd` is the live About window; `msg` is a valid message.
    unsafe { IsDialogMessageW(hwnd, msg).as_bool() }
}

/// Registers the class and creates the empty top-level window, not yet shown or sized.
fn create_window() -> windows::core::Result<(HWND, HINSTANCE)> {
    // SAFETY: Win32 window creation on the UI thread with static strings.
    unsafe {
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
            w!("About DesktopPet"),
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
        Ok((hwnd, instance))
    }
}

fn create(on_github: fn()) -> windows::core::Result<()> {
    let (hwnd, instance) = create_window()?;
    // SAFETY: reads the DPI of our own window.
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
    let font = message_font(dpi);
    let scale = |v: i32| v * dpi as i32 / 96;
    let child = |class: PCWSTR, text: &str, style: u32, ex: WINDOW_EX_STYLE, id: i32, rect| {
        let (x, y, w, h): (i32, i32, i32, i32) = rect;
        // SAFETY: creates a child of our own window; the text outlives the call.
        unsafe {
            let control = CreateWindowExW(
                ex,
                class,
                &HSTRING::from(text),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(style),
                scale(x),
                scale(y),
                scale(w),
                scale(h),
                Some(hwnd),
                Some(HMENU(id as isize as *mut c_void)),
                Some(instance),
                None,
            )
            .unwrap_or_default();
            SendMessageW(
                control,
                WM_SETFONT,
                Some(WPARAM(font.0 as usize)),
                Some(LPARAM(1)),
            );
            control
        }
    };

    let button_y = CLIENT_HEIGHT - MARGIN - BUTTON_H;
    child(
        w!("EDIT"),
        &text(),
        ES_MULTILINE as u32 | ES_READONLY as u32 | WS_VSCROLL.0,
        WS_EX_CLIENTEDGE,
        -1,
        (
            MARGIN,
            MARGIN,
            CLIENT_WIDTH - 2 * MARGIN,
            button_y - 2 * MARGIN,
        ),
    );
    child(
        w!("BUTTON"),
        "GitHub page",
        BS_PUSHBUTTON as u32,
        WINDOW_EX_STYLE(0),
        ID_GITHUB,
        (MARGIN, button_y, BUTTON_W, BUTTON_H),
    );
    let close = child(
        w!("BUTTON"),
        "Close",
        BS_DEFPUSHBUTTON as u32,
        WINDOW_EX_STYLE(0),
        IDOK.0,
        (
            CLIENT_WIDTH - MARGIN - BUTTON_W,
            button_y,
            BUTTON_W,
            BUTTON_H,
        ),
    );
    center_window(hwnd, dpi, (CLIENT_WIDTH, CLIENT_HEIGHT), STYLE, EX_STYLE);

    STATE.with_borrow_mut(|s| {
        *s = Some(State {
            hwnd,
            font,
            on_github,
        });
    });

    // SAFETY: shows our own window and focuses Close, so Enter and Esc close it at once.
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(close));
    }
    Ok(())
}

fn close(hwnd: HWND) {
    // SAFETY: closes our own window.
    unsafe {
        let _ = DestroyWindow(hwnd);
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            match (wparam.0 & 0xFFFF) as i32 {
                id if id == IDOK.0 || id == IDCANCEL.0 => close(hwnd),
                ID_GITHUB => {
                    if let Some(open) = STATE.with_borrow(|s| s.as_ref().map(|s| s.on_github)) {
                        open();
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_CTLCOLORSTATIC => {
            // A read-only text box is grey by default; paint it like a page instead.
            let hdc = HDC(wparam.0 as *mut c_void);
            // SAFETY: `hdc` is the text box's device context for this paint; system brushes
            // are shared and must not be deleted.
            unsafe {
                SetTextColor(hdc, COLORREF(GetSysColor(COLOR_WINDOWTEXT)));
                SetBkColor(hdc, COLORREF(GetSysColor(COLOR_WINDOW)));
                LRESULT(GetSysColorBrush(COLOR_WINDOW).0 as isize)
            }
        }
        WM_CLOSE => {
            // A multi-line text box sends this when Esc is pressed in it.
            close(hwnd);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_uses_windows_line_endings() {
        let text = text();
        assert!(text.starts_with("DesktopPet 2."));
        assert!(!text.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn help_mentions_every_settings_section() {
        for section in [
            "PETS",
            "JUMPING AND THROWING",
            "FUN",
            "WANDERING",
            "MONITORS",
            "APP",
        ] {
            assert!(HELP.contains(&format!("SETTINGS: {section}")), "{section}");
        }
    }
}
