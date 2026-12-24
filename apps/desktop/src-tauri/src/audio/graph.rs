use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, SocketAddr};

use serde::Deserialize;
use ts_rs::TS;

use crate::audio::control::eval::StatePatch;
use crate::audio::control::spec::ControlSpec;
use crate::audio::midi::router::MidiRoute;
use crate::audio::port::{AudioPort, Port};
use crate::error::{AppError, AppResult};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GraphSpec {
    pub nodes: Vec<NodeSpec>,
    pub edges: Vec<EdgeSpec>,
    #[serde(default)]
    pub sample_rate: Option<u32>,
    /// Engine buffer in frames: the device IO size and the block a speaker
    /// graph renders per callback.
    #[serde(default)]
    pub buffer_frames: Option<u32>,
    /// The last control-layer change the UI had seen when it drew this graph.
    #[serde(default)]
    pub control_revision: Option<u64>,
}

/// Engine buffer sizes the settings offer. Powers of two, so device buffers,
/// FFT-based stages and plugin hosts all accept them.
pub const BUFFER_FRAME_OPTIONS: [u32; 7] = [32, 64, 128, 256, 512, 1024, 2048];
pub const DEFAULT_BUFFER_FRAMES: u32 = 256;
/// Largest engine block; buffers that must hold any block are sized from it.
pub const MAX_BUFFER_FRAMES: usize = 2048;
/// Pipeline sample rates the engine accepts, and the one it runs without a
/// setting. The frontend reads these from `generated/engine.ts`.
pub const MIN_SAMPLE_RATE: u32 = 8_000;
pub const MAX_SAMPLE_RATE: u32 = 384_000;
pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;

#[derive(Debug, Deserialize)]
pub struct NodeSpec {
    pub id: String,
    pub kind: NodeKind,
    pub data: serde_json::Value,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EdgeSpec {
    pub id: String,
    pub source: String,
    pub source_handle: Port,
    pub target: String,
    pub target_handle: Port,
}

impl EdgeSpec {
    /// Control and MIDI cables never enter the audio graph.
    fn bypasses_audio(&self) -> bool {
        matches!(
            (&self.source_handle, &self.target_handle),
            (Port::Control(_), Port::Control(_)) | (Port::Midi(_), Port::Midi(_))
        )
    }

