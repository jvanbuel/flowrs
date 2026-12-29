use crate::app::model::popup::commands_help::{Command, PanelCommands, TABLE_COMMANDS};

pub static COMMANDS: PanelCommands = PanelCommands {
    title: "Task keys",
    commands: &[
        Command::main("c", "clear", "Clear the selected tasks"),
        Command::main("m", "mark", "Mark the selected tasks as success or failed"),
        Command::main("d", "graph", "Show the task graph"),
        Command::main("s", "sort", "Sort by duration, or back to graph order"),
        Command::new("V", "Select several rows"),
    ],
    shared: TABLE_COMMANDS,
};
