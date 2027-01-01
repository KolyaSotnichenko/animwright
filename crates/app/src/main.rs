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
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use animwright_cli::commands;
use animwright_core::{Character, own, textures};
use animwright_project::{Mark, Taste, shelf};
use animwright_sprites::Settings;
use anyhow::{Context, Result, bail};
use asked::Asked;
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use rayon::{ThreadPool, ThreadPoolBuilder};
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
    /// The motion file that the person is asked about.
    motion: Mutex<Option<Vec<u8>>>,
    /// What is known about the models that are being added or changed.
    examined: adopt::Examined,
    /// The open character. The lock is only held to take or to replace it, never while work is done on it.
    session: Mutex<Option<Arc<Session>>>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    /// The character that is being read now: its turn and name.
    opening: Mutex<Option<(u64, String)>>,
    /// Counts the readings that were started, and the one of the character that is open. The latest wins.
    turns: AtomicU64,
    open: AtomicU64,
    // Each of these keeps one kind of work from running twice at the same time. None keeps a read waiting.
    /// Reading a character again after its files changed.
    reloading: Mutex<()>,
    /// What the person changes in the files of the project.
    writing: Mutex<()>,
    /// Sprites, which need much memory.
    baking: Mutex<()>,
    /// Small pictures of clips.
    drawing: Mutex<()>,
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

/// Takes a reading off the list of what is going on, however it ends.
struct Opening<'a> {
    app: &'a App,
    turn: u64,
}

impl Drop for Opening<'_> {
    fn drop(&mut self) {
        let mut opening = locked(&self.app.opening);
        if opening.as_ref().is_some_and(|o| o.0 == self.turn) {
            *opening = None;
        }
    }
}

impl App {
    /// The open character as it is now. It stays the same for whoever has it, whatever is opened next.
    fn current(&self) -> Result<Arc<Session>> {
        locked(&self.session).clone().context("no project is open")
    }

    fn with<T>(&self, work: impl FnOnce(&Session) -> Result<T>) -> Answer<T> {
        answer(unbroken(|| work(&*self.current()?)))
    }

    /// Work that changes files of the project, one at a time.
    fn change<T>(&self, work: impl FnOnce(&Session) -> Result<T>) -> Answer<T> {
        let _one = locked(&self.writing);
        self.with(work)
    }

    fn rigging<T>(&self, work: impl FnOnce(&mut Rigging) -> Result<T>) -> Result<T> {
        let mut rigging = locked(&self.rigging);
        rigging.as_mut().context("no model is being given a skeleton").and_then(work)
    }

    fn begin_opening(&self, name: String) -> Opening<'_> {
        let turn = self.turns.fetch_add(1, Ordering::Relaxed) + 1;
        *locked(&self.opening) = Some((turn, name));
        Opening { app: self, turn }
    }

    /// Puts a character in the place of the open one, unless one that was asked for later is there already.
    fn put(&self, turn: u64, session: Session, watcher: Option<RecommendedWatcher>) {
        let mut now = locked(&self.session);
        if self.open.load(Ordering::Relaxed) > turn {
            return;
        }
        self.open.store(turn, Ordering::Relaxed);
        *now = Some(Arc::new(session));
        *locked(&self.watcher) = watcher;
    }

    /// The open character, read again first if its files changed.
    fn up_to_date(&self) -> Result<Arc<Session>> {
        if !self.current()?.stale() {
            return self.current();
        }
        let _one = locked(&self.reloading);
        let session = self.current()?;
        if !session.stale() {
            return Ok(session);
        }
        let (again, done) = session.reread();
        self.replace(&session, again);
        done?;
        self.current()
    }

    /// A new reading of `old`. It is thrown away if another character was opened meanwhile.
    fn replace(&self, old: &Arc<Session>, new: Session) {
        let mut now = locked(&self.session);
        if now.as_ref().is_some_and(|session| Arc::ptr_eq(session, old)) {
            *now = Some(Arc::new(new));
        }
    }

    /// The name of the character that is on its way to the screen.
    fn on_the_way(&self) -> Option<String> {
        let reading = locked(&self.opening).as_ref().map(|o| o.1.clone());
        reading.or_else(|| locked(&self.asked).as_ref().and_then(Asked::name))
    }
}