    /// The engine routes audio only; a control cable has no audio ends.
    fn audio_ports(&self) -> AppResult<(&AudioPort, &AudioPort)> {
        match (&self.source_handle, &self.target_handle) {
            (Port::Audio(AudioPort::Branch { .. }), _)
            | (_, Port::Audio(AudioPort::Branch { .. })) => Err(AppError::Validation(format!(
                "edge {} uses a branch output of a node that has none",
                self.id
            ))),
            (Port::Audio(s), Port::Audio(t)) => Ok((s, t)),
            _ => Err(AppError::Validation(format!(
                "edge {} is not an audio cable",
                self.id
            ))),
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Hash, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum NodeKind {
    Microphone,
    SystemAudio,
    AppAudio,
    Speaker,
    FileRecording,
    Gain,
    Mute,
    ChannelBalance,
    Saturator,
    Eq,
    LevelMeter,
    LufsMeter,
    Waveform,
    Spectrum,
    Limiter,
    Compressor,
    NoiseGate,
    Delay,
    Reverb,
    NoiseSuppressor,
    Declick,
    DeEsser,
    AudioFile,
    WebRtcCollaborator,
    NetReceiver,
    NetSender,
    Plugin,
    KeyInput,
    Toggle,
    Cycle,
    Timer,
    Logic,
    If,
    Switch,
    Select,
    LevelTrigger,
    MidiInput,
}

impl NodeKind {
    pub fn category(self) -> NodeCategory {
        match self {
            NodeKind::Microphone
            | NodeKind::SystemAudio
            | NodeKind::AppAudio
            | NodeKind::NetReceiver
            | NodeKind::AudioFile => NodeCategory::Input,
            NodeKind::Speaker | NodeKind::FileRecording | NodeKind::NetSender => {
                NodeCategory::Output
            }
            NodeKind::Gain
            | NodeKind::Mute
            | NodeKind::ChannelBalance
            | NodeKind::Saturator
            | NodeKind::Eq
            | NodeKind::LevelMeter
            | NodeKind::LevelTrigger
            | NodeKind::LufsMeter
            | NodeKind::Waveform
            | NodeKind::Spectrum
            | NodeKind::Limiter
            | NodeKind::Compressor
            | NodeKind::NoiseGate
            | NodeKind::Delay
            | NodeKind::Reverb
            | NodeKind::NoiseSuppressor
            | NodeKind::Declick
            | NodeKind::DeEsser
            | NodeKind::Plugin
            | NodeKind::If
            | NodeKind::Switch
            | NodeKind::Select => NodeCategory::Effect,
            NodeKind::KeyInput
            | NodeKind::Toggle
            | NodeKind::Cycle
            | NodeKind::Timer
            | NodeKind::Logic => NodeCategory::Control,
            NodeKind::MidiInput => NodeCategory::Midi,
            // Two destinations in one UI node: it sends to peers and emits what
            // they send back. `expand_roles` splits it into an output half and
            // an input half, so no single category is ever asked for.
            NodeKind::WebRtcCollaborator => {
                unreachable!("WebRtcCollaborator is split by expand_roles")
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NodeCategory {
    Input,
    Output,
    Effect,
    /// Run by `audio::control`; the audio graph never sees these nodes.
    Control,
    /// Read by `audio::midi`; the audio graph never sees these nodes either.
    Midi,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MicrophoneData {
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SystemAudioData {
    #[serde(default = "default_true")]
    pub exclude_current_app: bool,
    #[serde(default = "default_one")]
    pub volume: f32,
}
fn default_true() -> bool {
    true
}
fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AppAudioData {
    pub bundle_id: Option<String>,
    #[serde(default = "default_one")]
    pub volume: f32,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AudioFileData {
    pub file_path: Option<String>,
    #[serde(default)]
    pub loop_enabled: bool,
    #[serde(default = "default_one")]
    pub volume: f32,
    #[serde(default = "default_true")]
    pub auto_start: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SpeakerData {
    pub device_id: Option<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum WavBitDepth {
    F32,
    I24,
    I16,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum FlacBitDepth {
    I24,
    I16,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum AiffBitDepth {
    I24,
    I16,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum FlacCompression {
    Fast,
    Default,
    Best,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum OpusApplication {
    Audio,
    Voip,
    LowDelay,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "lowercase")]
#[ts(export)]
pub enum RecordingFormat {
    Wav {
        #[serde(rename = "bitDepth")]
        bit_depth: WavBitDepth,
    },
    Flac {
        #[serde(rename = "bitDepth")]
        bit_depth: FlacBitDepth,
        compression: FlacCompression,
    },
    Opus {
        bitrate: u32,
        application: OpusApplication,
    },
    Mp3 {
        #[serde(rename = "bitrateKbps")]
        bitrate_kbps: u32,
    },
    Aac {
        bitrate: u32,
    },
    Aiff {
        #[serde(rename = "bitDepth")]
        bit_depth: AiffBitDepth,
    },
}

impl Default for RecordingFormat {
    fn default() -> Self {
        RecordingFormat::Wav {
            bit_depth: WavBitDepth::F32,
        }
    }
}

impl RecordingFormat {
    /// LAME, the plain Opus encoder and Apple's AAC encoder are two-channel
    /// (probed: CoreAudio's AAC rejects 3+ channels); FLAC caps by spec.
    pub fn max_channels(self) -> u16 {
        match self {
            RecordingFormat::Mp3 { .. }
            | RecordingFormat::Opus { .. }
            | RecordingFormat::Aac { .. } => 2,
            RecordingFormat::Flac { .. } => 8,
            RecordingFormat::Wav { .. } | RecordingFormat::Aiff { .. } => 512,
        }
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum RecordingMode {
    New,
    Overwrite,
    Append,
}

impl Default for RecordingMode {
    fn default() -> Self {
        RecordingMode::New
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct FileRecordingData {
    pub file_path: Option<String>,
    #[serde(default)]
    pub format: RecordingFormat,
    #[serde(default)]
    pub mode: RecordingMode,
    #[serde(default = "default_two")]
    pub channels: u16,
    /// Pinned file sample rate; defaults to 48 kHz so the recorded rate is
    /// always explicit. Ignored for Opus/Mp3, which are locked to 48 kHz.
    #[serde(default = "default_rec_sample_rate")]
    pub sample_rate: Option<u32>,
    #[serde(default)]
    pub waveform_hidden: bool,
}

fn default_rec_sample_rate() -> Option<u32> {
    Some(DEFAULT_SAMPLE_RATE)
}

fn default_two() -> u16 {
    2
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct GainData {
    pub gain_db: f32,
    #[serde(default)]
    pub bypassed: bool,
}

/// Output open on an If: 1 while the condition holds, 2 otherwise.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct IfData {
    pub selected: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SwitchData {
    pub outputs: u32,
    pub selected: u32,
}

/// Input heard through a Select, 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SelectData {
    pub inputs: u32,
    pub selected: u32,
}

/// Most outputs a Switch, or inputs a Select, can have.
pub const MAX_SWITCH_OUTPUTS: u32 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MuteData {
    pub muted: bool,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ChannelBalanceData {
    pub left_gain_db: f32,
    pub right_gain_db: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct SaturatorData {
    pub threshold_db: f32,
    pub drive_db: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeclickData {
    /// 0..1; higher flags smaller spikes as clicks.
    pub sensitivity: f32,
    /// Longest click span repaired, in milliseconds.
    #[serde(default = "default_declick_width")]
    pub max_width_ms: f32,
    #[serde(default)]
    pub bypassed: bool,
}

fn default_declick_width() -> f32 {
    2.0
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DeEsserData {
    /// Crossover / detector frequency in Hz; the band above it is de-essed.
    pub frequency: f32,
    /// Level (dBFS) above which the sibilant band is compressed.
    pub threshold_db: f32,
    /// Compression ratio applied to the sibilant band.
    pub ratio: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct EqData {
    /// One gain per ISO octave band (see `EQ_FREQUENCIES_HZ` in effects.rs).
    pub gains_db: [f32; 10],
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LevelMeterData {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct LufsMeterData {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct WaveformData {}

#[derive(Debug, Clone, Copy, Default, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SpectrumData {}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LimiterData {
    pub ceiling_db: f32,
    pub lookahead_ms: f32,
    pub release_ms: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CompressorData {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub knee_db: f32,
    pub makeup_db: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoiseGateData {
    pub threshold_db: f32,
    pub range_db: f32,
    pub attack_ms: f32,
    pub hold_ms: f32,
    pub release_ms: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct DelayData {
    pub time_ms: f32,
    pub feedback: f32,
    pub mix: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ReverbData {
    pub room_size: f32,
    pub damping: f32,
    pub width: f32,
    pub mix: f32,
    #[serde(default)]
    pub bypassed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NoiseSuppressorData {
    pub attenuation_limit_db: f32,
    // Runtime knobs mirroring the upstream DeepFilterNet LADSPA plugin.
    #[serde(default)]
    pub post_filter_beta: f32,
    #[serde(default = "default_min_thresh_db")]
    pub min_thresh_db: f32,
    #[serde(default = "default_max_erb_thresh_db")]
    pub max_erb_thresh_db: f32,
    #[serde(default = "default_max_df_thresh_db")]
    pub max_df_thresh_db: f32,
    #[serde(default)]
    pub bypassed: bool,
}
fn default_min_thresh_db() -> f32 {
    -10.0
}
fn default_max_erb_thresh_db() -> f32 {
    30.0
}
fn default_max_df_thresh_db() -> f32 {
    20.0
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NetReceiverData {
    pub port: u16,
    #[serde(default = "default_channels")]
    pub channels: u32,
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, TS)]
#[serde(rename_all = "kebab-case")]
#[ts(export)]
pub enum NetCodec {
    PcmF32,
    PcmI16,
    Opus,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct NetSenderData {
    pub target_ip: String,
    pub port: u16,
    #[serde(default = "default_channels")]
    pub channels: u32,
    pub codec: NetCodec,
    pub opus_bitrate: u32,
    pub opus_application: OpusApplication,
    #[serde(default)]
    pub sample_rate: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MidiInputData {
    /// The device's name; none listens to every device.
    #[serde(default)]
    pub device: Option<String>,
    /// 1 to 16; none listens to every channel.
    #[serde(default)]
    pub channel: Option<u8>,
    /// The keyboard sends every note on a channel of its own, so `channel` does
    /// not apply.
    #[serde(default)]
    pub mpe: bool,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct PluginData {
    /// None until a plugin is picked, which pairs with an empty `path`.
    #[serde(default)]
    pub format: Option<crate::audio::plugins::PluginFormat>,
    pub path: String,
    pub plugin_id: String,
    #[serde(default)]
    pub bypassed: bool,
    #[serde(default)]
    pub state: Option<String>,
    /// The buses the plugin declared when it was picked, which is what gives
    /// the node its sockets before the pipeline runs. None for a node saved
    /// before this existed; the node reads it once and stores it.
    #[serde(default)]
    pub layout: Option<crate::audio::plugins::host_api::PortLayout>,
    /// A node wider than the plugin runs one copy per group of the plugin's own
    /// width, so every channel is processed. Off: one copy, and the channels
    /// beyond it pass through untouched.
    #[serde(default = "default_true")]
    pub auto_copies: bool,
    /// Keep the plugin's settings in the project, so they come back after the
    /// pipeline stops or the project is reopened. On unless the user turns it off.
    #[serde(default = "default_true")]
    pub save_params: bool,
    /// The plugin's parameter values by id, kept apart from `state`: some plugins
    /// do not put a value changed from outside into the state they hand back. They
    /// are set again when the plugin starts.
    #[serde(default)]
    pub params: std::collections::HashMap<String, f64>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct WebRtcCollaboratorData {
    pub opus_bitrate: u32,
    pub opus_application: OpusApplication,
    #[serde(default = "default_channels")]
    pub channels: u32,
    #[serde(default = "default_codec")]
    pub codec: NetCodec,
}
fn default_channels() -> u32 {
    1
}
fn default_codec() -> NetCodec {
    NetCodec::Opus
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InputSpec {
    Microphone {
        device_id: String,
    },
    SystemAudio {
        exclude_current_app: bool,
    },
    AppAudio {
        bundle_id: String,
    },
    AudioFile {
        file_path: String,
    },
    NetReceiver {
        port: u16,
    },
    /// Receive half of a WebRTC collaborator: audio arriving from peers, tapped
    /// per peer and per channel out of the session's jitter buffer.
    WebRtcRecv {
        node_id: String,
        opus_bitrate: u32,
        opus_application: OpusApplication,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputSpec {
    Speaker {
        device_id: String,
    },
    FileRecording {
        file_path: String,
        format: RecordingFormat,
        channels: u16,
        mode: RecordingMode,
        sample_rate: Option<u32>,
    },
    NetSender {
        node_id: String,
        target: SocketAddr,
        channels: u32,
        codec: NetCodec,
        opus_bitrate: u32,
        opus_application: OpusApplication,
        sample_rate: Option<u32>,
    },
    /// Send half of a WebRTC collaborator: per-channel audio handed to the
    /// session's encode task. The wire codec is set by the UI, not the graph.
    WebRtcSend {
        node_id: String,
        channels: u32,
        opus_bitrate: u32,
        opus_application: OpusApplication,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum EffectSpec {
    Gain(GainData),
    Mute(MuteData),
    ChannelBalance(ChannelBalanceData),
    Saturator(SaturatorData),
    Eq(EqData),
    LevelMeter(LevelMeterData),
    LufsMeter(LufsMeterData),
    Waveform(WaveformData),
    Spectrum(SpectrumData),
    Limiter(LimiterData),
    Compressor(CompressorData),
    NoiseGate(NoiseGateData),
    Delay(DelayData),
    Reverb(ReverbData),
    NoiseSuppressor(NoiseSuppressorData),
    Declick(DeclickData),
    DeEsser(DeEsserData),
    Plugin {
        node_id: String,
        format: Option<crate::audio::plugins::PluginFormat>,
        path: String,
        plugin_id: String,
        bypassed: bool,
        // Base64 CLAP state blob restored on instantiation; None keeps defaults.
        state: Option<String>,
        // What the plugin declared when it was picked. It sets the node's width,
        // so it is structural; None means it has not answered yet.
        layout: Option<crate::audio::plugins::host_api::PortLayout>,
        auto_copies: bool,
        // Parameter values set again after the state is restored.
        param_values: Vec<(u32, f64)>,
    },
}

impl EffectSpec {
    pub fn bypassed(&self) -> bool {
        match self {
            EffectSpec::Gain(d) => d.bypassed,
            EffectSpec::Mute(d) => d.bypassed,
            EffectSpec::ChannelBalance(d) => d.bypassed,
            EffectSpec::Saturator(d) => d.bypassed,
            EffectSpec::Eq(d) => d.bypassed,
            EffectSpec::Limiter(d) => d.bypassed,
            EffectSpec::Compressor(d) => d.bypassed,
            EffectSpec::NoiseGate(d) => d.bypassed,
            EffectSpec::Delay(d) => d.bypassed,
            EffectSpec::Reverb(d) => d.bypassed,
            EffectSpec::NoiseSuppressor(d) => d.bypassed,
            EffectSpec::Declick(d) => d.bypassed,
            EffectSpec::DeEsser(d) => d.bypassed,
            EffectSpec::Plugin { bypassed, .. } => *bypassed,
            EffectSpec::LevelMeter(_)
            | EffectSpec::LufsMeter(_)
            | EffectSpec::Waveform(_)
            | EffectSpec::Spectrum(_) => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ValidInput {
    pub id: String,
    pub spec: InputSpec,
    pub volume: f32,
    pub auto_start: bool,
}

#[derive(Debug, Clone)]
pub struct ValidOutput {
    pub id: String,
    pub spec: OutputSpec,
}

#[derive(Debug, Clone)]
pub struct ValidEffect {
    pub id: String,
    pub spec: EffectSpec,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EdgeKind {
    Main,
    Sidechain,
    /// Into a plugin's sidechain input `N` (1-based).
    Extra(usize),
}

#[derive(Debug, Clone)]
pub struct ValidEdge {
    pub from: String,
    pub source_handle: AudioPort,
    pub to: String,
    pub target_handle: AudioPort,
    pub kind: EdgeKind,
}

/// Validated DAG. Effects may have multiple incoming edges (mixer-bus
/// behaviour), at most one outgoing edge. Inputs may fan out to many
/// downstream nodes. The engine assembles a per-output sub-graph from these
/// fields at start time.
#[derive(Debug, Clone)]
pub struct ValidGraph {
    pub inputs: Vec<ValidInput>,
    pub outputs: Vec<ValidOutput>,
    pub effects: Vec<ValidEffect>,
    pub edges: Vec<ValidEdge>,
    pub control: ControlSpec,
    pub midi: Vec<MidiRoute>,
    pub control_revision: Option<u64>,
    pub sample_rate: u32,
    pub buffer_frames: u32,
}

/// One node of the expanded graph. A dual-role UI node appears once per role it
/// plays, so `role` belongs to this entry rather than to `kind`.
struct RoleNode<'a> {
    id: String,
    kind: NodeKind,
    role: NodeCategory,
    data: &'a serde_json::Value,
    /// Set on the gates a branching node expands into: whether this one is open.
    gate_open: Option<bool>,
}

/// Marks the receive half of a split dual-role node. Node ids are cuid2
/// (alphanumeric), so this can never collide with one.
const RECV_SUFFIX: &str = "#recv";

/// The gate carrying output `k` (1-based) of a branching node.
pub fn branch_gate_id(node_id: &str, k: usize) -> String {
    format!("{node_id}#b{k}")
}

/// How a branching node splits into gates: a fork feeds one input to every
/// gate and sends each gate out its own output; a join takes each input through
/// its own gate and sums the gates into one output.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    Fork,
    Join,
}

#[derive(Clone, Copy)]
struct Branching {
    shape: Shape,
    count: usize,
    selected: usize,
}

/// Where a join's gates are summed; its output is the node's.
fn join_mix_id(node_id: &str) -> String {
    format!("{node_id}#mix")
}

fn branching(n: &NodeSpec) -> AppResult<Option<Branching>> {
    let ranged = |count: u32, what: &str| {
        if (2..=MAX_SWITCH_OUTPUTS).contains(&count) {
            Ok(count)
        } else {
            Err(miss(&n.id, &format!("needs 2 to 8 {what}")))
        }
    };
    let (shape, count, selected) = match n.kind {
        NodeKind::If => (Shape::Fork, 2, parse::<IfData>(&n.data, "If")?.selected),
        NodeKind::Switch => {
            let d: SwitchData = parse(&n.data, "Switch")?;
            (Shape::Fork, ranged(d.outputs, "outputs")?, d.selected)
        }
        NodeKind::Select => {
            let d: SelectData = parse(&n.data, "Select")?;
            (Shape::Join, ranged(d.inputs, "inputs")?, d.selected)
        }
        _ => return Ok(None),
    };
    if !(1..=count).contains(&selected) {
        return Err(miss(&n.id, "selected branch does not exist"));
    }
    Ok(Some(Branching {
        shape,
        count: count as usize,
        selected: selected as usize,
    }))
}

/// A node audio may end at besides an output: an analyzer renders telemetry,
/// and a plugin can be an end point of its own (one that sends its input over
/// the network, say).
fn is_end_point_kind(kind: NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::LevelMeter
            | NodeKind::LevelTrigger
            | NodeKind::LufsMeter
            | NodeKind::Waveform
            | NodeKind::Spectrum
            | NodeKind::Plugin
    )
}

/// A plugin that makes sound without being fed any.
fn is_instrument(n: &RoleNode<'_>) -> bool {
    n.kind == NodeKind::Plugin
        && parse::<PluginData>(n.data, "Plugin")
            .ok()
            .and_then(|d| d.layout)
            .is_some_and(|l| l.main_in() == 0 && l.main_out() > 0)
}

impl GraphSpec {
    /// Splits dual-role nodes so that every node below plays exactly one role.
    /// Each half of a WebRTC collaborator exists only if something is wired to
    /// that side: a send-only node opens no receive tap, and a receive-only node
    /// never clocks silence onto the wire. A branching node becomes one gate per
    /// output, all fed the node's input, only the selected one open; the rest of
    /// the engine then routes them as plain effects.
    fn expand_roles(&self) -> AppResult<(Vec<RoleNode<'_>>, Vec<EdgeSpec>)> {
        let mut nodes: Vec<RoleNode<'_>> = Vec::with_capacity(self.nodes.len());
        let mut branched: HashMap<&str, Branching> = HashMap::new();
        for n in &self.nodes {
            if let Some(b) = branching(n)? {
                branched.insert(n.id.as_str(), b);
                for k in 1..=b.count {
                    nodes.push(RoleNode {
                        id: branch_gate_id(&n.id, k),
                        kind: n.kind,
                        role: NodeCategory::Effect,
                        data: &n.data,
                        gate_open: Some(k == b.selected),
                    });
                }
                if b.shape == Shape::Join {
                    nodes.push(RoleNode {
                        id: join_mix_id(&n.id),
                        kind: n.kind,
                        role: NodeCategory::Effect,
                        data: &n.data,
                        gate_open: None,
                    });
                }
                continue;
            }
            if n.kind != NodeKind::WebRtcCollaborator {
                if matches!(
                    n.kind.category(),
                    NodeCategory::Control | NodeCategory::Midi
                ) {
                    continue;
                }
                nodes.push(RoleNode {
                    id: n.id.clone(),
                    kind: n.kind,
                    role: n.kind.category(),
                    data: &n.data,
                    gate_open: None,
                });
                continue;
            }
            if self.edges.iter().any(|e| e.target == n.id) {
                nodes.push(RoleNode {
                    id: n.id.clone(),
                    kind: n.kind,
                    role: NodeCategory::Output,
                    data: &n.data,
                    gate_open: None,
                });
            }
            if self.edges.iter().any(|e| e.source == n.id) {
                nodes.push(RoleNode {
                    id: format!("{}{RECV_SUFFIX}", n.id),
                    kind: n.kind,
                    role: NodeCategory::Input,
                    data: &n.data,
                    gate_open: None,
                });
            }
        }

        // The send half keeps the original id, so edges into the node need no
        // rewrite; edges out of it now start at the receive half.
        let split: HashSet<&str> = self
            .nodes
            .iter()
            .filter(|n| n.kind == NodeKind::WebRtcCollaborator)
            .map(|n| n.id.as_str())
            .collect();
        let unrouted = |e: &EdgeSpec, node: &str| {
            AppError::Validation(format!("edge {} meets {node} on no branch of it", e.id))
        };
        let mut edges = Vec::with_capacity(self.edges.len());
        for e in self.edges.iter().filter(|e| !e.bypasses_audio()) {
            let (source, source_handle) = match branched.get(e.source.as_str()) {
                Some(b) => match (&e.source_handle, b.shape) {
                    (Port::Audio(AudioPort::Branch { branch, port }), Shape::Fork)
                        if *branch <= b.count =>
                    {
                        (
                            branch_gate_id(&e.source, *branch),
                            Port::Audio((**port).clone()),
                        )
                    }
                    (Port::Audio(AudioPort::Branch { .. }), _) | (_, Shape::Fork) => {
                        return Err(unrouted(e, &e.source))
                    }
                    (handle, Shape::Join) => (join_mix_id(&e.source), handle.clone()),
                },
                None if split.contains(e.source.as_str()) => (
                    format!("{}{RECV_SUFFIX}", e.source),
                    e.source_handle.clone(),
                ),
                None => (e.source.clone(), e.source_handle.clone()),
            };
            let edge = |id: String, target: String, target_handle: Port| EdgeSpec {
                id,
                source: source.clone(),
                source_handle: source_handle.clone(),
                target,
                target_handle,
            };
            match branched.get(e.target.as_str()) {
                Some(b) if b.shape == Shape::Fork => edges.extend((1..=b.count).map(|k| {
                    edge(
                        branch_gate_id(&e.id, k),
                        branch_gate_id(&e.target, k),
                        e.target_handle.clone(),
                    )
                })),
                Some(b) => match &e.target_handle {
                    Port::Audio(AudioPort::Branch { branch, port }) if *branch <= b.count => edges
                        .push(edge(
                            e.id.clone(),
                            branch_gate_id(&e.target, *branch),
                            Port::Audio((**port).clone()),
                        )),
                    _ => return Err(unrouted(e, &e.target)),
                },
                None => edges.push(edge(
                    e.id.clone(),
                    e.target.clone(),
                    e.target_handle.clone(),
                )),
            }
        }
        // A join's gates all sum into its mix.
        for (id, b) in branched.iter().filter(|(_, b)| b.shape == Shape::Join) {
            for k in 1..=b.count {
                edges.push(EdgeSpec {
                    id: format!("{}#m{k}", join_mix_id(id)),
                    source: branch_gate_id(id, k),
                    source_handle: Port::MAIN,
                    target: join_mix_id(id),
                    target_handle: Port::MAIN,
                });
            }
        }
        Ok((nodes, edges))
    }

    /// Every MIDI cable, from the devices its MIDI Input node listens to.
    fn midi_routes(&self) -> AppResult<Vec<MidiRoute>> {
        let find =
            |id: &str, kind: NodeKind| self.nodes.iter().find(|n| n.id == id && n.kind == kind);
        self.edges
            .iter()
            .filter(|e| matches!(e.source_handle, Port::Midi(_)) && e.bypasses_audio())
            .map(|e| {
                let (Some(input), Some(plugin)) = (
                    find(&e.source, NodeKind::MidiInput),
                    find(&e.target, NodeKind::Plugin),
                ) else {
                    return Err(AppError::Validation(format!(
                        "MIDI cable {} does not run from a MIDI Input to a plugin",
                        e.id
                    )));
                };
                let data: MidiInputData = parse(&input.data, "MIDI Input")?;
                if data.channel.is_some_and(|c| !(1..=16).contains(&c)) {
                    return Err(miss(&input.id, "MIDI Input channel is not 1 to 16"));
                }
                Ok(MidiRoute {
                    source: input.id.clone(),
                    target: plugin.id.clone(),
                    device: data.device,
                    channel: data.channel,
                    mpe: data.mpe,
                })
            })
            .collect()
    }

    /// Rules:
    /// - Inputs may fan out to many downstream nodes; if none, they're dropped.
    /// - Outputs may receive many incoming edges (mixed at the output).
    /// - Effects may have ≥1 incoming (act as a mixer-bus) and ≤1 outgoing.
    /// - Anything not on a path from some input to some output is dropped.
    /// - Cycles are rejected.
    pub fn validate(&self) -> AppResult<ValidGraph> {
        let mut node_ids = HashSet::new();
        for node in &self.nodes {
            if !node_ids.insert(node.id.as_str()) {
                return Err(AppError::Validation(format!(
                    "duplicate node id {:?}",
                    node.id
                )));
            }
        }
        let mut edge_ids = HashSet::new();
        for edge in &self.edges {
            if !edge_ids.insert(edge.id.as_str()) {
                return Err(AppError::Validation(format!(
                    "duplicate edge id {:?}",
                    edge.id
                )));
            }
        }
        let (nodes, edges) = self.expand_roles()?;
        let nodes_by_id: HashMap<&str, &RoleNode> =
            nodes.iter().map(|n| (n.id.as_str(), n)).collect();

        let mut outgoing: HashMap<&str, Vec<&str>> = HashMap::new();
        let mut incoming: HashMap<&str, Vec<&str>> = HashMap::new();
        for edge in &edges {
            edge.audio_ports()?;
            if !nodes_by_id.contains_key(edge.source.as_str())
                || !nodes_by_id.contains_key(edge.target.as_str())
            {
                return Err(AppError::Validation(format!(
                    "edge {} references unknown node",
                    edge.id
                )));
            }
            // Edges into an input node make no sense — fail loudly.
            if let Some(n) = nodes_by_id.get(edge.target.as_str()) {
                if n.role == NodeCategory::Input {
                    return Err(AppError::Validation(format!(
                        "edge points into input node {:?}",
                        n.id
                    )));
                }
            }
            // Edges out of an output node likewise.
            if let Some(n) = nodes_by_id.get(edge.source.as_str()) {
                if n.role == NodeCategory::Output {
                    return Err(AppError::Validation(format!(
                        "edge starts from output node {:?}",
                        n.id
                    )));
                }
            }
            outgoing
                .entry(edge.source.as_str())
                .or_default()
                .push(edge.target.as_str());
            incoming
                .entry(edge.target.as_str())
                .or_default()
                .push(edge.source.as_str());
        }

        check_acyclic(&nodes, &outgoing)?;

        let has_destination = nodes
            .iter()
            .any(|n| n.role == NodeCategory::Output || is_end_point_kind(n.kind))
            // A collaborator holds a live peer session from the moment it
            // exists, so an unwired one is a destination in waiting, not a
            // graph error.
            || self.nodes.iter().any(|n| n.kind == NodeKind::WebRtcCollaborator);
        if !has_destination {
            return Err(AppError::Validation(
                "no routing — connect an input to an output or a meter".into(),
            ));
        }

        let reachable_from_inputs = bfs_forward(&nodes, &outgoing, |n| {
            n.role == NodeCategory::Input || is_instrument(n)
        });
        let reachable_from_terminals: HashSet<&str> = bfs_backward_pred(&nodes, &incoming, |n| {
            n.role == NodeCategory::Output || is_end_point_kind(n.kind)
        });
        let routed: HashSet<&str> = reachable_from_inputs
            .intersection(&reachable_from_terminals)
            .copied()
            .collect();
        // Keep unrouted input nodes (so their capture + level meter run)
        // as well as nodes reachable from terminals (outputs, analyzers, and
        // their upstream effect chains, which stream silence if inputs disconnect).
        let mut keep = reachable_from_terminals;
        for n in &nodes {
            if n.role == NodeCategory::Input {
                keep.insert(n.id.as_str());
            }
        }

        let inputs = resolve_inputs(&nodes, &keep, &routed)?;
        let outputs = resolve_outputs(&nodes, &keep, &routed)?;
        let effects = resolve_effects(&nodes, &keep)?;

        let edges: Vec<ValidEdge> = edges
            .iter()
            .filter(|e| keep.contains(e.source.as_str()) && keep.contains(e.target.as_str()))
            .map(|e| {
                let (source, target) = e.audio_ports()?;
                Ok(ValidEdge {
                    from: e.source.clone(),
                    source_handle: source.clone(),
                    to: e.target.clone(),
                    target_handle: target.clone(),
                    kind: match target {
                        AudioPort::Sidechain => EdgeKind::Sidechain,
                        AudioPort::Extra(n) => EdgeKind::Extra(*n),
                        _ => EdgeKind::Main,
                    },
                })
            })
            .collect::<AppResult<_>>()?;

        let sample_rate = match self.sample_rate {
            Some(sr) if !(MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&sr) => {
                return Err(AppError::Validation(format!(
                    "pipeline sample rate {sr} out of bounds ({MIN_SAMPLE_RATE}..={MAX_SAMPLE_RATE})"
                )));
            }
            Some(sr) => sr,
            None => DEFAULT_SAMPLE_RATE,
        };

        let buffer_frames = match self.buffer_frames {
            Some(n) if !BUFFER_FRAME_OPTIONS.contains(&n) => {
                return Err(AppError::Validation(format!(
                    "buffer size {n} is not one of {BUFFER_FRAME_OPTIONS:?}"
                )));
            }
            Some(n) => n,
            None => DEFAULT_BUFFER_FRAMES,
        };

        Ok(ValidGraph {
            inputs,
            outputs,
            effects,
            edges,
            control: ControlSpec::read(&self.nodes, &self.edges)?,
            midi: self.midi_routes()?,
            control_revision: self.control_revision,
            sample_rate,
            buffer_frames,
        })
    }
}

impl ValidGraph {
    /// Builds a gate or a Mute as the control layer holds it, not as the graph
    /// was drawn.
    pub fn set_control_state(&mut self, node_id: &str, patch: StatePatch) {
        for e in &mut self.effects {
            let EffectSpec::Mute(d) = &mut e.spec else {
                continue;
            };
            match patch {
                StatePatch::Muted(muted) if e.id == node_id => d.muted = muted,
                StatePatch::Selected(k) => {
                    let gate = (1..=MAX_SWITCH_OUTPUTS)
                        .find(|g| e.id == branch_gate_id(node_id, *g as usize));
                    if let Some(gate) = gate {
                        d.muted = gate != k;
                    }
                }
                _ => {}
            }
        }
    }
}

/// `routed` are inputs on a real path to a terminal — they must resolve or
/// validation fails. `keep` may also include unrouted inputs (kept so their
/// capture + level meter run); if one of those fails to resolve (e.g. no
/// device selected yet) it's dropped silently rather than failing the graph.
fn resolve_inputs(
    nodes: &[RoleNode<'_>],
    keep: &HashSet<&str>,
    routed: &HashSet<&str>,
) -> AppResult<Vec<ValidInput>> {
    let mut result = Vec::new();
    for n in nodes {
        if n.role != NodeCategory::Input || !keep.contains(n.id.as_str()) {
            continue;
        }
        let resolved = (|| -> AppResult<(InputSpec, f32, bool)> {
            Ok(match n.kind {
                NodeKind::Microphone => {
                    let data: MicrophoneData = parse(n.data, "Microphone")?;
                    let spec = InputSpec::Microphone {
                        device_id: data
                            .device_id
                            .ok_or_else(|| miss(&n.id, "Microphone has no device selected"))?,
                    };
                    (spec, 1.0f32, true)
                }
                NodeKind::SystemAudio => {
                    let data: SystemAudioData = parse(n.data, "SystemAudio")?;
                    let spec = InputSpec::SystemAudio {
                        exclude_current_app: data.exclude_current_app,
                    };
                    (spec, data.volume, true)
                }
                NodeKind::AppAudio => {
                    let data: AppAudioData = parse(n.data, "AppAudio")?;
                    let spec = InputSpec::AppAudio {
                        bundle_id: data
                            .bundle_id
                            .ok_or_else(|| miss(&n.id, "App Audio has no application selected"))?,
                    };
                    (spec, data.volume, true)
                }
                NodeKind::AudioFile => {
                    let data: AudioFileData = parse(n.data, "AudioFile")?;
                    let spec = InputSpec::AudioFile {
                        file_path: data
                            .file_path
                            .ok_or_else(|| miss(&n.id, "Audio File has no file selected"))?,
                    };
                    (spec, data.volume, data.auto_start)
                }
                NodeKind::NetReceiver => {
                    let data: NetReceiverData = parse(n.data, "NetReceiver")?;
                    (InputSpec::NetReceiver { port: data.port }, 1.0f32, true)
                }
                // Receive half of a collaborator: the session is keyed by the
                // UI node, so the split suffix comes back off.
                NodeKind::WebRtcCollaborator => {
                    let data: WebRtcCollaboratorData = parse(n.data, "WebRtcCollaborator")?;
                    let spec = InputSpec::WebRtcRecv {
                        node_id: n.id.strip_suffix(RECV_SUFFIX).unwrap_or(&n.id).to_string(),
                        opus_bitrate: data.opus_bitrate,
                        opus_application: data.opus_application,
                    };
                    (spec, 1.0f32, true)
                }
                _ => unreachable!(),
            })
        })();
        let (spec, volume, auto_start) = match resolved {
            Ok(v) => v,
            Err(e) if routed.contains(n.id.as_str()) => return Err(e),
            Err(_) => continue,
        };
        result.push(ValidInput {
            id: n.id.clone(),
            spec,
            volume,
            auto_start,
        });
    }
    Ok(result)
}

fn resolve_outputs(
    nodes: &[RoleNode<'_>],
    keep: &HashSet<&str>,
    routed: &HashSet<&str>,
) -> AppResult<Vec<ValidOutput>> {
    let mut result = Vec::new();
    for n in nodes {
        if n.role != NodeCategory::Output || !keep.contains(n.id.as_str()) {
            continue;
        }
        let resolved = (|| -> AppResult<OutputSpec> {
            Ok(match n.kind {
                NodeKind::Speaker => {
                    let data: SpeakerData = parse(n.data, "Speaker")?;
                    OutputSpec::Speaker {
                        device_id: data
                            .device_id
                            .ok_or_else(|| miss(&n.id, "Speaker has no device selected"))?,
                    }
                }
                NodeKind::FileRecording => {
                    let data: FileRecordingData = parse(n.data, "FileRecording")?;
                    let file_path = data
                        .file_path
                        .ok_or_else(|| miss(&n.id, "File Recording has no path"))?;
                    let path = std::path::Path::new(&file_path);
                    let parent = path.parent().unwrap_or(std::path::Path::new("."));
                    if !parent.exists() {
                        return Err(choose_file_err(&n.id, "directory does not exist"));
                    }
                    match data.mode {
                        RecordingMode::New => {
                            if path.exists() {
                                return Err(choose_file_err(&n.id, "file already exists"));
                            }
                        }
                        RecordingMode::Overwrite => {}
                        RecordingMode::Append => {
                            if !matches!(
                                data.format,
                                RecordingFormat::Wav { .. } | RecordingFormat::Aiff { .. }
                            ) {
                                return Err(AppError::Validation(format!(
                                    "append recording is only supported for WAV/AIFF (node {})",
                                    n.id
                                )));
                            }
                        }
                    }
                    #[cfg(not(target_os = "macos"))]
                    if matches!(data.format, RecordingFormat::Aac { .. }) {
                        return Err(AppError::Validation(format!(
                            "AAC recording is only supported on macOS (node {})",
                            n.id
                        )));
                    }
                    let max = data.format.max_channels();
                    if data.channels == 0 || data.channels > max {
                        return Err(AppError::Validation(format!(
                            "recording node {} asks for {} channels; format allows 1..{max}",
                            n.id, data.channels
                        )));
                    }
                    if let Some(sr) = data.sample_rate {
                        // FLAC's format tops out at 655350 Hz (20-bit rate field);
                        // every other recording format caps at 384000.
                        let max = if matches!(data.format, RecordingFormat::Flac { .. }) {
                            655_350
                        } else {
                            MAX_SAMPLE_RATE
                        };
                        if !(MIN_SAMPLE_RATE..=max).contains(&sr) {
                            return Err(AppError::Validation(format!(
                                "recording node {} pins sample rate {sr}; expected 8000..{max}",
                                n.id
                            )));
                        }
                    }
                    OutputSpec::FileRecording {
                        file_path,
                        format: data.format,
                        channels: data.channels,
                        mode: data.mode,
                        sample_rate: data.sample_rate.filter(|_| {
                            !matches!(
                                data.format,
                                RecordingFormat::Opus { .. } | RecordingFormat::Mp3 { .. }
                            )
                        }),
                    }
                }
                NodeKind::NetSender => {
                    let data: NetSenderData = parse(n.data, "NetSender")?;
                    let ip: IpAddr = data
                        .target_ip
                        .trim()
                        .parse()
                        .map_err(|_| miss(&n.id, "Net Sender has an invalid target IP"))?;
                    OutputSpec::NetSender {
                        node_id: n.id.clone(),
                        target: SocketAddr::new(ip, data.port),
                        channels: data
                            .channels
                            .clamp(1, crate::audio::netaudio::MAX_CHANNELS as u32),
                        codec: data.codec,
                        opus_bitrate: data.opus_bitrate,
                        opus_application: data.opus_application,
                        sample_rate: data.sample_rate.filter(|_| data.codec != NetCodec::Opus),
                    }
                }
                // Send half of a collaborator: audio wired in goes to peers,
                // which is a destination like any other sender.
                NodeKind::WebRtcCollaborator => {
                    let data: WebRtcCollaboratorData = parse(n.data, "WebRtcCollaborator")?;
                    OutputSpec::WebRtcSend {
                        node_id: n.id.clone(),
                        channels: data
                            .channels
                            .clamp(1, crate::audio::netaudio::MAX_CHANNELS as u32),
                        opus_bitrate: data.opus_bitrate,
                        opus_application: data.opus_application,
                    }
                }
                _ => unreachable!(),
            })
        })();
        match resolved {
            Ok(spec) => result.push(ValidOutput {
                id: n.id.clone(),
                spec,
            }),
            Err(e) if routed.contains(n.id.as_str()) => return Err(e),
            Err(_) => continue,
        }
    }
    Ok(result)
}

fn resolve_effects(nodes: &[RoleNode<'_>], keep: &HashSet<&str>) -> AppResult<Vec<ValidEffect>> {
    let mut result = Vec::new();
    for n in nodes {
        if n.role != NodeCategory::Effect || !keep.contains(n.id.as_str()) {
            continue;
        }
        result.push(ValidEffect {
            id: n.id.clone(),
            spec: effect_from_node(n)?,
        });
    }
    Ok(result)
}

fn bfs_forward<'a>(
    nodes: &'a [RoleNode<'a>],
    outgoing: &HashMap<&'a str, Vec<&'a str>>,
    is_start: impl Fn(&RoleNode<'_>) -> bool,
) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut stack: Vec<&str> = nodes
        .iter()
        .filter(|n| is_start(n))
        .map(|n| n.id.as_str())
        .collect();
    while let Some(cur) = stack.pop() {
        if !seen.insert(cur) {
            continue;
        }
        if let Some(kids) = outgoing.get(cur) {
            for &k in kids {
                stack.push(k);
            }
        }
    }
    seen
}

fn bfs_backward_pred<'a>(
    nodes: &'a [RoleNode<'a>],
    incoming: &HashMap<&'a str, Vec<&'a str>>,
    is_terminal: impl Fn(&RoleNode<'_>) -> bool,
) -> HashSet<&'a str> {
    let mut seen = HashSet::new();
    let mut stack: Vec<&str> = nodes
        .iter()
        .filter(|n| is_terminal(n))
        .map(|n| n.id.as_str())
        .collect();
    while let Some(cur) = stack.pop() {
        if !seen.insert(cur) {
            continue;
        }
        if let Some(parents) = incoming.get(cur) {
            for &p in parents {
                stack.push(p);
            }
        }
    }
    seen
}

fn effect_from_node(n: &RoleNode<'_>) -> AppResult<EffectSpec> {
    if let Some(open) = n.gate_open {
        return Ok(EffectSpec::Mute(MuteData {
            muted: !open,
            bypassed: false,
        }));
    }
    // The only non-gate node a Select expands into is its unity-gain mix.
    if n.kind == NodeKind::Select {
        return Ok(EffectSpec::Gain(GainData {
            gain_db: 0.0,
            bypassed: false,
        }));
    }
    Ok(match n.kind {
        NodeKind::Gain => EffectSpec::Gain(parse(n.data, "Gain")?),
        NodeKind::Mute => EffectSpec::Mute(parse(n.data, "Mute")?),
        NodeKind::ChannelBalance => EffectSpec::ChannelBalance(parse(n.data, "ChannelBalance")?),
        NodeKind::Saturator => EffectSpec::Saturator(parse(n.data, "Saturator")?),
        NodeKind::Eq => EffectSpec::Eq(parse(n.data, "Eq")?),
        NodeKind::LevelMeter => EffectSpec::LevelMeter(parse(n.data, "LevelMeter")?),
        // Meters its input like a level meter; the editor turns the level into
        // a control signal against its threshold.
        NodeKind::LevelTrigger => EffectSpec::LevelMeter(LevelMeterData {}),
        NodeKind::LufsMeter => EffectSpec::LufsMeter(parse(n.data, "LufsMeter")?),
        NodeKind::Waveform => EffectSpec::Waveform(parse(n.data, "Waveform")?),
        NodeKind::Spectrum => EffectSpec::Spectrum(parse(n.data, "Spectrum")?),
        NodeKind::Limiter => EffectSpec::Limiter(parse(n.data, "Limiter")?),
        NodeKind::Compressor => EffectSpec::Compressor(parse(n.data, "Compressor")?),
        NodeKind::NoiseGate => EffectSpec::NoiseGate(parse(n.data, "NoiseGate")?),
        NodeKind::Delay => EffectSpec::Delay(parse(n.data, "Delay")?),
        NodeKind::Reverb => EffectSpec::Reverb(parse(n.data, "Reverb")?),
        NodeKind::NoiseSuppressor => EffectSpec::NoiseSuppressor(parse(n.data, "NoiseSuppressor")?),
        NodeKind::Declick => EffectSpec::Declick(parse(n.data, "Declick")?),
        NodeKind::DeEsser => EffectSpec::DeEsser(parse(n.data, "DeEsser")?),
        NodeKind::Plugin => {
            let data: PluginData = parse(n.data, "Plugin")?;
            // A node saved before ports were stored has no layout. The engine reads
            // it from the plugin itself, so sound does not wait for the node to be
            // shown on screen.
            let layout = match (&data.layout, data.format) {
                (None, Some(format)) if !data.path.is_empty() && !data.plugin_id.is_empty() => {
                    crate::audio::plugins::registry::probe_cached(
                        format,
                        &data.path,
                        &data.plugin_id,
                    )
                    .ok()
                }
                _ => data.layout.clone(),
            };
            EffectSpec::Plugin {
                node_id: n.id.clone(),
                format: data.format,
                path: data.path,
                plugin_id: data.plugin_id,
                bypassed: data.bypassed,
                state: data.state,
                layout,
                auto_copies: data.auto_copies,
                param_values: {
                    let mut v: Vec<(u32, f64)> = data
                        .params
                        .iter()
                        .filter_map(|(k, val)| Some((k.parse().ok()?, *val)))
                        .collect();
                    v.sort_by_key(|(id, _)| *id);
                    v
                },
            }
        }
        _ => unreachable!("non-effect kind passed to effect_from_node"),
    })
}

pub fn parse<T: for<'de> Deserialize<'de>>(value: &serde_json::Value, ctx: &str) -> AppResult<T> {
    serde_json::from_value::<T>(value.clone())
        .map_err(|e| AppError::Validation(format!("invalid {ctx} data: {e}")))
}

fn miss(node_id: &str, msg: &str) -> AppError {
    AppError::Validation(format!("{msg} (node {node_id})"))
}

fn choose_file_err(node_id: &str, reason: &str) -> AppError {
    AppError::Validation(format!("choose-file (node {node_id}): {reason}"))
}

fn check_acyclic(nodes: &[RoleNode<'_>], outgoing: &HashMap<&str, Vec<&str>>) -> AppResult<()> {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Mark {
        Unseen,
        InProgress,
        Done,
    }
    let mut marks: HashMap<&str, Mark> = nodes
        .iter()
        .map(|n| (n.id.as_str(), Mark::Unseen))
        .collect();
    for n in nodes {
        if marks[n.id.as_str()] == Mark::Unseen {
            visit(n.id.as_str(), outgoing, &mut marks)?;
        }
    }
    return Ok(());

    fn visit<'a>(
        cur: &'a str,
        outgoing: &HashMap<&str, Vec<&'a str>>,
        marks: &mut HashMap<&'a str, Mark>,
    ) -> AppResult<()> {
        match marks.get(cur).copied().unwrap_or(Mark::Unseen) {
            Mark::Done => return Ok(()),
            Mark::InProgress => {
                return Err(AppError::Validation(format!(
                    "cycle detected at node {cur}"
                )));
            }
            Mark::Unseen => {}
        }
        marks.insert(cur, Mark::InProgress);
        if let Some(kids) = outgoing.get(cur) {
            for &k in kids {
                visit(k, outgoing, marks)?;
            }
        }
        marks.insert(cur, Mark::Done);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes the engine limits the frontend offers and validates against,
    /// next to the ts-rs types, so the two sides never keep copies.
    #[test]
    fn export_engine_constants() {
        let Ok(dir) = std::env::var("TS_RS_EXPORT_DIR") else {
            return;
        };
        let options = BUFFER_FRAME_OPTIONS.map(|n| n.to_string()).join(", ");
        let crossovers = crate::audio::effects::eq::EQ_CROSSOVER_FREQS
            .map(|f| f.to_string())
            .join(", ");
        let spectrum = crate::audio::effects::waveform::SPECTRUM_FRAMES;
        let silent = crate::audio::effects::lufs_meter::LUFS_SILENT;
        let max_delay = crate::audio::effects::delay::MAX_DELAY_MS;
        let ts = format!(
            "// Generated from src-tauri/src/audio/graph.rs by `bun run generate`. Do not edit this file manually.\n\n\
             export const BUFFER_FRAME_OPTIONS = [{options}] as const;\n\
             export const DEFAULT_BUFFER_FRAMES = {DEFAULT_BUFFER_FRAMES};\n\
             export const MAX_BUFFER_FRAMES = {MAX_BUFFER_FRAMES};\n\
             export const MIN_SAMPLE_RATE = {MIN_SAMPLE_RATE};\n\
             export const MAX_SAMPLE_RATE = {MAX_SAMPLE_RATE};\n\
             export const DEFAULT_SAMPLE_RATE = {DEFAULT_SAMPLE_RATE};\n\
             export const EQ_CROSSOVER_FREQS = [{crossovers}] as const;\n\
             export const SPECTRUM_FRAMES = {spectrum};\n\
             export const LUFS_SILENT = {silent};\n\
             export const MAX_DELAY_MS = {max_delay};\n"
        );
        std::fs::write(std::path::Path::new(&dir).join("engine.ts"), ts).expect("write engine.ts");
    }

    fn node(id: &str, kind: NodeKind, data: serde_json::Value) -> NodeSpec {
        NodeSpec {
            id: id.to_string(),
            kind,
            data,
        }
    }

    fn gain_node(id: &str) -> NodeSpec {
        node(id, NodeKind::Gain, serde_json::json!({ "gainDb": 0.0 }))
    }

    fn mic(id: &str) -> NodeSpec {
        node(
            id,
            NodeKind::Microphone,
            serde_json::json!({ "deviceId": "dev" }),
        )
    }

    fn collab(id: &str) -> NodeSpec {
        node(
            id,
            NodeKind::WebRtcCollaborator,
            serde_json::json!({ "opusBitrate": 96_000, "opusApplication": "audio" }),
        )
    }

    fn speaker(id: &str) -> NodeSpec {
        node(
            id,
            NodeKind::Speaker,
            serde_json::json!({ "deviceId": "dev" }),
        )
    }

    fn edge(
        id: &str,
        source: &str,
        source_handle: &str,
        target: &str,
        target_handle: &str,
    ) -> EdgeSpec {
        EdgeSpec {
            id: id.to_string(),
            source: source.to_string(),
            source_handle: source_handle.parse().unwrap(),
            target: target.to_string(),
            target_handle: target_handle.parse().unwrap(),
        }
    }

    #[test]
    fn mixed_signal_cables_are_rejected() {
        for (sh, th) in [
            ("control:power", "audio:main"),
            ("audio:main", "control:power"),
        ] {
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: None,
                control_revision: None,
                nodes: vec![mic("m"), speaker("s")],
                edges: vec![edge("e", "m", sh, "s", th)],
            };
            assert!(g.validate().is_err(), "{sh} -> {th}");
        }
    }

    #[test]
    fn control_layer_stays_out_of_the_audio_graph() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![
                mic("m"),
                gain_node("g"),
                speaker("s"),
                node("k", NodeKind::KeyInput, serde_json::json!({})),
                node("t", NodeKind::Toggle, serde_json::json!({})),
            ],
            edges: vec![
                edge("e1", "m", "audio:main", "g", "audio:main"),
                edge("e2", "g", "audio:main", "s", "audio:main"),
                edge("c1", "k", "control:out", "t", "control:in"),
                edge("c2", "t", "control:out", "g", "control:power"),
            ],
        };
        let v = g.validate().expect("control nodes are ignored");
        assert_eq!(v.effects.len(), 1);
        assert_eq!(v.edges.len(), 2);
        assert_eq!(v.control.nodes.len(), 2);
        assert_eq!(v.control.cables.len(), 2);
    }

    fn synth(id: &str) -> NodeSpec {
        let bus = serde_json::json!([{ "name": "Main", "channels": 2, "main": true }]);
        node(
            id,
            NodeKind::Plugin,
            serde_json::json!({
                "format": "clap", "path": "/tmp/never.clap", "pluginId": "s",
                "layout": { "inputs": [], "outputs": bus, "midiIn": true }
            }),
        )
    }

    fn midi_graph(input: serde_json::Value, midi: EdgeSpec) -> GraphSpec {
        GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![
                node("keys", NodeKind::MidiInput, input),
                synth("p"),
                speaker("s"),
            ],
            edges: vec![midi, edge("a", "p", "audio:ch1", "s", "audio:ch1")],
        }
    }

    #[test]
    fn an_instrument_is_a_sound_source() {
        let cable = || edge("m", "keys", "midi:out", "p", "midi:in");
        let input = serde_json::json!({ "device": "Keys", "channel": 3 });
        let v = midi_graph(input.clone(), cable())
            .validate()
            .expect("valid");
        assert!(v.inputs.is_empty());
        assert_eq!((v.effects.len(), v.outputs.len(), v.edges.len()), (1, 1, 1));
        assert_eq!(
            v.midi,
            vec![MidiRoute {
                source: "keys".into(),
                target: "p".into(),
                device: Some("Keys".into()),
                channel: Some(3),
                mpe: false,
            }]
        );
        // Sound reaches the speaker, so one without a device is an error to
        // report, not a node to drop.
        let mut g = midi_graph(input, cable());
        g.nodes[2].data = serde_json::json!({});
        assert!(g.validate().is_err());
    }

    #[test]
    fn midi_cables_join_only_a_midi_input_and_a_plugin() {
        let bad = [
            edge("m", "keys", "midi:out", "s", "midi:in"),
            edge("m", "p", "midi:out", "p", "midi:in"),
            edge("m", "keys", "midi:out", "p", "audio:ch1"),
        ];
        for cable in bad {
            assert!(midi_graph(serde_json::json!({}), cable).validate().is_err());
        }
        let cable = edge("m", "keys", "midi:out", "p", "midi:in");
        let input = serde_json::json!({ "channel": 17 });
        assert!(midi_graph(input, cable).validate().is_err());
    }

    fn switch(id: &str, outputs: u32, selected: u32) -> NodeSpec {
        node(
            id,
            NodeKind::Switch,
            serde_json::json!({ "outputs": outputs, "selected": selected }),
        )
    }

    #[test]
    fn branching_node_becomes_one_gate_per_output() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), switch("sw", 3, 2), gain_node("g"), speaker("s")],
            edges: vec![
                edge("in", "m", "audio:ch1", "sw", "audio:ch1"),
                edge("b1", "sw", "audio:branch1:ch1", "s", "audio:ch1"),
                edge("b2", "sw", "audio:branch2:ch1", "g", "audio:ch1"),
                edge("out", "g", "audio:ch1", "s", "audio:ch1"),
            ],
        };
        let v = g.validate().expect("valid");
        let gate = |k| v.effects.iter().find(|e| e.id == branch_gate_id("sw", k));
        assert!(matches!(
            gate(1).map(|e| &e.spec),
            Some(EffectSpec::Mute(MuteData { muted: true, .. }))
        ));
        assert!(matches!(
            gate(2).map(|e| &e.spec),
            Some(EffectSpec::Mute(MuteData { muted: false, .. }))
        ));
        assert!(gate(3).is_none(), "an unwired output is pruned");
        assert!(v.edges.iter().any(|e| e.from == branch_gate_id("sw", 2)
            && e.to == "g"
            && e.source_handle == AudioPort::Channel(1)));
        assert!(v
            .edges
            .iter()
            .any(|e| e.from == "m" && e.to == branch_gate_id("sw", 1)));
    }

    #[test]
    fn select_joins_its_gates_into_one_mix() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![
                mic("a"),
                mic("b"),
                node(
                    "sel",
                    NodeKind::Select,
                    serde_json::json!({ "inputs": 2, "selected": 2 }),
                ),
                speaker("s"),
            ],
            edges: vec![
                edge("ea", "a", "audio:main", "sel", "audio:branch1:main"),
                edge("eb", "b", "audio:main", "sel", "audio:branch2:main"),
                edge("out", "sel", "audio:main", "s", "audio:main"),
            ],
        };
        let v = g.validate().expect("valid");
        let gate = |k| {
            v.effects
                .iter()
                .find(|e| e.id == branch_gate_id("sel", k))
                .map(|e| &e.spec)
        };
        assert!(matches!(
            gate(1),
            Some(EffectSpec::Mute(MuteData { muted: true, .. }))
        ));
        assert!(matches!(
            gate(2),
            Some(EffectSpec::Mute(MuteData { muted: false, .. }))
        ));
        let has = |from: &str, to: &str| v.edges.iter().any(|e| e.from == from && e.to == to);
        assert!(has("a", &branch_gate_id("sel", 1)));
        assert!(has("b", &branch_gate_id("sel", 2)));
        assert!(has(&branch_gate_id("sel", 1), "sel#mix"));
        assert!(has(&branch_gate_id("sel", 2), "sel#mix"));
        assert!(has("sel#mix", "s"));
    }

    #[test]
    fn level_trigger_is_an_end_point_metering_its_input() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![
                mic("m"),
                node("lt", NodeKind::LevelTrigger, serde_json::json!({})),
            ],
            edges: vec![edge("e", "m", "audio:main", "lt", "audio:main")],
        };
        let v = g
            .validate()
            .expect("a level trigger alone is a destination");
        assert!(matches!(v.effects[0].spec, EffectSpec::LevelMeter(_)));
    }

    #[test]
    fn select_rejects_an_input_on_no_branch() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![
                mic("a"),
                node(
                    "sel",
                    NodeKind::Select,
                    serde_json::json!({ "inputs": 2, "selected": 1 }),
                ),
                speaker("s"),
            ],
            edges: vec![
                edge("ea", "a", "audio:main", "sel", "audio:main"),
                edge("out", "sel", "audio:main", "s", "audio:main"),
            ],
        };
        assert!(g.validate().is_err());
    }

    #[test]
    fn branching_node_rejects_a_missing_output() {
        for handle in ["audio:branch4:ch1", "audio:ch1"] {
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: None,
                control_revision: None,
                nodes: vec![mic("m"), switch("sw", 3, 1), speaker("s")],
                edges: vec![
                    edge("in", "m", "audio:ch1", "sw", "audio:ch1"),
                    edge("out", "sw", handle, "s", "audio:ch1"),
                ],
            };
            assert!(g.validate().is_err(), "{handle}");
        }
    }

    #[test]
    fn branching_node_rejects_bad_data() {
        for (outputs, selected) in [(1, 1), (9, 1), (3, 0), (3, 4)] {
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: None,
                control_revision: None,
                nodes: vec![mic("m"), switch("sw", outputs, selected), speaker("s")],
                edges: vec![edge("e", "m", "audio:main", "s", "audio:main")],
            };
            assert!(g.validate().is_err(), "{outputs}/{selected}");
        }
    }

    #[test]
    fn branch_port_on_a_plain_node_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), speaker("s")],
            edges: vec![edge("e", "m", "audio:branch1:ch1", "s", "audio:ch1")],
        };
        assert!(g.validate().is_err());
    }

    #[test]
    fn audio_cable_into_a_control_node_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![
                mic("m"),
                speaker("s"),
                node("t", NodeKind::Toggle, serde_json::json!({})),
            ],
            edges: vec![
                edge("e1", "m", "audio:main", "s", "audio:main"),
                edge("e2", "m", "audio:main", "t", "audio:main"),
            ],
        };
        assert!(g.validate().is_err());
    }

    #[test]
    fn handle_without_signal_prefix_is_rejected() {
        let json = r#"{"nodes":[],"edges":[{"id":"e","source":"a","sourceHandle":"ch1","target":"b","targetHandle":"audio:main"}]}"#;
        assert!(serde_json::from_str::<GraphSpec>(json).is_err());
    }

    #[test]
    fn send_only_collaborator_is_an_output() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), collab("w")],
            edges: vec![edge("e", "m", "audio:main", "w", "audio:ch1")],
        };
        let v = g.validate().expect("send-only graph is valid");
        // The send half is a destination in its own right: no speaker, no meter,
        // and no monitor needed for the mic to reach peers.
        assert_eq!(v.outputs.len(), 1);
        assert!(matches!(
            v.outputs[0].spec,
            OutputSpec::WebRtcSend { channels: 1, .. }
        ));
        assert_eq!(v.outputs[0].id, "w");
        assert_eq!(v.inputs.len(), 1);
        assert!(!v
            .inputs
            .iter()
            .any(|i| matches!(i.spec, InputSpec::WebRtcRecv { .. })));
    }

    #[test]
    fn recv_only_collaborator_is_an_input() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![collab("w"), speaker("s")],
            edges: vec![edge("e", "w", "audio:peer:p:0", "s", "audio:main")],
        };
        let v = g.validate().expect("recv-only graph is valid");
        assert_eq!(v.inputs.len(), 1);
        assert_eq!(v.inputs[0].id, "w#recv");
        // The session is keyed by the UI node, so the split suffix is local.
        assert!(
            matches!(&v.inputs[0].spec, InputSpec::WebRtcRecv { node_id, .. } if node_id == "w")
        );
        assert!(!v
            .outputs
            .iter()
            .any(|o| matches!(o.spec, OutputSpec::WebRtcSend { .. })));
        assert_eq!(v.edges[0].from, "w#recv");
    }

    #[test]
    fn duplex_collaborator_is_both() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), collab("w"), speaker("s")],
            edges: vec![
                edge("e1", "m", "audio:main", "w", "audio:ch1"),
                edge("e2", "w", "audio:peer:p:0", "s", "audio:main"),
            ],
        };
        let v = g.validate().expect("duplex graph is valid");
        assert!(v.outputs.iter().any(|o| o.id == "w"));
        assert!(v.inputs.iter().any(|i| i.id == "w#recv"));
        assert!(v.edges.iter().any(|e| e.to == "w"));
        assert!(v.edges.iter().any(|e| e.from == "w#recv"));
    }

    #[test]
    fn unwired_collaborator_is_not_a_routing_error() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![collab("w")],
            edges: vec![],
        };
        let v = g
            .validate()
            .expect("an unwired collaborator is a destination in waiting");
        assert!(v.inputs.is_empty());
        assert!(v.outputs.is_empty());
    }

    #[test]
    fn unrouted_output_is_valid_and_streams_silence() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![speaker("s")],
            edges: vec![],
        };
        let v = g.validate().expect("unrouted output is valid");
        assert!(v.inputs.is_empty());
        assert_eq!(v.outputs.len(), 1);
        assert_eq!(v.outputs[0].id, "s");
    }

    #[test]
    fn effect_leading_to_output_survives_when_input_disconnects() {
        fn gain(id: &str) -> NodeSpec {
            node(id, NodeKind::Gain, serde_json::json!({ "gainDb": 0.0 }))
        }

        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![gain("g"), speaker("s")],
            edges: vec![edge("e", "g", "audio:main", "s", "audio:main")],
        };
        let v = g
            .validate()
            .expect("effect + output without inputs is valid");
        assert!(v.inputs.is_empty());
        assert_eq!(v.effects.len(), 1);
        assert_eq!(v.effects[0].id, "g");
        assert_eq!(v.outputs.len(), 1);
        assert_eq!(v.outputs[0].id, "s");
        assert_eq!(v.edges.len(), 1);
    }

    #[test]
    fn default_sample_rate_is_48000() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![speaker("s")],
            edges: vec![],
        };
        let v = g.validate().expect("graph valid");
        assert_eq!(v.sample_rate, 48_000);
    }

    // The frontend sends the engine format camelCased next to the graph.
    #[test]
    fn engine_format_arrives_from_the_frontend_payload() {
        let g: GraphSpec = serde_json::from_value(serde_json::json!({
            "nodes": [],
            "edges": [],
            "sampleRate": 96_000,
            "bufferFrames": 64
        }))
        .expect("payload parses");
        assert_eq!(g.sample_rate, Some(96_000));
        assert_eq!(g.buffer_frames, Some(64));
    }

    #[test]
    fn default_buffer_is_256_frames() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![speaker("s")],
            edges: vec![],
        };
        assert_eq!(g.validate().expect("graph valid").buffer_frames, 256);
    }

