//! RT-side of a hosted plugin: the `Send` audio processor plus preallocated
//! de-interleave scratch. Lives on the DSP worker thread.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clack_host::events::event_types::{
    MidiEvent, NoteExpressionEvent, NoteExpressionType, NoteOffEvent, NoteOnEvent, ParamValueEvent,
};
use clack_host::events::io::EventBuffer;
use clack_host::events::{Match, Pckn};
use clack_host::prelude::*;
use clack_host::utils::Cookie;

use crate::audio::effects::Effect;
use crate::audio::midi::expression::{
    starts_note, Expression, ExpressionTracker, MAX_EXPRESSIONS_PER_BLOCK,
};
use crate::audio::midi::{
    BlockEvent, MidiReader, MAX_MIDI_PER_BLOCK, NOTE_OFF, NOTE_ON, POLY_PRESSURE,
};
use crate::audio::plugins::clap_host::SplitwaveHost;
use crate::audio::plugins::host_api::PortBus;
use crate::audio::plugins::param_ring::MAX_PARAM_CHANGES_PER_BLOCK;
use crate::audio::plugins::ParamRing;

/// What the plugin's note port understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteInput {
    Midi,
    /// CLAP's own note events only. Bend, pressure and slide become note
    /// expressions; pedals and other controllers have no counterpart.
    Clap,
}

/// Writes a block's MIDI into the plugin's event list, in the dialect it takes.
struct NoteWriter {
    input: NoteInput,
    expression: ExpressionTracker,
}

impl NoteWriter {
    fn write(&mut self, events: &mut EventBuffer, block: &[BlockEvent]) {
        let mut room = MAX_EXPRESSIONS_PER_BLOCK;
        for &BlockEvent { offset, bytes } in block {
            if self.input == NoteInput::Midi {
                events.push(&MidiEvent::new(offset, 0, bytes));
                continue;
            }
            let [status, key, velocity] = bytes;
            let channel = status & 0x0F;
            let note = Pckn::new(0u16, channel, key, Match::All);
            let level = velocity as f64 / 127.0;
            match status & 0xF0 {
                NOTE_ON if velocity > 0 => events.push(&NoteOnEvent::new(offset, note, level)),
                NOTE_ON | NOTE_OFF => events.push(&NoteOffEvent::new(offset, note, level)),
                _ => {}
            }
            let mut express = |to: Pckn, expression: Expression| {
                if room == 0 {
                    return;
                }
                room -= 1;
                let (kind, value) = match expression {
                    Expression::Tuning(v) => (NoteExpressionType::Tuning, v),
                    Expression::Pressure(v) => (NoteExpressionType::Pressure, v),
                    Expression::Brightness(v) => (NoteExpressionType::Brightness, v),
                };
                events.push(&NoteExpressionEvent::new(offset, to, kind, value));
            };
            if status & 0xF0 == POLY_PRESSURE {
                express(note, Expression::Pressure(level));
            }
            self.expression.read(bytes, |c, e| {
                express(Pckn::new(0u16, c, Match::All, Match::All), e)
            });
            if starts_note(bytes) {
                self.expression.at_note_on(channel, |e| express(note, e));
            }
        }
    }
}

/// Audio flows through the plugin's main (index 0) input/output ports and each
/// extra input port after it (its sidechains). The block handed to `process` is
/// interleaved at `max(in, out) + sum(aux)` wide: the main channels first (the
/// plugin reads its input width and writes its output width), then each extra
/// input's in port order. An extra port nothing feeds gets silence,
/// because a missing port buffer makes the plugin read a null pointer and crash.
pub struct PluginNode {
    processor: StartedPluginAudioProcessor<SplitwaveHost>,
    in_ports: AudioPorts,
    out_ports: AudioPorts,
    in_bufs: Vec<Vec<Vec<f32>>>,
    /// The input port carrying the main signal, when the plugin has one.
    main_in: Option<usize>,
    /// The input ports that are not main, in port order: the sidechains.
    aux_ports: Vec<usize>,
    out_bufs: Vec<Vec<Vec<f32>>>,
    /// The output port carrying the main signal, when the plugin has one.
    main_out: Option<usize>,
    steady: u64,
    max_frames: usize,
    // UI parameter writes drained into `events` and fed to `process` each block.
    params: Arc<ParamRing>,
    // Per-node read position into the shared broadcast ring; every stereo pair
    // of a wide plugin reads the same writes through its own cursor.
    param_cursor: usize,
    events: EventBuffer,
    /// `None` for a plugin without a note input.
    notes: Option<NoteWriter>,
    midi: Option<MidiReader>,
    // Cleared on drop so the host's main thread can reclaim the matching
    // main-thread instance once its processor is gone from the DAG.
    alive: Arc<AtomicBool>,
    /// Channels the plugin reads on its main input, and writes on its main
    /// output. They differ for a plugin that widens or narrows the signal.
    in_ch: usize,
    out_ch: usize,
    /// Channels of each sidechain port, in `aux_ports` order, laid out after the
    /// main ones in every block.
    aux: Vec<usize>,
    aux_total: usize,
    /// Reported by the plugin at activation. The DAG pads shorter parallel
    /// paths by it, so a wrong value here is an audible phase error rather
    /// than a missing feature.
    latency: usize,
}

