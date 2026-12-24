//! The thread that runs the control layer of the running pipeline. It alone
//! owns the evaluator: key handlers, the MIDI and meter threads and the engine
//! all post to it, so changes reach the UI in the order they happened.
//!
//! It never waits for the engine thread, which waits for it on every graph.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::json;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};
use tracing::warn;
use ts_rs::TS;

use super::eval::{Action, Evaluator, Event, FileAction, Output, StatePatch};
use super::spec::ControlSpec;
use crate::audio::engine::Command;
use crate::keys::Watcher;
use crate::state::AppState;

const SIGNALS_EVENT: &str = "control://signals";
const STATE_EVENT: &str = "control://state";
const HOTKEYS_EVENT: &str = "control://hotkeys";

/// Counts the settings changes the control layer has made. A graph drawn up by
/// a UI that has seen the latest one carries the user's own edits; an older one
/// may only be late. Never restarts, so runs cannot be confused.
static REVISION: AtomicU64 = AtomicU64::new(0);

/// Whether shortcuts are taken from other apps rather than only watched.
static TAKE_OVER: AtomicBool = AtomicBool::new(false);

static RUNNING: Mutex<Option<Sender<Msg>>> = Mutex::new(None);

enum Msg {
    Event(Event),
    Set(String, StatePatch),
    Apply {
        spec: ControlSpec,
        revision: Option<u64>,
        reply: Sender<Vec<(String, StatePatch)>>,
    },
    Snapshot(Sender<ControlSnapshot>),
    /// `TAKE_OVER` changed.
    Keys,
    Stop,
}

/// What the control layer hands the engine to carry out.
#[derive(Debug, Clone, PartialEq)]
pub enum ControlCommand {
    State(String, StatePatch),
    File(String, FileAction),
}

/// Everything an editor opened mid-run needs to catch up.
#[derive(Debug, Clone, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ControlSnapshot {
    #[ts(type = "number")]
    pub revision: u64,
    /// The settings the control layer owns, by node.
    pub states: Vec<(String, StatePatch)>,
    /// `[node, port, level]`
    pub signals: Vec<(String, String, f32)>,
    /// Why a Key Input's shortcut could not be claimed, by node.
    pub hotkey_errors: HashMap<String, String>,
}

/// Hands an event to the running pipeline's control layer, if there is one.
pub fn post(event: Event) {
    send(Msg::Event(event));
}

pub fn set_keys_taken_over(on: bool) {
    if TAKE_OVER.swap(on, Ordering::Relaxed) != on {
        send(Msg::Keys);
    }
}

pub fn snapshot() -> ControlSnapshot {
    let (tx, rx) = mpsc::channel();
    send(Msg::Snapshot(tx));
    rx.recv().unwrap_or_else(|_| ControlSnapshot {
        revision: REVISION.load(Ordering::Relaxed),
        ..ControlSnapshot::default()
    })
}

fn send(msg: Msg) {
    let running = RUNNING.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(tx) = running.as_ref() {
        let _ = tx.send(msg);
    }
}

pub struct ControlLayer {
    tx: Sender<Msg>,
    join: Option<JoinHandle<()>>,
}

impl ControlLayer {
    pub fn start(app: AppHandle) -> Self {
        let (tx, rx) = mpsc::channel();
        let worker = Worker {
            keys: Hotkeys {
                app: app.clone(),
                tx: tx.clone(),
                claimed: HashSet::new(),
                watcher: None,
                errors: HashMap::new(),
            },
            engine: app.state::<AppState>().audio_tx.clone(),
            app,
            eval: Evaluator::default(),
            epoch: Instant::now(),
            looped: false,
        };
        let join = thread::Builder::new()
            .name("control".into())
            .spawn(move || worker.run(rx))
            .map_err(|error| warn!(%error, "control thread failed to start"))
            .ok();
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = Some(tx.clone());
        Self { tx, join }
    }

    /// Moves the control layer onto a new graph and returns the settings it
    /// owns as they stand, for the engine to build from. `revision` is the last
    /// change the graph's author had seen; `None` when the graph is a fresh
    /// start and rules outright.
    pub fn apply(&self, spec: ControlSpec, revision: Option<u64>) -> Vec<(String, StatePatch)> {
        let (reply, rx) = mpsc::channel();
        let _ = self.tx.send(Msg::Apply {
            spec,
            revision,
            reply,
        });
        rx.recv().unwrap_or_default()
    }

    /// A setting changed in the UI.
    pub fn set(&self, node: &str, patch: StatePatch) {
        let _ = self.tx.send(Msg::Set(node.to_owned(), patch));
    }
}

