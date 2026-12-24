//! A MIDI device playing an instrument plugin through a whole pipeline. The
//! instrument is the synth macOS ships, so there is nothing to run elsewhere.

#[cfg(target_os = "macos")]
mod common;

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use common::*;
    use serde_json::json;
    use splitwave_lib::testkit::Rig;
    use std::time::Duration;

    let graph = |channel: Option<u8>, wired: bool| {
        let g = Graph::new(256)
            .node(
                "keys",
                "midiInput",
                json!({ "device": "Keys", "channel": channel }),
            )
            .node(
                "synth",
                "plugin",
                json!({
                    "format": "au",
                    "path": "au://aumu/dls /appl",
                    "pluginId": "dls ",
                    "layout": {
                        "inputs": [],
                        "outputs": [{ "name": "Main", "channels": 2, "main": true }],
                        "midiIn": true
                    }
                }),
            )
            .node("s", "speaker", speaker("out"))
            .edge_handles("synth", "audio:ch1", "s", "audio:ch1")
            .edge_handles("synth", "audio:ch2", "s", "audio:ch2");
        if wired {
            g.edge_handles("keys", "midi:out", "synth", "midi:in")
        } else {
            g
        }
    };
    let mut rig = Rig::new(devices());
    let peaks = |rig: &Rig, wait: u64| {
        std::thread::sleep(Duration::from_millis(wait));
        rig.clear_played();
        std::thread::sleep(Duration::from_millis(200));
        let x = rig.played("out");
        assert!(x.len() > 200 * 48, "the speaker stalled");
        let peak = |ch: usize| {
            x.iter()
                .skip(ch)
                .step_by(2)
                .fold(0.0f32, |a, s| a.max(s.abs()))
        };
        (peak(0), peak(1))
    };
    /// The synth's own reverb takes this long to fade below `silent`.
    const REVERB_MS: u64 = 3000;
    let silent = |(l, r): (f32, f32)| l < 1e-3 && r < 1e-3;
    let sounds = |(l, r): (f32, f32)| l > 0.01 && r > 0.01;

    rig.apply(graph(None, true).json()).expect("graph starts");
    assert!(silent(peaks(&rig, 300)), "sound before any note");

    rig.send_midi("Pads", [0x90, 60, 110]);
    assert!(silent(peaks(&rig, 50)), "played by a device not chosen");

    // An organ, so a held note does not fade by itself.
    rig.send_midi("Keys", [0xC0, 16, 0]);
    rig.send_midi("Keys", [0x90, 60, 110]);
    assert!(sounds(peaks(&rig, 50)), "a pressed key is not heard");
    assert!(sounds(peaks(&rig, 500)), "a held key fell silent");
    rig.send_midi("Keys", [0x80, 60, 0]);
    assert!(silent(peaks(&rig, REVERB_MS)), "a released key plays on");

    // Taking the cable off while a key is down must not leave it sounding.
    rig.send_midi("Keys", [0x90, 60, 110]);
    assert!(sounds(peaks(&rig, 50)));
    rig.apply(graph(None, false).json()).expect("edit applies");
    assert!(
        silent(peaks(&rig, REVERB_MS)),
        "the note outlived its cable"
    );

    rig.apply(graph(Some(2), true).json())
        .expect("edit applies");
    rig.send_midi("Keys", [0x90, 60, 110]);
    assert!(silent(peaks(&rig, 50)), "played on a channel not chosen");
    rig.send_midi("Keys", [0x91, 60, 110]);
    assert!(sounds(peaks(&rig, 50)), "the chosen channel is not heard");
    rig.stop();
    println!("an instrument plays through a pipeline: ok");
}
