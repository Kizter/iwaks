//! iwaks-player: libmpv playback wrapper + pure queue/repeat logic.
//!
//! libmpv is loaded at **runtime** via `libloading` (Windows: ship
//! `libmpv-2.dll` next to the executable, or set `IWAKS_LIBMPV`). Builds and
//! unit tests compile without the DLL — playback tests skip when absent.

pub mod engine;
pub mod eq_import;
pub mod ffi;
pub mod output;
pub mod player;
pub mod queue;
pub mod shape;

pub use engine::Engine;
pub use output::{volume_db, Signal, SoundMode};
pub use player::{
    AudioDevice, Crossfade, Options, OutputError, PlayFailure, Player, PlayerState, ReplayGainMode,
    DEFAULT_CROSSFADE_SECONDS,
};
pub use queue::RepeatMode;
pub use shape::Shape;
