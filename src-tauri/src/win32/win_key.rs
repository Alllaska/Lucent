//! « La touche Windows ouvre le menu Lucent » (`winKeyMenu`) / « … la recherche » (`winKeySearch`), both off by
//! default: a `WH_KEYBOARD_LL` hook on its own thread turns a *lone* Windows key press-and-release into Lucent's
//! Start menu (or search) instead of Windows' Start (`winkey:press`; the menu wins when both are on).
//! The Win key press is held back until it is clear what it is for: released alone, Windows never saw it, so Start
//! cannot open (masking the release behind another key, vk 0xE8 or Ctrl, did not stop the Windows 11 shell); any
//! other key first (Win+E, Win+Shift+S…), and the held Win press is replayed just before that key, so every shortcut
//! still works. Start keeps working whenever the hook is absent or steps aside: setting off, no Start button /
//! Search widget on the dock (the dock decides, `set_win_key_search`), app quit (unhooked at exit, and Windows drops
//! LL hooks with the process), the dock hidden behind a fullscreen app, a modifier already down (Ctrl+Win…), or an
//! elevated foreground window (UIPI would drop the replayed keys there).
//!
//! **Safety fallback** (on purpose): a lone Win press while the Lucent Start menu is open is not taken over.
//! Windows gets the key and opens its own Start, and the dock closes its menu (`winkey:native`). The menu
//! counts as open from the moment the hook asks for it (before the page answers), so even a frozen dock
//! leaves Windows Start one more Win press away. Win+<key> shortcuts pass through as always.

use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};

use once_cell::sync::OnceCell;
use parking_lot::Mutex;
use tauri::{AppHandle, Emitter};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};

/// What the hook does with one key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    Pass,
    /// A Win press (or its auto-repeat) held back: Windows does not see it yet.
    Swallow,
    /// Another key while Win is held back: replay the Win press, then this key (both injected, in order).
    ReplayWinThen,
    /// The release of a held-back lone Win press: swallowed (Windows never saw the key), open Lucent.
    Open,
}

pub const VK_LWIN: u32 = 0x5B;
pub const VK_RWIN: u32 = 0x5C;

/// Pure lone-Win detector (unit tested). `take_over`, read only when Win goes down: the hook may hold the press
/// back (no modifier already down, nothing fullscreen, a foreground window that accepts our replayed keys).
#[derive(Debug, Default)]
pub struct LoneWin {
    down: Option<u32>,
    held_back: bool,
}

impl LoneWin {
    pub fn key(&mut self, vk: u32, pressed: bool, take_over: bool) -> Verdict {
        let is_win = vk == VK_LWIN || vk == VK_RWIN;
        match (self.down, is_win, pressed) {
            (None, true, true) => {
                self.down = Some(vk);
                self.held_back = take_over;
                if take_over { Verdict::Swallow } else { Verdict::Pass }
            }
            // Auto-repeat of the held Win key.
            (Some(held), true, true) if held == vk => {
                if self.held_back { Verdict::Swallow } else { Verdict::Pass }
            }
            (Some(held), true, false) if held == vk => {
                let lone = self.held_back;
                *self = LoneWin::default();
                if lone { Verdict::Open } else { Verdict::Pass }
            }
            // Any other key (or the other Win key) pressed while Win is held: a shortcut.
            (Some(_), _, true) if self.held_back => {
                self.held_back = false;
                Verdict::ReplayWinThen
            }
            _ => Verdict::Pass,
        }
    }
}

/// `dwExtraInfo` on our own replayed events, so the hook lets them through without counting them.
const OWN_INPUT: usize = 0x5747_4C53; // "WGLS"
/// Unassigned key tapped before the dock takes the foreground (Windows lets the sender of the last input do it).
const VK_MASK: u16 = 0xE8;
const WM_OPEN_SEARCH: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x31;
/// wParam = Win vk | key vk << 8 | key-up << 16, lParam = scan code | extended << 16.
const WM_REPLAY: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x32;
/// Re-register the hook so it is called first again (posted 150 ms after a foreground change).
const WM_REHOOK: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x33;
/// A lone Win press went to Windows Start (the safety fallback): tell the dock to close its menu.
const WM_NATIVE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 0x34;
/// Delays between a foreground change and the re-registrations: WebView2 installs its hook as it takes focus,
/// sometimes a few hundred ms late.
const REHOOK_DELAYS: [u64; 2] = [150, 600];

