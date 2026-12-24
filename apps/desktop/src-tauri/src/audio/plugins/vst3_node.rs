//! RT side of a hosted VST3 plugin: the processor, its bus buffers, and the
//! parameter queues the plugin reads inside `process`.
//!
//! Everything here is allocated when the node is built. `process` runs on the
//! DSP worker, where an allocation or a lock is a dropout.

#![allow(non_snake_case)]

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;

use vst3::Steinberg::Vst::kNoParamId;
use vst3::Steinberg::Vst::{
    AudioBusBuffers, AudioBusBuffers__type0, ControllerNumbers_, Event, Event_, Event__type0,
    IAudioProcessor, IAudioProcessorTrait, IEventList, IEventListTrait, IParamValueQueue,
    IParamValueQueueTrait, IParameterChanges, IParameterChangesTrait, NoteExpressionTypeIDs_,
    NoteExpressionValueEvent, NoteOffEvent, NoteOnEvent, ParamID, ParamValue, PolyPressureEvent,
    ProcessData, ProcessModes_, SymbolicSampleSizes_,
};
use vst3::Steinberg::{int32, kResultOk, kResultTrue, tresult};
use vst3::{Class, ComPtr, ComWrapper};

use crate::audio::effects::Effect;
use crate::audio::midi::expression::{
    starts_note, Expression, ExpressionTracker, MAX_EXPRESSIONS_PER_BLOCK,
};
use crate::audio::midi::notes::HeldNotes;
use crate::audio::midi::{
    BlockEvent, MidiBytes, MidiReader, CHANNEL_PRESSURE, CONTROL_CHANGE, MAX_MIDI_PER_BLOCK,
    NOTE_OFF, NOTE_ON, PITCH_BEND, POLY_PRESSURE, PROGRAM_CHANGE, TIMBRE,
};
use crate::audio::plugins::param_ring::MAX_PARAM_CHANGES_PER_BLOCK;
use crate::audio::plugins::ParamRing;

/// Points one parameter can take within a block. A wheel swept faster than this
/// lands on its latest value.
const MAX_POINTS: usize = 16;

/// One parameter's changes within a block. A write from the UI lands on the
/// first frame; a MIDI controller lands where it was moved.
#[derive(Default)]
pub struct ParamQueue {
    id: AtomicU32,
    values: [AtomicU64; MAX_POINTS],
    offsets: [AtomicI32; MAX_POINTS],
    points: AtomicUsize,
}

impl ParamQueue {
    fn add(&self, offset: int32, value: ParamValue) {
        let n = self.points.load(Ordering::Relaxed);
        let at = n.min(MAX_POINTS - 1);
        self.values[at].store(value.to_bits(), Ordering::Relaxed);
        self.offsets[at].store(offset, Ordering::Relaxed);
        self.points.store(at + 1, Ordering::Relaxed);
    }
}

impl Class for ParamQueue {
    type Interfaces = (IParamValueQueue,);
}

impl IParamValueQueueTrait for ParamQueue {
    unsafe fn getParameterId(&self) -> ParamID {
        self.id.load(Ordering::Relaxed)
    }

    unsafe fn getPointCount(&self) -> int32 {
        self.points.load(Ordering::Relaxed) as int32
    }

    unsafe fn getPoint(
        &self,
        index: int32,
        sampleOffset: *mut int32,
        value: *mut ParamValue,
    ) -> tresult {
        if index < 0 || index as usize >= self.points.load(Ordering::Relaxed) {
            return vst3::Steinberg::kInvalidArgument;
        }
        let at = index as usize;
        *sampleOffset = self.offsets[at].load(Ordering::Relaxed);
        *value = f64::from_bits(self.values[at].load(Ordering::Relaxed));
        kResultOk
    }

    unsafe fn addPoint(
        &self,
        _sampleOffset: int32,
        _value: ParamValue,
        _index: *mut int32,
    ) -> tresult {
        // Only the plugin would call this, to write automation back to the
        // host. We record no automation.
        vst3::Steinberg::kNotImplemented
    }
}