/// Long work that splits itself up gets threads of its own. In the common ones its pieces would stand
/// before those of a clip that the window asks for meanwhile, which then waits for all of it.
fn aside<T: Send>(work: impl FnOnce() -> Result<T> + Send) -> Result<T> {
    static THREADS: LazyLock<Option<ThreadPool>> = LazyLock::new(|| ThreadPoolBuilder::new().build().ok());
    match &*THREADS {
        Some(threads) => threads.install(work),
        None => work(),
    }
}

/// Runs slow work on a thread of its own, so that neither the window nor another command waits for it.
async fn slow<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&AppHandle) -> Result<T> + Send + 'static,
) -> Answer<T> {
    let app = app.clone();
    let done = tauri::async_runtime::spawn_blocking(move || answer(unbroken(|| work(&app)))).await;
    done.unwrap_or_else(|error| Err(error.to_string()))
}

/// Slow work on the open character.
async fn on_session<T: Send + 'static>(
    app: &AppHandle,
    work: impl FnOnce(&Session) -> Result<T> + Send + 'static,
) -> Answer<T> {
    slow(app, |app| work(&*app.state::<App>().current()?)).await
}

fn open(app: &AppHandle, root: &Path) -> Result<()> {
    let state = app.state::<App>();
    let name = root.file_name().map(|n| n.to_string_lossy().into_owned());
    // A heavy model takes a while, and the window says so. Without a name there is nothing to wait for.
    let reading = state.begin_opening(name.clone().unwrap_or_default());
    app.emit("opening", name)?;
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
    state.put(reading.turn, session, Some(watcher));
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
    slow(&app, |app| {
        let open = app.state::<App>().current().ok().map(|s| s.project.root().to_owned());
        Ok(recent::show(&recent_list(app)?, &shelf::made(), open.as_deref()))
    })
    .await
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
    slow(&app, move |app| open_in(app, &root)).await
}

/// A picture for a character on the launch screen that this window has not opened yet.
#[tauri::command]
async fn portrait(app: AppHandle, root: PathBuf, clip: Option<String>, size: usize) -> Answer<String> {
    slow(&app, move |_| Session::open(&root)?.portrait(clip.as_deref(), size.clamp(16, 1024))).await
}

/// Copies the open character out of a folder that will be deleted, and opens the copy. Returns its place.
#[tauri::command]
async fn keep_character(app: AppHandle) -> Answer<PathBuf> {
    slow(&app, |app| {
        let project = app.state::<App>().current()?.project.clone();
        let name = project.root().file_name().context("the character has no folder")?.to_string_lossy();
        let folder = adopt::free_folder(&shelf::home().context("the home folder is unknown")?, &name);
        project.copy_to(&folder)?;
        adopt::bring_model(project.root(), &folder)?;
        open(app, &folder)?;
        project.report_moved(&folder)?;
        Ok(folder)
    })
    .await
}

/// What the window was asked to open, once.
#[tauri::command]
async fn asked(app: State<'_, App>) -> Answer<Option<Asked>> {
    Ok(locked(&app.asked).take())
}

/// The name of the character that is being read or is about to be. The page asks at its start, because the
/// event that tells of it may be over before the page listens.
#[tauri::command]
async fn opening(app: State<'_, App>) -> Answer<Option<String>> {
    Ok(app.on_the_way())
}

/// The character that was asked for is on the screen now, and an agent may be waiting to hear that.
#[tauri::command]
async fn showing(app: State<'_, App>) -> Answer<()> {
    app.with(|s| {
        // A folder that cannot be written to is still worth a look.
        drop(s.project.report_shown());
        Ok(())
    })
}

