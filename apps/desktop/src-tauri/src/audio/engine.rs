//! Audio thread entry point.
//!
//! The thread owns all `cpal::Stream`s (which are `!Send` on macOS). All
//! heavy lifting lives in `pipeline::build`; this module is just a command
//! dispatcher.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use tauri::{AppHandle, Emitter};
use tracing::{error, info, warn};

use crate::audio::control::eval::StatePatch;
use crate::audio::control::runtime::{ControlCommand, ControlLayer};
use crate::audio::graph::ValidGraph;
use crate::audio::pipeline::{self, ActivePipeline};
use crate::error::{AppError, AppResult};

const STATE_EVENT: &str = "audio://state";

/// How often a running pipeline checks that each speaker's graph is built for
/// the callbacks its device really makes.
const CALLBACK_CHECK: Duration = Duration::from_millis(100);

pub enum Command {
    Start {
        graph: ValidGraph,
        app: AppHandle,
        reply: Sender<AppResult<()>>,
    },
    Stop {
        reply: Sender<AppResult<()>>,
    },
    /// Hot reconfigure: keep the running pipeline, diff against `graph`,
    /// and only touch what changed. Errors with `NotRunning` if no pipeline
    /// has been started yet.
    Reconcile {
        graph: ValidGraph,
        app: AppHandle,
        reply: Sender<AppResult<()>>,
    },
    /// Live parameter update for an effect node. Silently no-ops when the
    /// pipeline isn't running or the node id isn't an effect.
    UpdateEffect {
        node_id: String,
        data: serde_json::Value,
        reply: Sender<AppResult<()>>,
    },
    /// Seek an audio-file input to a given frame index. Silent no-op when
    /// the node isn't an AudioFile.
    SeekAudioFile {
        node_id: String,
        frame: i64,
        reply: Sender<AppResult<()>>,
    },
    /// Toggle loop-on-EOF for an audio-file input. Silent no-op when the
    /// node isn't an AudioFile.
    SetAudioFileLoop {
        node_id: String,
        enabled: bool,
        reply: Sender<AppResult<()>>,
    },
    /// Pause or resume an audio-file input. Silent no-op when not an AudioFile.
    SetAudioFilePaused {
        node_id: String,
        paused: bool,
        reply: Sender<AppResult<()>>,
    },
    /// Live volume update for an input node. Silent no-op when not running.
    SetInputVolume {
        node_id: String,
        scalar: f32,
        reply: Sender<AppResult<()>>,
    },
    /// A decision of the control layer. No reply: its thread never waits here.
    Control(ControlCommand),
    IsRunning {
        reply: Sender<bool>,
    },
    /// Round-trip latency, DSP load and node timings (empty when idle).
    LatencyReport {
        reply: Sender<crate::audio::pipeline::LatencyReport>,
    },
}

