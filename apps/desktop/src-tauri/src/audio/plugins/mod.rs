//! Third-party audio plugin hosting. Each format backend (CLAP and VST3
//! everywhere, AU on macOS) implements `PluginBackend`, so the node graph and
//! the UI reference plugins through one format-agnostic descriptor.

#[cfg(target_os = "macos")]
mod au_backend;
#[cfg(target_os = "macos")]
pub mod au_host;
mod clap_backend;
pub mod clap_host;
pub mod clap_registry;
pub mod editor;
#[cfg(target_os = "linux")]
mod editor_x11;
pub mod host_api;
pub mod main_thread;
mod node;
pub mod param_ring;
pub mod registry;
pub mod scan;
pub mod vst3_backend;
pub mod vst3_com;
pub mod vst3_editor;
pub mod vst3_host;
pub mod vst3_node;
pub mod vst3_registry;
#[cfg(target_os = "linux")]
pub mod vst3_runloop;

#[cfg(target_os = "macos")]
pub use au_host::AuNode;
pub use host_api::{PluginParamInfo, PluginStatus};
pub use node::PluginNode;
pub use param_ring::ParamRing;

use std::path::{Path, PathBuf};

use serde::Serialize;

pub use scan::scan_all;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize, ts_rs::TS)]
#[serde(rename_all = "lowercase")]
#[ts(export)]
pub enum PluginFormat {
    Clap,
    Au,
    Vst3,
}

/// One instantiable plugin found by a scan. `uid` is stable across scans so the
/// graph can store a reference and re-resolve the plugin when the project loads.
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PluginDescriptor {
    pub uid: String,
    pub format: PluginFormat,
    pub path: String,
    // A single bundle may expose several plugins, keyed by this format-native id.
    pub plugin_id: String,
    pub name: String,
    pub vendor: String,
    pub version: String,
    /// Plays the notes it is sent, rather than processing audio.
    pub instrument: bool,
    /// What the plugin says it is, in its own words: `Reverb`, `Dynamics`.
    pub tags: Vec<String>,
    /// The plugin's own one-line description. Only CLAP has one.
    pub description: String,
}

/// A pluggable format backend. One deterministic scan path per format; a bundle
/// that fails to load is skipped and logged, never aborts the whole scan.
pub trait PluginBackend {
    #[allow(dead_code)]
    fn format(&self) -> PluginFormat;
    /// Standard install directories to search for this format.
    fn search_dirs(&self) -> Vec<PathBuf>;
    /// Bundle / library extension that marks a plugin, without the leading dot.
    fn extension(&self) -> &'static str;
    /// Enumerate the plugins inside one bundle / library path. `Err` means the
    /// bundle could not be read this time, as opposed to holding no effects.
    fn scan_bundle(&self, _path: &Path) -> Result<Vec<PluginDescriptor>, String> {
        Ok(Vec::new())
    }
    /// Full discovery for this format. The default walks `search_dirs` for
    /// `extension` bundles; a format whose registry is not the filesystem
    /// (Audio Units) overrides it.
    fn scan(&self) -> Vec<PluginDescriptor> {
        let mut out = Vec::new();
        for dir in self.search_dirs() {
            scan::walk(
                &dir,
                self.extension(),
                &mut |bundle| match self.scan_bundle(bundle) {
                    Ok(found) => out.extend(found),
                    Err(err) => tracing::warn!("{}: {err}", bundle.display()),
                },
            );
        }
        out
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use std::sync::{Mutex, MutexGuard, OnceLock};

    /// Real plugin bundles (CLAP/VST3/AU) are not thread-safe for concurrent
    /// host instantiation: loading several at once deadlocks inside their
    /// editor/objc singletons. Plugin-host tests must hold this lock.
    pub fn plugin_test_lock() -> MutexGuard<'static, ()> {
        static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
        LOCK.get_or_init(|| Mutex::new(()))
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    /// Peaks an instrument plays before a note, while it is held, and long after
    /// it is let go.
    #[derive(Debug)]
    pub struct Played {
        pub before: f32,
        pub held: f32,
        pub after: f32,
    }

    pub fn play_note(node: &mut super::host_api::HostedNode) -> Played {
        use crate::audio::effects::Effect;
        use crate::audio::midi::MidiQueue;

        const FRAMES: usize = 512;
        let queue = std::sync::Arc::new(MidiQueue::new());
        node.listen_midi(queue.clone(), 48_000);
        let width =
            node.in_channels().max(node.out_channels()) + node.aux_buses().iter().sum::<usize>();
        let mut peak = |blocks: usize| {
            let mut peak = 0.0f32;
            for _ in 0..blocks {
                let mut block = vec![0.0f32; FRAMES * width];
                node.process(&mut block, FRAMES);
                assert!(block.iter().all(|s| s.is_finite()));
                peak = block.iter().fold(peak, |a, s| a.max(s.abs()));
            }
            peak
        };
        let before = peak(20);
        queue.push([0x90, 60, 110]);
        let held = peak(100);
        queue.push([0x80, 60, 0]);
        // Ten seconds for the release and any reverb to die away.
        peak(940);
        let after = peak(20);
        Played {
            before,
            held,
            after,
        }
    }
}
