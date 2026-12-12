//! shush-core: the domain logic of shush, with no CLI or UI dependencies.
//!
//! Scanning, metadata extraction, safe file operations with a journal, the
//! query language and the frontend-neutral [`session::Session`] all live here,
//! so every frontend (CLI, TUI, GUI) shares the same behaviour.

pub mod config;
pub mod display;
pub mod metadata;
pub mod model;
pub mod ops;
pub mod query;
pub mod scanner;
pub mod session;

#[doc(hidden)]
pub mod fixtures;