pub fn run(rx: Receiver<Command>) {
    info!("audio thread started");
    let mut active: Option<ActivePipeline> = None;
    let mut host_app: Option<AppHandle> = None;
    // Lives and dies with `active`.
    let mut control: Option<ControlLayer> = None;

    loop {
        let cmd = match rx.recv_timeout(CALLBACK_CHECK) {
            Ok(cmd) => cmd,
            Err(RecvTimeoutError::Timeout) => {
                if let (Some(p), Some(app)) = (active.as_mut(), host_app.as_ref()) {
                    if let Err(e) = p.fit_speaker_callbacks(pipeline::Host::app(app.clone())) {
                        error!(error = %e, "speaker rebuild failed, clearing active pipeline");
                        active = None;
                        control = None;
                        let _ = app.emit(STATE_EVENT, serde_json::json!({ "kind": "stopped" }));
                    }
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        match cmd {
            Command::Start {
                mut graph,
                app,
                reply,
            } => {
                if active.is_some() {
                    warn!("start ignored: pipeline already running");
                    let _ = reply.send(Err(AppError::AlreadyRunning));
                    continue;
                }
                host_app = Some(app.clone());
                let layer = ControlLayer::start(app.clone());
                let states = layer.apply(graph.control.clone(), None);
                for (id, patch) in &states {
                    graph.set_control_state(id, *patch);
                }
                match pipeline::build(&graph, pipeline::Host::app(app)) {
                    Ok(mut p) => {
                        settle(&mut p, states);
                        control = Some(layer);
                        info!("pipeline built and running");
                        active = Some(p);
                        let _ = reply.send(Ok(()));
                    }
                    Err(e) => {
                        error!(error = %e, "failed to start pipeline");
                        let _ = reply.send(Err(e));
                    }
                }
            }
            Command::Stop { reply } => {
                control = None;
                if active.take().is_none() {
                    info!("stop: pipeline was already idle");
                } else {
                    info!("pipeline torn down");
                }
                let _ = reply.send(Ok(()));
            }
            Command::Reconcile {
                mut graph,
                app,
                reply,
            } => match active.as_mut() {
                None => {
                    let _ = reply.send(Err(AppError::NotRunning));
                }
                Some(p) => {
                    let states = control.as_ref().map_or_else(Vec::new, |c| {
                        c.apply(graph.control.clone(), graph.control_revision)
                    });
                    for (id, patch) in &states {
                        graph.set_control_state(id, *patch);
                    }
                    let r = p.reconcile(&graph, pipeline::Host::app(app.clone()));
                    if r.is_ok() {
                        settle(p, states);
                    }
                    if let Err(e) = &r {
                        error!(error = %e, "reconcile failed, clearing active pipeline");
                        active = None;
                        control = None;
                        let _ = app.emit(STATE_EVENT, serde_json::json!({ "kind": "stopped" }));
                    }
                    let _ = reply.send(r);
                }
            },
            Command::UpdateEffect {
                node_id,
                data,
                reply,
            } => {
                if let Some(p) = &active {
                    p.update_effect(&node_id, &data);
                }
                if let Some(c) = &control {
                    for patch in StatePatch::read(&data) {
                        c.set(&node_id, patch);
                    }
                }
                let _ = reply.send(Ok(()));
            }
            Command::SeekAudioFile {
                node_id,
                frame,
                reply,
            } => {
                if let Some(p) = &active {
                    p.seek_audio_file(&node_id, frame);
                }
                let _ = reply.send(Ok(()));
            }
            Command::SetAudioFileLoop {
                node_id,
                enabled,
                reply,
            } => {
                if let Some(p) = &active {
                    p.set_audio_file_loop(&node_id, enabled);
                }
                if let Some(c) = &control {
                    c.set(&node_id, StatePatch::LoopEnabled(enabled));
                }
                let _ = reply.send(Ok(()));
            }
            Command::SetAudioFilePaused {
                node_id,
                paused,
                reply,
            } => {
                if let Some(p) = &active {
                    p.set_audio_file_paused(&node_id, paused);
                }
                let _ = reply.send(Ok(()));
            }
            Command::SetInputVolume {
                node_id,
                scalar,
                reply,
            } => {
                if let Some(p) = &active {
                    p.set_input_volume(&node_id, scalar);
                }
                let _ = reply.send(Ok(()));
            }
            Command::Control(command) => {
                if let Some(p) = &mut active {
                    p.control(&command);
                }
            }
            Command::IsRunning { reply } => {
                let _ = reply.send(active.is_some());
            }
            Command::LatencyReport { reply } => {
                let report = active
                    .as_mut()
                    .map(|p| p.latency_report())
                    .unwrap_or_default();
                let _ = reply.send(report);
            }
        }
    }

    info!("audio thread stopped");
}

/// Live controls outlive a rebuild, and a fresh file reader starts without its
/// loop, so what the control layer holds is written over both.
fn settle(p: &mut ActivePipeline, states: Vec<(String, StatePatch)>) {
    for (id, patch) in states {
        p.control(&ControlCommand::State(id, patch));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use std::time::Duration;

    /// Drives `engine::run` on a thread with a command queue; returns the
    /// sender plus a join guard that ends the run when dropped.
    struct EngineHarness {
        /// Taken and dropped in `Drop` BEFORE joining, so the engine's
        /// `recv()` sees the disconnect and the run loop exits.
        tx: Option<Sender<Command>>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl EngineHarness {
        fn spawn() -> Self {
            let (tx, rx) = channel::<Command>();
            let thread = std::thread::spawn(move || run(rx));
            Self {
                tx: Some(tx),
                thread: Some(thread),
            }
        }

        fn is_running(&self) -> bool {
            let (reply, rx) = channel();
            self.tx
                .as_ref()
                .expect("live sender")
                .send(Command::IsRunning { reply })
                .expect("send");
            rx.recv_timeout(Duration::from_secs(5)).expect("reply")
        }

        fn latency_report(&self) -> crate::audio::pipeline::LatencyReport {
            let (reply, rx) = channel();
            self.tx
                .as_ref()
                .expect("live sender")
                .send(Command::LatencyReport { reply })
                .expect("send");
            rx.recv_timeout(Duration::from_secs(5)).expect("reply")
        }
    }

    impl Drop for EngineHarness {
        fn drop(&mut self) {
            if let Some(t) = self.thread.take() {
                drop(self.tx.take()); // disconnect first, then join
                let _ = t.join();
            }
        }
    }

    #[test]
    fn idle_engine_reports_not_running_and_zero_latency() {
        let harness = EngineHarness::spawn();
        assert!(!harness.is_running());
        assert_eq!(harness.latency_report().path, None);
    }

    #[test]
    fn idle_commands_ack_without_a_pipeline() {
        let harness = EngineHarness::spawn();
        macro_rules! ok_cmd {
            ($cmd:expr) => {{
                let (reply, rx) = channel();
                let cmd = $cmd(reply);
                harness
                    .tx
                    .as_ref()
                    .expect("live sender")
                    .send(cmd)
                    .expect("send");
                rx.recv_timeout(Duration::from_secs(5))
                    .expect("reply")
                    .expect("no-op succeeds");
            }};
        }
        ok_cmd!(|reply| Command::Stop { reply });
        ok_cmd!(|reply| Command::UpdateEffect {
            node_id: "n".into(),
            data: serde_json::json!({}),
            reply
        });
        ok_cmd!(|reply| Command::SeekAudioFile {
            node_id: "n".into(),
            frame: 10,
            reply
        });
        ok_cmd!(|reply| Command::SetAudioFileLoop {
            node_id: "n".into(),
            enabled: true,
            reply
        });
        ok_cmd!(|reply| Command::SetAudioFilePaused {
            node_id: "n".into(),
            paused: true,
            reply
        });
        ok_cmd!(|reply| Command::SetInputVolume {
            node_id: "n".into(),
            scalar: 0.5,
            reply
        });
        assert!(!harness.is_running(), "still idle after all no-ops");
    }

    #[test]
    fn run_exits_when_the_channel_closes() {
        // Dropping the sender ends the recv loop; the thread joins cleanly in
        // the harness Drop (no hang, no leaked audio thread).
        let harness = EngineHarness::spawn();
        assert!(!harness.is_running());
        drop(harness);
    }
}
