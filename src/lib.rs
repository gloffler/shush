//! shush — a keyboard-driven manager for audio plugins.
//!
//! All core logic lives in this library so it can be tested without the TUI.

pub mod cli;
pub mod config;
pub mod display;
pub mod metadata;
pub mod model;
pub mod ops;
pub mod query;
pub mod scanner;
pub mod ui;

#[doc(hidden)]
pub mod fixtures;