/// The `inputParameterChanges` the plugin reads each block. Holds its queues
/// for the life of the node so a block costs no allocation.
pub struct ParamChanges {
    queues: Vec<ComWrapper<ParamQueue>>,
    used: AtomicUsize,
}

impl ParamChanges {
    fn new() -> Self {
        Self {
            queues: (0..MAX_PARAM_CHANGES_PER_BLOCK)
                .map(|_| ComWrapper::new(ParamQueue::default()))
                .collect(),
            used: AtomicUsize::new(0),
        }
    }

    fn clear(&self) {
        for queue in &self.queues {
            queue.points.store(0, Ordering::Relaxed);
        }
        self.used.store(0, Ordering::Relaxed);
    }

    /// Returns false once the block's queues are spent; the ring keeps the
    /// unread writes for the next block.
    fn push(&self, id: ParamID, offset: int32, value: ParamValue) -> bool {
        let n = self.used.load(Ordering::Relaxed);
        let known = self.queues[..n]
            .iter()
            .find(|q| q.id.load(Ordering::Relaxed) == id);
        if let Some(queue) = known {
            queue.add(offset, value);
            return true;
        }
        let Some(queue) = self.queues.get(n) else {
            return false;
        };
        queue.id.store(id, Ordering::Relaxed);
        queue.add(offset, value);
        self.used.store(n + 1, Ordering::Relaxed);
        true
    }
}

impl Class for ParamChanges {
    type Interfaces = (IParameterChanges,);
}

impl IParameterChangesTrait for ParamChanges {
    unsafe fn getParameterCount(&self) -> int32 {
        self.used.load(Ordering::Relaxed) as int32
    }

    unsafe fn getParameterData(&self, index: int32) -> *mut IParamValueQueue {
        let used = self.used.load(Ordering::Relaxed);
        if index < 0 || index as usize >= used {
            return std::ptr::null_mut();
        }
        self.queues[index as usize]
            .as_com_ref::<IParamValueQueue>()
            .map(|r| r.as_ptr())
            .unwrap_or(std::ptr::null_mut())
    }

    unsafe fn addParameterData(
        &self,
        _id: *const ParamID,
        _index: *mut int32,
    ) -> *mut IParamValueQueue {
        std::ptr::null_mut()
    }
}

/// The notes of one block. Written before `process` and only read during it,
/// both on the audio thread.
pub struct NoteList {
    events: UnsafeCell<Vec<Event>>,
}

// SAFETY: one thread at a time touches it, see above.
unsafe impl Sync for NoteList {}

impl NoteList {
    fn new() -> Self {
        Self {
            events: UnsafeCell::new(Vec::with_capacity(
                MAX_MIDI_PER_BLOCK + MAX_EXPRESSIONS_PER_BLOCK,
            )),
        }
    }

    /// SAFETY: only outside `process`, on the thread that calls it.
    #[allow(clippy::mut_from_ref)]
    unsafe fn events(&self) -> &mut Vec<Event> {
        &mut *self.events.get()
    }
}

impl Class for NoteList {
    type Interfaces = (IEventList,);
}

impl IEventListTrait for NoteList {
    unsafe fn getEventCount(&self) -> int32 {
        (*self.events.get()).len() as int32
    }

    unsafe fn getEvent(&self, index: int32, e: *mut Event) -> tresult {
        let events = &*self.events.get();
        match usize::try_from(index).ok().and_then(|i| events.get(i)) {
            Some(event) => {
                *e = *event;
                kResultOk
            }
            None => vst3::Steinberg::kInvalidArgument,
        }
    }

    unsafe fn addEvent(&self, _e: *mut Event) -> tresult {
        vst3::Steinberg::kNotImplemented
    }
}

/// CCs 0..=127, then channel pressure and pitch bend, as VST3 numbers them.
const CONTROLLERS: usize = ControllerNumbers_::kCountCtrlNumber as usize;