/// Whether a character is open, after the page was loaded again.
#[tauri::command]
async fn started(app: State<'_, App>) -> Answer<bool> {
    Ok(app.current().is_ok())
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
    slow(&app, |app| {
        let Some(folder) = app.dialog().file().blocking_pick_folder() else { return Ok(false.into()) };
        open_in(app, &folder.into_path()?)
    })
    .await
}

/// The file that the person picked: a model to make a character of, or None when they changed their mind.
#[tauri::command]
async fn choose_model(app: AppHandle) -> Answer<Option<PathBuf>> {
    slow(&app, |app| {
        let picked = app.dialog().file().add_filter("3D", &["glb", "vrm", "fbx"]).blocking_pick_file();
        Ok(picked.map(|f| f.into_path()).transpose()?)
    })
    .await
}

#[tauri::command]
async fn choose_place(app: AppHandle) -> Answer<Option<PathBuf>> {
    slow(&app, |app| Ok(app.dialog().file().blocking_pick_folder().map(|f| f.into_path()).transpose()?)).await
}

/// The bytes of a model that the window turns into a GLB itself.
#[tauri::command]
async fn read_model(app: AppHandle, path: PathBuf) -> Answer<Response> {
    slow(&app, move |_| {
        std::fs::read(&path).with_context(|| format!("cannot read {}", path.display())).map(Response::new)
    })
    .await
}

/// The file of a picture that an FBX names, if it is there, and where it was looked for.
#[tauri::command]
async fn find_texture(app: AppHandle, model: PathBuf, names: Vec<String>) -> Answer<Value> {
    slow(&app, move |_| {
        let (path, looked) = textures::find(model.parent().unwrap_or(Path::new("")), &names);
        Ok(serde_json::json!({ "path": path, "looked": looked }))
    })
    .await
}

/// Whether a GLB holds animations and no model.
#[tauri::command]
async fn motion_only(app: AppHandle, path: PathBuf) -> Answer<bool> {
    slow(&app, move |_| Ok(std::fs::read(&path).is_ok_and(|bytes| own::motion_only(&bytes)))).await
}

/// Deletes an added motion file, named by one of its animations.
#[tauri::command]
async fn remove_motion(app: AppHandle, name: String) -> Answer<()> {
    slow(&app, move |app| {
        let state = app.state::<App>();
        let _one = locked(&state.writing);
        state.current()?.remove_motion(&name)
    })
    .await
}

/// How the animations of a motion file suit the open character. The file is kept for `add_motion`.
#[tauri::command]
async fn motion_fit(app: AppHandle, path: PathBuf, name: String) -> Answer<Value> {
    slow(&app, move |app| {
        let bytes = std::fs::read(&path).with_context(|| format!("cannot read {}", path.display()))?;
        let state = app.state::<App>();
        let fit = state.current()?.motion_fit(&bytes, &name)?;
        *locked(&state.motion) = Some(bytes);
        Ok(serde_json::to_value(fit)?)
    })
    .await
}

#[tauri::command]
async fn add_motion(app: AppHandle, name: String) -> Answer<Vec<String>> {
    slow(&app, move |app| {
        let state = app.state::<App>();
        let bytes = locked(&state.motion).take().context("no motion file was chosen")?;
        let _one = locked(&state.writing);
        state.current()?.add_motion(&bytes, &name)
    })
    .await
}

