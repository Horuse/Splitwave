# CONCEPT.md

Pro-audio routing. Tauri 2 + SvelteKit 5 (runes) frontend with a node graph, Rust engine (cpal + rtrb + rubato + hound), CoreAudio HAL and Swift ScreenCaptureKit bridge on macOS.

## Sections

- [RT audio path](#rt-audio-path)
- [DspWorker pacing](#dspworker-pacing)
- [Effects](#effects)
- [Layout](#layout)
- [Frontend](#frontend)
- [Rust quirks](#rust-quirks)
- [Platforms](#platforms)

## RT audio path

Inside cpal / SCK callbacks and `DspWorker::run`:

- Allocations (growing `Vec::push`, `String::from`, `Box::new`)
- Locks (`Mutex::lock`; `try_lock` only if a miss is acceptable)
- Syscalls (I/O, logging, IPC)
- Non-deterministic latency ops

One exception: waking a sleeping helper thread with `Thread::unpark` (an offload worker after its input was pushed, a network send thread after a block went into its rings; `audio/wake.rs`). It never blocks; when the thread is awake it is a single atomic swap, and otherwise one futex, `dispatch_semaphore_signal` or `WakeByAddressSingle` wake. Polling with `sleep` instead costs the worker up to a poll period of its deadline.

Shared RT↔UI state: `Arc<AtomicU32>` (f32-as-bits, `Ordering::Relaxed`). See `MeterHandle` / `EffectControl` in `audio/effects.rs`.

Ring buffers: `rtrb` SPSC. Use `bulk_pop` / `bulk_push`, never per-sample loops.

Resampling uses two explicit policies:

- Fixed stream rates, such as pipeline → speaker, use `FftFixedIn`. It is the high-throughput synchronous converter and can skip trailing physical channels that have never carried a route.
- A rate that follows an independent or drifting clock uses `SincFixedIn` or `SincFixedOut`, including ratio adjustment where the receiver owns pacing.

Dev builds require:

    [profile.dev.package.rubato]   opt-level = 3
    [profile.dev.package.realfft]  opt-level = 3
    [profile.dev.package.rustfft]  opt-level = 3

Without these, one chunk takes ~16 ms and the worker stalls.

## DspWorker pacing

- Speakers render inside the device callback (`pipeline/output/render.rs`): the device is the clock, one engine block per callback, no output ring. The engine block is the user's buffer setting (32-2048 frames); the device IO buffer is requested at the same size. The graph reaches the callback through an SPSC handoff and is handed back on teardown, so it never drops on the audio thread.
- `Clock` paces the timer workers: monitoring and recording at `TIMER_BLOCK_FRAMES`, a wire sender at the engine block, since its latency is heard at the far end. Sleeps to a per-block deadline; a missed deadline produces silence, never a rate error. Recording must follow the wall clock, not the source: a file source decodes faster than real time and would otherwise over-run the encoder.
- Live sources hold their queue at a measured headroom (`pipeline/cushion.rs`), sized by `audio/adaptive_depth.rs`, which also sizes the network jitter buffer. A source on another clock reads through an asynchronous resampler (`pipeline/asrc.rs`) whose ratio a slow PI loop steers (`audio/drift_loop.rs`, zita-a2j style, 0.05 Hz, at most 1000 ppm), fed the queue plus what the producer has made but not yet written (`input_bridge::WriteClock`, lowpassed by `ArrivalClock`): drift is absorbed by the ratio, never by splices. The network receiver (`stream_recv.rs`) runs the same loop against its packets' write timing, holding the fill right after a packet at its start level. A source on the speaker's own clock (a process tap on the default output, a mic on the same device or clock domain) reads straight. Either way the queue is spliced only once, when the start depth guessed before measuring is corrected (the loop holds still meanwhile), and after running dry it is realigned only under the silence already played, with fades at every stop and start. Running dry deepens a queue only by audio that later arrives late (`OutageJudge`), and only when that happens again within a minute; a source that goes quiet (paused app, DTX sender) never does. Capture buffers (mic, tap aggregate) are requested at the engine block.
- An edit rebuilds only what it changed. A node whose build inputs are unchanged (same id, structural spec, width, rate, block) is built as an empty placeholder, and when the new graph swaps in on the running worker it takes over the old node's live state (`OutputGraph::adopt_from`): a source its ring, queue and resamplers, with the bridge feeding that ring kept; an effect its instances, controls and handles; an edge its delay line when the delay is unchanged. Only a graph that is not swapped in place is built from scratch.
- Nothing steps the output: a speaker fades in over 10 ms when it starts and out over 10 ms before it retires. A swap whose heard part is unchanged (every node reaching the output carried over, fed by the same edges at the same delays; `OutputGraph::plays_like`) goes in at once; any other fades the running graph out over 10 ms, swaps, carrying over what it can, and fades the new one in (`worker.rs`).
- An effect that cannot answer within the engine block (offloaded plugins, the noise suppressor) runs on an offload thread (`effects/offload.rs`). One that can only step in whole blocks of its own (a model hop) names that block, and the offload gathers exactly those before calling it; the effect never pads or buffers for it itself. The offload's pad is the least that never starves at the worst alignment of those blocks against the engine's, plus a 5 ms turnaround. The effect declares only its own latency (a model's algorithmic delay, a resampler's queues), the offload adds its pad, PDC aligns against the sum, and the node shows it.
- Stall: per-source `last_pop_at`; >150 ms silence: zero-fill and proceed.
- RT promotion happens after speaker startup prefill. Every overdue Linux tick performs a real blocking sleep before more DSP work; an unbounded catch-up loop is forbidden even when the ring can absorb it.

## Effects

- `RuntimeEffect` enum dispatch, no `Box<dyn>` — LLVM inlines per variant.
- Params: `Arc<AtomicU32>` cells shared with `EffectControl`. UI writes; RT reads next block.
- Live updates: `update_effect(node_id, data)` Tauri command → `EffectControl::apply_update(&Value)`.
- Only `LevelMeter` publishes telemetry back (peak/RMS atomics, tick thread).

## MIDI to plugins

Notes never pass through the UI or the control layer. `midi.rs` hands raw messages to `audio/midi/router.rs`, which copies each into the queue of every plugin a `midi:` cable leads to; the plugin's RT node reads its queue once per block (`MidiReader`) and gets each event's frame offset from its arrival time.

- A MIDI cable is not part of the audio graph: `set_routes` applies it, and nothing is rebuilt.
- The router tracks held notes per cable and device. A removed cable or a lost device ends them, unless another cable still holds the same note.
- A plugin with no main input but a main output is an instrument and counts as a source in `GraphSpec::validate`.
- CLAP gets raw MIDI where its note port takes it, else CLAP notes. VST3 gets note events, and controllers as the parameters its `IMidiMapping` names. AU gets `MusicDeviceMIDIEvent`.
- `midi/expression.rs` turns bend, pressure and slide into per-note values for a plugin that takes no raw MIDI: CLAP note expressions, and VST3 note expressions where `IMidiMapping` names no parameter.
- MPE is a switch on MIDI Input. The reader sends each plugin instance the MPE Configuration Message before its first event, because the keyboard sent its own long before the plugin loaded.
- A VST3 plugin may reassign its controllers while it runs (`kMidiCCAssignmentChanged`): the main thread rewrites the shared `MidiMap`, the RT node reads it.

## Control layer

Key Input, Toggle, Cycle, Timer, Logic, Level Trigger, the triggers of If / Switch / Select, a Mute's `open` and the Audio File buttons run in `audio/control/`, only while a pipeline runs. The editor may be closed.

- `eval.rs` is the logic alone: events and a clock in, changed signals and actions out. `runtime.rs` is its thread, an ordinary one, never RT. It must not wait for the engine thread, which waits for it on every graph.
- A signal is a level from 0 to 1, high from 0.5. Several cables into one input take the highest.
- The engine owns `on`, `step`, `selected`, `muted` and `loopEnabled` while running. Each change it makes bumps a revision sent with `control://state`; a graph from the UI carries the last revision the UI had seen (`controlRevision`). Equal: the graph's values are the user's edits and apply. Older: the graph is late, the engine keeps its values and sends them again.
- `modules/control/bridge.svelte.ts` writes those changes into the open editor, or into storage when the pipeline is not open.
- `keys/` watches the keyboard without taking keys from other apps: an event tap on macOS (Input Monitoring), a low-level hook on Windows, evdev on Linux (`input` group). The "Take over shortcut keys" setting registers global shortcuts instead, which needs no permission but swallows the key.
- Pages without an engine run `packages/nodes/src/engine/control_sim.ts`. It and `eval.rs` answer to `packages/nodes/fixtures/control.json`.

## Layout

    apps/desktop/src/lib/modules/
      audio/     methods.ts, stores.svelte.ts, types.ts, ui/
      flow/      ui/ (xyflow nodes; node.svelte wrapper, editor, sidebar)
      form/      ui/ (combobox.svelte etc.)
      pipeline/  methods.ts, stores.svelte.ts, types.ts
      theme/     stores.ts

Each module's `index.ts` is a barrel. Module-internal files are underscore-prefixed (`_slider.svelte`).

## Frontend

- Svelte 5 runes only. No `export let`, no stores in component scope.
- xyflow nodes wrap with `Wrapper` from `flow/ui/node.svelte` (`accent`, `hasInput`, `hasOutput`).
- Interactive elements inside nodes: `nodrag nopan` (+ `nowheel` if scrollable).
- Numeric readouts: `font-mono tabular-nums`.
- IDs: `@paralleldrive/cuid2`. Not nanoid, not uuid.
- Never serialise `-Infinity` / `NaN` over Tauri — `serde_json` emits `null`, which fails `isFinite()`. Use a sentinel (e.g. `-120` dB floor) or send amplitude.

## Rust quirks

- `audio/macos_hal.rs` — custom CoreAudio FFI. `cpal`'s `supported_*_configs` hides non-default routes; `default_*_config` errors on inactive routes.
- `audio/sck_capture.rs` — FFI to a Swift static lib in `native/`, built via direct `swiftc` in `build.rs`. Do not add the `screencapturekit` crate — its `swift build` fails on host CLT due to a `PackageDescription` dylib ABI mismatch.
- `audio/permission.rs` — `CGPreflightScreenCaptureAccess` (non-prompting).
- `audio/recorder.rs` — `hound`, f32 stereo PCM, periodic flush.

## Platforms

Three real backends: CoreAudio + ScreenCaptureKit (macOS), PipeWire (Linux), WASAPI (Windows). `device/`, `capture/`, `volume/`, `virtual_device/`, `pipeline/input/`, `pipeline/output/` each carry one file per OS — a change in one usually needs the other two.

A backend that cannot support the feature returns an error; it does not substitute a different rate, device, or format.

### Linux: PipeWire and RTKit

- PipeWire process callbacks and promoted DSP workers are RT code. They may touch only preallocated buffers, SPSC rings and relaxed atomics.
- `audio_thread_priority` obtains real-time scheduling through RTKit. Its frame argument is the maximum uninterrupted render quantum, not a latency target. Pass the actual known block size; pass `0` when PipeWire owns an unknown callback quantum.
- Linux `RLIMIT_RTTIME` measures CPU time spent under real-time scheduling without a blocking syscall. Crossing the soft limit sends `SIGXCPU`; crossing the hard limit sends `SIGKILL`. Preemption and `sched_yield` do not reset it. Startup prefill runs before promotion, and deadline catch-up must block between blocks. Never raise or disable the OS limit to hide an overload.
- An offload worker runs promoted but parks only when its input is empty; one whose effect cannot keep up would never park, so after 20 ms of uninterrupted work it sleeps 1 ms (`effects/offload.rs`).
- A `SIGXCPU` followed by `SIGKILL` from the audio thread with `si_code=SI_KERNEL` is an RT-budget failure. A Rust panic hook and in-process crash modal cannot observe `SIGKILL`; preserve the previous-run unexpected-exit report.

### macOS: CoreAudio

- CoreAudio owns the device callback cadence. Callback code follows the common RT rules and must return within the negotiated buffer duration.
- Time-constraint scheduling and Audio Workgroups express period, computation and deadline to Darwin. A deadline miss normally appears as an overload or audio dropout; Linux `RLIMIT_RTTIME` semantics do not apply.
- Device sample-rate or channel-layout changes require rebuilding the stream. Do not retain callbacks, HAL objects or plugin UI objects past their documented owner lifetime.

### Windows: WASAPI

- WASAPI owns the render callback cadence. Use the negotiated mix/device format exactly and rebuild after endpoint invalidation or format change.
- Time-critical audio work belongs to MMCSS/Pro Audio scheduling. Do not use generic process or thread priority boosts as a substitute, and never block, allocate or perform COM/UI work in the render callback.
- COM initialization and endpoint management remain on control threads. The callback exchanges audio and status only through preallocated buffers and lock-free state.

### Capture & Sample Rate Negotiation per Platform

App Audio and System Audio capture adhere to OS-specific hardware/driver semantics:

- **macOS (CoreAudio Process Tap / ScreenCaptureKit)**:
    - Process Taps (`AudioHardwareCreateProcessTap`) tap directly into the system audio server buffer before delivery to hardware.
    - Rate is strictly dictated by the active hardware output device's nominal sample rate (configured in Audio MIDI Setup). CoreAudio taps do not provide arbitrary client-side resampling.
    - _In plain terms_: the sample rate shown in the App/System Audio UI will always equal your macOS output device's sample rate (not the pipeline setting). When Pipeline Sample Rate matches the output device, capture is bit-transparent (no resamplers active).
- **Windows (WASAPI)**:
    - _System Audio_: standard WASAPI Loopback on the default render endpoint. The sample rate matches the physical output endpoint's configured mix format (`IAudioClient::GetMixFormat`).
    - _App Audio_: process loopback via `VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`. The virtual capture endpoint accepts any target sample rate at initialization; we initialize it directly with the Pipeline sample rate.
    - _In plain terms_: App Audio runs at whatever sample rate is configured in your pipeline settings (zero internal resamplers). System Audio runs at your default Windows playback device's sample rate.
- **Linux (PipeWire)**:
    - Both App and System Audio negotiate the Pipeline sample rate directly via SPA format parameters (`spa::param::ParamType::Format`).
    - PipeWire natively delivers frames matching the requested pipeline quantum/rate without extra application-level resampling if negotiated.
    - _In plain terms_: both App Audio and System Audio sample rates will always equal whatever sample rate is configured in your pipeline settings.

### Cross-platform output contract

- The physical stream always receives its native channel width. Sample-rate conversion may stop at the highest routed channel; remaining channels are explicitly zero-filled before the device ring.
- Callback scratch storage is allocated before playback. Oversized callbacks are processed in channel-aligned chunks and never grow a `Vec` on the audio thread.
- Fixed-rate conversion, drift correction and channel mapping are separate decisions. Do not choose a resampler merely because two nominal rates differ.
