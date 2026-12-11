//! shush — a keyboard-driven manager for audio plugins.
//!
//! All core logic lives in this library so it can be tested without the TUI.

pub mod config;
pub mod metadata;
pub mod model;
pub mod ops;
pub mod scanner;

#[doc(hidden)]
pub mod fixtures;
