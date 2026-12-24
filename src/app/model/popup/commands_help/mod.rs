//! The keys of a table panel: all of them in the help popup, and the main ones
//! as hints below the table.

mod render;

#[derive(Debug)]
pub struct Command {
    pub key: &'static str,
    pub description: &'static str,
    /// A word for the hints below the table, for a main key.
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

    /// A main key, which also shows below the table.
    pub const fn main(key: &'static str, hint: &'static str, description: &'static str) -> Self {
        Self {
            key,
            description,
            hint: Some(hint),
        }
    }
}

/// The keys of one panel, shown together with [`SHARED_COMMANDS`].
#[derive(Debug)]
pub struct PanelCommands {
    pub title: &'static str,
    pub commands: &'static [Command],
}

/// The keys that do the same on every table panel.
const SHARED_COMMANDS: &[Command] = &[
    Command::main("Enter", "open", "Open the selected item (also l, Right)"),
    Command::new("Esc", "Go back (also h, Left)"),
    Command::new("j / k", "Move down or up (also Down, Up)"),
    Command::new("gg / G", "Go to the first or last row"),
    Command::main("/", "filter", "Filter the rows"),
    Command::new("o", "Open the selected item in the browser"),
    Command::main("?", "help", "Show or close this help"),
    Command::new("q", "Quit (also Ctrl-c)"),
];
