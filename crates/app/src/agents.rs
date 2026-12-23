//! Connecting the coding agents on this computer, for the window.

use std::path::PathBuf;

use animwright_agents::{Agent, Computer, Kind, Problem};
use serde::Serialize;
use tauri::State;

use crate::App;

/// What went wrong, in a form that the page can put into the person's language.
#[derive(Serialize)]
pub struct Failure {
    kind: &'static str,
    path: Option<PathBuf>,
    text: String,
}

type Answer<T> = Result<T, Failure>;

impl From<Problem> for Failure {
    fn from(problem: Problem) -> Self {
        let text = problem.to_string();
        let (kind, path) = match problem {
            Problem::Temporary(path) => ("temporary", Some(path)),
            Problem::Unreadable { path, .. } => ("unreadable", Some(path)),
            Problem::Link(path) | Problem::Foreign(path) => ("foreign", Some(path)),
            Problem::File { path, .. } => ("file", Some(path)),
            Problem::Terminal(_) => ("terminal", None),
            Problem::Unknown(_) | Problem::NotFound(_) => ("missing", None),
        };
        Self { kind, path, text }
    }
}

fn other(text: impl ToString) -> Failure {
    Failure { kind: "other", path: None, text: text.to_string() }
}

fn computer() -> Answer<Computer> {
    Computer::this().ok_or_else(|| other("the home folder is unknown"))
}

fn program() -> Answer<PathBuf> {
    std::env::current_exe().map_err(other)
}

/// After an update the agents get the new skill, and after a move the new place.
pub fn refresh() {
    if let (Some(computer), Ok(program)) = (Computer::this(), std::env::current_exe()) {
        computer.refresh(&program);
    }
}

#[tauri::command]
pub async fn agents() -> Answer<Vec<Agent>> {
    Ok(computer()?.agents())
}

#[tauri::command]
pub async fn connect_agent(id: String) -> Answer<()> {
    Ok(computer()?.connect(Kind::named(&id)?, &program()?)?)
}

#[tauri::command]
pub async fn disconnect_agent(id: String) -> Answer<()> {
    Ok(computer()?.disconnect(Kind::named(&id)?)?)
}

/// Starts the agent in a terminal, in the folder of the open character.
#[tauri::command]
pub async fn launch_agent(app: State<'_, App>, id: String) -> Answer<()> {
    let folder = app.with(|s| Ok(s.project.root().to_owned())).map_err(other)?;
    Ok(computer()?.launch(Kind::named(&id)?, &folder)?)
}