/// Foreground changed (from the sentinel's EVENT_SYSTEM_FOREGROUND hook). Windows calls the most recently
/// installed low-level keyboard hook first, and a focused WebView2 (the dock with the Lucent menu open)
/// installs its own, which took the Windows key before ours: a press with the menu open never reached this
/// hook and opened Windows Search. Re-registering ours after each foreground change keeps it first.
pub fn foreground_changed() {
    let tid = HOOK_THREAD.load(Ordering::SeqCst);
    if tid == 0 || tid == HOOK_STARTING {
        return;
    }
    let _ = std::thread::Builder::new().name("lucent-winkey-rehook".into()).spawn(move || {
        let mut slept = 0;
        for at in REHOOK_DELAYS {
            std::thread::sleep(std::time::Duration::from_millis(at - slept));
            slept = at;
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostThreadMessageW(tid, WM_REHOOK, WPARAM(0), LPARAM(0));
            }
        }
    });
}

static HOOK_THREAD: AtomicU32 = AtomicU32::new(0);
const HOOK_STARTING: u32 = u32::MAX;
static STATE: Mutex<LoneWin> = Mutex::new(LoneWin { down: None, held_back: false });
static DOCK: AtomicIsize = AtomicIsize::new(0);
static APP: OnceCell<AppHandle> = OnceCell::new();
static WANTED: AtomicBool = AtomicBool::new(false);

/// The dock's Start menu, as far as the Windows key is concerned.
const MENU_NOT_OWNER: u8 = 0;
const MENU_CLOSED: u8 = 1;
const MENU_OPEN: u8 = 2;
static MENU: AtomicU8 = AtomicU8::new(MENU_NOT_OWNER);

/// From the dock: `None` = the Start menu does not own the Windows key (off, or the Search widget has it),
/// `Some(open)` = it does and is open / closed.
pub fn set_menu_state(open: Option<bool>) {
    MENU.store(open.map_or(MENU_NOT_OWNER, |o| if o { MENU_OPEN } else { MENU_CLOSED }), Ordering::SeqCst);
}