    #[test]
    fn every_offered_buffer_size_is_accepted() {
        for n in BUFFER_FRAME_OPTIONS {
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: Some(n),
                control_revision: None,
                nodes: vec![speaker("s")],
                edges: vec![],
            };
            assert_eq!(g.validate().expect("graph valid").buffer_frames, n);
        }
        assert_eq!(
            *BUFFER_FRAME_OPTIONS.last().unwrap() as usize,
            MAX_BUFFER_FRAMES
        );
    }

    #[test]
    fn unsupported_buffer_size_is_a_validation_error() {
        for n in [0, 1, 48, 100, 4096] {
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: Some(n),
                control_revision: None,
                nodes: vec![speaker("s")],
                edges: vec![],
            };
            assert!(g.validate().is_err(), "{n} frames must be rejected");
        }
    }

    #[test]
    fn custom_sample_rate_is_preserved() {
        for sr in [44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 384_000] {
            let g = GraphSpec {
                sample_rate: Some(sr),
                buffer_frames: None,
                control_revision: None,
                nodes: vec![speaker("s")],
                edges: vec![],
            };
            let v = g.validate().expect("graph valid");
            assert_eq!(v.sample_rate, sr);
        }
    }

    #[test]
    fn out_of_bounds_sample_rate_is_rejected() {
        for sr in [0, 4_000, 7_999, 384_001, 1_000_000] {
            let g = GraphSpec {
                sample_rate: Some(sr),
                buffer_frames: None,
                control_revision: None,
                nodes: vec![speaker("s")],
                edges: vec![],
            };
            assert!(g.validate().is_err());
        }
    }

    #[test]
    fn edge_to_unknown_node_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m")],
            edges: vec![edge("e", "m", "audio:main", "ghost", "audio:main")],
        };
        assert!(g.validate().is_err());
    }

    #[test]
    fn duplicate_graph_ids_are_rejected_before_routing() {
        let duplicate_nodes = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("same"), speaker("same")],
            edges: vec![],
        };
        let error = duplicate_nodes.validate().expect_err("duplicate node id");
        assert!(format!("{error}").contains("duplicate node id \"same\""));

        let duplicate_edges = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), speaker("s")],
            edges: vec![
                edge("same", "m", "audio:main", "s", "audio:ch1"),
                edge("same", "m", "audio:main", "s", "audio:ch2"),
            ],
        };
        let error = duplicate_edges.validate().expect_err("duplicate edge id");
        assert!(format!("{error}").contains("duplicate edge id \"same\""));
    }

    #[test]
    fn edge_into_input_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), mic("m2")],
            edges: vec![edge("e", "m", "audio:main", "m2", "audio:main")],
        };
        let err = g.validate().expect_err("edges into inputs are nonsense");
        assert!(format!("{err}").contains("points into input"));
    }

    #[test]
    fn edge_from_output_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![speaker("s"), speaker("s2")],
            edges: vec![edge("e", "s", "audio:main", "s2", "audio:main")],
        };
        // An output feeding an output trips the output-source check (targets
        // aren't inputs, so the input-role rule doesn't fire first).
        let err = g.validate().expect_err("edge from output");
        assert!(format!("{err}").contains("starts from output"));
    }

    #[test]
    fn no_destination_at_all_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), gain_node("g")],
            edges: vec![edge("e", "m", "audio:main", "g", "audio:main")],
        };
        let err = g.validate().expect_err("no output, no meter");
        assert!(format!("{err}").contains("no routing"));
    }

    #[test]
    fn cycle_between_effects_is_rejected() {
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), gain_node("g1"), gain_node("g2"), speaker("s")],
            edges: vec![
                edge("e1", "m", "audio:main", "g1", "audio:main"),
                edge("e2", "g1", "audio:main", "g2", "audio:main"),
                edge("e3", "g2", "audio:main", "g1", "audio:main"),
                edge("e4", "g2", "audio:main", "s", "audio:main"),
            ],
        };
        let err = g.validate().expect_err("cycle");
        assert!(format!("{err}").contains("cycle"));
    }

    #[test]
    fn routed_input_missing_device_fails_loudly() {
        let mut mic_node = mic("m");
        mic_node.data = serde_json::json!({}); // no deviceId
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic_node, speaker("s")],
            edges: vec![edge("e", "m", "audio:main", "s", "audio:main")],
        };
        let err = g.validate().expect_err("routed mic without device");
        assert!(format!("{err}").contains("no device selected"));
    }

    #[test]
    fn unrouted_input_missing_device_is_dropped_silently() {
        let mut mic_node = mic("m");
        mic_node.data = serde_json::json!({});
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic_node, mic("m2"), speaker("s")],
            edges: vec![edge("e1", "m2", "audio:main", "s", "audio:main")],
        };
        let v = g.validate().expect("unrouted mic is kept but not resolved");
        assert_eq!(v.inputs.len(), 1);
        assert_eq!(v.inputs[0].id, "m2");
    }

    #[test]
    fn unrouted_output_without_device_is_dropped() {
        let mut sp = speaker("s");
        sp.data = serde_json::json!({});
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), sp, speaker("s2")],
            edges: vec![edge("e2", "m", "audio:main", "s2", "audio:main")],
        };
        let v = g.validate().expect("valid");
        assert_eq!(v.outputs.len(), 1);
        assert_eq!(v.outputs[0].id, "s2");
    }

    #[test]
    fn routed_output_missing_device_fails() {
        let mut sp = speaker("s");
        sp.data = serde_json::json!({});
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), sp],
            edges: vec![edge("e", "m", "audio:main", "s", "audio:main")],
        };
        let err = g.validate().expect_err("routed speaker without device");
        assert!(format!("{err}").contains("Speaker has no device"));
    }

    #[test]
    fn system_audio_defaults_volume_and_exclude() {
        let sys = node("sys", NodeKind::SystemAudio, serde_json::json!({}));
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![sys, speaker("s")],
            edges: vec![edge("e", "sys", "audio:main", "s", "audio:main")],
        };
        let v = g.validate().expect("valid");
        assert_eq!(v.inputs[0].volume, 1.0);
        assert!(
            matches!(&v.inputs[0].spec, InputSpec::SystemAudio { exclude_current_app } if *exclude_current_app)
        );
    }

    #[test]
    fn file_recording_new_mode_refuses_existing_file() {
        let dir = std::env::temp_dir();
        let path = dir.join(format!("splitwave-test-{}.wav", std::process::id()));
        std::fs::write(&path, b"x").expect("create file");
        let rec = node(
            "rec",
            NodeKind::FileRecording,
            serde_json::json!({
                "filePath": path.to_str().unwrap(),
                "mode": "new",
                "format": { "kind": "wav", "bitDepth": "f32" },
                "channels": 2
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), rec],
            edges: vec![edge("e", "m", "audio:main", "rec", "audio:main")],
        };
        let err = g.validate().expect_err("new mode + existing file");
        assert!(format!("{err}").contains("already exists"));
        std::fs::remove_file(&path).ok();
    }

    #[test]
    fn file_recording_missing_directory_is_a_choose_file_error() {
        let rec = node(
            "rec",
            NodeKind::FileRecording,
            serde_json::json!({
                "filePath": "/nonexistent-dir-xyz/test.wav",
                "mode": "overwrite",
                "format": { "kind": "wav", "bitDepth": "f32" },
                "channels": 2
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), rec],
            edges: vec![edge("e", "m", "audio:main", "rec", "audio:main")],
        };
        let err = g.validate().expect_err("missing dir");
        assert!(format!("{err}").contains("choose-file"));
    }

    #[test]
    fn file_recording_append_is_wav_aiff_only() {
        let rec = node(
            "rec",
            NodeKind::FileRecording,
            serde_json::json!({
                "filePath": "/tmp/splitwave-test-append.flac",
                "mode": "append",
                "format": { "kind": "flac", "bitDepth": "i24", "compression": "default" },
                "channels": 2
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), rec],
            edges: vec![edge("e", "m", "audio:main", "rec", "audio:main")],
        };
        let err = g.validate().expect_err("append flac");
        assert!(format!("{err}").contains("WAV/AIFF"), "actual: {err}");
    }

    #[test]
    fn file_recording_channel_bounds() {
        // FLAC caps at 8; WAV/AIFF allow up to 512.
        for channels in [0u16, 9u16] {
            let rec = node(
                "rec",
                NodeKind::FileRecording,
                serde_json::json!({
                    "filePath": "/tmp/splitwave-test.flac",
                    "mode": "overwrite",
                    "format": { "kind": "flac", "bitDepth": "i24", "compression": "default" },
                    "channels": channels
                }),
            );
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: None,
                control_revision: None,
                nodes: vec![mic("m"), rec],
                edges: vec![edge("e", "m", "audio:main", "rec", "audio:main")],
            };
            assert!(g.validate().is_err(), "channels {channels}");
        }
        for channels in [0u16, 513u16] {
            let rec = node(
                "rec",
                NodeKind::FileRecording,
                serde_json::json!({
                    "filePath": "/tmp/splitwave-test.wav",
                    "mode": "overwrite",
                    "format": { "kind": "wav", "bitDepth": "f32" },
                    "channels": channels
                }),
            );
            let g = GraphSpec {
                sample_rate: None,
                buffer_frames: None,
                control_revision: None,
                nodes: vec![mic("m"), rec],
                edges: vec![edge("e", "m", "audio:main", "rec", "audio:main")],
            };
            assert!(g.validate().is_err(), "channels {channels}");
        }
    }

    #[test]
    fn file_recording_sample_rate_bounds() {
        let rec = node(
            "rec",
            NodeKind::FileRecording,
            serde_json::json!({
                "filePath": "/tmp/splitwave-test.wav",
                "mode": "overwrite",
                "format": { "kind": "wav", "bitDepth": "f32" },
                "channels": 2,
                "sampleRate": 500_000
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), rec],
            edges: vec![edge("e", "m", "audio:main", "rec", "audio:main")],
        };
        assert!(g.validate().is_err());
    }

    #[test]
    fn net_sender_rejects_bad_ip_and_clamps_channels() {
        let bad = node(
            "net",
            NodeKind::NetSender,
            serde_json::json!({
                "targetIp": "not-an-ip",
                "port": 5000,
                "codec": "pcm-f32",
                "opusBitrate": 96_000,
                "opusApplication": "audio",
                "channels": 2
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), bad],
            edges: vec![edge("e", "m", "audio:main", "net", "audio:ch1")],
        };
        let err = g.validate().expect_err("bad ip");
        assert!(format!("{err}").contains("invalid target IP"));

        let good = node(
            "net",
            NodeKind::NetSender,
            serde_json::json!({
                "targetIp": "127.0.0.1",
                "port": 5000,
                "codec": "pcm-f32",
                "opusBitrate": 96_000,
                "opusApplication": "audio",
                "channels": 1000
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), good],
            edges: vec![edge("e", "m", "audio:main", "net", "audio:ch1")],
        };
        let v = g.validate().expect("valid");
        assert!(matches!(
            &v.outputs[0].spec,
            OutputSpec::NetSender { channels, .. } if *channels == 255
        ));
    }

    #[test]
    fn opus_net_sender_drops_pinned_sample_rate() {
        let good = node(
            "net",
            NodeKind::NetSender,
            serde_json::json!({
                "targetIp": "127.0.0.1",
                "port": 5000,
                "codec": "opus",
                "opusBitrate": 96_000,
                "opusApplication": "audio",
                "channels": 2,
                "sampleRate": 96000
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![mic("m"), good],
            edges: vec![edge("e", "m", "audio:main", "net", "audio:ch1")],
        };
        let v = g.validate().expect("valid");
        assert!(matches!(
            &v.outputs[0].spec,
            OutputSpec::NetSender {
                sample_rate: None,
                ..
            }
        ));
    }

    #[test]
    fn effect_with_broken_data_is_rejected() {
        let bad_gain = node("g", NodeKind::Gain, serde_json::json!({ "gainDb": "loud" }));
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![bad_gain, speaker("s")],
            edges: vec![edge("e", "g", "audio:main", "s", "audio:main")],
        };
        let err = g.validate().expect_err("gain with string db");
        assert!(format!("{err}").contains("invalid Gain data"));
    }

    #[test]
    fn plugin_node_resolves_to_plugin_spec() {
        let plugin = node(
            "p",
            NodeKind::Plugin,
            serde_json::json!({
                "format": "vst3",
                "path": "/tmp/never.vst3",
                "pluginId": "abc",
                "bypassed": false
            }),
        );
        let g = GraphSpec {
            sample_rate: None,
            buffer_frames: None,
            control_revision: None,
            nodes: vec![plugin, speaker("s")],
            edges: vec![edge("e", "p", "audio:main", "s", "audio:main")],
        };
        let v = g.validate().expect("valid");
        assert!(v.effects.iter().any(|e| matches!(
            &e.spec,
            EffectSpec::Plugin { path, plugin_id, .. } if path == "/tmp/never.vst3" && plugin_id == "abc"
        )));
    }

    #[test]
    fn defaults_are_reachable() {
        assert!(matches!(
            RecordingFormat::default(),
            RecordingFormat::Wav {
                bit_depth: WavBitDepth::F32
            }
        ));
        assert_eq!(RecordingMode::default(), RecordingMode::New);
    }
}
