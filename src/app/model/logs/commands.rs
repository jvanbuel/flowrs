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