/// How MIDI reaches a plugin that has no events for most of it. Written on the
/// main thread, the only one that may ask the plugin, and read on the audio
/// thread: the plugin may reassign its controllers while it plays.
pub struct MidiMap {
    /// The parameter behind each controller of each channel; `kNoParamId` for
    /// none.
    controllers: Box<[AtomicU32]>,
    /// The parameter that picks a program, and its highest step.
    program: AtomicU32,
    program_steps: AtomicU32,
    /// Which note expressions the plugin plays.
    tuning: AtomicBool,
    brightness: AtomicBool,
}

impl MidiMap {
    pub fn new() -> Self {
        Self {
            controllers: (0..16 * CONTROLLERS)
                .map(|_| AtomicU32::new(kNoParamId))
                .collect(),
            program: AtomicU32::new(kNoParamId),
            program_steps: AtomicU32::new(0),
            tuning: AtomicBool::new(false),
            brightness: AtomicBool::new(false),
        }
    }

    pub fn assign(&self, assigned: impl Fn(usize, usize) -> Option<ParamID>) {
        for (i, slot) in self.controllers.iter().enumerate() {
            let id = assigned(i / CONTROLLERS, i % CONTROLLERS).unwrap_or(kNoParamId);
            slot.store(id, Ordering::Relaxed);
        }
    }

    pub fn set_program(&self, id: ParamID, steps: u32) {
        self.program_steps.store(steps, Ordering::Relaxed);
        self.program.store(id, Ordering::Relaxed);
    }

    /// Takes the `NoteExpressionTypeIDs` the plugin declares.
    pub fn set_expressions(&self, plays: impl Fn(u32) -> bool) {
        let tuning = plays(NoteExpressionTypeIDs_::kTuningTypeID as u32);
        let brightness = plays(NoteExpressionTypeIDs_::kBrightnessTypeID as u32);
        self.tuning.store(tuning, Ordering::Relaxed);
        self.brightness.store(brightness, Ordering::Relaxed);
    }

    fn assigned(&self, channel: u8, controller: usize) -> Option<ParamID> {
        let id = &self.controllers[channel as usize * CONTROLLERS + controller];
        Some(id.load(Ordering::Relaxed)).filter(|id| *id != kNoParamId)
    }

    /// The parameter a message moves and where to, if it moves one.
    fn change(&self, [status, a, b]: MidiBytes) -> Option<(ParamID, ParamValue)> {
        let (controller, value) = match status & 0xF0 {
            CONTROL_CHANGE => ((a & 0x7F) as usize, b as f64 / 127.0),
            CHANNEL_PRESSURE => (AFTERTOUCH, a as f64 / 127.0),
            PITCH_BEND => (BEND, (((b as u16) << 7) | a as u16) as f64 / 16383.0),
            PROGRAM_CHANGE => {
                let id = self.program.load(Ordering::Relaxed);
                let steps = self.program_steps.load(Ordering::Relaxed);
                let picked = (a as u32).min(steps) as f64 / steps.max(1) as f64;
                return (id != kNoParamId).then_some((id, picked));
            }
            _ => return None,
        };
        Some((self.assigned(status & 0x0F, controller)?, value))
    }

