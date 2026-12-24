//! The control layer's logic, free of threads and devices: events and the
//! current time go in, changed signals and actions come out. The demo pages run
//! a TypeScript twin (`packages/nodes/src/engine/control_sim.ts`); both answer
//! to `packages/nodes/fixtures/control.json`.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use serde_json::Value;
use ts_rs::TS;

use super::spec::{Cable, ControlNode, ControlSpec, Cue, TimerMode};
use crate::midi::{MidiKind, MidiMessage};

/// A signal is a level from 0 to 1; a node that only knows on and off reads it
/// against this.
const HIGH: f32 = 0.5;
/// Long enough for anything downstream to see the rising edge.
const PULSE_MS: f64 = 50.0;
/// Pedals and buttons send 0 or 127; a knob counts as on past halfway.
const CC_ON: u8 = 64;
/// Passes a change may take to settle. Only a feedback loop needs more.
const MAX_PASSES: usize = 64;
/// An input unwired while loud is metered no more, so its trigger must let go
/// by itself. Longer than a graph rebuild leaves the meters silent.
const METER_LOST_MS: f64 = 500.0;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    Hotkey {
        key: String,
        pressed: bool,
    },
    Midi(MidiMessage),
    /// A MIDI device was unplugged; whatever it held is let go.
    MidiLost(String),
    /// Linear peak at a Level Trigger's input.
    Level {
        node: String,
        peak: f32,
    },
}

/// A node setting the control layer can change while the pipeline runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum StatePatch {
    On(bool),
    Step(u32),
    Selected(u32),
    Muted(bool),
    LoopEnabled(bool),
}

