use crate::app::model::popup::commands_help::{Command, PanelCommands};

pub static COMMANDS: PanelCommands = PanelCommands {
    title: "Log keys",
    commands: &[
        Command::new("h / l", "Previous or next try (also Left, Right)"),
        Command::new("j / k", "Scroll down or up (also Down, Up)"),
        Command::new("gg / G", "Go to the top or the end"),
        Command::new("F", "Follow the end of the log, or stop following"),
        Command::new("/", "Search the log"),
        Command::new("n / N", "Go to the next or previous match"),
        Command::new("o", "Open the log in the browser"),
        Command::new("Esc", "Clear the search, or go back"),
        Command::new("?", "Show or close this help"),
        Command::new("q", "Quit (also Ctrl-c)"),
    ],
    shared: &[],
};

/// The hints while the log is on screen.
pub const LOG_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[Command::main("F", "follow", "")],
    shared: &[
        Command::main("/", "search", ""),
        Command::main("?", "help", ""),
    ],
};

/// The hints while the matches of a search are highlighted.
pub const MATCH_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[Command::main("Esc", "clear", "")],
    shared: &[
        Command::main("n/N", "next/prev", ""),
        Command::main("?", "help", ""),
    ],
};

/// The hints while a search has no matches.
pub const NO_MATCH_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[],
    shared: &[
        Command::main("Esc", "clear", ""),
        Command::main("?", "help", ""),
    ],
};

/// The hint while there is no log to show.
pub const NO_LOG_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[],
    shared: &[Command::main("?", "help", "")],
};

/// No hints while the search bar is open, since it takes every key.
pub const SEARCH_BAR_HINTS: PanelCommands = PanelCommands {
    title: "",
    commands: &[],
    shared: &[],
};
