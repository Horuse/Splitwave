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
    CallNextHookEx, GetMessageW, PeekMessageW, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, KBDLLHOOKSTRUCT, LLKHF_EXTENDED, LLKHF_UP, MSG, PM_NOREMOVE,
    WH_KEYBOARD_LL, WM_QUIT,
};

use super::{codes, mods, Key};

thread_local! {
    /// The hook runs on the thread that set it and takes no context.
    static ON_KEY: RefCell<Option<Box<dyn Fn(Key)>>> = const { RefCell::new(None) };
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
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {}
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
    let bit = |key: VIRTUAL_KEY, bit| {
        if unsafe { GetAsyncKeyState(i32::from(key.0)) } < 0 {
            bit
        } else {
            0
        }
    };
    let key = Key {
        code,
        down: !event.flags.contains(LLKHF_UP),
        mods: bit(VK_LWIN, mods::COMMAND)
            | bit(VK_RWIN, mods::COMMAND)
            | bit(VK_CONTROL, mods::CONTROL)
            | bit(VK_MENU, mods::ALT)
            | bit(VK_SHIFT, mods::SHIFT),
    };
    ON_KEY.with_borrow(|on_key| {
        if let Some(on_key) = on_key {
            on_key(key);
        }
    });
}