/// Keeps a GLB that the window made until the person has decided about it. Returns its place.
#[tauri::command]
async fn keep_model(app: AppHandle, request: tauri::ipc::Request<'_>) -> Answer<PathBuf> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else { return Err("no model was sent".into()) };
    let bytes = bytes.clone();
    slow(&app, move |app| {
        let folder = app.path().app_cache_dir()?;
        std::fs::create_dir_all(&folder)?;
        let path = folder.join("converted.glb");
        // An FBX comes with a size and a turn on the armature and on the meshes.
        std::fs::write(&path, animwright_core::clean::clean(&bytes)?.unwrap_or(bytes))?;
        Ok(path)
    })
    .await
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
async fn examine(app: AppHandle, model: PathBuf, character: Character, part: Option<String>) -> Answer<Value> {
    slow(&app, move |app| aside(|| app.state::<App>().examined.examine(&model, &character, part.as_deref()))).await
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
    slow(&app, move |app| {
        let from = if carry { Some(app.state::<App>().current()?.project.clone()) } else { None };
        adopt::create(&folder, &model, &name, character)?;
        if rigged {
            app.state::<App>().rigging(|r| r.keep(&folder, &name))?;
        }
        let left = from.map_or(Ok(Vec::new()), |from| adopt::carry(&from, &folder))?;
        open(app, &folder)?;
        Ok(left)
    })
    .await
}

/// Starts giving a skeleton to a model that has none.
#[tauri::command]
async fn rig_open(app: AppHandle, model: PathBuf) -> Answer<Value> {
    slow(&app, move |app| {
        let folder = app.path().app_cache_dir()?.join("rigging");
        let rigging = Rigging::open(&model, &folder)?;
        let view = rigging.view()?;
        *locked(&app.state::<App>().rigging) = Some(rigging);
        Ok(view)
    })
    .await
}

#[tauri::command]
async fn rig_move(
    app: AppHandle,
    name: String,
    left: Option<f64>,
    forward: Option<f64>,
    up: Option<f64>,
) -> Answer<Value> {
    slow(&app, move |app| app.state::<App>().rigging(|r| r.move_joint(&name, left, forward, up))).await
}

#[tauri::command]
async fn rig_turn(app: AppHandle) -> Answer<Value> {
    slow(&app, |app| app.state::<App>().rigging(Rigging::turn)).await
}

/// Takes some seconds, and tells how far it is with `rigging` events.
#[tauri::command]
async fn rig_bind(app: AppHandle) -> Answer<Value> {
    slow(&app, |app| {
        app.state::<App>().rigging(|r| {
            aside(|| {
                r.bind(&|done| {
                    let _ = app.emit("rigging", done);
                })
            })
        })
    })
    .await
}

#[tauri::command]
async fn rig_save(app: AppHandle) -> Answer<PathBuf> {
    slow(&app, |app| app.state::<App>().rigging(|r| r.save())).await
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
async fn change_character(app: AppHandle, character: Character) -> Answer<()> {
    slow(&app, move |app| {
        let state = app.state::<App>();
        let _one = locked(&state.writing);
        adopt::change(state.current()?.project.root(), character)
    })
    .await
}

/// The model without any clip, in the form of a clip that does not move.
#[tauri::command]
async fn rest(app: AppHandle) -> Answer<Value> {
    on_session(&app, |s| Ok(s.rest())).await
}

/// Puts the example knight into a folder of the person's choice and opens it.
#[tauri::command]
async fn take_knight(app: AppHandle) -> Answer<bool> {
    slow(&app, |app| {
        let Some(folder) = app.dialog().file().blocking_pick_folder() else { return Ok(false) };
        let folder = folder.into_path()?.join("knight");
        std::fs::create_dir_all(&folder)?;
        for (name, bytes) in KNIGHT {
            let path = folder.join(name);
            // The person may have opened the example here before and changed it.
            if !path.exists() {
                std::fs::write(&path, bytes).with_context(|| format!("cannot write {}", path.display()))?;
            }
        }
        open(app, &folder)?;
        Ok(true)
    })
    .await
}

#[tauri::command]
async fn overview(app: AppHandle) -> Answer<Value> {
    slow(&app, |app| {
        let session = app.state::<App>().up_to_date()?;
        let mut overview = session.overview()?;
        // Another number than before means that the model has to be loaded again.
        overview["read"] = session.read.into();
        Ok(overview)
    })
    .await
}

#[tauri::command]
async fn model(app: AppHandle) -> Answer<Response> {
    on_session(&app, |s| s.model()).await.map(Response::new)
}

#[tauri::command]
async fn clip(app: AppHandle, id: String, version: Option<u32>) -> Answer<Value> {
    on_session(&app, move |s| s.clip(&id, version)).await
}

#[tauri::command]
async fn variant(app: AppHandle, id: String, index: usize) -> Answer<Value> {
    on_session(&app, move |s| s.variant(&id, index)).await
}

#[tauri::command]
async fn strip(app: AppHandle, id: String, version: Option<u32>, frames: Vec<usize>, size: usize) -> Answer<String> {
    slow(&app, move |app| {
        let state = app.state::<App>();
        let session = state.current()?;
        let _one = locked(&state.drawing);
        session.strip(&id, version, &frames, size.clamp(16, 400))
    })
    .await
}

#[tauri::command]
async fn accept(app: State<'_, App>, id: String, version: Option<u32>) -> Answer<()> {
    app.change(|s| s.project.accept(&id, version))
}

#[tauri::command]
async fn keep(app: State<'_, App>, id: String) -> Answer<u32> {
    app.change(|s| s.project.record(&id, animwright_project::Author::Agent, ""))
}

#[tauri::command]
async fn restore(app: State<'_, App>, id: String, version: u32) -> Answer<u32> {
    app.change(|s| s.restore(&id, version))
}

#[tauri::command]
async fn add_mark(app: State<'_, App>, mark: Mark) -> Answer<u32> {
    app.change(|s| s.project.add_mark(mark))
}

#[tauri::command]
async fn remove_mark(app: State<'_, App>, id: u32) -> Answer<()> {
    app.change(|s| s.project.remove_mark(id))
}

#[tauri::command]
async fn hold(app: State<'_, App>, on: bool) -> Answer<()> {
    app.change(|s| s.project.hold(on))
}

/// The clip as sprites with these settings.
#[tauri::command]
async fn sprites(app: AppHandle, id: String, version: Option<u32>, settings: Settings) -> Answer<Value> {
    slow(&app, move |app| {
        let state = app.state::<App>();
        let session = state.current()?;
        let _one = locked(&state.baking);
        aside(|| session.sprites(&id, version, &settings))
    })
    .await
}

#[tauri::command]
async fn set_sprites(app: State<'_, App>, settings: Settings) -> Answer<()> {
    app.change(|s| settings.save(s.project.root()))
}

#[tauri::command]
async fn save_sprites(app: AppHandle, id: String, version: Option<u32>) -> Answer<PathBuf> {
    slow(&app, move |app| {
        let state = app.state::<App>();
        let session = state.current()?;
        let _one = locked(&state.baking);
        aside(|| session.save_sprites(&id, version))
    })
    .await
}

#[tauri::command]
async fn use_variant(app: State<'_, App>, id: String, index: usize) -> Answer<u32> {
    app.change(|s| s.use_variant(&id, index))
}

#[tauri::command]
async fn reject_variant(app: State<'_, App>, id: String, index: usize, why: String) -> Answer<()> {
    app.change(|s| s.reject_variant(&id, index, &why))
}

#[tauri::command]
async fn add_taste(app: State<'_, App>, taste: Taste) -> Answer<()> {
    app.change(|s| s.project.set_taste(|all| all.push(taste)))
}

#[tauri::command]
async fn remove_taste(app: State<'_, App>, taste: Taste) -> Answer<()> {
    app.change(|s| s.project.set_taste(|all| all.retain(|t| *t != taste)))
}

/// Where the clips go: the folder that the person picks, or the right place in the project of a game.
#[tauri::command]
async fn export_place(app: AppHandle, engine: String, sprites: bool) -> Answer<Option<PathBuf>> {
    slow(&app, move |app| {
        let Some(picked) = app.dialog().file().blocking_pick_folder() else { return Ok(None) };
        let picked = picked.into_path()?;
        let session = app.state::<App>().current()?;
        let name = session.project.root().file_name().context("the character has no folder")?.to_string_lossy();
        let name = if sprites { format!("{name}-sprites") } else { name.into_owned() };
        let folder = export::place(&engine, &picked, &name);
        export::check(&engine, &folder)?;
        Ok(Some(folder))
    })
    .await
}

/// For a folder chosen before, which may no longer be what it was.
#[tauri::command]
async fn export_check(app: AppHandle, engine: String, folder: PathBuf) -> Answer<()> {
    slow(&app, move |_| export::check(&engine, &folder)).await
}

#[tauri::command]
async fn export_clips(
    app: AppHandle,
    engine: String,
    sprites: bool,
    folder: Option<PathBuf>,
    travel: bool,
    drafts: bool,
) -> Answer<Value> {
    on_session(&app, move |s| {
        let (character, root) = (s.project.character(), s.project.root());
        let own = || root.join("export").join(if sprites { format!("{engine}-sprites") } else { engine.clone() });
        let folder = folder.unwrap_or_else(own);
        aside(|| match sprites {
            true => export::export_sprites(&engine, &character, &folder, drafts),
            false => export::export(&engine, &character, &folder, travel, drafts),
        })
    })
    .await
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
            opening,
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
            find_texture,
            motion_only,
            motion_fit,
            add_motion,
            remove_motion,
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
            export_check,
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

    fn knight() -> (tempfile::TempDir, Session) {
        let folder = tempfile::tempdir().unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        for name in ["Knight.glb", "character.toml", "attack.toml"] {
            std::fs::copy(example.join(name), folder.path().join(name)).unwrap();
        }
        let session = Session::open(folder.path()).unwrap();
        (folder, session)
    }

    #[test]
    fn a_read_does_not_wait_for_slow_work() {
        let (_folder, session) = knight();
        let app = App::default();
        app.put(1, session, None);
        let (go, wait) = channel::<()>();
        let (tell, started) = channel::<()>();
        std::thread::scope(|scope| {
            // Slow work holds the character and the locks of its kind until it is let go.
            let app = &app;
            scope.spawn(move || {
                app.with(|_| {
                    let _held = (locked(&app.baking), locked(&app.drawing));
                    tell.send(()).unwrap();
                    wait.recv().unwrap();
                    Ok(())
                })
            });
            started.recv().unwrap();
            let (done, read) = channel();
            scope.spawn(move || done.send(app.up_to_date().and_then(|s| s.overview())).unwrap());
            let overview = read.recv_timeout(Duration::from_secs(60));
            go.send(()).unwrap();
            assert!(overview.expect("the read waited").is_ok());
        });
    }

    #[test]
    fn a_change_of_files_is_read_and_never_takes_the_place_of_another_character() {
        let (folder, session) = knight();
        let (_other, newer) = knight();
        let app = App::default();
        app.put(1, session, None);
        let before = app.current().unwrap();
        assert_eq!(app.up_to_date().unwrap().read, before.read);
        let character = folder.path().join("character.toml");
        let text = std::fs::read_to_string(&character).unwrap();
        std::fs::write(&character, format!("{text}\n")).unwrap();
        assert!(app.up_to_date().unwrap().read > before.read);

        // A reading that ends after another character was opened is thrown away, and so is an older opening.
        let old = app.current().unwrap();
        let again = old.reread().0;
        app.put(3, newer, None);
        let open = app.current().unwrap().read;
        app.replace(&old, again);
        app.put(2, old.reread().0, None);
        assert_eq!(app.current().unwrap().read, open);
    }

    #[test]
    fn what_is_on_its_way_is_named() {
        let app = App::default();
        assert_eq!(app.on_the_way(), None);
        *locked(&app.asked) = Some(Asked::new("/games/zoo".into(), None));
        assert_eq!(app.on_the_way().as_deref(), Some("zoo"));
        locked(&app.asked).take();
        let reading = app.begin_opening("hero".into());
        assert_eq!(app.on_the_way().as_deref(), Some("hero"));
        drop(reading);
        assert_eq!(app.on_the_way(), None);
    }

    #[test]
    fn a_panic_in_one_command_does_not_stop_the_next() {
        let folder = tempfile::tempdir().unwrap();
        let example = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/knight");
        for name in ["Knight.glb", "character.toml", "attack.toml"] {
            std::fs::copy(example.join(name), folder.path().join(name)).unwrap();
        }
        let app = App::default();
        app.put(1, Session::open(folder.path()).unwrap(), None);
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
