# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [2.0.0-beta.3] - 2026-11-29

### Added

- **Tray panel** - run, stop and switch pipelines from the menu bar (macOS) or system tray (Windows). The icon shows a dot while a pipeline runs and a warning when a device, app or file it needs is missing. Closing the window keeps Splitwave in the tray; turn it off with Keep running in the tray in Settings by @Horuse in (#88).
- **Pipeline icons** - give a pipeline any Fluent icon from a searchable picker. It shows in the pipeline list, the editor and the tray panel by @Horuse in (#88).

### Changed

- Opening Splitwave a second time brings up the running window instead of a second copy by @Horuse in (#88).
- Run in the editor becomes Stop & Run when another pipeline is playing by @Horuse in (#88).

### Fixed

- Fixed a memory leak from animated numbers and transitions on macOS by @Horuse in (#87).
- Fixed edits to one pipeline reaching another pipeline that was running by @Horuse in (#88).

## [2.0.0-beta.2] - 2026-11-24

### Added

- **Plugin sidechains** - VST3, Audio Unit and CLAP plugins with a sidechain input get a `sidechain` socket on the node for each one they declare, and unused inputs stay off. The node reads the plugin's own ports when it is picked by @Horuse in (#85).
- **Copy per channel group** - a cable wider than the plugin is first offered to the plugin whole; if it refuses, one copy runs per group of channels and the node shows how many (`x3`). With copies off, the channels past the plugin's width pass through untouched and are marked on the node by @Horuse in (#85).
- **Save settings** - a plugin's settings are kept in the project when a knob moves, a value changes in its window, or the window closes, and come back after the pipeline stops or the project reopens. The switch is on the node by @Horuse in (#85).
- **Plugin knobs and presets** - pin parameters as knobs on the node, save presets per plugin, and collapse the parameter list by @Horuse in (#84).
- **Control signals and conditions** - dashed cables and diamond sockets carry on/off signals. New nodes: Key Input (keyboard and MIDI), Toggle, Select, Level Trigger, Cycle, Timer, If, Switch and Logic. Mute and the audio file transport buttons take control inputs by @Horuse in (#77, #83).
- **Wiki** - guides for getting started, canvas and nodes with live pipeline diagrams, and a Copy page button by @Horuse in (#84).
- **What's new** - announcements with unread dots, and a changelog page built from GitHub releases by @Horuse in (#84).
- **Editor** - run time, latency and Run/Stop on the canvas, a box select button, node search in the side panel and a collapsed summary row for big nodes by @Horuse in (#84).

### Changed

- **Redesigned app** - sidebar navigation, card lists for pipelines and virtual devices, redesigned nodes and settings, and light and dark themes on a shared component set by @Horuse in (#84).
- The plugin sets the node's width from its own ports; the host no longer forces the cable's width on it or falls back to stereo copies by @Horuse in (#85).
- Cables and handles are typed by signal (`audio:` and `control:`). Saved pipelines are migrated to format 3 when opened, and a Mute's global shortcut becomes a Key Input node wired into its `open` input by @Horuse in (#77).
- The project is a Bun workspace: the app moved to `apps/desktop`, with shared `ui`, `nodes` and `wiki` packages and a separate landing by @Horuse in (#84).
- Upgraded Tauri to 2.12.5 and tao to 0.37.3, and the front end to SvelteKit 3, Vite 8, mdsvex 1 and xyflow 2 by @Horuse in (#84).

### Fixed

- Fixed the plugin window button staying on "open" after the plugin was rebuilt, so the next click did nothing by @Horuse in (#85).
- Fixed a plugin that fails to load being tried again on every stereo pair, and one that will not load slowing down every graph edit by @Horuse in (#85).
- Fixed a sidechain reaching only the first copy of a plugin and edits in a plugin's window reaching only the first copy by @Horuse in (#85).
- Fixed the Noise Gate state label: Open, Hold, Release and Closed now follow what the gate is doing by @Horuse in (#84).
- Fixed every node going blurry when zoomed while a Waveform or Spectrum was on the canvas by @Horuse in (#84).
- Fixed the plugin list popover drawing under node sockets by @Horuse in (#85).

## [2.0.0-beta.1] - 2026-11-01

### Added

- **Low-latency engine** - speakers render the graph in the device callback at the configured buffer size (32 to 2048 frames), so latency follows the buffer setting instead of a fixed internal ring by @Horuse in (#59).
- **Buffer size setting** with a round-trip latency readout and a working-block badge by @Horuse in (#59).
- **Adaptive buffering** - each live queue is sized from measured jitter; silence from a quiet source no longer deepens any buffer by @Horuse in (#59).

### Changed

- Inputs on a different clock than the speaker are absorbed by a drift-steered resampler instead of splices by @Horuse in (#59).
- Graph edits apply immediately and keep unchanged nodes running; a swap that changes what is heard fades out and in instead of stepping by @Horuse in (#59).
- Network streams send one engine block per packet (Opus from 2.5 ms) and the receive buffer is sized from the link, with no 20 ms floor or 60 ms start by @Horuse in (#59).
- WebRTC send graphs run at 48 kHz; joining gives up on a silent signaling server by @Horuse in (#59).
- Gain and mute ramps, fades and splices are set in time rather than blocks; delay time glides like tape; spectrum keeps the same resolution at any sample rate by @Horuse in (#59).
- Mono sources fill both sides of a stereo pair, so linked detectors hear them at their own level by @Horuse in (#59).
- macOS virtual driver updated to version 6: ring sized in time, stale reads refused by @Horuse in (#59).

### Fixed

- Fixed audio dropouts caused by allocations on the audio thread (input staging, network receive, LUFS history, noise suppressor) by @Horuse in (#59).
- Fixed a stalled speaker keeping piled-up input as permanent latency after a device overload by @Horuse in (#59).
- Fixed file seeks briefly playing the old position; seeks are now sample-accurate and the playhead shows what is heard by @Horuse in (#59).
- Fixed the monitor graph running at a fraction of real time and starving speakers fed by the same file by @Horuse in (#59).
- Fixed device xruns ending a stream (cpal 0.18.2) by @Horuse in (#59).
- Fixed slow plugin loads not being waited for by @Horuse in (#59).

## [1.5.0] - 2026-11-01

### Added

- **Crash diagnostics** - the session log is kept on disk and its redacted tail is attached to crash reports; main-thread hangs are detected and reported as "Not responding" by @Horuse in (#70).

### Changed

- Spectrum FFT now runs in Rust and bars render via canvas, cutting main-thread and IPC load by @a-32x in (#62).

### Fixed

- Fixed the window freezing on Windows when opening or starting a pipeline: device and volume commands now run off the main thread by @Horuse in (#71).

## [1.4.1] - 2026-10-20

### Fixed

- **Linux plugin editors** - VST3 and CLAP editors now open on native Wayland and X11 sessions in their own X11 windows, at the display's HiDPI scale, while the rest of the app stays native Wayland by @Horuse in (#66). Thanks to @ushiocheng for the help in (#61).
- Fixed the pipeline editor hanging for minutes with several plugin nodes: plugins are now scanned once and cached on disk, and only new or changed bundles are rescanned by @Horuse in (#65).
- Crash reports now carry diagnostic info into the GitHub issue form by @Horuse.

## [1.4.0] - 2026-09-27

### Added

- **UI scale control** - adjust the interface scale in Settings; the value persists across launches by @Horuse in (#55).

### Fixed

- Fixed VST3 stepped parameters jumping by a full range instead of one step by stepping them by 1/stepCount by @Horuse in (#56).
- Fixed a Linux crash (SIGABRT) when setting device volume to 0% by @Horuse in (#54).

## [1.3.0] - 2026-09-20

### Added

- **Remotely managed announcements** - banner and modal presentation targeted by app version, release channel, platform, architecture, and expiry date by @Horuse in (#46).
- **Dynamic capture sample rates** - Windows WASAPI App Audio loopback initializes directly at the configured pipeline sample rate, eliminating redundant internal resampling by @Horuse in (#50).
- **Resampling status tooltips** - input and output nodes display active sample rate conversion indicators when hardware rates differ from the pipeline sample rate by @Horuse in (#50).
- Bit-transparent audio passthrough unit test suite in Rust verifying bit-exact sample passthrough by @Horuse in (#50).

### Fixed

- **Bit-transparent audio passthrough** - bypassed input and output resamplers when native device and pipeline sample rates match, preventing resampling overhead and preserving audio quality bit-for-bit by @Horuse in (#50).
- **Reactive audio format tracking** - hardware sample rate, channel count, and sample format on Microphone, App Audio, System Audio, and Speaker nodes update reactively without requiring reloads by @Horuse in (#50).
- Fixed in-app updater throwing invalid resource ID when installing updates by registering update handles into webview resource tables by @Horuse in (#46).
- Fixed version display falling back to "v?" in updater banner and about modal by making cached app info reactive by @Horuse in (#46).
- Prevented closed plugin editor windows from reopening during pipeline reconcile when connecting or disconnecting edges by @Horuse in (#46).
- Fixed Waveform monitors showing phantom channels when disconnected and kept their node size, resize controls, and channel layout synchronized by @Horuse in (#46).
- Kept the live buffer-limit notice exclusive to the waveform embedded in File Recording by @Horuse in (#46).
- Disabled browser context menu and web inspector on right-click across all platforms by @Horuse in (#46).

## [1.2.0] - 2026-09-11

### Added

- **Configurable pipeline sample rate** - select the pipeline processing sample rate in Settings (presets from 44.1 kHz to 192 kHz, or custom step) and configure sample rates per virtual device. When device and pipeline rates match, audio passes through bit-transparently without resampling, with a subtle indicator in the header by @Horuse in (#39).
- **Overhauled Waveform scope** - redesigned high-performance canvas oscilloscope with deterministic time-normalized zoom, smooth live recording tail, multi-lane view, buffer boundary marker, and disk-backed peak navigation for WAV and AIFF files by @Horuse in (#31).
- **File recording append mode & rate controls** - WAV and AIFF recordings can now append to existing files or prompt before overwrite. Recording formats auto-fit supported sample rates and bit depths, with customizable sample rate selection by @Horuse in (#31).
- **Managed VB-CABLE virtual microphone on Windows** - install, verify, and configure the virtual microphone directly from Splitwave without manual driver management by @DeadMorose777 in (#26).
- **Device auto-reconnect** - disconnecting an active audio interface or Bluetooth headset no longer fails the pipeline; streams pause cleanly and resume automatically once the device is plugged back by @Horuse in (#38).
- **Safe mode** - if the engine encounters an unexpected crash, Splitwave restarts in safe mode with an alert banner and pauses pipeline auto-activation so you can safely inspect and edit the graph.
- **Beta updates channel** - opt into pre-release and beta builds directly from Settings, with a pre-release indicator badge in the header.
- **Opus audio file decoding** - Audio File node supports decoding Opus files via Symphonia libopus by @Horuse in (#31).

### Changed

- Network audio nodes (Net Sender and Net Receiver) use a leaner v2 wire protocol with dynamic format detection and configurable sample rates by @Horuse in (#39).
- Audio node specifications use unified styling and a reusable numeric stepper across controls by @Horuse in (#31, #39).
- Real-time speaker pacing and prefill budgets are bounded across all platforms to prevent drift and latency creep by @Horuse in (#41).

### Fixed

- Linux PipeWire format negotiation queries native device parameters and tracks negotiated rates accurately, resolving virtual monitor capture issues and reducing idle meter CPU overhead by @Horuse in (#41).
- Plugin hosting: resolved VST3 and Audio Unit editor lifecycle deadlocks on reopen, enforced proper UI thread affinity, and enabled flexible window resizing by @Horuse in (#37).
- Audio File playback: fixed unexpected EOF errors on truncated WAV files, fixed MP3 decoding on files with broken Xing headers, and stabilized loop synchronization by @Horuse in (#31).
- Leaked event listeners in node flow were removed on unmount, preventing stale nodes from waking up after graph edits by @Horuse in (#31).

## [1.1.0] - 2026-08-17

### Added

- **Persistent pipeline activation** - the pipeline that was running when the app closed is remembered and starts again on launch. App Audio and Audio File sources that are not available yet are left out and reconnect automatically once they appear (#21).
- **Device volume in dB** - the hardware volume sliders on input and output nodes show their attenuation in decibels and follow changes made outside the app through native OS listeners on every platform (#20).
- **Native audio on Linux** - device volume is driven through libpulse and virtual devices through the PipeWire library instead of shelling out to `wpctl`, `pactl` and `pw-cli` (#23).
- **End-to-end latency badge in the header** - combines the input backlog, the graph's delay compensation and the adaptive output buffer into one live readout.
- **System theme** - the header theme toggle now cycles light, dark and system.

### Changed

- Recording is paced by the wall clock, so file sources that decode faster than real time no longer over-run the encoder.
- Speaker ring fill adapts to the device's own buffer size, running at that latency instead of underrunning on large-buffer (PipeWire) setups.

### Fixed

- Update checks work in sandboxed AppImage builds on Linux (bundled CA roots), and a missing build for the current OS/arch shows a friendly note instead of an error.
- Activating a pipeline from the list prompts for a missing recording file instead of failing.
- Pipeline name input sizes itself to its content and is capped at 64 characters.
- Virtual device page marks unsaved edits as dirty until applied.
- Log and snapshot lists no longer produce duplicate list keys (#18).

## [1.0.0]

### Added

- **Log viewer** - Cmd/Ctrl+Shift+L opens an in-app log window in every build, showing engine and interface logs together with level filtering, search and one-click copy.
- **Virtual device apply without root** - device changes are picked up through a watched shared config instead of requiring elevated privileges.
- **Plugin hosting** - load your own plugins as effect nodes: CLAP and VST3 on every platform, Audio Unit on macOS. The plugin's own editor opens in a native window, its parameters are editable in the node itself, and its state is saved with the pipeline. Linux editors need an X11 session (XWayland included).
- **Separate channel routing** (#12) - each channel of a device gets its own handle, so you can wire, process and mix individual channels instead of fixed stereo pairs. Existing pipelines are migrated automatically.
- **WebRTC, Net Sender and Net Receiver nodes** (#10) - stream audio between machines and into WebRTC sessions.
- **Mute hotkey** - bind any key or combination to a Mute node and toggle it system-wide, even when Splitwave is in the background. Optionally a spoken cue confirms the switch on an output device of your choice, at its own volume.
- **Spectrum analyzer** node with per-channel FFT.
- **De-esser** node with presets, and a **Declick** node for removing clicks and crackle.
- **Effect presets** - save any effect's settings and reuse them anywhere, with factory presets included.
- **Pipeline templates** - start from a ready-made graph instead of an empty canvas.
- **Settings window** - theme, canvas behaviour, history depth, update checks and preset management in one place.
- Analyzer node now reports signal metrics and delivery profiles.
- Crashes are saved and shown on the next launch instead of vanishing with the window.
- Node icons and a refreshed modal design.

### Changed

- Plugins receive the node's full channel width instead of being forced into stereo.
- Effect nodes got a visual pass.
- Device and application dropdowns rescan when opened, so a device plugged in while the app was running shows up without pressing Rescan.

### Fixed

- Cables that point at a channel a device does not have are now flagged, and edges left dangling blink with a warning on the node.
- Fan-out nodes are computed once and shared, monitoring included, instead of being processed per branch.
- Gain-reduction readouts no longer freeze, and the monitor backlog is bounded.
- Spectrum taps keep updating in monitor mode.
- Virtual devices can be applied while the engine is idle.
- Node previews render without a flow canvas open.
- macOS: the private CATap capture aggregate no longer shows up in device menus.

## [0.5.0] - 2026-06-07

### Added

- Numeric readouts on sliders are now editable.
- EQ faders snap in 0.1 dB steps for finer control.

### Fixed

- Virtual audio device no longer produces garbled audio when used as a microphone, including when several apps capture it at once (stream format mismatch).

## [0.4.0] - 2026-06-05

### Added

- Noise Suppressor exposes advanced controls: a DeepFilterNet post-filter toggle and adjustable processing thresholds.
- New app icons and refreshed branding.

### Fixed

- Audio file playback no longer drops audio under bursty load - file sources keep their backlog instead of being trimmed.
- "Reveal in folder" works for recordings, and transport buttons have tooltips.
- Level meter readout settles at the dB floor on silence instead of drifting to -inf.
- "Check for Updates" reports the actual failure cause instead of a bare "builder error", with a one-click button to copy it.

## [0.3.0] - 2026-06-03

### Added

- Full Linux support (#2) and Windows support (#4), both experimental.
- Noise Suppressor node for speech denoising, powered by DeepFilterNet3.

### Fixed

- Errors show as toast notifications instead of in the header.
- Lower and more stable microphone latency.
- Correct output device selection for Bluetooth headsets with identical names.

## [0.2.0] - 2026-05-20

### Added

- Multi-format audio file decoding - the Audio File node plays more than WAV.
- Audio File transport controls: pause, stop and skip.
- Input volume control for App Audio, System Audio and Audio File.
- Separate Monitor category - meter nodes that work without an output connection.

### Fixed

- Speaker: more reliable device selection, by always enumerating devices.
- Speaker: the output stream recovers when the system default device switches.
- Updater: the up-to-date modal shows only on a manual menu check.
- Virtual device: `devices.plist` is set to 644 so `_coreaudiod` can read it.

## [0.1.1] - 2026-05-18

### Added

- macOS Intel (x86_64) support alongside Apple Silicon.

### Fixed

- Crash when stopping audio capture.
- Audio recording stability issues.

## [0.1.0] - 2026-05-18

Initial release.

### Added

- Inputs: microphone, system audio capture, per-app audio capture, audio file playback with loop and auto-stop.
- Outputs: speaker, and file recording in WAV, FLAC, AIFF, Opus, MP3 and AAC.
- Effects: Gain, Mute, Channel Balance, 10-band graphic EQ, Compressor, Limiter, Noise Gate, Saturator, Delay, Reverb, Level Meter, LUFS Meter, Waveform.
- Node graph routing with hot reconcile: edit the graph while the pipeline runs without interrupting streams.
- Undo/redo, node copy/paste, pipeline snapshot history, auto-update and the virtual audio driver.

[1.4.0]: https://github.com/Horuse/Splitwave/compare/v1.3.0...v1.4.0
[1.3.0]: https://github.com/Horuse/Splitwave/compare/v1.2.0...v1.3.0
[1.2.0]: https://github.com/Horuse/Splitwave/compare/v1.1.0...v1.2.0
[1.1.0]: https://github.com/Horuse/Splitwave/compare/v1.0.0...v1.1.0
[1.0.0]: https://github.com/Horuse/Splitwave/compare/v0.5.0...v1.0.0
[0.5.0]: https://github.com/Horuse/Splitwave/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/Horuse/Splitwave/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/Horuse/Splitwave/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/Horuse/Splitwave/compare/v0.1.1...v0.2.0
[0.1.1]: https://github.com/Horuse/Splitwave/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/Horuse/Splitwave/releases/tag/v0.1.0