    /// The event that tells one note what a finger does to it; `None` when the
    /// plugin has a parameter for it on that channel or cannot play it.
    fn express(&self, offset: u32, channel: u8, key: u8, e: Expression) -> Option<Event> {
        let (controller, plays) = match e {
            Expression::Tuning(_) => (BEND, self.tuning.load(Ordering::Relaxed)),
            Expression::Pressure(_) => (AFTERTOUCH, true),
            Expression::Brightness(_) => (TIMBRE as usize, self.brightness.load(Ordering::Relaxed)),
        };
        if !plays || self.assigned(channel, controller).is_some() {
            return None;
        }
        let expression = |type_id, value: f64| {
            (
                Event_::EventTypes_::kNoteExpressionValueEvent,
                Event__type0 {
                    noteExpressionValue: NoteExpressionValueEvent {
                        typeId: type_id as u32,
                        noteId: note_id(channel, key),
                        value: value.clamp(0.0, 1.0),
                    },
                },
            )
        };
        let (kind, data) = match e {
            // The full range is ten octaves either way.
            Expression::Tuning(semitones) => expression(
                NoteExpressionTypeIDs_::kTuningTypeID,
                0.5 + semitones / 240.0,
            ),
            Expression::Brightness(v) => expression(NoteExpressionTypeIDs_::kBrightnessTypeID, v),
            Expression::Pressure(v) => pressure(channel, key, v as f32),
        };
        Some(live_event(offset, kind, data))
    }
}

const AFTERTOUCH: usize = ControllerNumbers_::kAfterTouch as usize;
const BEND: usize = ControllerNumbers_::kPitchBend as usize;

/// Names a sounding note to the plugin. A key cannot sound twice on a channel,
/// so the two make an id.
fn note_id(channel: u8, key: u8) -> i32 {
    channel as i32 * 128 + key as i32
}

fn pressure(channel: u8, key: u8, pressure: f32) -> (Event_::EventTypes, Event__type0) {
    (
        Event_::EventTypes_::kPolyPressureEvent,
        Event__type0 {
            polyPressure: PolyPressureEvent {
                channel: channel as i16,
                pitch: key as i16,
                pressure,
                noteId: note_id(channel, key),
            },
        },
    )
}

fn live_event(offset: u32, kind: Event_::EventTypes, data: Event__type0) -> Event {
    Event {
        busIndex: 0,
        sampleOffset: offset as int32,
        ppqPosition: 0.0,
        flags: Event_::EventFlags_::kIsLive as u16,
        r#type: kind as u16,
        __field0: data,
    }
}

/// A block's MIDI on its way into the plugin's events and parameter changes.
struct NoteWriter {
    map: Arc<MidiMap>,
    expression: ExpressionTracker,
    held: HeldNotes,
}

impl NoteWriter {
    fn write(&mut self, block: &[BlockEvent], notes: &mut Vec<Event>, changes: &ParamChanges) {
        let mut room = MAX_EXPRESSIONS_PER_BLOCK;
        for event in block {
            let bytes = event.bytes;
            self.held.track(bytes);
            if let Some(note) = note_event(event) {
                notes.push(note);
            } else if let Some((id, value)) = self.map.change(bytes) {
                changes.push(id, event.offset as int32, value);
            }
            let Self {
                map,
                expression,
                held,
            } = self;
            let mut express = |channel, key, e| {
                if room > 0 {
                    if let Some(event) = map.express(event.offset, channel, key, e) {
                        notes.push(event);
                        room -= 1;
                    }
                }
            };
            expression.read(bytes, |channel, e| {
                held.keys(channel).for_each(|key| express(channel, key, e));
            });
            if starts_note(bytes) {
                let channel = bytes[0] & 0x0F;
                expression.at_note_on(channel, |e| express(channel, bytes[1], e));
            }
        }
    }
}

fn note_event(event: &BlockEvent) -> Option<Event> {
    let [status, key, value] = event.bytes;
    let id = note_id(status & 0x0F, key);
    let (channel, pitch) = ((status & 0x0F) as i16, key as i16);
    let level = value as f32 / 127.0;
    let (kind, data) = match status & 0xF0 {
        NOTE_ON if value > 0 => (
            Event_::EventTypes_::kNoteOnEvent,
            Event__type0 {
                noteOn: NoteOnEvent {
                    channel,
                    pitch,
                    tuning: 0.0,
                    velocity: level,
                    length: 0,
                    noteId: id,
                },
            },
        ),
        NOTE_ON | NOTE_OFF => (
            Event_::EventTypes_::kNoteOffEvent,
            Event__type0 {
                noteOff: NoteOffEvent {
                    channel,
                    pitch,
                    velocity: level,
                    noteId: id,
                    tuning: 0.0,
                },
            },
        ),
        POLY_PRESSURE => pressure(status & 0x0F, key, level),
        _ => return None,
    };
    Some(live_event(event.offset, kind, data))
}

