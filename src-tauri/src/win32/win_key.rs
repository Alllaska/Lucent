//! « La touche Windows ouvre la recherche » (`winKeySearch`, off by default): a `WH_KEYBOARD_LL` hook on its
//! own thread turns a *lone* Windows key press-and-release into WinGlass search instead of Start.
//! Only the release of a lone Win key is held back; it is replayed at once behind an unassigned "mask"
//! key (vk 0xE8), so the shell sees Win+<mask> (no Start menu) and the Win key is never left down.
//! Win+E, Win+D, Win+Shift+S… pass untouched. Start keeps working whenever the hook is absent: setting
//! off, no Search widget on the dock (the dock decides, `set_win_key_search`), app quit (unhooked at exit,
//! and Windows drops LL hooks with the process), the dock hidden behind a fullscreen app, or an elevated
//! foreground window (UIPI would drop the replayed release and leave Win stuck down).

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering};

use once_cell::sync::OnceCell;
use parking_lot::Mutex;
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

/// What the hook does with one key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// The release of a lone Win press: hold it back, replay it behind the mask key, open search.
    OpenSearch,
}

pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;

/// Pure lone-Win detector (unit tested). `others_held`: another key or modifier was already down when Win
/// went down (Ctrl+Win…), which is a combination, never a lone press.
#[derive(Debug, Default)]
pub struct LoneWin {
    down: Option<u32>,
    spoiled: bool,
}

impl LoneWin {
    pub fn key(&mut self, vk: u32, pressed: bool, others_held: bool) -> Verdict {
        let is_win = vk == VK_LWIN || vk == VK_RWIN;
        match (self.down, is_win, pressed) {
            // Auto-repeat of the held Win key changes nothing.
            (Some(held), true, true) if held == vk => Verdict::Pass,
            (None, true, true) => {
                self.down = Some(vk);
                self.spoiled = others_held;
                Verdict::Pass
            }
            (Some(held), true, false) if held == vk => {
                let lone = !self.spoiled;
                self.down = None;
                self.spoiled = false;
                if lone { Verdict::OpenSearch } else { Verdict::Pass }
            }
            // Any other key (or the other Win key) while Win is held: a shortcut.
            (Some(_), _, _) => {
                self.spoiled = true;
                Verdict::Pass
            }
            (None, _, _) => Verdict::Pass,
        }
    }
}

/// `dwExtraInfo` on our own replayed events, so the hook lets them through without counting them.
const OWN_INPUT: usize = 0x5747_4C53; // "WGLS"
const VK_MASK: u16 = 0xE8;
const WM_OPEN_SEARCH: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x31;

static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
const HOOK_STARTING: u32 = u32::MAX;
static STATE: Mutex<LoneWin> = Mutex::new(LoneWin { down: None, spoiled: false });
static DOCK: AtomicIsize = AtomicIsize::new(0);
static APP: OnceCell<AppHandle> = OnceCell::new();
static WANTED: AtomicBool = AtomicBool::new(false);

/// Install (`Some(dock)`) or remove (`None`) the hook. Idempotent; the hook is removed on its own thread.
pub fn set_enabled(app: &AppHandle, dock: Option<HWND>) {
    use windows::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
    let _ = APP.set(app.clone());
    WANTED.store(dock.is_some(), Ordering::SeqCst);
    let Some(dock) = dock else {
        let tid = HOOK_THREAD.swap(0, Ordering::SeqCst);
        if tid != 0 && tid != HOOK_STARTING {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        *STATE.lock() = LoneWin::default();
        return;
    };
    DOCK.store(dock.0 as isize, Ordering::SeqCst);
    if HOOK_THREAD.compare_exchange(0, HOOK_STARTING, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return;
    }
    let spawned = std::thread::Builder::new().name("winglass-winkey".into()).spawn(|| unsafe {
        use windows::Win32::System::LibraryLoader::GetModuleHandleW;
        use windows::Win32::System::Threading::GetCurrentThreadId;
        use windows::Win32::UI::WindowsAndMessaging::{
            DispatchMessageW, GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
            WH_KEYBOARD_LL, WM_USER,
        };
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
        let tid = GetCurrentThreadId();
        if HOOK_THREAD.compare_exchange(HOOK_STARTING, tid, Ordering::SeqCst, Ordering::SeqCst).is_err() {
            return; // turned off before it started
        }
        let instance = GetModuleHandleW(None).unwrap_or_default();
        if let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), Some(instance.into()), 0) {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                if msg.message == WM_OPEN_SEARCH {
                    open_search(msg.wParam.0 as u16);
                    continue;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let _ = UnhookWindowsHookEx(hook);
        }
        let _ = HOOK_THREAD.compare_exchange(tid, 0, Ordering::SeqCst, Ordering::SeqCst);
    });
    if spawned.is_err() {
        HOOK_THREAD.store(0, Ordering::SeqCst);
    }
}

