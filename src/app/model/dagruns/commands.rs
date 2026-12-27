use crate::app::model::popup::commands_help::{Command, PanelCommands, TABLE_COMMANDS};

pub static COMMANDS: PanelCommands = PanelCommands {
    title: "DAG run keys",
    commands: &[
        Command::main("t", "trigger", "Trigger a DAG run"),
        Command::main("c", "clear", "Clear the selected runs"),
        Command::main("m", "mark", "Mark the selected runs as success or failed"),
        Command::main("v", "code", "Show the DAG code"),
        Command::main("d", "graph", "Show the task graph"),
        Command::new("V", "Select several rows"),
    ],
    shared: TABLE_COMMANDS,
};
