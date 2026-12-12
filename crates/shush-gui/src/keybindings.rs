//! Keyboard-first: every action has a key, and the keys mirror the TUI.
//!
//! The root view sets one mode identifier as its key context (`Browse`,
//! `Search`, `Confirm` or `Help`) next to `Shush`, so single-letter keys only
//! act in browse mode and typing in the search line is never stolen.

use gpui::{App, KeyBinding, actions};

actions!(
    shush,
    [
        MoveDown,
        MoveUp,
        HalfPageDown,
        HalfPageUp,
        PageDown,
        PageUp,
        Top,
        Bottom,
        ToggleMark,
        MarkAll,
        Disable,
        Enable,
        Remove,
        Undo,
        Rescan,
        CycleSort,
        ReverseSort,
        CycleFormat,
        FocusSearch,
        ToggleDetail,
        ToggleHelp,
        Confirm,
        Cancel,
        Backspace,
        Quit,
    ]
);

/// One row of the help overlay.
pub struct Entry {
    pub keys: &'static str,
    pub what: &'static str,
}

/// What the help overlay shows, in order.
pub const HELP: &[Entry] = &[
    Entry {
        keys: "j k  ↓ ↑",
        what: "move",
    },
    Entry {
        keys: "ctrl-d ctrl-u",
        what: "half page down / up",
    },
    Entry {
        keys: "g G",
        what: "first / last",
    },
    Entry {
        keys: "/",
        what: "search (name: vendor: format: status: …)",
    },
    Entry {
        keys: "f",
        what: "cycle format filter",
    },
    Entry {
        keys: "s S",
        what: "cycle sort / reverse",
    },
    Entry {
        keys: "space",
        what: "mark",
    },
    Entry {
        keys: "a",
        what: "mark / unmark all visible",
    },
    Entry {
        keys: "d",
        what: "disable (move out of the DAW's sight)",
    },
    Entry {
        keys: "e",
        what: "enable (move back)",
    },
    Entry {
        keys: "x",
        what: "move to trash",
    },
    Entry {
        keys: "u",
        what: "undo last operation",
    },
    Entry {
        keys: "r",
        what: "rescan",
    },
    Entry {
        keys: "i  enter",
        what: "toggle details",
    },
    Entry {
        keys: "esc",
        what: "clear search, then marks",
    },
    Entry {
        keys: "?",
        what: "this help",
    },
    Entry {
        keys: "q  cmd-q",
        what: "quit",
    },
];

pub fn register(cx: &mut App) {
    let b = Some("Browse");
    let s = Some("Search");
    let c = Some("Confirm");
    cx.bind_keys([
        // Always
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("ctrl-c", Quit, None),
        // Browse
        KeyBinding::new("j", MoveDown, b),
        KeyBinding::new("down", MoveDown, b),
        KeyBinding::new("k", MoveUp, b),
        KeyBinding::new("up", MoveUp, b),
        KeyBinding::new("ctrl-d", HalfPageDown, b),
        KeyBinding::new("ctrl-u", HalfPageUp, b),
        KeyBinding::new("pagedown", PageDown, b),
        KeyBinding::new("pageup", PageUp, b),
        KeyBinding::new("g", Top, b),
        KeyBinding::new("home", Top, b),
        KeyBinding::new("shift-g", Bottom, b),
        KeyBinding::new("end", Bottom, b),
        KeyBinding::new("space", ToggleMark, b),
        KeyBinding::new("a", MarkAll, b),
        KeyBinding::new("d", Disable, b),
        KeyBinding::new("e", Enable, b),
        KeyBinding::new("x", Remove, b),
        KeyBinding::new("delete", Remove, b),
        KeyBinding::new("u", Undo, b),
        KeyBinding::new("r", Rescan, b),
        KeyBinding::new("s", CycleSort, b),
        KeyBinding::new("shift-s", ReverseSort, b),
        KeyBinding::new("f", CycleFormat, b),
        KeyBinding::new("/", FocusSearch, b),
        KeyBinding::new("i", ToggleDetail, b),
        KeyBinding::new("enter", ToggleDetail, b),
        KeyBinding::new("?", ToggleHelp, b),
        KeyBinding::new("shift-/", ToggleHelp, b),
        KeyBinding::new("escape", Cancel, b),
        KeyBinding::new("q", Quit, b),
        // Search: printable keys are typed into the query by the root view.
        KeyBinding::new("escape", Cancel, s),
        KeyBinding::new("enter", Confirm, s),
        KeyBinding::new("backspace", Backspace, s),
        KeyBinding::new("down", MoveDown, s),
        KeyBinding::new("up", MoveUp, s),
        // Confirm
        KeyBinding::new("y", Confirm, c),
        KeyBinding::new("enter", Confirm, c),
        KeyBinding::new("n", Cancel, c),
        KeyBinding::new("q", Cancel, c),
        KeyBinding::new("escape", Cancel, c),
        KeyBinding::new("j", MoveDown, c),
        KeyBinding::new("down", MoveDown, c),
        KeyBinding::new("k", MoveUp, c),
        KeyBinding::new("up", MoveUp, c),
        // Help: any key closes it (handled by the root view).
    ]);
}