unsafe extern "system" fn keyboard_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, PostThreadMessageW, WM_KEYDOWN, WM_SYSKEYDOWN};
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != OWN_INPUT {
            let pressed = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let is_win = info.vkCode == VK_LWIN || info.vkCode == VK_RWIN;
            let others = is_win && pressed && modifiers_held();
            let verdict = STATE.lock().key(info.vkCode, pressed, others);
            if verdict == Verdict::OpenSearch && WANTED.load(Ordering::SeqCst) && can_take_over() {
                let tid = HOOK_THREAD.load(Ordering::SeqCst);
                let posted = unsafe { PostThreadMessageW(tid, WM_OPEN_SEARCH, WPARAM(info.vkCode as usize), LPARAM(0)) };
                if posted.is_ok() {
                    return LRESULT(1); // replayed behind the mask key by `open_search`
                }
            }
        }
    }
    unsafe { CallNextHookEx(None, code, wp, lp) }
}

fn modifiers_held() -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_MENU, VK_SHIFT};
    [VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } as u16 & 0x8000 != 0)
}

/// Not over a fullscreen app (the dock is hidden there: Start as usual), and only when our replayed
/// release can reach the foreground window (UIPI drops input into an elevated one).
fn can_take_over() -> bool {
    !super::window_manager::overlays_hidden() && foreground_accepts_input()
}

fn foreground_accepts_input() -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION};
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    unsafe fn elevated(process: HANDLE) -> Option<bool> {
        let mut token = HANDLE::default();
        unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) }.ok()?;
        let mut info = TOKEN_ELEVATION::default();
        let mut len = 0u32;
        let ok = unsafe { GetTokenInformation(token, TokenElevation, Some(&mut info as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut len) };
        let _ = unsafe { CloseHandle(token) };
        ok.ok().map(|_| info.TokenIsElevated != 0)
    }
    unsafe {
        if elevated(GetCurrentProcess()) == Some(true) {
            return true;
        }
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return true; // desktop / Start transition: nothing above us
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut pid));
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return false };
        // An elevated process's token cannot be opened from a normal one: that is the answer too.
        let answer = elevated(process) == Some(false);
        let _ = CloseHandle(process);
        answer
    }
}

/// On the hook thread, right after the held-back release: mask down / up + the Win release (so the key is
/// never left down), then the dock takes the foreground (we sent the last input, so Windows allows it).
fn open_search(win_vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    let key = |vk: u16, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: OWN_INPUT } },
    };
    let inputs = [key(VK_MASK, KEYBD_EVENT_FLAGS(0)), key(VK_MASK, KEYEVENTF_KEYUP), key(win_vk, KEYEVENTF_KEYUP)];
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
        let dock = DOCK.load(Ordering::SeqCst);
        if dock != 0 {
            let _ = SetForegroundWindow(HWND(dock as *mut core::ffi::c_void));
        }
    }
    if let Some(app) = APP.get() {
        let _ = app.emit("search:open", ());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: u32 = 0x41;
    const E: u32 = 0x45;

    fn run(events: &[(u32, bool)]) -> Vec<Verdict> {
        let mut s = LoneWin::default();
        events.iter().map(|&(vk, down)| s.key(vk, down, false)).collect()
    }

    #[test]
    fn a_lone_press_and_release_opens_search() {
        assert_eq!(run(&[(VK_LWIN, true), (VK_LWIN, false)]), [Verdict::Pass, Verdict::OpenSearch]);
        assert_eq!(run(&[(VK_RWIN, true), (VK_RWIN, false)]), [Verdict::Pass, Verdict::OpenSearch]);
    }

    #[test]
    fn auto_repeat_while_held_is_still_lone() {
        let v = run(&[(VK_LWIN, true), (VK_LWIN, true), (VK_LWIN, true), (VK_LWIN, false)]);
        assert_eq!(v.last(), Some(&Verdict::OpenSearch));
    }

    #[test]
    fn shortcuts_pass_through() {
        // Win+E: E down / up while Win is held, released last or first.
        assert_eq!(run(&[(VK_LWIN, true), (E, true), (E, false), (VK_LWIN, false)]).last(), Some(&Verdict::Pass));
        assert_eq!(run(&[(VK_LWIN, true), (E, true), (VK_LWIN, false), (E, false)])[2], Verdict::Pass);
        // Both Win keys at once.
        assert_eq!(run(&[(VK_LWIN, true), (VK_RWIN, true), (VK_RWIN, false), (VK_LWIN, false)]).last(), Some(&Verdict::Pass));
    }

    #[test]
    fn a_modifier_already_down_makes_a_combination() {
        let mut s = LoneWin::default();
        assert_eq!(s.key(VK_LWIN, true, true), Verdict::Pass);
        assert_eq!(s.key(VK_LWIN, false, false), Verdict::Pass);
    }

    #[test]
    fn state_resets_after_each_release() {
        let mut s = LoneWin::default();
        for (vk, down) in [(VK_LWIN, true), (A, true), (A, false), (VK_LWIN, false)] {
            s.key(vk, down, false);
        }
        assert_eq!(s.key(VK_LWIN, true, false), Verdict::Pass);
        assert_eq!(s.key(VK_LWIN, false, false), Verdict::OpenSearch);
        // Keys typed without Win never open anything; a stray Win release without its press neither.
        assert_eq!(run(&[(A, true), (A, false), (VK_LWIN, false)]), [Verdict::Pass; 3]);
    }
}
