//! The queue one plugin node reads its MIDI from, and the reader that turns it
//! into the events of an audio block.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use super::notes::HeldNotes;
use super::{mpe_configuration, MidiBytes, NOTE_ON};
use crate::audio::plugins::param_ring::{ParamRing, CAPACITY};

/// Most events one block hands a plugin; the rest wait for the next block.
pub const MAX_MIDI_PER_BLOCK: usize = 256;

/// A note-on older than this is dropped: a bypassed plugin does not read its
/// queue, and must not play what was pressed meanwhile once it is back.
const STALE_NOTE_NANOS: u64 = 250_000_000;

fn now_nanos() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
}

/// Messages with the moment each arrived, over the lock-free ring that carries
/// parameter writes: the message is the id, the time the value. An `f64` holds
/// nanoseconds exactly for the first hundred days.
pub struct MidiQueue {
    ring: ParamRing,
    /// The keyboard gives every note a channel of its own.
    mpe: AtomicBool,
}

impl MidiQueue {
    pub fn new() -> Self {
        // Fixes the epoch here, not on the audio thread.
        now_nanos();
        Self {
            ring: ParamRing::new(),
            mpe: AtomicBool::new(false),
        }
    }

    pub fn set_mpe(&self, on: bool) {
        self.mpe.store(on, Ordering::Relaxed);
    }

    /// Any thread but the audio one.
    pub fn push(&self, bytes: MidiBytes) {
        self.push_at(bytes, now_nanos());
    }