impl Drop for PluginNode {
    fn drop(&mut self) {
        self.alive.store(false, Ordering::Release);
    }
}

fn main_in_channels(inputs: &[PortBus]) -> usize {
    inputs
        .iter()
        .find(|b| b.main)
        .map_or(0, |b| b.channels as usize)
}

fn alloc(port_channels: &[u32], max_frames: usize) -> Vec<Vec<Vec<f32>>> {
    port_channels
        .iter()
        .map(|&ch| vec![vec![0.0; max_frames]; ch.max(1) as usize])
        .collect()
}

impl PluginNode {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        processor: StartedPluginAudioProcessor<SplitwaveHost>,
        inputs: &[PortBus],
        outputs: &[PortBus],
        max_frames: usize,
        params: Arc<ParamRing>,
        alive: Arc<AtomicBool>,
        latency: usize,
        notes: Option<NoteInput>,
    ) -> Self {
        let input_channels: Vec<u32> = inputs.iter().map(|b| b.channels).collect();
        let output_channels: Vec<u32> = outputs.iter().map(|b| b.channels).collect();
        let main_out = outputs.iter().position(|b| b.main);
        let in_ch = main_in_channels(inputs);
        let out_ch = main_out.map_or(0, |i| outputs[i].channels as usize);
        let main_in = inputs.iter().position(|b| b.main);
        let aux_ports: Vec<usize> = (0..inputs.len()).filter(|&i| !inputs[i].main).collect();
        let aux: Vec<usize> = aux_ports
            .iter()
            .map(|&i| inputs[i].channels as usize)
            .collect();
        let aux_total = aux.iter().sum();
        let param_cursor = params.reader();
        Self {
            processor,
            in_ports: AudioPorts::with_capacity(
                input_channels.iter().map(|c| *c as usize).sum(),
                input_channels.len(),
            ),
            out_ports: AudioPorts::with_capacity(
                output_channels.iter().map(|c| *c as usize).sum(),
                output_channels.len(),
            ),
            in_bufs: alloc(&input_channels, max_frames),
            main_in,
            aux_ports,
            out_bufs: alloc(&output_channels, max_frames),
            main_out,
            steady: 0,
            max_frames,
            params,
            param_cursor,
            events: EventBuffer::with_capacity(
                MAX_PARAM_CHANGES_PER_BLOCK + MAX_MIDI_PER_BLOCK + MAX_EXPRESSIONS_PER_BLOCK,
            ),
            notes: notes.map(|input| NoteWriter {
                input,
                expression: ExpressionTracker::default(),
            }),
            midi: None,
            alive,
            in_ch,
            out_ch,
            aux,
            aux_total,
            latency,
        }
    }
}

