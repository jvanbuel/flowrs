//! The keys of a panel: all of them in the help popup, and the main ones as
//! hints at the bottom right of its border.

mod render;

#[derive(Debug)]
pub struct Command {
    pub key: &'static str,
    pub description: &'static str,
    /// A word for the hints at the bottom right, for a main key.
    pub hint: Option<&'static str>,
}

impl Command {
    /// A key that shows only in the help popup.
    pub const fn new(key: &'static str, description: &'static str) -> Self {
        Self {
            key,
            description,
            hint: None,
        }
    }

    /// A main key, which also shows at the bottom right.
    pub const fn main(key: &'static str, hint: &'static str, description: &'static str) -> Self {
        Self {
            key,
            description,
            hint: Some(hint),
        }
    }
}

/// The keys of one panel.
#[derive(Debug)]
pub struct PanelCommands {
    pub title: &'static str,
    pub commands: &'static [Command],
    /// Keys the panel has in common with others, listed below its own:
    /// [`TABLE_COMMANDS`] on a table panel.
    pub shared: &'static [Command],
}

/// The keys that do the same on every table panel.
pub const TABLE_COMMANDS: &[Command] = &[
    Command::main("Enter", "open", "Open the selected item (also l, Right)"),
    Command::new("Esc", "Go back (also h, Left)"),
    Command::new("j / k", "Move down or up (also Down, Up)"),
    Command::new("gg / G", "Go to the first or last row"),
    Command::main("/", "filter", "Filter the rows"),
    Command::new("o", "Open the selected item in the browser"),
    Command::main("?", "help", "Show or close this help"),
    Command::new("q", "Quit (also Ctrl-c)"),
];
