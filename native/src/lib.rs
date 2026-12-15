//! Native Caelum engine. No UI or sidecar is needed to exercise the library.
pub mod audio;
#[cfg(any(feature = "package", feature = "packaged-speech"))]
pub mod blas;
pub mod chunks;
pub mod cli;
pub mod config;
pub mod credentials;
pub mod history;
pub mod local;
pub mod models;
pub mod online;
pub mod platform;
pub mod profile;
pub mod quality;
pub mod session;
pub mod speech;
#[cfg(feature = "desktop")]
pub mod ui;
pub mod updates;
#[cfg(feature = "whisper")]
mod whisper;
