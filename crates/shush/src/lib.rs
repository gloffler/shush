//! shush: a keyboard-driven manager for audio plugins.
//!
//! The domain logic lives in `shush-core` and is re-exported here, so
//! `shush::scanner`, `shush::ops` and the rest keep working. This crate adds
//! the CLI and the terminal UI.

pub use shush_core::*;

pub mod cli;
pub mod ui;
