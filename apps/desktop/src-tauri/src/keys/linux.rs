//! Reads the keyboards themselves, which works the same under X11 and Wayland.

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File, OpenOptions};
use std::io::{ErrorKind, Read};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::thread::{self, JoinHandle};

use tracing::warn;

use super::{codes, mods, Key};

const DENIED: &str = "Splitwave may not read the keyboard. Add your user to the input group \
(sudo usermod -aG input $USER) and sign in again, or turn on \"Take over shortcut keys\" in \
Settings.";

/// How often to look for a keyboard plugged in meanwhile.
const RESCAN_MS: i32 = 2000;
const EV_KEY: u16 = 1;
/// Keys end here; mouse and gamepad buttons follow.
const KEY_LIMIT: usize = 256;
const EVENT_SIZE: usize = size_of::<libc::input_event>();

struct Keyboard {
    file: File,
    down: BTreeSet<u16>,
}

#[derive(Default)]
struct Keyboards {
    open: HashMap<PathBuf, Keyboard>,
    denied: bool,
}

pub struct Listener {
    stop: OwnedFd,
    join: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start(on_key: impl Fn(Key) + Send + 'static) -> Result<Self, String> {
        let mut keyboards = Keyboards::default();
        keyboards.scan();
        if keyboards.open.is_empty() && keyboards.denied {
            return Err(DENIED.into());
        }
        // SAFETY: a new descriptor, owned here once checked.
        let fd = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC) };
        if fd < 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let stop = unsafe { OwnedFd::from_raw_fd(fd) };
        let stopped = stop.try_clone().map_err(|e| e.to_string())?;
        let join = thread::Builder::new()
            .name("keys".into())
            .spawn(move || run(keyboards, &stopped, &on_key))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            stop,
            join: Some(join),
        })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        let one = 1u64;
        // SAFETY: an eventfd takes exactly eight bytes.
        unsafe { libc::write(self.stop.as_raw_fd(), (&raw const one).cast(), 8) };
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

fn run(mut keyboards: Keyboards, stop: &OwnedFd, on_key: &dyn Fn(Key)) {
    loop {
        let paths: Vec<PathBuf> = keyboards.open.keys().cloned().collect();
        let mut fds: Vec<libc::pollfd> = paths
            .iter()
            .map(|p| keyboards.open[p].file.as_raw_fd())
            .chain([stop.as_raw_fd()])
            .map(|fd| libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            })
            .collect();
        // SAFETY: `fds` is a live array of its own length.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), fds.len() as libc::nfds_t, RESCAN_MS) };
        if ready < 0 {
            let error = std::io::Error::last_os_error();
            if error.kind() == ErrorKind::Interrupted {
                continue;
            }
            warn!(%error, "keyboards can no longer be read");
            return;
        }
        if fds[paths.len()].revents != 0 {
            return;
        }
        if ready == 0 {
            keyboards.scan();
            continue;
        }
        for (path, fd) in paths.iter().zip(&fds) {
            if fd.revents != 0 && !keyboards.read(path, on_key) {
                keyboards.unplugged(path, on_key);
            }
        }
    }
}

impl Keyboards {
    fn scan(&mut self) {
        let Ok(dir) = fs::read_dir("/dev/input") else {
            return;
        };
        for path in dir.flatten().map(|e| e.path()) {
            let is_event = path
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with("event"));
            if !is_event || self.open.contains_key(&path) {
                continue;
            }
            let opened = OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
                .open(&path);
            match opened {
                Ok(file) if has_keys(&file) => {
                    let down = BTreeSet::new();
                    self.open.insert(path, Keyboard { file, down });
                }
                Ok(_) => {}
                Err(e) => self.denied |= e.kind() == ErrorKind::PermissionDenied,
            }
        }
    }

    /// Reports what a keyboard has queued; false once it is gone.
    fn read(&mut self, path: &PathBuf, on_key: &dyn Fn(Key)) -> bool {
        let mut buf = [0u8; EVENT_SIZE * 32];
        loop {
            let Some(keyboard) = self.open.get_mut(path) else {
                return true;
            };
            let read = match keyboard.file.read(&mut buf) {
                Ok(0) => return false,
                Ok(n) => n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => return true,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(_) => return false,
            };
            for raw in buf[..read].chunks_exact(EVENT_SIZE) {
                // SAFETY: the kernel hands over whole events; any bytes are a
                // valid one.
                let event: libc::input_event =
                    unsafe { std::ptr::read_unaligned(raw.as_ptr().cast()) };
                if event.type_ == EV_KEY {
                    self.key(path, event.code, event.value != 0, on_key);
                }
            }
        }
    }

    fn key(&mut self, path: &PathBuf, key: u16, down: bool, on_key: &dyn Fn(Key)) {
        if let Some(keyboard) = self.open.get_mut(path) {
            if down {
                keyboard.down.insert(key);
            } else {
                keyboard.down.remove(&key);
            }
        }
        if let Some(code) = codes::name(|row| row.2 == key) {
            on_key(Key {
                code,
                down,
                mods: self.mods(),
            });
        }
    }

    fn mods(&self) -> u8 {
        self.open
            .values()
            .flat_map(|k| &k.down)
            .map(|key| match key {
                125 | 126 => mods::COMMAND,
                29 | 97 => mods::CONTROL,
                56 | 100 => mods::ALT,
                42 | 54 => mods::SHIFT,
                _ => 0,
            })
            .fold(0, |all, bit| all | bit)
    }

    /// Lets go of what was held on it, or a push to talk would stay open.
    fn unplugged(&mut self, path: &PathBuf, on_key: &dyn Fn(Key)) {
        let held = self.open.get(path).map(|k| k.down.clone());
        for key in held.unwrap_or_default() {
            self.key(path, key, false, on_key);
        }
        self.open.remove(path);
    }
}

/// Whether the device has any key a shortcut could use.
fn has_keys(file: &File) -> bool {
    let mut bits = [0u8; KEY_LIMIT / 8];
    // EVIOCGBIT(EV_KEY, len): which keys the device can send.
    let request =
        (2u32 << 30) | ((bits.len() as u32) << 16) | (0x45 << 8) | (0x20 + u32::from(EV_KEY));
    // SAFETY: the kernel writes at most the length encoded in the request.
    let got = unsafe { libc::ioctl(file.as_raw_fd(), request as _, bits.as_mut_ptr()) };
    got >= 0
        && codes::name(|row| {
            let key = usize::from(row.2);
            bits[key / 8] & (1 << (key % 8)) != 0
        })
        .is_some()
}