impl Effect for PluginNode {
    fn process(&mut self, samples: &mut [f32], frames: usize) {
        let (in_ch, out_ch) = (self.in_ch, self.out_ch);
        let width = in_ch.max(out_ch);
        let stride = width + self.aux_total;
        if frames == 0 || frames > self.max_frames || samples.len() < frames * stride {
            return;
        }
        let Self {
            processor,
            in_ports,
            out_ports,
            in_bufs,
            out_bufs,
            steady,
            params,
            param_cursor,
            events,
            notes,
            midi,
            ..
        } = self;

        // Drain UI parameter writes into events fed to the plugin this block.
        // Global target (all ports/channels/keys), null cookie: the plugin
        // resolves the parameter by its stable id.
        events.clear();
        let mut drained = 0;
        while drained < MAX_PARAM_CHANGES_PER_BLOCK {
            let Some((id, value)) = params.read(param_cursor) else {
                break;
            };
            if let Some(param_id) = ClapId::from_raw(id) {
                events.push(&ParamValueEvent::new(
                    0,
                    param_id,
                    Pckn::match_all(),
                    value,
                    Cookie::empty(),
                ));
            }
            drained += 1;
        }
        // After the parameters: those fall on frame 0, and events must be in order.
        if let (Some(notes), Some(midi)) = (notes, midi) {
            notes.write(events, midi.block(frames));
        }

        // Main input port; silence stays in every other port, and in any channel
        // the plugin declares beyond what the pipeline carries.
        if let Some(main) = self.main_in.and_then(|i| in_bufs.get_mut(i)) {
            for (c, channel) in main.iter_mut().take(in_ch).enumerate() {
                for i in 0..frames {
                    channel[i] = samples[i * stride + c];
                }
            }
        }
        // The extra input ports, each after the one before it.
        let mut offset = width;
        for (bus, &channels) in self.aux.iter().enumerate() {
            if let Some(side) = in_bufs.get_mut(self.aux_ports[bus]) {
                for (c, channel) in side.iter_mut().take(channels).enumerate() {
                    for i in 0..frames {
                        channel[i] = samples[i * stride + offset + c];
                    }
                }
            }
            offset += channels;
        }

        let inputs = in_ports.with_input_buffers(in_bufs.iter_mut().map(|port| AudioPortBuffer {
            latency: 0,
            channels: AudioPortBufferType::f32_input_only(port.iter_mut().map(|ch| InputChannel {
                buffer: &mut ch[..frames],
                is_constant: false,
            })),
        }));
        let mut outputs =
            out_ports.with_output_buffers(out_bufs.iter_mut().map(|port| AudioPortBuffer {
                latency: 0,
                channels: AudioPortBufferType::f32_output_only(
                    port.iter_mut().map(|ch| &mut ch[..frames]),
                ),
            }));

        let processed = processor
            .process(
                &inputs,
                &mut outputs,
                &events.as_input(),
                &mut OutputEvents::void(),
                Some(*steady),
                None,
            )
            .is_ok();
        drop(inputs);
        drop(outputs);

        if processed {
            if let Some(main) = self.main_out.and_then(|i| out_bufs.get(i)) {
                for (c, src) in main.iter().take(out_ch).enumerate() {
                    for i in 0..frames {
                        samples[i * stride + c] = src[i];
                    }
                }
            }
        }
        *steady += frames as u64;
    }

    fn latency_frames(&self) -> usize {
        self.latency
    }
}

impl PluginNode {
    pub fn in_channels(&self) -> usize {
        self.in_ch
    }

    pub fn out_channels(&self) -> usize {
        self.out_ch
    }

    pub fn listen_midi(&mut self, reader: MidiReader) {
        self.midi = self.notes.is_some().then_some(reader);
    }

    pub fn aux_buses(&self) -> &[usize] {
        &self.aux
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clack_host::events::spaces::CoreEventSpace;

    fn write(input: NoteInput, block: &[MidiEventBytes]) -> Vec<String> {
        let mut events = EventBuffer::with_capacity(1024);
        let mut writer = NoteWriter {
            input,
            expression: ExpressionTracker::default(),
        };
        let block: Vec<BlockEvent> = block
            .iter()
            .map(|&bytes| BlockEvent { offset: 3, bytes })
            .collect();
        crate::audio::rt_guard::assert_no_alloc("clap notes", || {
            writer.write(&mut events, &block);
        });
        events
            .iter()
            .map(|e| match e.as_core_event() {
                Some(CoreEventSpace::NoteOn(_)) => "on".to_string(),
                Some(CoreEventSpace::NoteOff(_)) => "off".to_string(),
                Some(CoreEventSpace::Midi(_)) => "midi".to_string(),
                Some(CoreEventSpace::NoteExpression(x)) => format!(
                    "{:?} {:.1} key {}",
                    x.expression_type().unwrap(),
                    x.value(),
                    x.pckn().raw_key()
                ),
                other => format!("{other:?}"),
            })
            .collect()
    }

    type MidiEventBytes = crate::audio::midi::MidiBytes;

    #[test]
    fn a_plugin_without_raw_midi_gets_bend_and_pressure_as_expressions() {
        let played = [
            [0xE0, 0, 0],
            [0x90, 60, 100],
            [0xD0, 127, 0],
            [0xA0, 60, 0],
            [0xB0, 64, 127],
            [0x80, 60, 0],
        ];
        assert_eq!(
            write(NoteInput::Clap, &played),
            [
                "Tuning -2.0 key -1",
                "on",
                "Tuning -2.0 key 60",
                "Pressure 1.0 key -1",
                "Pressure 0.0 key 60",
                "off"
            ]
        );
        assert_eq!(write(NoteInput::Midi, &played), ["midi"; 6]);
    }

    #[test]
    fn a_flood_of_bends_leaves_room_for_the_notes() {
        let mut block = crate::audio::midi::mpe_configuration(true).to_vec();
        block.extend([[0xE0, 0, 0]; 200]);
        block.push([0x91, 60, 100]);
        let out = write(NoteInput::Clap, &block);
        assert_eq!(out.len(), MAX_EXPRESSIONS_PER_BLOCK + 1);
        assert_eq!(out.last().unwrap(), "on");
    }
}
