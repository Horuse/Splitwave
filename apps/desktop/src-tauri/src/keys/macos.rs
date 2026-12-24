use std::cell::{Cell, RefCell};
use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

use objc2_core_foundation::{
    kCFRunLoopCommonModes, kCFRunLoopDefaultMode, CFMachPort, CFRetained, CFRunLoop,
};
use objc2_core_graphics::{
    CGEvent, CGEventField, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
    CGEventTapOptions, CGEventTapPlacement, CGEventTapProxy, CGEventType,
    CGPreflightListenEventAccess, CGRequestListenEventAccess,
};

use super::held::HeldKeys;
use super::{codes, mods, Key};

const DENIED: &str = "Splitwave may not see the keyboard. Allow it in System Settings > \
Privacy & Security > Input Monitoring and reopen the app, or turn on \"Take over shortcut keys\" \
in Settings.";

/// How often to check that held keys are still down.
const TURN_SECONDS: f64 = 0.2;

struct Watch {
    on_key: Box<dyn Fn(Key)>,
    held: RefCell<HeldKeys>,
    tap: Cell<Option<NonNull<CFMachPort>>>,
}

struct RunLoop(CFRetained<CFRunLoop>);
// SAFETY: only `stop` is called from another thread, which Core Foundation
// allows.
unsafe impl Send for RunLoop {}

pub struct Listener {
    stopped: Arc<AtomicBool>,
    run_loop: RunLoop,
    join: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start(on_key: impl Fn(Key) + Send + 'static) -> Result<Self, String> {
        if !CGPreflightListenEventAccess() {
            // Shows the system's prompt the first time and nothing after that.
            CGRequestListenEventAccess();
            return Err(DENIED.into());
        }
        let (tx, rx) = mpsc::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = stopped.clone();
        let join = thread::Builder::new()
            .name("keys".into())
            .spawn(move || run(Box::new(on_key), &stop, &tx))
            .map_err(|e| e.to_string())?;
        match rx.recv() {
            Ok(Some(run_loop)) => Ok(Self {
                stopped,
                run_loop,
                join: Some(join),
            }),
            _ => Err(DENIED.into()),
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        self.run_loop.0.stop();
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(on_key: Box<dyn Fn(Key)>, stopped: &AtomicBool, ready: &mpsc::Sender<Option<RunLoop>>) {
    let watch = Watch {
        on_key,
        held: RefCell::default(),
        tap: Cell::new(None),
    };
    let mask = (1u64 << CGEventType::KeyDown.0) | (1u64 << CGEventType::KeyUp.0);
    // SAFETY: `watch` outlives the run loop below, the only place the callback
    // is called from.
    let tap = unsafe {
        CGEvent::tap_create(
            CGEventTapLocation::SessionEventTap,
            CGEventTapPlacement::TailAppendEventTap,
            CGEventTapOptions::ListenOnly,
            mask,
            Some(on_event),
            (&raw const watch).cast_mut().cast(),
        )
    };
    let source = tap
        .as_ref()
        .and_then(|tap| CFMachPort::new_run_loop_source(None, Some(tap), 0));
    let (Some(tap), Some(source), Some(run_loop)) = (tap, source, CFRunLoop::current()) else {
        let _ = ready.send(None);
        return;
    };
    watch.tap.set(Some(NonNull::from(&*tap)));
    // SAFETY: a constant of Core Foundation.
    run_loop.add_source(Some(&source), unsafe { kCFRunLoopCommonModes });
    CGEvent::tap_enable(&tap, true);
    let _ = ready.send(Some(RunLoop(run_loop)));
    // A stop that comes before the loop runs is lost, hence the short turns.
    while !stopped.load(Ordering::Relaxed) {
        // SAFETY: as above.
        CFRunLoop::run_in_mode(unsafe { kCFRunLoopDefaultMode }, TURN_SECONDS, false);
        watch.release_missed();
    }
    tap.invalidate();
}

unsafe extern "C-unwind" fn on_event(
    _proxy: CGEventTapProxy,
    kind: CGEventType,
    event: NonNull<CGEvent>,
    watch: *mut c_void,
) -> *mut CGEvent {
    // SAFETY: `run` passes a `Watch` that lives as long as the tap.
    let watch = unsafe { &*watch.cast::<Watch>() };
    match kind {
        CGEventType::KeyDown | CGEventType::KeyUp => {
            let e = Some(unsafe { event.as_ref() });
            let key = CGEvent::integer_value_field(e, CGEventField::KeyboardEventKeycode) as u16;
            watch.report(key, kind == CGEventType::KeyDown, CGEvent::flags(e));
        }
        // macOS turns a tap off when it was slow to answer, and says so once.
        CGEventType::TapDisabledByTimeout | CGEventType::TapDisabledByUserInput => {
            if let Some(tap) = watch.tap.get() {
                CGEvent::tap_enable(unsafe { tap.as_ref() }, true);
            }
            watch.held.borrow_mut().confirm();
            watch.release_missed();
        }
        _ => {}
    }
    event.as_ptr()
}

impl Watch {
    fn report(&self, key: u16, down: bool, flags: CGEventFlags) {
        if down {
            self.held.borrow_mut().press(key, key);
        } else {
            self.held.borrow_mut().release(key);
        }
        let Some(code) = codes::name(|row| row.3 == Some(key)) else {
            return;
        };
        let bit = |flag, bit| if flags.contains(flag) { bit } else { 0 };
        (self.on_key)(Key {
            code,
            down,
            mods: bit(CGEventFlags::MaskCommand, mods::COMMAND)
                | bit(CGEventFlags::MaskControl, mods::CONTROL)
                | bit(CGEventFlags::MaskAlternate, mods::ALT)
                | bit(CGEventFlags::MaskShift, mods::SHIFT),
        });
    }

    /// Lets go of keys released while the tap was off or blind, or a push to
    /// talk would stay open.
    fn release_missed(&self) {
        let missed = self.held.borrow_mut().take_missed(|key| {
            CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, key)
        });
        for key in missed {
            self.report(key, false, CGEventFlags::empty());
        }
    }
}