impl Drop for ControlLayer {
    fn drop(&mut self) {
        *RUNNING.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let _ = self.tx.send(Msg::Stop);
        // The next run may claim the same keys, so these must be let go first.
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

struct Worker {
    app: AppHandle,
    engine: Sender<Command>,
    keys: Hotkeys,
    eval: Evaluator,
    epoch: Instant,
    /// A feedback loop was already reported for this graph.
    looped: bool,
}

impl Worker {
    fn run(mut self, rx: Receiver<Msg>) {
        loop {
            let msg = match self.eval.deadline() {
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                Some(due) => rx.recv_timeout(Duration::from_secs_f64(
                    ((due - self.now()) / 1000.0).max(0.0),
                )),
            };
            let now = self.now();
            match msg {
                Ok(Msg::Event(event)) => {
                    let out = self.eval.handle(&event, now);
                    self.deliver(out);
                }
                Ok(Msg::Set(node, patch)) => {
                    let out = self.eval.set(&node, patch, now);
                    self.deliver(out);
                }
                Ok(Msg::Apply {
                    spec,
                    revision,
                    reply,
                }) => {
                    let current = REVISION.load(Ordering::Relaxed);
                    let keep = revision.is_some_and(|r| r != current);
                    self.looped = false;
                    let mut out = self.eval.apply(&spec, keep, now);
                    if keep {
                        restate(&self.eval, &spec, &mut out);
                    }
                    let _ = reply.send(
                        self.eval
                            .states()
                            .map(|(id, s)| (id.to_owned(), s))
                            .collect(),
                    );
                    self.deliver(out);
                    self.keys.update(&self.eval);
                }
                Ok(Msg::Keys) => {
                    // The new listener may never see a held key let go.
                    for key in self.eval.hotkeys() {
                        let pressed = false;
                        let out = self.eval.handle(&Event::Hotkey { key, pressed }, now);
                        self.deliver(out);
                    }
                    self.keys.update(&self.eval);
                }
                Ok(Msg::Snapshot(reply)) => {
                    let _ = reply.send(ControlSnapshot {
                        revision: REVISION.load(Ordering::Relaxed),
                        states: self
                            .eval
                            .states()
                            .map(|(id, s)| (id.to_owned(), s))
                            .collect(),
                        signals: self
                            .eval
                            .signals()
                            .map(|(id, port, v)| (id.to_owned(), port.to_owned(), v))
                            .collect(),
                        hotkey_errors: self.keys.errors_by_node(&self.eval),
                    });
                }
                Err(RecvTimeoutError::Timeout) => {
                    let out = self.eval.advance(now);
                    self.deliver(out);
                }
                Ok(Msg::Stop) | Err(RecvTimeoutError::Disconnected) => break,
            }
        }
        self.keys.release_except(&HashSet::new());
    }

    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64() * 1000.0
    }

    fn deliver(&mut self, out: Output) {
        if out.unsettled && !self.looped {
            self.looped = true;
            warn!("control cables form a loop that never settles");
        }
        let mut patches = Vec::new();
        for action in out.actions {
            let command = match action {
                Action::State { node, patch } => {
                    patches.push(json!({ "nodeId": node, "patch": patch }));
                    ControlCommand::State(node, patch)
                }
                Action::File { node, action } => ControlCommand::File(node, action),
                Action::Cue { cue, muted } => {
                    let spawned = thread::Builder::new().name("cue".into()).spawn(move || {
                        let played =
                            crate::audio::pipeline::play_cue(&cue.device_id, muted, cue.gain, true);
                        if let Err(error) = played {
                            warn!(%error, "mute cue failed");
                        }
                    });
                    if let Err(error) = spawned {
                        warn!(%error, "cue thread failed to start");
                    }
                    continue;
                }
            };
            let _ = self.engine.send(Command::Control(command));
        }
        if !patches.is_empty() {
            let revision = REVISION.fetch_add(1, Ordering::Relaxed) + 1;
            let _ = self.app.emit(
                STATE_EVENT,
                json!({ "revision": revision, "patches": patches }),
            );
        }
        if !out.signals.is_empty() {
            let _ = self.app.emit(SIGNALS_EVENT, out.signals);
        }
    }
}

/// A graph that arrived late may carry an edit of a setting this layer kept.
/// Saying what was kept puts the UI right.
fn restate(eval: &Evaluator, spec: &ControlSpec, out: &mut Output) {
    let mut asked = Evaluator::default();
    asked.apply(spec, false, 0.0);
    let asked: HashMap<&str, StatePatch> = asked.states().collect();
    for (id, state) in eval.states() {
        let told = out
            .actions
            .iter()
            .any(|a| matches!(a, Action::State { node, .. } if node == id));
        if !told && asked.get(id) != Some(&state) {
            out.actions.push(Action::State {
                node: id.to_owned(),
                patch: state,
            });
        }
    }
}

/// The shortcuts of the running graph, and who listens for them.
struct Hotkeys {
    app: AppHandle,
    tx: Sender<Msg>,
    /// Keys taken from every other app, by the user's choice.
    claimed: HashSet<String>,
    /// Watches keys without taking them.
    watcher: Option<Watcher>,
    errors: HashMap<String, String>,
}

impl Hotkeys {
    /// Listens for the shortcuts the graph uses and lets go of the rest.
    fn update(&mut self, eval: &Evaluator) {
        let wanted: HashSet<String> = eval.hotkeys().into_iter().collect();
        self.errors.clear();
        if TAKE_OVER.load(Ordering::Relaxed) {
            self.watcher = None;
            self.claim(wanted);
        } else {
            self.release_except(&HashSet::new());
            self.watch(&wanted);
        }
        let _ = self.app.emit(HOTKEYS_EVENT, self.errors_by_node(eval));
    }

