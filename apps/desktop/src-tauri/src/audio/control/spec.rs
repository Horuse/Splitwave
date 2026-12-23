//! What the control layer reads from the graph: its nodes and dashed cables.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::audio::graph::{
    parse, AudioFileData, EdgeSpec, IfData, MuteData, NodeKind, NodeSpec, SelectData, SwitchData,
};
use crate::audio::port::Port;
use crate::error::AppResult;
use crate::midi::{MidiKind, MidiMessage};

const CUE_VOLUME_DEFAULT: f32 = 40.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum LogicOp {
    A,
    Not,
    And,
    Or,
    Xor,
    Nand,
    Nor,
    Xnor,
}

impl LogicOp {
    pub fn uses_b(self) -> bool {
        !matches!(self, LogicOp::A | LogicOp::Not)
    }

    pub fn evaluate(self, a: bool, b: bool) -> bool {
        match self {
            LogicOp::A => a,
            LogicOp::Not => !a,
            LogicOp::And => a && b,
            LogicOp::Or => a || b,
            LogicOp::Xor => a != b,
            LogicOp::Nand => !(a && b),
            LogicOp::Nor => !(a || b),
            LogicOp::Xnor => a == b,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TimerMode {
    Delay,
    Repeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum KeyInputSource {
    Keyboard,
    Midi,
}

/// A learned MIDI control: one note or CC on one channel of one device.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct MidiBinding {
    pub device: String,
    pub channel: u8,
    pub kind: MidiKind,
    pub number: u8,
}

impl MidiBinding {
    pub fn matches(&self, m: &MidiMessage) -> bool {
        self.device == m.device
            && self.channel == m.channel
            && self.kind == m.kind
            && self.number == m.number
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct KeyInputData {
    #[ts(optional)]
    pub source: Option<KeyInputSource>,
    #[ts(optional)]
    pub hotkey: Option<String>,
    #[ts(optional)]
    pub midi: Option<MidiBinding>,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ToggleData {
    #[serde(default)]
    pub on: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct CycleData {
    pub steps: u32,
    pub step: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct TimerData {
    pub mode: TimerMode,
    pub ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LogicData {
    pub op: LogicOp,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct LevelTriggerData {
    #[serde(default = "default_threshold")]
    pub threshold_db: f64,
    #[serde(default = "default_hold")]
    pub hold_ms: f64,
}

fn default_threshold() -> f64 {
    -40.0
}
fn default_hold() -> f64 {
    300.0
}

#[derive(Deserialize)]
struct IfOp {
    op: Option<LogicOp>,
}

/// The sound a Mute makes when a control input flips it.
#[derive(Debug, Clone, PartialEq)]
pub struct Cue {
    pub device_id: String,
    pub gain: f32,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CueData {
    #[serde(default)]
    cue_enabled: bool,
    cue_device_id: Option<String>,
    cue_volume: Option<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ControlNode {
    Hotkey(Option<String>),
    Midi(Option<MidiBinding>),
    Toggle(ToggleData),
    Cycle(CycleData),
    Timer(TimerData),
    Logic(LogicOp),
    LevelTrigger(LevelTriggerData),
    If {
        op: LogicOp,
        selected: u32,
    },
    /// A Switch or a Select: a rising edge on `selectK` picks branch K.
    Branches {
        count: u32,
        selected: u32,
    },
    Mute {
        muted: bool,
        cue: Option<Cue>,
    },
    AudioFile {
        loop_enabled: bool,
    },
}

impl ControlNode {
    fn read(n: &NodeSpec) -> AppResult<Option<Self>> {
        Ok(Some(match n.kind {
            NodeKind::KeyInput => {
                let d: KeyInputData = parse(&n.data, "KeyInput")?;
                match d.source.unwrap_or(KeyInputSource::Keyboard) {
                    KeyInputSource::Keyboard => ControlNode::Hotkey(d.hotkey),
                    KeyInputSource::Midi => ControlNode::Midi(d.midi),
                }
            }
            NodeKind::Toggle => ControlNode::Toggle(parse(&n.data, "Toggle")?),
            NodeKind::Cycle => ControlNode::Cycle(parse(&n.data, "Cycle")?),
            NodeKind::Timer => ControlNode::Timer(parse(&n.data, "Timer")?),
            NodeKind::Logic => ControlNode::Logic(parse::<LogicData>(&n.data, "Logic")?.op),
            NodeKind::LevelTrigger => ControlNode::LevelTrigger(parse(&n.data, "LevelTrigger")?),
            NodeKind::If => ControlNode::If {
                op: parse::<IfOp>(&n.data, "If")?.op.unwrap_or(LogicOp::A),
                selected: parse::<IfData>(&n.data, "If")?.selected,
            },
            NodeKind::Switch => {
                let d: SwitchData = parse(&n.data, "Switch")?;
                ControlNode::Branches {
                    count: d.outputs,
                    selected: d.selected,
                }
            }
            NodeKind::Select => {
                let d: SelectData = parse(&n.data, "Select")?;
                ControlNode::Branches {
                    count: d.inputs,
                    selected: d.selected,
                }
            }
            NodeKind::Mute => {
                let cue: CueData = parse(&n.data, "Mute")?;
                ControlNode::Mute {
                    muted: parse::<MuteData>(&n.data, "Mute")?.muted,
                    cue: cue
                        .cue_device_id
                        .filter(|_| cue.cue_enabled)
                        .map(|device_id| Cue {
                            device_id,
                            gain: cue.cue_volume.unwrap_or(CUE_VOLUME_DEFAULT) / 100.0,
                        }),
                }
            }
            NodeKind::AudioFile => ControlNode::AudioFile {
                loop_enabled: parse::<AudioFileData>(&n.data, "AudioFile")?.loop_enabled,
            },
            _ => return Ok(None),
        }))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cable {
    pub source: String,
    pub source_port: String,
    pub target: String,
    pub target_port: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct ControlSpec {
    pub nodes: Vec<(String, ControlNode)>,
    pub cables: Vec<Cable>,
}

impl ControlSpec {
    pub fn read(nodes: &[NodeSpec], edges: &[EdgeSpec]) -> AppResult<Self> {
        let mut spec = Self::default();
        for n in nodes {
            if let Some(node) = ControlNode::read(n)? {
                spec.nodes.push((n.id.clone(), node));
            }
        }
        for e in edges {
            if let (Port::Control(s), Port::Control(t)) = (&e.source_handle, &e.target_handle) {
                spec.cables.push(Cable {
                    source: e.source.clone(),
                    source_port: s.clone(),
                    target: e.target.clone(),
                    target_port: t.clone(),
                });
            }
        }
        Ok(spec)
    }
}
