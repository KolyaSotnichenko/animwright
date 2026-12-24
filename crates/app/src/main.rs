// No console window beside the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod adopt;
mod agents;
mod asked;
mod export;
mod flat;
mod recent;
mod rigging;
mod session;
mod update;

use std::any::Any;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use animwright_cli::commands;
use animwright_core::Character;
use animwright_project::{Mark, Taste, shelf};
use animwright_sprites::Settings;
use anyhow::{Context, Result, bail};
use asked::Asked;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use rigging::Rigging;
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
    /// What this program was started with, or was asked for while it runs. The page takes it when it is ready.
    asked: Mutex<Option<Asked>>,
    /// The model that gets a skeleton now.
    rigging: Mutex<Option<Rigging>>,
    session: Mutex<Option<Session>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
}

type Answer<T> = std::result::Result<T, String>;

fn answer<T>(result: Result<T>) -> Answer<T> {
    result.map_err(|e| format!("{e:#}"))
}

/// Every value behind these locks is replaced as a whole, so a panic leaves nothing half made that
/// would be a reason to refuse all that comes after it.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Runs a command so that a panic in it comes back to the page as an error.
fn unbroken<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| bail!("the window failed on this: {}", said(&*panic)))
}

fn said(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<&str>().copied();
    text.or_else(|| panic.downcast_ref::<String>().map(String::as_str)).unwrap_or("no reason was given")
}

impl App {
    fn with<T>(&self, work: impl FnOnce(&mut Session) -> Result<T>) -> Answer<T> {
        let mut session = locked(&self.session);
        answer(unbroken(|| session.as_mut().context("no project is open").and_then(work)))
    }

    fn rigging<T>(&self, work: impl FnOnce(&mut Rigging) -> Result<T>) -> Answer<T> {
        let mut rigging = locked(&self.rigging);
        answer(unbroken(|| rigging.as_mut().context("no model is being given a skeleton").and_then(work)))
    }
}

fn open(app: &AppHandle, root: &Path) -> Result<()> {
    // A heavy model takes a while, and the window says so. Without a name there is nothing to wait for.
    app.emit("opening", root.file_name().map(|n| n.to_string_lossy()))?;
    let session = Session::open(root).inspect_err(|_| drop(app.emit("opening", None::<String>)))?;
    let root = session.project.root().to_owned();
    // The list is a convenience, so it never keeps a character from opening.
    let _ = recent_list(app).and_then(|list| recent::add(&list, &root, session.portrait(None, 80).unwrap_or_default()));
    let (send, receive) = channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        // Reading a file is an event too on Linux, and must not cause another read.
        if event.is_ok_and(|e| !e.kind.is_access() && e.paths.iter().any(|p| !p.ends_with(".animwright/lock"))) {
            let _ = send.send(());
        }
    })?;
    watcher.watch(&root, RecursiveMode::Recursive)?;
    let handle = app.clone();
    std::thread::spawn(move || tell_changes(&receive, || handle.emit("changed", ())));
    let state = app.state::<App>();
    *locked(&state.session) = Some(session);
    *locked(&state.watcher) = Some(watcher);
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

fn recent_list(app: &AppHandle) -> Result<PathBuf> {
    let folder = app.path().app_config_dir()?;
    let list = folder.join("recent.json");
    // The app was called Aviato before version 0.2.
    let old = folder.with_file_name("app.aviato.desktop").join("recent.json");
    if !list.exists() && old.is_file() {
        std::fs::create_dir_all(&folder)?;
        std::fs::copy(old, &list)?;
    }
    Ok(list)
}

#[tauri::command]
async fn recent_characters(app: AppHandle) -> Answer<Vec<Value>> {
    let open = locked(&app.state::<App>().session).as_ref().map(|s| s.project.root().to_owned());
    answer(recent_list(&app).map(|list| recent::show(&list, &shelf::made(), open.as_deref())))
}

/// Opens the character in a folder that a person picked, or the only one below it. With several there it
/// puts all of them on the launch screen, and answers how many.
fn open_in(app: &AppHandle, folder: &Path) -> Result<Value> {
    let found = shelf::characters_in(folder);
    match found.as_slice() {
        [] => bail!("no character in {}", folder.display()),
        [only] => open(app, only).map(|()| true.into()),
        several => {
            let list = recent_list(app)?;
            for root in several.iter().rev() {
                recent::add(&list, root, String::new())?;
            }
            Ok(several.len().into())
        }
    }
}

