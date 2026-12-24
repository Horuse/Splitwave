use std::cell::RefCell;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, MapVirtualKeyW, MAPVK_VK_TO_VSC_EX, VIRTUAL_KEY, VK_CONTROL, VK_LWIN,
    VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PeekMessageW, PostThreadMessageW, SetTimer, SetWindowsHookExW,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, MSG, PM_NOREMOVE,
    WH_KEYBOARD_LL, WM_QUIT, WM_TIMER,
};

use super::held::HeldKeys;
use super::{codes, mods, Key};

/// How often to check that held keys are still down.
const CHECK_MS: u32 = 200;

thread_local! {
    /// The hook runs on the thread that set it and takes no context.
    static ON_KEY: RefCell<Option<Box<dyn Fn(Key)>>> = const { RefCell::new(None) };
    static HELD: RefCell<HeldKeys> = RefCell::default();
}

pub struct Listener {
    thread_id: u32,
    join: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start(on_key: impl Fn(Key) + Send + 'static) -> Result<Self, String> {
        let (tx, rx) = mpsc::channel();
        let join = thread::Builder::new()
            .name("keys".into())
            .spawn(move || run(Box::new(on_key), &tx))
            .map_err(|e| e.to_string())?;
        let thread_id = rx.recv().map_err(|e| e.to_string())??;
        Ok(Self {
            thread_id,
            join: Some(join),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: the thread made its message queue before it gave out its id.
        let asked = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
        if let (Ok(()), Some(join)) = (asked, self.join.take()) {
            let _ = join.join();
        }
    }
}

fn run(on_key: Box<dyn Fn(Key)>, ready: &mpsc::Sender<Result<u32, String>>) {
    ON_KEY.set(Some(on_key));
    let mut msg = MSG::default();
    // SAFETY: plain Win32 calls; the hook is removed before the thread ends.
    unsafe {
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_event), None, 0) {
            Ok(hook) => hook,
            Err(e) => {
                let _ = ready.send(Err(format!("Windows refused to report keys: {e}")));
                return;
            }
        };
        let _ = ready.send(Ok(GetCurrentThreadId()));
        // The timer goes with the thread.
        SetTimer(None, 0, CHECK_MS, None);
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_TIMER {
                release_missed();
            }
        }
        let _ = UnhookWindowsHookEx(hook);
    }
}

unsafe extern "system" fn on_event(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: Windows passes this struct with every keyboard event.
        report(unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) });
    }
    // Passed on untouched, so the app in front gets the key as usual.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn report(event: &KBDLLHOOKSTRUCT) {
    let scan = if event.scanCode == 0 {
        // Macro tools send keys by meaning, with no scan code.
        (unsafe { MapVirtualKeyW(event.vkCode, MAPVK_VK_TO_VSC_EX) }) as u16
    } else if event.flags.contains(LLKHF_EXTENDED) {
        0xE000 | event.scanCode as u16
    } else {
        event.scanCode as u16
    };
    let Some(code) = codes::name(|row| row.1 == scan) else {
        return;
    };
    let down = !event.flags.contains(LLKHF_UP);
    HELD.with_borrow_mut(|held| {
        if down {
            held.press(scan, event.vkCode as u16);
        } else {
            held.release(scan);
        }
    });
    let bit = |key: VIRTUAL_KEY, bit| if is_down(key.0) { bit } else { 0 };
    send(Key {
        code,
        down,
        mods: bit(VK_LWIN, mods::COMMAND)
            | bit(VK_RWIN, mods::COMMAND)
            | bit(VK_CONTROL, mods::CONTROL)
            | bit(VK_MENU, mods::ALT)
            | bit(VK_SHIFT, mods::SHIFT),
    });
}

/// Lets go of keys released where the hook does not reach, such as the lock
/// screen, or a push to talk would stay open.
fn release_missed() {
    for scan in HELD.with_borrow_mut(|held| held.take_missed(is_down)) {
        if let Some(code) = codes::name(|row| row.1 == scan) {
            send(Key {
                code,
                down: false,
                mods: 0,
            });
        }
    }
}

fn is_down(virtual_key: u16) -> bool {
    // SAFETY: reads the state of one key.
    unsafe { GetAsyncKeyState(i32::from(virtual_key)) < 0 }
}

fn send(key: Key) {
    ON_KEY.with_borrow(|on_key| {
        if let Some(on_key) = on_key {
            on_key(key);
        }
    });
}
