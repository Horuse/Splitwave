use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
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

use super::{codes, mods, Key};

const DENIED: &str = "Splitwave may not see the keyboard. Allow it in System Settings > \
Privacy & Security > Input Monitoring and reopen the app, or turn on \"Take over shortcut keys\" \
in Settings.";

const TURN_SECONDS: f64 = 0.5;

struct Watch {
    on_key: Box<dyn Fn(Key)>,
    down: RefCell<BTreeSet<u16>>,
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
        down: RefCell::default(),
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
            watch.release_missed();
        }
        _ => {}
    }
    event.as_ptr()
}

impl Watch {
    fn report(&self, key: u16, down: bool, flags: CGEventFlags) {
        if down {
            self.down.borrow_mut().insert(key);
        } else {
            self.down.borrow_mut().remove(&key);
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

    /// Lets go of keys released while the tap was off, or a push to talk would
    /// stay open.
    fn release_missed(&self) {
        let down: Vec<u16> = self.down.borrow().iter().copied().collect();
        for key in down {
            if !CGEventSource::key_state(CGEventSourceStateID::CombinedSessionState, key) {
                self.report(key, false, CGEventFlags::empty());
            }
        }
    }
}