/// Channel buffers for one bus, plus the pointer array the plugin is handed.
struct Bus {
    channels: Vec<Vec<f32>>,
    ptrs: Vec<*mut f32>,
}

impl Bus {
    fn new(channel_count: usize, max_frames: usize) -> Self {
        let mut channels = vec![vec![0.0; max_frames]; channel_count.max(1)];
        let ptrs = channels.iter_mut().map(|c| c.as_mut_ptr()).collect();
        Self { channels, ptrs }
    }
}

/// Audio flows through the first main bus in each direction and each sidechain
/// input. The block handed to `process` is interleaved at `channels + sum(aux)`
/// wide: the main channels first, then each sidechain in bus order. Every bus
/// the plugin declares has a buffer, silent when nothing feeds it, because a
/// missing buffer makes the plugin read a null pointer.
pub struct Vst3Node {
    processor: ComPtr<IAudioProcessor>,
    inputs: Vec<Bus>,
    outputs: Vec<Bus>,
    input_buses: Vec<AudioBusBuffers>,
    output_buses: Vec<AudioBusBuffers>,
    changes: ComWrapper<ParamChanges>,
    changes_ptr: *mut IParameterChanges,
    params: Arc<ParamRing>,
    param_cursor: usize,
    max_frames: usize,
    /// Channels the plugin reads on its main input and writes on its main
    /// output, which differ for a plugin that widens or narrows the signal.
    in_ch: usize,
    out_ch: usize,
    main_in: Option<usize>,
    main_out: Option<usize>,
    /// The input buses that are not main, in bus order: the sidechains.
    aux_buses: Vec<usize>,
    /// Channels of each sidechain, in `aux_buses` order.
    aux: Vec<usize>,
    aux_total: usize,
    latency: usize,
    alive: Arc<AtomicBool>,
    notes: ComWrapper<NoteList>,
    /// `None` for a plugin without a note input.
    writer: Option<NoteWriter>,
    midi: Option<MidiReader>,
}

// SAFETY: the processor and component interfaces are declared thread-safe by
// the bindings, and everything else is owned by this node. The node is built on
// the main thread and then belongs to one DSP worker.
unsafe impl Send for Vst3Node {}

impl Drop for Vst3Node {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

impl Vst3Node {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        processor: ComPtr<IAudioProcessor>,
        input_channels: &[usize],
        input_main: &[bool],
        output_channels: &[usize],
        output_main: &[bool],
        max_frames: usize,
        params: Arc<ParamRing>,
        alive: Arc<AtomicBool>,
        midi_map: Option<Arc<MidiMap>>,
    ) -> Self {
        let mut inputs: Vec<Bus> = input_channels
            .iter()
            .map(|c| Bus::new(*c, max_frames))
            .collect();
        let mut outputs: Vec<Bus> = output_channels
            .iter()
            .map(|c| Bus::new(*c, max_frames))
            .collect();

        let main_in = input_main.iter().position(|m| *m);
        let main_out = output_main.iter().position(|m| *m);
        let in_ch = main_in.map_or(0, |i| input_channels[i]);
        let out_ch = main_out.map_or(0, |i| output_channels[i]);
        let aux_buses: Vec<usize> = (0..input_main.len()).filter(|&i| !input_main[i]).collect();
        let aux: Vec<usize> = aux_buses.iter().map(|&i| input_channels[i]).collect();
        let aux_total = aux.iter().sum();
        let input_buses = inputs.iter_mut().map(bus_buffers).collect();
        let output_buses = outputs.iter_mut().map(bus_buffers).collect();

        let changes = ComWrapper::new(ParamChanges::new());
        let changes_ptr = changes
            .as_com_ref::<IParameterChanges>()
            .map(|r| r.as_ptr())
            .expect("ParamChanges implements IParameterChanges");

        let param_cursor = params.reader();
        let latency = unsafe { processor.getLatencySamples() } as usize;

        Self {
            processor,
            inputs,
            outputs,
            input_buses,
            output_buses,
            changes,
            changes_ptr,
            params,
            param_cursor,
            max_frames,
            in_ch,
            out_ch,
            main_in,
            main_out,
            aux_buses,
            aux,
            aux_total,
            latency,
            alive,
            notes: ComWrapper::new(NoteList::new()),
            writer: midi_map.map(|map| NoteWriter {
                map,
                expression: ExpressionTracker::default(),
                held: HeldNotes::default(),
            }),
            midi: None,
        }
    }
}