    fn watch(&mut self, wanted: &HashSet<String>) {
        if wanted.is_empty() {
            self.watcher = None;
            return;
        }
        if self.watcher.is_none() {
            let tx = self.tx.clone();
            let started = Watcher::start(move |key, pressed| {
                let _ = tx.send(Msg::Event(Event::Hotkey {
                    key: key.to_owned(),
                    pressed,
                }));
            });
            match started {
                Ok(watcher) => self.watcher = Some(watcher),
                Err(error) => {
                    warn!(%error, "keyboard not watched");
                    self.errors = wanted.iter().map(|k| (k.clone(), error.clone())).collect();
                }
            }
        }
        if let Some(watcher) = &self.watcher {
            for key in watcher.watch(wanted.iter()) {
                self.errors.insert(key, "This key cannot be used".into());
            }
        }
    }

    fn claim(&mut self, wanted: HashSet<String>) {
        self.release_except(&wanted);
        for key in wanted {
            if self.claimed.contains(&key) {
                continue;
            }
            let (tx, name) = (self.tx.clone(), key.clone());
            let claimed =
                self.app
                    .global_shortcut()
                    .on_shortcut(key.as_str(), move |_, _, event| {
                        let _ = tx.send(Msg::Event(Event::Hotkey {
                            key: name.clone(),
                            pressed: event.state == ShortcutState::Pressed,
                        }));
                    });
            match claimed {
                Ok(()) => {
                    self.claimed.insert(key);
                }
                Err(error) => {
                    warn!(%key, %error, "global shortcut unavailable");
                    self.errors.insert(key, error.to_string());
                }
            }
        }
    }

    fn release_except(&mut self, wanted: &HashSet<String>) {
        for key in self.claimed.difference(wanted).cloned().collect::<Vec<_>>() {
            self.claimed.remove(&key);
            if let Err(error) = self.app.global_shortcut().unregister(key.as_str()) {
                warn!(%key, %error, "global shortcut not released");
            }
        }
    }

    fn errors_by_node(&self, eval: &Evaluator) -> HashMap<String, String> {
        self.errors
            .iter()
            .flat_map(|(key, error)| {
                eval.nodes_on_hotkey(key)
                    .map(|id| (id.to_owned(), error.clone()))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::graph::NodeSpec;

    fn toggle(on: bool) -> ControlSpec {
        let nodes: Vec<NodeSpec> =
            serde_json::from_value(json!([{ "id": "t", "kind": "toggle", "data": { "on": on } }]))
                .unwrap();
        ControlSpec::read(&nodes, &[]).unwrap()
    }

    #[test]
    fn a_late_graph_is_answered_with_what_was_kept() {
        let mut eval = Evaluator::default();
        eval.apply(&toggle(true), false, 0.0);
        let mut out = eval.apply(&toggle(false), true, 1.0);
        restate(&eval, &toggle(false), &mut out);
        assert_eq!(
            out.actions,
            [Action::State {
                node: "t".into(),
                patch: StatePatch::On(true)
            }]
        );

        let mut out = eval.apply(&toggle(true), true, 2.0);
        restate(&eval, &toggle(true), &mut out);
        assert!(out.actions.is_empty(), "nothing to say when they agree");
    }
}
