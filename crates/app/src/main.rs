// No console window beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod session;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use anyhow::{Context, Result};
use aviato_project::{Mark, Taste};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::Value;
use session::Session;
use tauri::ipc::Response;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

/// The example that comes with the app: its file names and contents.
const KNIGHT: [(&str, &[u8]); 9] = [
    ("Knight.glb", include_bytes!("../../../examples/knight/Knight.glb")),
    ("KNIGHT-LICENSE.txt", include_bytes!("../../../examples/knight/KNIGHT-LICENSE.txt")),
    ("character.toml", include_bytes!("../../../examples/knight/character.toml")),
    ("idle.toml", include_bytes!("../../../examples/knight/idle.toml")),
    ("run.toml", include_bytes!("../../../examples/knight/run.toml")),
    ("attack.toml", include_bytes!("../../../examples/knight/attack.toml")),
    ("hit.toml", include_bytes!("../../../examples/knight/hit.toml")),
    ("death.toml", include_bytes!("../../../examples/knight/death.toml")),
    ("jump.toml", include_bytes!("../../../examples/knight/jump.toml")),
];

#[derive(Default)]
struct App {
    session: Mutex<Option<Session>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

type Answer<T> = std::result::Result<T, String>;

fn answer<T>(result: Result<T>) -> Answer<T> {
    result.map_err(|e| format!("{e:#}"))
}

impl App {
    fn with<T>(&self, work: impl FnOnce(&mut Session) -> Result<T>) -> Answer<T> {
        let mut session = self.session.lock().map_err(|e| e.to_string())?;
        answer(session.as_mut().context("no project is open").and_then(work))
    }
}

fn open(app: &AppHandle, root: &Path) -> Result<()> {
    let session = Session::open(root)?;
    let root = session.project.root().to_owned();
    let (send, receive) = channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading a file is an event too on Linux, and must not cause another read.
        if event.is_ok_and(|e| !e.kind.is_access() && e.paths.iter().any(|p| !p.ends_with(".aviato/lock"))) {
            let _ = send.send(());
        }
    })?;
    watcher.watch(&root, RecursiveMode::Recursive)?;
    let handle = app.clone();
    std::thread::spawn(move || tell_changes(&receive, || handle.emit("changed", ())));
    let state = app.state::<App>();
    *state.session.lock().unwrap() = Some(session);
    *state.watcher.lock().unwrap() = Some(watcher);
    if let Ok(path) = last_project(app) {
        let _ = std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))
            .and_then(|()| std::fs::write(path, root.to_string_lossy().as_bytes()));
    }
    Ok(())
}

/// Tells once about changes that come together. Ends when the project is closed.
fn tell_changes<E>(receive: &Receiver<()>, tell: impl Fn() -> std::result::Result<(), E>) {
    while receive.recv().is_ok() {
        std::thread::sleep(Duration::from_millis(60));
        while receive.try_recv().is_ok() {}
        if tell().is_err() {
            return;
        }
    }
}

fn last_project(app: &AppHandle) -> Result<PathBuf> {
    Ok(app.path().app_config_dir()?.join("last-project"))
}

/// Opens the folder given on the command line, or the last one. False when there is none.
#[tauri::command]
async fn start(app: AppHandle) -> Answer<bool> {
    if app.state::<App>().session.lock().unwrap().is_some() {
        return Ok(true);
    }
    if let Some(folder) = std::env::args_os().nth(1) {
        return answer(open(&app, Path::new(&folder)).map(|()| true));
    }
    let last = last_project(&app).ok().and_then(|p| std::fs::read_to_string(p).ok());
    // A folder that was moved or deleted is no reason to fail at the start.
    Ok(last.is_some_and(|folder| open(&app, Path::new(&folder)).is_ok()))
}

#[tauri::command]
async fn choose_folder(app: AppHandle) -> Answer<bool> {
    let Some(folder) = app.dialog().file().blocking_pick_folder() else { return Ok(false) };
    answer(folder.into_path().map_err(Into::into).and_then(|f| open(&app, &f)).map(|()| true))
}