fn bus_buffers(bus: &mut Bus) -> AudioBusBuffers {
    AudioBusBuffers {
        numChannels: bus.channels.len() as int32,
        silenceFlags: 0,
        __field0: AudioBusBuffers__type0 {
            channelBuffers32: bus.ptrs.as_mut_ptr(),
        },
    }
}

impl Effect for Vst3Node {
    fn process(&mut self, samples: &mut [f32], frames: usize) {
        let (in_ch, out_ch) = (self.in_ch, self.out_ch);
        let width = in_ch.max(out_ch);
        let stride = width + self.aux_total;
        if frames == 0 || frames > self.max_frames || samples.len() < frames * stride {
            return;
        }

        self.changes.clear();
        while self.changes.used.load(Ordering::Relaxed) < MAX_PARAM_CHANGES_PER_BLOCK {
            let Some((id, value)) = self.params.read(&mut self.param_cursor) else {
                break;
            };
            if !self.changes.push(id, 0, value) {
                break;
            }
        }

        // SAFETY: this is the thread that runs `process`, and it is not in it.
        let notes = unsafe { self.notes.events() };
        notes.clear();
        if let (Some(writer), Some(midi)) = (&mut self.writer, &mut self.midi) {
            writer.write(midi.block(frames), notes, &self.changes);
        }

        // Main input bus; silence stays in any channel the plugin declares
        // beyond what the pipeline carries.
        if let Some(main) = self.main_in.and_then(|i| self.inputs.get_mut(i)) {
            for (c, channel) in main.channels.iter_mut().take(in_ch).enumerate() {
                for i in 0..frames {
                    channel[i] = samples[i * stride + c];
                }
            }
        }
        let mut offset = width;
        for (n, &channels) in self.aux.iter().enumerate() {
            if let Some(side) = self.inputs.get_mut(self.aux_buses[n]) {
                for (c, channel) in side.channels.iter_mut().take(channels).enumerate() {
                    for i in 0..frames {
                        channel[i] = samples[i * stride + offset + c];
                    }
                }
            }
            offset += channels;
        }

        let mut data = ProcessData {
            processMode: ProcessModes_::kRealtime as int32,
            symbolicSampleSize: SymbolicSampleSizes_::kSample32 as int32,
            numSamples: frames as int32,
            numInputs: self.input_buses.len() as int32,
            numOutputs: self.output_buses.len() as int32,
            inputs: self.input_buses.as_mut_ptr(),
            outputs: self.output_buses.as_mut_ptr(),
            inputParameterChanges: self.changes_ptr,
            outputParameterChanges: std::ptr::null_mut(),
            inputEvents: self.notes_ptr(),
            outputEvents: std::ptr::null_mut(),
            // No transport to report: Splitwave is a router, not a sequencer.
            processContext: std::ptr::null_mut(),
        };

        // SAFETY: every buffer named by `data` is owned by this node and sized
        // for at least `frames`.
        let processed = unsafe { self.processor.process(&mut data) } == kResultOk;

        if processed {
            if let Some(main) = self.main_out.and_then(|i| self.outputs.get(i)) {
                for (c, src) in main.channels.iter().take(out_ch).enumerate() {
                    for i in 0..frames {
                        samples[i * stride + c] = src[i];
                    }
                }
            }
        }
    }