#[tauri::command]
async fn open_folder(app: AppHandle, root: PathBuf) -> Answer<Value> {
    answer(open_in(&app, &root))
}

/// A picture for a character on the launch screen that this window has not opened yet.
#[tauri::command]
async fn portrait(root: PathBuf, clip: Option<String>, size: usize) -> Answer<String> {
    answer(Session::open(&root).and_then(|s| s.portrait(clip.as_deref(), size.clamp(16, 1024))))
}

/// Copies the open character out of a folder that will be deleted, and opens the copy. Returns its place.
#[tauri::command]
async fn keep_character(app: AppHandle) -> Answer<PathBuf> {
    let project = app.state::<App>().with(|s| Ok(s.project.clone()))?;
    answer((|| {
        let name = project.root().file_name().context("the character has no folder")?.to_string_lossy();
        let folder = adopt::free_folder(&shelf::home().context("the home folder is unknown")?, &name);
        project.copy_to(&folder)?;
        adopt::bring_model(project.root(), &folder)?;
        open(&app, &folder)?;
        project.report_moved(&folder)?;
        Ok(folder)
    })())
}

/// What the window was asked to open, once.
#[tauri::command]
fn asked(app: State<'_, App>) -> Option<Asked> {
    locked(&app.asked).take()
}

/// The character that was asked for is on the screen now, and an agent may be waiting to hear that.
#[tauri::command]
async fn showing(app: State<'_, App>) -> Answer<()> {
    // A folder that cannot be written to is still worth a look.
    app.with(|s| Ok(drop(s.project.report_shown())))
}

/// Whether a character is open, after the page was loaded again.
#[tauri::command]
fn started(app: State<'_, App>) -> bool {
    locked(&app.session).is_some()
}

/// Something outside wants a character on the screen: an agent, or the system for a dropped folder.
fn ask(app: &AppHandle, asked: Option<Asked>) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
    if asked.is_some() {
        *locked(&app.state::<App>().asked) = asked;
        let _ = app.emit("asked", ());
    }
}

#[tauri::command]
async fn choose_folder(app: AppHandle) -> Answer<Value> {
    let Some(folder) = app.dialog().file().blocking_pick_folder() else { return Ok(false.into()) };
    answer(folder.into_path().map_err(Into::into).and_then(|f| open_in(&app, &f)))
}

/// The file that the person picked: a model to make a character of, or None when they changed their mind.
#[tauri::command]
async fn choose_model(app: AppHandle) -> Answer<Option<PathBuf>> {
    let picked = app.dialog().file().add_filter("3D", &["glb", "vrm", "fbx"]).blocking_pick_file();
    answer(picked.map(|f| f.into_path().map_err(Into::into)).transpose())
}

#[tauri::command]
async fn choose_place(app: AppHandle) -> Answer<Option<PathBuf>> {
    let picked = app.dialog().file().blocking_pick_folder();
    answer(picked.map(|f| f.into_path().map_err(Into::into)).transpose())
}

/// The bytes of a model that the window turns into a GLB itself.
#[tauri::command]
async fn read_model(path: PathBuf) -> Answer<Response> {
    answer(std::fs::read(&path).with_context(|| format!("cannot read {}", path.display())).map(Response::new))
}

/// Keeps a GLB that the window made until the person has decided about it. Returns its place.
#[tauri::command]
async fn keep_model(app: AppHandle, request: tauri::ipc::Request<'_>) -> Answer<PathBuf> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("no model was sent".into()) };
    answer((|| {
        let folder = app.path().app_cache_dir()?;
        std::fs::create_dir_all(&folder)?;
        let path = folder.join("converted.glb");
        std::fs::write(&path, bytes)?;
        Ok(path)
    })())
}

/// Where a new character of this name would go.
#[tauri::command]
async fn new_place(app: AppHandle, name: String, inside: Option<PathBuf>) -> Answer<PathBuf> {
    answer((|| {
        let inside = match inside {
            Some(folder) => folder,
            None => app.path().document_dir().or_else(|_| app.path().home_dir())?.join("Animwright"),
        };
        Ok(adopt::free_folder(&inside, &name))
    })())
}