    fn push_at(&self, [a, b, c]: MidiBytes, at: u64) {
        self.ring.push(u32::from_be_bytes([0, a, b, c]), at as f64);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockEvent {
    /// Frame of the block the event falls on.
    pub offset: u32,
    pub bytes: MidiBytes,
}

/// One plugin instance's place in its queue. RT-safe.
pub struct MidiReader {
    queue: Arc<MidiQueue>,
    cursor: usize,
    sample_rate: f64,
    held: HeldNotes,
    /// Messages were lost, so whatever is held is being ended first.
    releasing: bool,
    /// What the plugin was last told about MPE. An instance starts out plain.
    mpe: bool,
    events: Vec<BlockEvent>,
}

impl MidiReader {
    pub fn new(queue: Arc<MidiQueue>, sample_rate: u32) -> Self {
        Self {
            cursor: queue.ring.reader(),
            queue,
            sample_rate: sample_rate as f64,
            held: HeldNotes::default(),
            releasing: false,
            mpe: false,
            events: Vec::with_capacity(MAX_MIDI_PER_BLOCK),
        }
    }

    /// The events of the next `frames` frames, in order. An event keeps the
    /// distance to its neighbours it was played with: it lands one block after
    /// it arrived rather than on the block's first frame.
    pub fn block(&mut self, frames: usize) -> &[BlockEvent] {
        self.block_at(frames, now_nanos())
    }

    fn block_at(&mut self, frames: usize, now: u64) -> &[BlockEvent] {
        self.events.clear();
        let last_frame = frames.saturating_sub(1) as u32;
        if self.queue.ring.reader().wrapping_sub(self.cursor) > CAPACITY {
            self.releasing = true;
        }
        while self.releasing && self.events.len() < MAX_MIDI_PER_BLOCK {
            match self.held.release_next() {
                Some(bytes) => self.events.push(BlockEvent { offset: 0, bytes }),
                None => self.releasing = false,
            }
        }
        let mpe = self.queue.mpe.load(Ordering::Relaxed);
        if mpe != self.mpe && self.events.len() + 3 <= MAX_MIDI_PER_BLOCK {
            self.mpe = mpe;
            for bytes in mpe_configuration(mpe) {
                self.events.push(BlockEvent { offset: 0, bytes });
            }
        }
        let mut offset = 0;
        while self.events.len() < MAX_MIDI_PER_BLOCK {
            let Some((packed, at)) = self.queue.ring.read(&mut self.cursor) else {
                break;
            };
            let [_, a, b, c] = packed.to_be_bytes();
            let bytes = [a, b, c];
            let age = now.saturating_sub(at as u64);
            if a & 0xF0 == NOTE_ON && c > 0 && age > STALE_NOTE_NANOS {
                continue;
            }
            let age_frames = (age as f64 * self.sample_rate / 1e9) as u64;
            offset = (frames as u64)
                .saturating_sub(age_frames)
                .min(last_frame as u64)
                .max(offset as u64) as u32;
            self.held.track(bytes);
            self.events.push(BlockEvent { offset, bytes });
        }
        &self.events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 1_000_000;
    const T0: u64 = 10_000 * MS;

    fn pair() -> (Arc<MidiQueue>, MidiReader) {
        let queue = Arc::new(MidiQueue::new());
        let reader = MidiReader::new(queue.clone(), 48_000);
        (queue, reader)
    }

    #[test]
    fn events_keep_their_spacing_inside_the_block() {
        let (queue, mut reader) = pair();
        // A 10 ms block is 480 frames.
        queue.push_at([0x90, 60, 100], T0 + 2 * MS);
        queue.push_at([0x90, 64, 100], T0 + 7 * MS);
        let events = reader.block_at(480, T0 + 10 * MS).to_vec();
        assert_eq!(
            events,
            vec![
                BlockEvent {
                    offset: 96,
                    bytes: [0x90, 60, 100]
                },
                BlockEvent {
                    offset: 336,
                    bytes: [0x90, 64, 100]
                },
            ]
        );
        assert!(reader.block_at(480, T0 + 20 * MS).is_empty());
    }

    #[test]
    fn offsets_stay_in_the_block_and_in_order() {
        let (queue, mut reader) = pair();
        queue.push_at([0x90, 1, 1], T0);
        queue.push_at([0x90, 2, 1], T0 + 60 * MS);
        queue.push_at([0x90, 3, 1], T0 + 55 * MS);
        let offsets: Vec<u32> = reader
            .block_at(64, T0 + 60 * MS)
            .iter()
            .map(|e| e.offset)
            .collect();
        assert_eq!(offsets, vec![0, 63, 63]);
    }

    #[test]
    fn notes_pressed_while_nobody_read_are_not_played_late() {
        let (queue, mut reader) = pair();
        queue.push_at([0x90, 60, 100], T0);
        queue.push_at([0xB0, 7, 90], T0);
        queue.push_at([0x80, 60, 0], T0);
        let bytes: Vec<_> = reader
            .block_at(64, T0 + 1_000 * MS)
            .iter()
            .map(|e| e.bytes)
            .collect();
        assert_eq!(bytes, vec![[0xB0, 7, 90], [0x80, 60, 0]]);
    }

    #[test]
    fn an_overrun_ends_the_notes_whose_release_was_lost() {
        let (queue, mut reader) = pair();
        queue.push_at([0x90, 60, 100], T0);
        assert_eq!(reader.block_at(64, T0).len(), 1);
        queue.push_at([0x80, 60, 0], T0);
        for _ in 0..CAPACITY {
            queue.push_at([0xB0, 1, 5], T0);
        }
        let events = reader.block_at(64, T0).to_vec();
        assert_eq!(events[0].bytes, [0x80, 60, 0]);
        assert_eq!(events.len(), MAX_MIDI_PER_BLOCK);
        assert_eq!(reader.block_at(64, T0).len(), MAX_MIDI_PER_BLOCK);
    }

    #[test]
    fn the_plugin_is_told_about_mpe_before_the_first_note() {
        let (queue, mut reader) = pair();
        queue.set_mpe(true);
        queue.push_at([0x91, 60, 100], T0);
        let bytes: Vec<_> = reader.block_at(64, T0).iter().map(|e| e.bytes).collect();
        assert_eq!(bytes[..3], mpe_configuration(true));
        assert_eq!(bytes[3..], [[0x91, 60, 100]]);
        assert!(reader.block_at(64, T0).is_empty(), "told once");
        queue.set_mpe(false);
        assert_eq!(reader.block_at(64, T0).len(), 3);
    }

    #[test]
    fn reading_a_block_never_allocates() {
        let (queue, mut reader) = pair();
        for n in 0..CAPACITY {
            queue.push([0x90, (n % 128) as u8, 100]);
        }
        crate::audio::rt_guard::assert_no_alloc("midi block", || {
            assert_eq!(reader.block(256).len(), MAX_MIDI_PER_BLOCK);
        });
    }
}