impl StatePatch {
    /// The settings of this kind in a UI patch of node data.
    pub fn read(data: &Value) -> Vec<Self> {
        let flag = |k: &str| data.get(k).and_then(Value::as_bool);
        let index = |k: &str| {
            data.get(k)
                .and_then(Value::as_u64)
                .and_then(|v| u32::try_from(v).ok())
        };
        [
            flag("on").map(StatePatch::On),
            index("step").map(StatePatch::Step),
            index("selected").map(StatePatch::Selected),
            flag("muted").map(StatePatch::Muted),
            flag("loopEnabled").map(StatePatch::LoopEnabled),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileAction {
    Play,
    Stop,
    Back,
    Forward,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    State { node: String, patch: StatePatch },
    File { node: String, action: FileAction },
    Cue { cue: Cue, muted: bool },
}

#[derive(Debug, Default, PartialEq)]
pub struct Output {
    /// `(node, port, level)` for every signal that moved.
    pub signals: Vec<(String, String, f32)>,
    pub actions: Vec<Action>,
    /// A feedback loop kept flipping and was cut off.
    pub unsettled: bool,
}

struct Node {
    kind: ControlNode,
    /// Level the outside world holds a source at: a key, a trigger.
    level: f32,
    /// Inputs as last seen, for rising edges.
    was_high: HashMap<String, bool>,
    /// When a running Timer last started counting.
    since: Option<f64>,
    pulse_until: Option<f64>,
    last_above: f64,
    last_metered: f64,
    /// What a wired `open` or condition last asked for. It acts when this
    /// changes, so a click in the UI holds until the input moves again.
    asked: Option<bool>,
}

impl Node {
    fn new(kind: ControlNode) -> Self {
        Self {
            kind,
            level: 0.0,
            was_high: HashMap::new(),
            since: None,
            pulse_until: None,
            last_above: f64::NEG_INFINITY,
            last_metered: f64::NEG_INFINITY,
            asked: None,
        }
    }

    fn state(&self) -> Option<StatePatch> {
        Some(match &self.kind {
            ControlNode::Toggle(d) => StatePatch::On(d.on),
            ControlNode::Cycle(d) => StatePatch::Step(d.step),
            ControlNode::If { selected, .. } | ControlNode::Branches { selected, .. } => {
                StatePatch::Selected(*selected)
            }
            ControlNode::Mute { muted, .. } => StatePatch::Muted(*muted),
            ControlNode::AudioFile { loop_enabled } => StatePatch::LoopEnabled(*loop_enabled),
            _ => return None,
        })
    }

    /// Whether `patch` belongs to this node and is within its range.
    fn set_state(&mut self, patch: StatePatch) -> bool {
        match (&mut self.kind, patch) {
            (ControlNode::Toggle(d), StatePatch::On(v)) => d.on = v,
            (ControlNode::Cycle(d), StatePatch::Step(v)) if (1..=d.steps).contains(&v) => {
                d.step = v
            }
            (ControlNode::If { selected, .. }, StatePatch::Selected(v)) if v == 1 || v == 2 => {
                *selected = v
            }
            (ControlNode::Branches { selected, count }, StatePatch::Selected(v))
                if (1..=*count).contains(&v) =>
            {
                *selected = v
            }
            (ControlNode::Mute { muted, .. }, StatePatch::Muted(v)) => *muted = v,
            (ControlNode::AudioFile { loop_enabled }, StatePatch::LoopEnabled(v)) => {
                *loop_enabled = v
            }
            _ => return false,
        }
        true
    }
}

#[derive(Default)]
pub struct Evaluator {
    nodes: BTreeMap<String, Node>,
    cables: Vec<Cable>,
    signals: BTreeMap<(String, String), f32>,
}

fn step_port(k: u32) -> String {
    format!("step{k}")
}

fn select_port(k: u32) -> String {
    format!("select{k}")
}

fn level(on: bool) -> f32 {
    f32::from(u8::from(on))
}

impl Evaluator {
    /// Takes the graph as it now is. A node already here keeps what it was
    /// doing; `keep_state` also keeps the settings the control layer owns, for
    /// a graph drawn up before the last change it made.
    pub fn apply(&mut self, spec: &ControlSpec, keep_state: bool, now: f64) -> Output {
        let mut old = std::mem::take(&mut self.nodes);
        for (id, kind) in &spec.nodes {
            let mut node = Node::new(kind.clone());
            if let Some(prev) = old.remove(id) {
                if std::mem::discriminant(&prev.kind) == std::mem::discriminant(kind) {
                    if keep_state {
                        if let Some(state) = prev.state() {
                            node.set_state(state);
                        }
                    }
                    let rebound = matches!(kind, ControlNode::Hotkey(_) | ControlNode::Midi(_))
                        && prev.kind != *kind;
                    let restarted = matches!(kind, ControlNode::Timer(_)) && prev.kind != *kind;
                    if !rebound {
                        node.level = prev.level;
                    }
                    if !restarted {
                        node.since = prev.since;
                        node.pulse_until = prev.pulse_until;
                    }
                    node.was_high = prev.was_high;
                    node.last_above = prev.last_above;
                    node.last_metered = prev.last_metered;
                    node.asked = prev.asked;
                }
            }
            self.nodes.insert(id.clone(), node);
        }
        let rewired: Vec<(String, String)> = spec
            .cables
            .iter()
            .filter(|c| !self.cables.contains(c))
            .map(|c| (c.target.clone(), c.target_port.clone()))
            .collect();
        self.cables = spec.cables.clone();

        // A cable plugged into a high signal is not a press: the input starts
        // from the level it finds.
        let mut out = Output::default();
        self.settle_logic(&mut out);
        for (target, port) in rewired {
            let high = self.is_high(&target, &port);
            if let Some(node) = self.nodes.get_mut(&target) {
                node.was_high.insert(port, high);
            }
        }
        self.settle(now, &mut out);
        out
    }

    pub fn handle(&mut self, event: &Event, now: f64) -> Output {
        let mut moved = false;
        for (id, node) in &mut self.nodes {
            let before = node.level;
            match (&node.kind, event) {
                (ControlNode::Hotkey(Some(k)), Event::Hotkey { key, pressed }) if k == key => {
                    node.level = level(*pressed)
                }
                (ControlNode::Midi(Some(b)), Event::Midi(m)) if b.matches(m) => {
                    node.level = level(match m.kind {
                        MidiKind::Note => m.value > 0,
                        MidiKind::Cc => m.value >= CC_ON,
                    })
                }
                (ControlNode::Midi(Some(b)), Event::MidiLost(device)) if b.device == *device => {
                    node.level = 0.0
                }
                (ControlNode::LevelTrigger(d), Event::Level { node: at, peak }) if at == id => {
                    node.last_metered = now;
                    let db = if *peak <= 1e-6 {
                        f64::NEG_INFINITY
                    } else {
                        20.0 * f64::from(*peak).log10()
                    };
                    if db >= d.threshold_db {
                        node.last_above = now;
                        node.level = 1.0;
                    } else if now - node.last_above > d.hold_ms {
                        node.level = 0.0;
                    }
                }
                _ => {}
            }
            moved |= node.level != before;
        }
        // Meters and controllers report far more than anything listens for.
        if !moved {
            return Output::default();
        }
        self.advance(now)
    }

    /// Runs whatever timers are due at `now`.
    pub fn advance(&mut self, now: f64) -> Output {
        let mut out = Output::default();
        self.settle(now, &mut out);
        out
    }

    /// A change made in the UI. It is reported like any other: a change made
    /// here just before may still be on its way and would otherwise land last.
    pub fn set(&mut self, node: &str, patch: StatePatch, now: f64) -> Output {
        let mut out = Output::default();
        if self.nodes.get_mut(node).is_some_and(|n| n.set_state(patch)) {
            out.actions.push(Action::State {
                node: node.to_owned(),
                patch,
            });
        }
        self.settle(now, &mut out);
        out
    }

    /// When `advance` next has something to do.
    pub fn deadline(&self) -> Option<f64> {
        self.nodes
            .values()
            .filter_map(|n| {
                let d = match &n.kind {
                    ControlNode::Timer(d) => d,
                    ControlNode::LevelTrigger(_) if n.level >= HIGH => {
                        return Some(n.last_metered + METER_LOST_MS)
                    }
                    _ => return None,
                };
                let due = n
                    .since
                    .filter(|_| d.mode == TimerMode::Repeat || n.level < HIGH)
                    .map(|s| s + d.ms);
                [due, n.pulse_until].into_iter().flatten().reduce(f64::min)
            })
            .reduce(f64::min)
    }

    pub fn states(&self) -> impl Iterator<Item = (&str, StatePatch)> {
        self.nodes
            .iter()
            .filter_map(|(id, n)| n.state().map(|s| (id.as_str(), s)))
    }

    pub fn signals(&self) -> impl Iterator<Item = (&str, &str, f32)> {
        self.signals
            .iter()
            .map(|((id, port), v)| (id.as_str(), port.as_str(), *v))
    }

    /// The combinations Key Inputs listen for, each once.
    pub fn hotkeys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .nodes
            .values()
            .filter_map(|n| match &n.kind {
                ControlNode::Hotkey(k) => k.clone(),
                _ => None,
            })
            .collect();
        keys.sort();
        keys.dedup();
        keys
    }

    /// The Key Inputs bound to `key`.
    pub fn nodes_on_hotkey<'a>(&'a self, key: &'a str) -> impl Iterator<Item = &'a str> {
        self.nodes.iter().filter_map(move |(id, n)| {
            matches!(&n.kind, ControlNode::Hotkey(Some(k)) if k == key).then_some(id.as_str())
        })
    }

    /// The highest signal wired into the input; `None` with nothing wired.
    fn input(&self, node: &str, port: &str) -> Option<f32> {
        self.cables
            .iter()
            .filter(|c| c.target == node && c.target_port == port)
            .map(|c| {
                self.signals
                    .get(&(c.source.clone(), c.source_port.clone()))
                    .copied()
                    .unwrap_or(0.0)
            })
            .reduce(f32::max)
    }

    fn is_high(&self, node: &str, port: &str) -> bool {
        self.input(node, port).is_some_and(|v| v >= HIGH)
    }

    fn settle(&mut self, now: f64, out: &mut Output) {
        let ids: Vec<String> = self.nodes.keys().cloned().collect();
        for _ in 0..MAX_PASSES {
            self.settle_logic(out);
            // Every node reads the same settled signals, so the order they run
            // in does not matter.
            let mut acted = false;
            for id in &ids {
                acted |= self.run(id, now, out);
            }
            if !self.publish(out) && !acted {
                return;
            }
        }
        out.unsettled = true;
    }

    /// Publishes every output until the Logic nodes stop changing.
    fn settle_logic(&mut self, out: &mut Output) {
        for _ in 0..MAX_PASSES {
            if !self.publish(out) {
                return;
            }
        }
        out.unsettled = true;
    }

    /// Writes each node's outputs; true if any moved.
    fn publish(&mut self, out: &mut Output) -> bool {
        let mut next: BTreeMap<(String, String), f32> = BTreeMap::new();
        for (id, node) in &self.nodes {
            let mut emit = |port: String, v: f32| {
                next.insert((id.clone(), port), v);
            };
            match &node.kind {
                ControlNode::Hotkey(_)
                | ControlNode::Midi(_)
                | ControlNode::Timer(_)
                | ControlNode::LevelTrigger(_) => emit("out".into(), node.level),
                ControlNode::Toggle(d) => emit("out".into(), level(d.on)),
                ControlNode::Cycle(d) => {
                    for k in 1..=d.steps {
                        emit(step_port(k), level(k == d.step));
                    }
                }
                ControlNode::Logic(op) => emit(
                    "out".into(),
                    level(op.evaluate(self.is_high(id, "a"), self.is_high(id, "b"))),
                ),
                _ => {}
            }
        }
        let mut moved = false;
        for (key, v) in &next {
            if self.signals.get(key) != Some(v) {
                moved = true;
                record(out, key, *v);
            }
        }
        for key in self.signals.keys().filter(|k| !next.contains_key(*k)) {
            moved = true;
            record(out, key, 0.0);
        }
        self.signals = next;
        moved
    }

    /// Reacts to a node's inputs and clock; true if its state changed.
    fn run(&mut self, id: &str, now: f64, out: &mut Output) -> bool {
        let ports: Vec<String> = match &self.nodes[id].kind {
            ControlNode::Toggle(_) => vec!["in".into()],
            ControlNode::Cycle(_) => vec!["next".into(), "reset".into()],
            ControlNode::Branches { count, .. } => (1..=*count).map(select_port).collect(),
            ControlNode::AudioFile { .. } => ["play", "stop", "back", "forward", "loop"]
                .map(String::from)
                .to_vec(),
            _ => Vec::new(),
        };
        let levels: Vec<bool> = ports.iter().map(|p| self.is_high(id, p)).collect();
        let start = self.is_high(id, "start");
        let open = self.input(id, "open").map(|v| v >= HIGH);
        let condition = match &self.nodes[id].kind {
            ControlNode::If { op, .. } => {
                let (a, b) = (self.input(id, "a"), self.input(id, "b"));
                let high = |v: Option<f32>| v.is_some_and(|v| v >= HIGH);
                (a.is_some() || (op.uses_b() && b.is_some())).then(|| op.evaluate(high(a), high(b)))
            }
            _ => None,
        };

        let node = self.nodes.get_mut(id).expect("ids come from the map");
        let before = node.state();
        let level_before = node.level;
        let mut rising = Vec::new();
        for (port, high) in ports.into_iter().zip(levels) {
            let was = node.was_high.insert(port.clone(), high).unwrap_or(false);
            if high && !was {
                rising.push(port);
            }
        }

        let mut cue_for = None;
        match &mut node.kind {
            ControlNode::Toggle(d) if !rising.is_empty() => d.on = !d.on,
            ControlNode::Cycle(d) => {
                for port in &rising {
                    d.step = if port == "next" {
                        d.step % d.steps + 1
                    } else {
                        1
                    };
                }
            }
            ControlNode::Branches { selected, count } => {
                if let Some(k) = (1..=*count)
                    .rev()
                    .find(|k| rising.contains(&select_port(*k)))
                {
                    *selected = k;
                }
            }
            ControlNode::AudioFile { loop_enabled } => {
                for port in &rising {
                    let action = match port.as_str() {
                        "play" => FileAction::Play,
                        "stop" => FileAction::Stop,
                        "back" => FileAction::Back,
                        "forward" => FileAction::Forward,
                        _ => {
                            *loop_enabled = !*loop_enabled;
                            continue;
                        }
                    };
                    out.actions.push(Action::File {
                        node: id.to_owned(),
                        action,
                    });
                }
            }
            ControlNode::If { selected, .. } => {
                if let Some(v) = condition.filter(|v| node.asked != Some(*v)) {
                    *selected = if v { 1 } else { 2 };
                }
                node.asked = condition;
            }
            ControlNode::Mute { muted, cue } => {
                if let Some(v) = open.filter(|v| node.asked != Some(*v)) {
                    if *muted == v {
                        cue_for = cue.clone();
                    }
                    *muted = !v;
                }
                node.asked = open;
            }
            ControlNode::LevelTrigger(_) if now - node.last_metered >= METER_LOST_MS => {
                node.level = 0.0;
            }
            ControlNode::Timer(d) => {
                if !start {
                    node.since = None;
                    node.pulse_until = None;
                    node.level = 0.0;
                } else {
                    let since = *node.since.get_or_insert(now);
                    if node.pulse_until.is_some_and(|t| now >= t) {
                        node.pulse_until = None;
                        node.level = 0.0;
                    }
                    if now - since >= d.ms {
                        match d.mode {
                            TimerMode::Delay => node.level = 1.0,
                            TimerMode::Repeat => {
                                // From the due time, so repeats do not drift;
                                // from now if the thread slept through one.
                                let due = since + d.ms;
                                node.since = Some(if now - due < d.ms { due } else { now });
                                node.level = 1.0;
                                node.pulse_until = Some(now + PULSE_MS.min(d.ms / 2.0));
                            }
                        }
                    }
                }
            }
            _ => {}
        }

        let after = node.state();
        if after != before {
            if let Some(patch) = after {
                out.actions.push(Action::State {
                    node: id.to_owned(),
                    patch,
                });
            }
        }
        if let (Some(cue), Some(StatePatch::Muted(muted))) = (cue_for, after) {
            out.actions.push(Action::Cue { cue, muted });
        }
        after != before || node.level != level_before
    }
}

fn record(out: &mut Output, key: &(String, String), v: f32) {
    match out
        .signals
        .iter_mut()
        .find(|(id, port, _)| *id == key.0 && *port == key.1)
    {
        Some(entry) => entry.2 = v,
        None => out.signals.push((key.0.clone(), key.1.clone(), v)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::{EdgeSpec, NodeSpec};
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Deserialize)]
    struct Case {
        name: String,
        nodes: Vec<NodeSpec>,
        cables: Vec<[String; 4]>,
        steps: Vec<Step>,
    }

    #[derive(Deserialize)]
    struct Step {
        at: f64,
        key: Option<(String, bool)>,
        midi: Option<MidiMessage>,
        level: Option<(String, f32)>,
        /// Signals that must stand at the given level after the step.
        #[serde(default)]
        signals: BTreeMap<String, f32>,
        /// Actions the step must produce, in order.
        #[serde(default)]
        actions: Vec<Value>,
    }

    fn describe(action: &Action) -> Value {
        match action {
            Action::State { node, patch } => json!([node, patch]),
            Action::File { node, action } => {
                json!([node, format!("{action:?}").to_lowercase()])
            }
            Action::Cue { muted, .. } => json!(["cue", muted]),
        }
    }

    fn spec(nodes: &[NodeSpec], cables: &[[String; 4]]) -> ControlSpec {
        let edges: Vec<EdgeSpec> = cables
            .iter()
            .enumerate()
            .map(|(i, [s, sp, t, tp])| EdgeSpec {
                id: format!("e{i}"),
                source: s.clone(),
                source_handle: format!("control:{sp}").parse().unwrap(),
                target: t.clone(),
                target_handle: format!("control:{tp}").parse().unwrap(),
            })
            .collect();
        ControlSpec::read(nodes, &edges).expect("valid control nodes")
    }

    fn graph(nodes: Value, cables: &[[&str; 4]]) -> ControlSpec {
        let nodes: Vec<NodeSpec> = serde_json::from_value(nodes).unwrap();
        let cables: Vec<[String; 4]> = cables.iter().map(|c| c.map(String::from)).collect();
        spec(&nodes, &cables)
    }

    fn press(key: &str, pressed: bool) -> Event {
        Event::Hotkey {
            key: key.into(),
            pressed,
        }
    }

    fn state(e: &Evaluator, id: &str) -> StatePatch {
        e.states().find(|(n, _)| *n == id).expect("has state").1
    }

    #[test]
    fn shared_fixtures() {
        let cases: Vec<Case> = serde_json::from_str(include_str!(
            "../../../../../../packages/nodes/fixtures/control.json"
        ))
        .expect("fixtures parse");
        for case in cases {
            let mut e = Evaluator::default();
            let mut pending = e.apply(&spec(&case.nodes, &case.cables), false, 0.0);
            for (i, step) in case.steps.iter().enumerate() {
                let mut actions = std::mem::take(&mut pending.actions);
                let event = if let Some((key, pressed)) = &step.key {
                    Some(press(key, *pressed))
                } else if let Some(m) = &step.midi {
                    Some(Event::Midi(m.clone()))
                } else {
                    step.level.as_ref().map(|(node, peak)| Event::Level {
                        node: node.clone(),
                        peak: *peak,
                    })
                };
                let out = match event {
                    Some(event) => e.handle(&event, step.at),
                    None => e.advance(step.at),
                };
                actions.extend(out.actions);
                let at = format!("{} step {i}", case.name);
                let got: Vec<Value> = actions.iter().map(describe).collect();
                assert_eq!(got, step.actions, "{at}: actions");
                for (key, want) in &step.signals {
                    let (id, port) = key.split_once('.').expect("node.port");
                    let got = e
                        .signals()
                        .find(|(n, p, _)| *n == id && *p == port)
                        .map(|s| s.2);
                    assert_eq!(got, Some(*want), "{at}: {key}");
                }
            }
        }
    }

    #[test]
    fn a_stale_graph_does_not_undo_a_press() {
        let g = graph(
            json!([
                { "id": "k", "kind": "keyInput", "data": { "hotkey": "F1" } },
                { "id": "t", "kind": "toggle", "data": { "on": false } }
            ]),
            &[["k", "out", "t", "in"]],
        );
        let mut e = Evaluator::default();
        e.apply(&g, false, 0.0);
        e.handle(&press("F1", true), 1.0);
        assert_eq!(state(&e, "t"), StatePatch::On(true));
        e.apply(&g, true, 2.0);
        assert_eq!(state(&e, "t"), StatePatch::On(true));
        e.apply(&g, false, 3.0);
        assert_eq!(state(&e, "t"), StatePatch::On(false), "an undo applies");
        assert!(
            e.advance(4.0).actions.is_empty(),
            "the held key is not a new press"
        );
    }

    #[test]
    fn wiring_a_held_key_is_not_a_press() {
        let nodes = json!([
            { "id": "k", "kind": "keyInput", "data": { "hotkey": "F1" } },
            { "id": "t", "kind": "toggle", "data": { "on": false } }
        ]);
        let mut e = Evaluator::default();
        e.apply(&graph(nodes.clone(), &[]), false, 0.0);
        e.handle(&press("F1", true), 1.0);
        let out = e.apply(&graph(nodes, &[["k", "out", "t", "in"]]), false, 2.0);
        assert!(out.actions.is_empty());
        e.handle(&press("F1", false), 3.0);
        assert_eq!(e.handle(&press("F1", true), 4.0).actions.len(), 1);
    }

    #[test]
    fn a_click_holds_until_the_wired_input_moves() {
        let g = graph(
            json!([
                { "id": "k", "kind": "keyInput", "data": { "hotkey": "F1" } },
                { "id": "m", "kind": "mute", "data": { "muted": true } }
            ]),
            &[["k", "out", "m", "open"]],
        );
        let mut e = Evaluator::default();
        e.apply(&g, false, 0.0);
        e.set("m", StatePatch::Muted(false), 1.0);
        assert_eq!(state(&e, "m"), StatePatch::Muted(false));
        e.handle(&press("F1", true), 2.0);
        e.handle(&press("F1", false), 3.0);
        assert_eq!(state(&e, "m"), StatePatch::Muted(true));
    }

    #[test]
    fn a_click_is_reported_after_the_change_it_overrides() {
        let g = graph(
            json!([
                { "id": "k", "kind": "keyInput", "data": { "hotkey": "F1" } },
                { "id": "m", "kind": "mute", "data": { "muted": true } }
            ]),
            &[["k", "out", "m", "open"]],
        );
        let muted = |on| Action::State {
            node: "m".into(),
            patch: StatePatch::Muted(on),
        };
        let mut e = Evaluator::default();
        e.apply(&g, false, 0.0);
        assert_eq!(e.handle(&press("F1", true), 1.0).actions, [muted(false)]);
        let click = e.set("m", StatePatch::Muted(true), 1.0);
        assert_eq!(click.actions, [muted(true)]);
        assert!(e.set("k", StatePatch::Muted(true), 1.0).actions.is_empty());
    }

    #[test]
    fn unplugging_a_midi_device_lets_its_notes_go() {
        let g = graph(
            json!([{ "id": "k", "kind": "keyInput", "data": {
                "source": "midi",
                "midi": { "device": "Pad", "channel": 1, "kind": "note", "number": 60 }
            } }]),
            &[],
        );
        let mut e = Evaluator::default();
        e.apply(&g, false, 0.0);
        let note = MidiMessage {
            device: "Pad".into(),
            channel: 1,
            kind: MidiKind::Note,
            number: 60,
            value: 100,
        };
        e.handle(&Event::Midi(note), 1.0);
        assert!(e
            .handle(&Event::MidiLost("Other".into()), 2.0)
            .signals
            .is_empty());
        assert_eq!(
            e.handle(&Event::MidiLost("Pad".into()), 3.0).signals,
            [("k".into(), "out".into(), 0.0)]
        );
    }

    #[test]
    fn rebinding_a_held_key_releases_it() {
        let bound = |key: &str| {
            graph(
                json!([{ "id": "k", "kind": "keyInput", "data": { "hotkey": key } }]),
                &[],
            )
        };
        let mut e = Evaluator::default();
        e.apply(&bound("F1"), false, 0.0);
        e.handle(&press("F1", true), 1.0);
        let out = e.apply(&bound("F2"), false, 2.0);
        assert_eq!(out.signals, [("k".into(), "out".into(), 0.0)]);
    }

    #[test]
    fn a_feedback_loop_is_cut_off() {
        let g = graph(
            json!([{ "id": "n", "kind": "logic", "data": { "op": "not" } }]),
            &[["n", "out", "n", "a"]],
        );
        assert!(Evaluator::default().apply(&g, false, 0.0).unsettled);
    }

    #[test]
    fn deadlines_follow_the_timers() {
        let g = graph(
            json!([
                { "id": "k", "kind": "keyInput", "data": { "hotkey": "F1" } },
                { "id": "t", "kind": "timer", "data": { "mode": "repeat", "ms": 200 } }
            ]),
            &[["k", "out", "t", "start"]],
        );
        let mut e = Evaluator::default();
        e.apply(&g, false, 0.0);
        assert_eq!(e.deadline(), None);
        e.handle(&press("F1", true), 10.0);
        assert_eq!(e.deadline(), Some(210.0));
        e.advance(210.0);
        assert_eq!(e.deadline(), Some(260.0), "the pulse ends first");
        e.advance(260.0);
        assert_eq!(e.deadline(), Some(410.0));
        e.handle(&press("F1", false), 300.0);
        assert_eq!(e.deadline(), None);
    }
}