/// A fresh lone-Win candidate goes to Windows instead of Lucent: the safety fallback.
fn native_fallback(menu: u8) -> bool {
    menu == MENU_OPEN
}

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
    let spawned = std::thread::Builder::new().name("lucent-winkey".into()).spawn(|| unsafe {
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
        if let Ok(mut hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), Some(instance.into()), 0) {
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                // The work runs on its own short thread: this one must stay free to answer the hook at once.
                // Windows skips (and then drops) a low-level hook whose thread is busy: the next Win press
                // then went straight to Start while the dock was still being brought forward.
                if msg.message == WM_OPEN_SEARCH {
                    let _ = std::thread::Builder::new().name("lucent-winkey-open".into()).spawn(open_search);
                    continue;
                }
                if msg.message == WM_REHOOK {
                    // New hook first, then drop the old one: no gap where the key would reach Windows.
                    if let Ok(fresh) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_proc), Some(instance.into()), 0) {
                        let _ = UnhookWindowsHookEx(hook);
                        hook = fresh;
                    }
                    continue;
                }
                if msg.message == WM_NATIVE {
                    if let Some(app) = APP.get() {
                        let app = app.clone();
                        let _ = std::thread::Builder::new().name("lucent-winkey-native".into()).spawn(move || {
                            let _ = app.emit("winkey:native", ());
                        });
                    }
                    continue;
                }
                if msg.message == WM_REPLAY {
                    let (w, l) = (msg.wParam.0, msg.lParam.0 as usize);
                    let _ = std::thread::Builder::new().name("lucent-winkey-replay".into()).spawn(move || replay(w, l));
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
    use windows::Win32::UI::WindowsAndMessaging::{CallNextHookEx, HC_ACTION, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, PostThreadMessageW, WM_KEYDOWN, WM_SYSKEYDOWN};
    if code == HC_ACTION as i32 {
        let info = unsafe { &*(lp.0 as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != OWN_INPUT {
            let pressed = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            let is_win = info.vkCode == VK_LWIN || info.vkCode == VK_RWIN;
            let mut state = STATE.lock();
            // Only a fresh Win press asks whether the hook may take over (the checks open a process handle).
            let fresh = is_win && pressed && state.down.is_none();
            // Menu already open: this press is Windows' (Start, or Win+<key>), and the menu closes.
            let native = fresh && WANTED.load(Ordering::SeqCst) && native_fallback(MENU.load(Ordering::SeqCst));
            let take_over = fresh && !native && WANTED.load(Ordering::SeqCst) && !modifiers_held() && can_take_over();
            let held = state.down.unwrap_or(0);
            let verdict = state.key(info.vkCode, pressed, take_over);
            drop(state);
            #[cfg(debug_assertions)]
            if is_win || verdict != Verdict::Pass {
                use std::io::Write;
                if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(std::env::temp_dir().join("lucent-winkey-probe.log")) {
                    let fg = unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0 as isize;
                    let _ = writeln!(f, "{:?} vk {:#x} down {pressed} fresh {fresh} wanted {} mods {} hidden {} fg_ok {} fg {fg:#x} -> {verdict:?}", std::time::SystemTime::now(), info.vkCode, WANTED.load(Ordering::SeqCst), modifiers_held(), super::window_manager::overlays_hidden(), foreground_accepts_input());
                }
            }
            let tid = HOOK_THREAD.load(Ordering::SeqCst);
            let post = |msg: u32, w: usize, l: isize| unsafe { PostThreadMessageW(tid, msg, WPARAM(w), LPARAM(l)) }.is_ok();
            if native {
                MENU.store(MENU_CLOSED, Ordering::SeqCst);
                post(WM_NATIVE, 0, 0);
            }
            let swallow = match verdict {
                Verdict::Pass => false,
                Verdict::Swallow => true,
                Verdict::Open => post(WM_OPEN_SEARCH, 0, 0) || {
                    // Could not reach the hook thread: give Windows its key back (press + release).
                    post(WM_REPLAY, held as usize | (held as usize) << 8 | 1 << 16, 0);
                    true
                },
                Verdict::ReplayWinThen => {
                    let up = usize::from(!pressed);
                    let ext = usize::from(info.flags.0 & LLKHF_EXTENDED.0 != 0);
                    post(WM_REPLAY, held as usize | (info.vkCode as usize) << 8 | up << 16, (info.scanCode as usize | ext << 16) as isize)
                }
            };
            if swallow {
                return LRESULT(1);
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

fn send(keys: &[(u16, u16, bool, bool)]) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, SendInput, VIRTUAL_KEY};
    let inputs: Vec<INPUT> = keys
        .iter()
        .map(|&(vk, scan, up, ext)| {
            let mut flags = KEYBD_EVENT_FLAGS(0);
            if up {
                flags |= KEYEVENTF_KEYUP;
            }
            if ext {
                flags |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: OWN_INPUT } },
            }
        })
        .collect();
    unsafe {
        SendInput(&inputs, size_of::<INPUT>() as i32);
    }
}

/// Off the hook thread: the held-back Win press, then the key that made it a shortcut (Win+E…). Win keys are
/// extended keys. When both vks are the same Win key (the open could not be posted) it is a press + release.
fn replay(w: usize, l: usize) {
    let (win, key, up) = ((w & 0xFF) as u16, ((w >> 8) & 0xFF) as u16, (w >> 16) & 1 == 1);
    let (scan, ext) = ((l & 0xFFFF) as u16, (l >> 16) & 1 == 1);
    send(&[(win, 0, false, true), (key, scan, up, ext || key == win)]);
}

/// Off the hook thread, after a lone Win press-and-release that Windows never saw: the dock takes the foreground
/// (an unassigned key tap first: Windows lets the sender of the last input do that) and Lucent opens.
fn open_search() {
    use windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    send(&[(VK_MASK, 0, false, false), (VK_MASK, 0, true, false)]);
    let dock = DOCK.load(Ordering::SeqCst);
    if dock != 0 {
        unsafe {
            let _ = SetForegroundWindow(HWND(dock as *mut core::ffi::c_void));
        }
    }
    // Counted open before the page answers: a frozen dock still lets the next Win press reach Windows Start.
    let _ = MENU.compare_exchange(MENU_CLOSED, MENU_OPEN, Ordering::SeqCst, Ordering::SeqCst);
    if let Some(app) = APP.get() {
        let _ = app.emit("winkey:press", ());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Verdict::*;

    const A: u32 = 0x41;
    const E: u32 = 0x45;
    const SHIFT: u32 = 0xA0;

    fn run(events: &[(u32, bool)]) -> Vec<Verdict> {
        let mut s = LoneWin::default();
        events.iter().map(|&(vk, down)| s.key(vk, down, true)).collect()
    }

    #[test]
    fn a_lone_press_is_never_seen_by_windows() {
        assert_eq!(run(&[(VK_LWIN, true), (VK_LWIN, false)]), [Swallow, Open]);
        assert_eq!(run(&[(VK_RWIN, true), (VK_RWIN, true), (VK_RWIN, true), (VK_RWIN, false)]), [Swallow, Swallow, Swallow, Open]);
    }

    #[test]
    fn shortcuts_replay_the_win_press_once_then_pass() {
        // Win+E, Win released last or first.
        assert_eq!(run(&[(VK_LWIN, true), (E, true), (E, false), (VK_LWIN, false)]), [Swallow, ReplayWinThen, Pass, Pass]);
        assert_eq!(run(&[(VK_LWIN, true), (E, true), (VK_LWIN, false), (E, false)]), [Swallow, ReplayWinThen, Pass, Pass]);
        // Win+Shift+S: the first other key replays Win, the rest pass; auto-repeat after that passes too.
        assert_eq!(run(&[(VK_LWIN, true), (SHIFT, true), (VK_LWIN, true), (0x53, true), (0x53, false), (SHIFT, false), (VK_LWIN, false)]), [Swallow, ReplayWinThen, Pass, Pass, Pass, Pass, Pass]);
        // Both Win keys at once.
        assert_eq!(run(&[(VK_LWIN, true), (VK_RWIN, true), (VK_RWIN, false), (VK_LWIN, false)]), [Swallow, ReplayWinThen, Pass, Pass]);
    }

    #[test]
    fn without_take_over_everything_passes() {
        let mut s = LoneWin::default();
        assert_eq!([s.key(VK_LWIN, true, false), s.key(VK_LWIN, true, true), s.key(VK_LWIN, false, true)], [Pass; 3]);
    }

    #[test]
    fn a_second_press_with_the_menu_open_goes_to_windows_start() {
        assert!(native_fallback(MENU_OPEN));
        // Menu closed, or the Search widget owns the key: Lucent takes the press as usual.
        assert!(!native_fallback(MENU_CLOSED));
        assert!(!native_fallback(MENU_NOT_OWNER));
        set_menu_state(Some(true));
        assert_eq!(MENU.load(Ordering::SeqCst), MENU_OPEN);
        set_menu_state(None);
        assert_eq!(MENU.load(Ordering::SeqCst), MENU_NOT_OWNER);
        // Not taken over: the press and its release reach Windows untouched.
        let mut s = LoneWin::default();
        assert_eq!([s.key(VK_LWIN, true, false), s.key(VK_LWIN, false, false)], [Pass, Pass]);
    }

    #[test]
    fn state_resets_after_each_release() {
        assert_eq!(run(&[(VK_LWIN, true), (A, true), (A, false), (VK_LWIN, false), (VK_LWIN, true), (VK_LWIN, false)])[4..], [Swallow, Open]);
        // Keys typed without Win, a key released while Win is held, a stray Win release: untouched.
        assert_eq!(run(&[(A, true), (A, false), (VK_LWIN, false)]), [Pass; 3]);
        assert_eq!(run(&[(A, true), (VK_LWIN, true), (A, false), (VK_LWIN, false)]), [Pass, Swallow, Pass, Open]);
    }
}