#[tauri::command]
async fn examine(model: PathBuf, character: Character, part: Option<String>) -> Answer<Value> {
    answer(adopt::examine(&model, &character, part.as_deref()))
}

/// Makes a folder with the model in it, and opens it. With `carry` the clips of the open character
/// go along. Returns the names of those that this body cannot do.
#[tauri::command]
async fn adopt_model(
    app: AppHandle,
    folder: PathBuf,
    model: PathBuf,
    name: String,
    character: Character,
    carry: bool,
    rigged: bool,
) -> Answer<Vec<String>> {
    let from = if carry { Some(app.state::<App>().with(|s| Ok(s.project.clone()))?) } else { None };
    answer(adopt::create(&folder, &model, &name, character).and_then(|()| {
        if rigged {
            app.state::<App>().rigging(|r| r.keep(&folder, &name)).map_err(anyhow::Error::msg)?;
        }
        let left = from.map_or(Ok(Vec::new()), |from| adopt::carry(&from, &folder))?;
        open(&app, &folder)?;
        Ok(left)
    }))
}

/// Starts giving a skeleton to a model that has none.
#[tauri::command]
async fn rig_open(app: AppHandle, model: PathBuf) -> Answer<Value> {
    answer((|| {
        let folder = app.path().app_cache_dir()?.join("rigging");
        let rigging = Rigging::open(&model, &folder)?;
        let view = rigging.view()?;
        *locked(&app.state::<App>().rigging) = Some(rigging);
        Ok(view)
    })())
}

#[tauri::command]
async fn rig_move(
    app: State<'_, App>,
    name: String,
    left: Option<f64>,
    forward: Option<f64>,
    up: Option<f64>,
) -> Answer<Value> {
    app.rigging(|r| r.move_joint(&name, left, forward, up))
}

#[tauri::command]
async fn rig_turn(app: State<'_, App>) -> Answer<Value> {
    app.rigging(Rigging::turn)
}

/// Takes some seconds, and tells how far it is with `rigging` events.
#[tauri::command]
async fn rig_bind(app: AppHandle) -> Answer<Value> {
    app.state::<App>().rigging(|r| {
        r.bind(&|done| {
            let _ = app.emit("rigging", done);
        })
    })
}

#[tauri::command]
async fn rig_save(app: State<'_, App>) -> Answer<PathBuf> {
    app.rigging(|r| r.save())
}

/// The open character: where its model is and what its file says.
#[tauri::command]
async fn character(app: State<'_, App>) -> Answer<(PathBuf, Character)> {
    app.with(|s| {
        let character = Character::read(&s.project.character())?;
        Ok((s.project.root().join(&character.model), character))
    })
}

#[tauri::command]
async fn change_character(app: State<'_, App>, character: Character) -> Answer<()> {
    app.with(|s| adopt::change(s.project.root(), character))
}

