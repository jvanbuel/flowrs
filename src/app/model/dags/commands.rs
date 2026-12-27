use crate::app::model::popup::commands_help::{Command, PanelCommands, TABLE_COMMANDS};

pub static COMMANDS: PanelCommands = PanelCommands {
    title: "DAG keys",
    commands: &[
        Command::main("t", "trigger", "Trigger a DAG run"),
        Command::main("p", "pause", "Pause or unpause the DAG"),
        Command::main("v", "code", "Show the DAG code"),
    ],
    shared: TABLE_COMMANDS,
};
