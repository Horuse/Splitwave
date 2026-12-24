//! Which device plays which plugin. Runs on the MIDI threads and the engine
//! thread, never on an audio one, so a plain lock guards it.

use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, Weak};

use super::notes::HeldNotes;
use super::{MidiBytes, MidiQueue};

/// One cable from a MIDI Input node to a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiRoute {
    pub source: String,
    pub target: String,
    /// `None` listens to every device.
    pub device: Option<String>,
    /// 1..=16; `None` listens to every channel.
    pub channel: Option<u8>,
    /// The device is an MPE keyboard, which needs every channel.
    pub mpe: bool,
}

impl MidiRoute {
    fn takes(&self, device: &str, bytes: MidiBytes) -> bool {
        self.device.as_deref().is_none_or(|d| d == device)
            && (self.mpe || self.channel.is_none_or(|c| c == (bytes[0] & 0x0F) + 1))
    }
}

struct Live {
    route: MidiRoute,
    /// What each device has left sounding through this cable.
    held: HashMap<String, HeldNotes>,
}

#[derive(Default)]
struct Router {
    routes: Vec<Live>,
    /// Owned by the plugins that read them.
    queues: HashMap<String, Weak<MidiQueue>>,
}

impl Router {
    fn queue(&mut self, node_id: &str) -> Arc<MidiQueue> {
        self.queues.retain(|_, q| q.strong_count() > 0);
        if let Some(queue) = self.queues.get(node_id).and_then(Weak::upgrade) {
            return queue;
        }
        let queue = Arc::new(MidiQueue::new());
        queue.set_mpe(self.mpe(node_id));
        self.queues
            .insert(node_id.to_string(), Arc::downgrade(&queue));
        queue
    }

    fn mpe(&self, target: &str) -> bool {
        self.routes
            .iter()
            .any(|l| l.route.mpe && l.route.target == target)
    }

    fn set_routes(&mut self, routes: Vec<MidiRoute>) {
        let (kept, gone): (Vec<Live>, Vec<Live>) = std::mem::take(&mut self.routes)
            .into_iter()
            .partition(|l| routes.contains(&l.route));
        self.routes = kept;
        for route in routes {
            if !self.routes.iter().any(|l| l.route == route) {
                self.routes.push(Live {
                    route,
                    held: HashMap::new(),
                });
            }
        }
        for live in gone {
            for held in live.held.into_values() {
                self.release(&live.route.target, held);
            }
        }
        for (target, queue) in &self.queues {
            if let Some(queue) = queue.upgrade() {
                queue.set_mpe(self.mpe(target));
            }
        }
    }

    /// Ends what one device held in `target`, except what another cable still
    /// holds there.
    fn release(&self, target: &str, mut held: HeldNotes) {
        let Some(queue) = self.queues.get(target).and_then(Weak::upgrade) else {
            return;
        };
        while let Some(end) = held.release_next() {
            let still_held = self
                .routes
                .iter()
                .filter(|l| l.route.target == target)
                .any(|l| l.held.values().any(|h| h.holds(end)));
            if !still_held {
                queue.push(end);
            }
        }
    }

    fn send(&mut self, device: &str, bytes: MidiBytes) {
        for i in 0..self.routes.len() {
            let (before, rest) = self.routes.split_at_mut(i);
            let live = &mut rest[0];
            if !live.route.takes(device, bytes) {
                continue;
            }
            if let Some(held) = live.held.get_mut(device) {
                held.track(bytes);
            } else {
                let mut held = HeldNotes::default();
                held.track(bytes);
                live.held.insert(device.to_string(), held);
            }
            // Two cables carrying the same message to one plugin play it once.
            let target = &live.route.target;
            if before
                .iter()
                .any(|l| l.route.target == *target && l.route.takes(device, bytes))
            {
                continue;
            }
            if let Some(queue) = self.queues.get(target).and_then(Weak::upgrade) {
                queue.push(bytes);
            }
        }
    }

    fn device_lost(&mut self, device: &str) {
        let gone: Vec<(String, HeldNotes)> = self
            .routes
            .iter_mut()
            .filter_map(|l| Some((l.route.target.clone(), l.held.remove(device)?)))
            .collect();
        for (target, held) in gone {
            self.release(&target, held);
        }
    }
}

fn router() -> MutexGuard<'static, Router> {
    static ROUTER: LazyLock<Mutex<Router>> = LazyLock::new(Mutex::default);
    ROUTER.lock().unwrap_or_else(|e| e.into_inner())
}