    fn latency_frames(&self) -> usize {
        self.latency
    }
}

impl Vst3Node {
    pub fn in_channels(&self) -> usize {
        self.in_ch
    }

    pub fn out_channels(&self) -> usize {
        self.out_ch
    }

    pub fn listen_midi(&mut self, reader: MidiReader) {
        self.midi = self.writer.is_some().then_some(reader);
    }

    /// Null for a plugin without a note input, as it always was.
    fn notes_ptr(&self) -> *mut IEventList {
        self.writer
            .as_ref()
            .and_then(|_| self.notes.as_com_ref::<IEventList>())
            .map_or(std::ptr::null_mut(), |r| r.as_ptr())
    }

    pub fn aux_buses(&self) -> &[usize] {
        &self.aux
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vst3::ComRef;

    /// The plugin sees exactly the changes pushed this block, and a block that
    /// pushes fewer than the last must not expose the leftovers.
    #[test]
    fn param_changes_expose_only_this_blocks_queues() {
        let changes = ComWrapper::new(ParamChanges::new());
        let c = changes.to_com_ptr::<IParameterChanges>().unwrap();
        unsafe {
            assert_eq!(c.getParameterCount(), 0);

            changes.push(7, 0, 0.25);
            changes.push(9, 0, 0.5);
            assert_eq!(c.getParameterCount(), 2);

            let q = ComRef::from_raw(c.getParameterData(1)).unwrap();
            assert_eq!(q.getParameterId(), 9);
            assert_eq!(q.getPointCount(), 1);
            let (mut offset, mut value) = (-1, 0.0);
            assert_eq!(q.getPoint(0, &mut offset, &mut value), kResultOk);
            assert_eq!((offset, value), (0, 0.5));

            // Out of range asks are answered with null, not a stale queue.
            assert!(c.getParameterData(2).is_null());

            changes.clear();
            changes.push(3, 0, 1.0);
            assert_eq!(c.getParameterCount(), 1);
            let q = ComRef::from_raw(c.getParameterData(0)).unwrap();
            assert_eq!(q.getParameterId(), 3);
        }
    }

    #[test]
    fn a_controller_swept_in_one_block_keeps_its_points() {
        let changes = ComWrapper::new(ParamChanges::new());
        let c = changes.to_com_ptr::<IParameterChanges>().unwrap();
        for i in 0..MAX_POINTS as i32 + 4 {
            assert!(changes.push(7, i, i as f64));
        }
        unsafe {
            assert_eq!(c.getParameterCount(), 1);
            let q = ComRef::from_raw(c.getParameterData(0)).unwrap();
            assert_eq!(q.getPointCount(), MAX_POINTS as i32);
            let (mut offset, mut value) = (-1, 0.0);
            q.getPoint(MAX_POINTS as i32 - 1, &mut offset, &mut value);
            assert_eq!((offset, value), (MAX_POINTS as i32 + 3, 19.0));
        }
    }

    #[test]
    fn midi_controllers_move_the_parameters_assigned_to_them() {
        let map = MidiMap::new();
        map.assign(|channel, controller| (channel == 1).then_some(1000 + controller as ParamID));
        assert_eq!(map.change([0xB1, 74, 127]), Some((1074, 1.0)));
        assert_eq!(map.change([0xE1, 0x7F, 0x7F]), Some((1129, 1.0)));
        assert_eq!(map.change([0xD1, 0, 0]), Some((1128, 0.0)));
        assert_eq!(map.change([0xB0, 74, 127]), None, "unassigned channel");
        assert_eq!(map.change([0xC1, 5, 0]), None, "no programs");
        map.set_program(7, 10);
        assert_eq!(map.change([0xC1, 5, 0]), Some((7, 0.5)));
        assert_eq!(map.change([0xC1, 99, 0]), Some((7, 1.0)), "past the last");
        map.assign(|_, _| None);
        assert_eq!(map.change([0xB1, 74, 127]), None, "reassigned");
    }

    fn write(map: MidiMap, block: &[MidiBytes]) -> (Vec<Event>, usize) {
        let mut writer = NoteWriter {
            map: Arc::new(map),
            expression: ExpressionTracker::default(),
            held: HeldNotes::default(),
        };
        let block: Vec<BlockEvent> = block
            .iter()
            .map(|&bytes| BlockEvent { offset: 0, bytes })
            .collect();
        let (list, changes) = (NoteList::new(), ParamChanges::new());
        // SAFETY: nothing else reads the list.
        let notes = unsafe { list.events() };
        crate::audio::rt_guard::assert_no_alloc("vst3 notes", || {
            writer.write(&block, notes, &changes);
        });
        (notes.clone(), changes.used.load(Ordering::Relaxed))
    }

    #[test]
    fn an_mpe_finger_moves_only_its_own_note() {
        let map = MidiMap::new();
        map.set_expressions(|_| true);
        let mut block = crate::audio::midi::mpe_configuration(true).to_vec();
        block.extend([
            [0x91, 60, 100],
            [0x92, 64, 100],
            [0xE2, 0, 0],
            [0xD1, 127, 0],
        ]);
        let (notes, moved) = write(map, &block);
        assert_eq!(moved, 0);
        assert_eq!(notes.len(), 4);
        // SAFETY: the types asserted first say which member is set.
        unsafe {
            assert_eq!(notes[2].r#type, 4);
            let bend = notes[2].__field0.noteExpressionValue;
            assert_eq!((bend.typeId, bend.noteId), (2, note_id(2, 64)));
            assert!((bend.value - (0.5 - 48.0 / 240.0)).abs() < 1e-9);
            assert_eq!(notes[3].r#type, 3);
            let press = notes[3].__field0.polyPressure;
            assert_eq!((press.noteId, press.pressure), (note_id(1, 60), 1.0));
        }
    }

    #[test]
    fn a_bend_with_a_parameter_is_not_sent_twice() {
        let map = MidiMap::new();
        map.set_expressions(|_| true);
        map.assign(|_, controller| (controller == BEND).then_some(5));
        let (notes, moved) = write(map, &[[0x90, 60, 100], [0xE0, 0, 0]]);
        assert_eq!((notes.len(), moved), (1, 1));
    }

    #[test]
    fn notes_become_vst3_events() {
        let event = |bytes| note_event(&BlockEvent { offset: 9, bytes });
        let on = event([0x92, 60, 127]).unwrap();
        assert_eq!((on.r#type, on.sampleOffset), (0, 9));
        // SAFETY: the type above says which member is set.
        let note = unsafe { on.__field0.noteOn };
        assert_eq!((note.channel, note.pitch, note.velocity), (2, 60, 1.0));
        assert_eq!(event([0x92, 60, 0]).unwrap().r#type, 1, "silent note-on");
        assert!(event([0xB2, 1, 2]).is_none());
    }

    #[test]
    fn the_queue_pool_is_bounded_and_never_grows() {
        let changes = ParamChanges::new();
        for i in 0..MAX_PARAM_CHANGES_PER_BLOCK {
            assert!(changes.push(i as u32, 0, 0.0), "queue {i} should fit");
        }
        assert!(
            !changes.push(999, 0, 0.0),
            "pushing past capacity must fail rather than allocate"
        );
    }
}

/// Whether the plugin can run at all in the format the pipeline uses.
pub fn supports_f32(processor: &ComPtr<IAudioProcessor>) -> bool {
    let supported =
        unsafe { processor.canProcessSampleSize(SymbolicSampleSizes_::kSample32 as int32) };
    supported == kResultTrue
}
