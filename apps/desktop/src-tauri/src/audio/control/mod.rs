//! The control layer: keys, MIDI, timers and logic that drive a running
//! pipeline. It never touches the audio path; what it decides reaches the
//! engine as the same commands the UI sends.

pub mod eval;
pub mod runtime;
pub mod spec;