/// The model without any clip, in the form of a clip that does not move.
#[tauri::command]
async fn rest(app: State<'_, App>) -> Answer<Value> {
    app.with(|s| Ok(s.rest()))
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
    app.with(|s| s.project.record(&id, animwright_project::Author::Agent, ""))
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

/// The clip as sprites with these settings.
#[tauri::command]
async fn sprites(app: State<'_, App>, id: String, version: Option<u32>, settings: Settings) -> Answer<Value> {
    app.with(|s| s.sprites(&id, version, &settings))
}

#[tauri::command]
async fn set_sprites(app: State<'_, App>, settings: Settings) -> Answer<()> {
    app.with(|s| settings.save(s.project.root()))
}

#[tauri::command]
async fn save_sprites(app: State<'_, App>, id: String, version: Option<u32>) -> Answer<PathBuf> {
    app.with(|s| s.save_sprites(&id, version))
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

/// Where the clips go: the folder that the person picks, or the right place in the project of a game.
#[tauri::command]
async fn export_place(app: AppHandle, engine: String, sprites: bool) -> Answer<Option<PathBuf>> {
    let picked = app.dialog().file().blocking_pick_folder();
    let Some(picked) = picked.map(|p| p.into_path().map_err(|e| e.to_string())).transpose()? else { return Ok(None) };
    app.state::<App>().with(|s| {
        let name = s.project.root().file_name().context("the character has no folder")?.to_string_lossy();
        let name = if sprites { format!("{name}-sprites") } else { name.into_owned() };
        Ok(Some(export::place(&engine, &picked, &name)))
    })
}

#[tauri::command]
async fn export_clips(
    app: State<'_, App>,
    engine: String,
    sprites: bool,
    folder: Option<PathBuf>,
    travel: bool,
    drafts: bool,
) -> Answer<Value> {
    let (character, root) = app.with(|s| Ok((s.project.character(), s.project.root().to_owned())))?;
    let own = || root.join("export").join(if sprites { format!("{engine}-sprites") } else { engine.clone() });
    let folder = folder.unwrap_or_else(own);
    if sprites {
        return answer(export::export_sprites(&engine, &character, &folder, drafts));
    }
    answer(export::export(&engine, &character, &folder, travel, drafts))
}

/// Whether the engine imported the export well, and what it said. Nothing until it has done so.
#[tauri::command]
async fn export_result(folder: PathBuf) -> Answer<Option<(bool, String)>> {
    answer(animwright_cli::work::imported(&folder))
}

/// How an agent starts the MCP server that is part of this very program.
#[tauri::command]
fn program() -> Answer<String> {
    std::env::current_exe().map(|p| p.display().to_string()).map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args_os().skip(1).map(|a| a.to_string_lossy().into_owned()).collect();
    // The commands work here too, because this may be the only program that is installed.
    if commands::is_command(&args) {
        return commands::main(args);
    }
    let first = App::default();
    let here = std::env::current_dir().unwrap_or_default();
    *locked(&first.asked) = Asked::from_args(&args, &here);
    std::thread::spawn(agents::refresh);
    tauri::Builder::default()
        // The first of the plugins, so that a second window never gets far.
        .plugin(tauri_plugin_single_instance::init(|app, args, here| {
            ask(app, Asked::from_args(args.get(1..).unwrap_or_default(), Path::new(&here)));
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(first)
        .manage(update::Waiting::default())
        .invoke_handler(tauri::generate_handler![
            asked,
            showing,
            started,
            portrait,
            keep_character,
            program,
            update::find_update,
            update::install_update,
            agents::agents,
            agents::connect_agent,
            agents::disconnect_agent,
            agents::launch_agent,
            choose_folder,
            recent_characters,
            open_folder,
            take_knight,
            choose_model,
            choose_place,
            read_model,
            keep_model,
            new_place,
            examine,
            adopt_model,
            rig_open,
            rig_move,
            rig_turn,
            rig_bind,
            rig_save,
            character,
            change_character,
            rest,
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
            sprites,
            set_sprites,
            save_sprites,
            export_place,
            export_clips,
            export_result,
            use_variant,
            reject_variant,
            add_taste,
            remove_taste
        ])
        .build(tauri::generate_context!())
        .expect("the window could not start")
        .run(|_app, _event| {
            // A folder dropped on the app's icon, or `open -a Animwright <folder>`.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Opened { urls } = &_event {
                let folder = urls.iter().find_map(|url| url.to_file_path().ok());
                ask(_app, folder.map(|root| Asked::new(root, None)));
            }
        });
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panic_in_one_command_does_not_stop_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        for name in ["Knight.glb", "character.toml", "attack.toml"] {
            std::fs::copy(example.join(name), folder.path().join(name)).unwrap();
        }
        let app = App::default();
        *locked(&app.session) = Some(Session::open(folder.path()).unwrap());
        let failed = app.with(|_| -> Result<()> { panic!("frame 99 of 27") });
        assert_eq!(failed.unwrap_err(), "the window failed on this: frame 99 of 27");
        assert!(app.with(|s| s.overview()).is_ok());

        // Even a lock that was left poisoned is taken again.
        let _ = std::thread::scope(|scope| {
            scope
                .spawn(|| {
                    let _held = locked(&app.session);
                    panic!("while holding the lock");
                })
                .join()
        });
        assert!(app.session.is_poisoned());
        assert!(app.with(|s| s.overview()).is_ok());
    }
}