/// Puts the example knight into a folder of the person's choice and opens it.
#[tauri::command]
async fn take_knight(app: AppHandle) -> Answer<bool> {
    let Some(folder) = app.dialog().file().blocking_pick_folder() else { return Ok(false) };
    answer((|| {
        let folder = folder.into_path()?.join("knight");
        std::fs::create_dir_all(&folder)?;
        for (name, bytes) in KNIGHT {
            let path = folder.join(name);
            // The person may have opened the example here before and changed it.
            if !path.exists() {
                std::fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
            }
        }
        open(&app, &folder)?;
        Ok(true)
    })())
}

#[tauri::command]
async fn overview(app: State<'_, App>) -> Answer<Value> {
    app.with(|s| {
        let reloaded = s.refresh()?;
        let mut overview = s.overview()?;
        overview["reloaded"] = reloaded.into();
        Ok(overview)
    })
}

#[tauri::command]
async fn model(app: State<'_, App>) -> Answer<Response> {
    app.with(|s| s.model()).map(Response::new)
}

#[tauri::command]
async fn clip(app: State<'_, App>, id: String, version: Option<u32>) -> Answer<Value> {
    app.with(|s| s.clip(&id, version))
}

#[tauri::command]
async fn variant(app: State<'_, App>, id: String, index: usize) -> Answer<Value> {
    app.with(|s| s.variant(&id, index))
}

#[tauri::command]
async fn strip(
    app: State<'_, App>,
    id: String,
    version: Option<u32>,
    frames: Vec<usize>,
    size: usize,
) -> Answer<String> {
    app.with(|s| s.strip(&id, version, &frames, size.clamp(16, 400)))
}

#[tauri::command]
async fn accept(app: State<'_, App>, id: String, version: Option<u32>) -> Answer<()> {
    app.with(|s| s.project.accept(&id, version))
}

#[tauri::command]
async fn keep(app: State<'_, App>, id: String) -> Answer<u32> {
    app.with(|s| s.project.record(&id, aviato_project::Author::Agent, ""))
}

#[tauri::command]
async fn restore(app: State<'_, App>, id: String, version: u32) -> Answer<u32> {
    app.with(|s| s.restore(&id, version))
}

#[tauri::command]
async fn add_mark(app: State<'_, App>, mark: Mark) -> Answer<u32> {
    app.with(|s| s.project.add_mark(mark))
}

#[tauri::command]
async fn remove_mark(app: State<'_, App>, id: u32) -> Answer<()> {
    app.with(|s| s.project.remove_mark(id))
}

#[tauri::command]
async fn hold(app: State<'_, App>, on: bool) -> Answer<()> {
    app.with(|s| s.project.hold(on))
}

#[tauri::command]
async fn use_variant(app: State<'_, App>, id: String, index: usize) -> Answer<u32> {
    app.with(|s| s.use_variant(&id, index))
}

#[tauri::command]
async fn reject_variant(app: State<'_, App>, id: String, index: usize, why: String) -> Answer<()> {
    app.with(|s| s.reject_variant(&id, index, &why))
}

#[tauri::command]
async fn add_taste(app: State<'_, App>, taste: Taste) -> Answer<()> {
    app.with(|s| s.project.set_taste(|all| all.push(taste)))
}

#[tauri::command]
async fn remove_taste(app: State<'_, App>, taste: Taste) -> Answer<()> {
    app.with(|s| s.project.set_taste(|all| all.retain(|t| *t != taste)))
}

/// How an agent starts the MCP server that is part of this very program.
#[tauri::command]
fn program() -> Answer<String> {
    std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| e.to_string())
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        if let Err(error) = aviato_cli::mcp::serve() {
            eprintln!("error: {error:#}");
            std::process::exit(2);
        }
        return;
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(App::default())
        .invoke_handler(tauri::generate_handler![
            start,
            program,
            choose_folder,
            take_knight,
            overview,
            model,
            clip,
            variant,
            strip,
            accept,
            keep,
            restore,
            add_mark,
            remove_mark,
            hold,
            use_variant,
            reject_variant,
            add_taste,
            remove_taste
        ])
        .run(tauri::generate_context!())
        .expect("the window could not start");
}