/// The queue a plugin node reads. Every instance built for the node while one
/// of them lives gets the same queue, so a rebuild misses nothing.
pub fn queue(node_id: &str) -> Arc<MidiQueue> {
    router().queue(node_id)
}

/// Replaces the cables. Notes sounding through one that is gone are ended.
pub fn set_routes(routes: Vec<MidiRoute>) {
    router().set_routes(routes);
}

pub fn send(device: &str, bytes: MidiBytes) {
    router().send(device, bytes);
}

/// Ends the notes of a device that was unplugged mid-note.
pub fn device_lost(device: &str) {
    router().device_lost(device);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::midi::MidiReader;

    const ON: MidiBytes = [0x90, 60, 100];
    const OFF: MidiBytes = [0x80, 60, 0];

    fn route(source: &str, device: Option<&str>, channel: Option<u8>) -> MidiRoute {
        MidiRoute {
            source: source.into(),
            target: "synth".into(),
            device: device.map(str::to_string),
            channel,
            mpe: false,
        }
    }

    fn setup(routes: Vec<MidiRoute>) -> (Router, MidiReader) {
        let mut router = Router::default();
        let reader = MidiReader::new(router.queue("synth"), 48_000);
        router.set_routes(routes);
        (router, reader)
    }

    fn got(reader: &mut MidiReader) -> Vec<MidiBytes> {
        reader.block(64).iter().map(|e| e.bytes).collect()
    }

    #[test]
    fn a_route_takes_its_device_and_channel_only() {
        let (mut router, mut reader) = setup(vec![route("in", Some("Keys"), Some(2))]);
        router.send("Pads", [0x91, 60, 100]);
        router.send("Keys", [0x90, 60, 100]);
        assert!(got(&mut reader).is_empty());
        router.send("Keys", [0x91, 60, 100]);
        assert_eq!(got(&mut reader), vec![[0x91, 60, 100]]);
    }

    #[test]
    fn an_mpe_cable_takes_every_channel_and_says_so() {
        let mpe = MidiRoute {
            mpe: true,
            ..route("in", None, Some(2))
        };
        let (mut router, mut reader) = setup(vec![mpe]);
        router.send("Seaboard", [0x95, 60, 100]);
        let bytes = got(&mut reader);
        assert_eq!(bytes[..3], crate::audio::midi::mpe_configuration(true));
        assert_eq!(bytes[3..], [[0x95, 60, 100]]);
    }

    #[test]
    fn overlapping_cables_play_a_note_once() {
        let (mut router, mut reader) =
            setup(vec![route("a", None, None), route("b", Some("Keys"), None)]);
        router.send("Keys", ON);
        assert_eq!(got(&mut reader), vec![ON]);
    }

    #[test]
    fn a_removed_cable_ends_its_notes() {
        let (mut router, mut reader) = setup(vec![route("a", None, None)]);
        router.send("Keys", ON);
        router.set_routes(vec![route("a", None, None)]);
        assert_eq!(got(&mut reader), vec![ON], "an unchanged cable plays on");
        router.set_routes(Vec::new());
        assert_eq!(got(&mut reader), vec![OFF]);
    }

    #[test]
    fn a_note_another_cable_holds_plays_on() {
        let both = vec![route("a", None, None), route("b", Some("Keys"), None)];
        let (mut router, mut reader) = setup(both.clone());
        router.send("Keys", ON);
        got(&mut reader);
        router.set_routes(both[1..].to_vec());
        assert!(got(&mut reader).is_empty());
        router.device_lost("Keys");
        assert_eq!(got(&mut reader), vec![OFF]);
    }

    #[test]
    fn a_lost_device_ends_only_its_own_notes() {
        let (mut router, mut reader) = setup(vec![route("a", None, None)]);
        router.send("Keys", ON);
        router.send("Pads", [0x99, 36, 100]);
        got(&mut reader);
        router.device_lost("Pads");
        assert_eq!(got(&mut reader), vec![[0x89, 36, 0]]);
    }

    #[test]
    fn a_rebuilt_plugin_reads_the_same_queue() {
        let mut router = Router::default();
        let first = router.queue("synth");
        assert!(Arc::ptr_eq(&first, &router.queue("synth")));
        drop(first);
        router.queue("other");
        assert_eq!(router.queues.len(), 1, "a dead plugin's queue is forgotten");
    }
}
