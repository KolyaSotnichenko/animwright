//! Tells the coding agents on this computer about Animwright, so that nobody has to type commands or edit settings.
//!
//! An agent gets two things: how to start the MCP server, and the skill. Claude Code takes both as one plugin.

mod files;
mod launch;

use std::path::{Path, PathBuf};

use include_dir::{Dir, include_dir};
use serde::Serialize;
use serde_json::{Map, Value, json};
use toml_edit::{DocumentMut, Item, Table, value};

use files::{read, write};

static SKILL: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../skills/animwright");
const NAME: &str = "animwright";
/// What it was called before version 0.2. An agent connected then is moved to the new name.
const OLD_NAME: &str = "aviato";

#[derive(Debug, thiserror::Error)]
pub enum Problem {
    #[error("no agent is called \"{0}\"; known are claude, codex, cursor, gemini and vscode")]
    Unknown(String),
    #[error("{} is a temporary place: move Animwright to the Applications folder and open it from there", .0.display())]
    Temporary(PathBuf),
    #[error("{} is not understood, so it was left as it is: {why}", path.display())]
    Unreadable { path: PathBuf, why: String },
    #[error("{} is a link to another folder, so it was left as it is", .0.display())]
    Link(PathBuf),
    #[error("{} already holds something else called animwright, so it was left as it is", .0.display())]
    Foreign(PathBuf),
    #[error("cannot use {}: {error}", path.display())]
    File { path: PathBuf, error: std::io::Error },
    #[error("{0} was not found on this computer")]
    NotFound(&'static str),
    #[error("no terminal could be opened: {0}")]
    Terminal(std::io::Error),
}

type Result<T> = std::result::Result<T, Problem>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Claude,
    Codex,
    Cursor,
    Gemini,
    VsCode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Off,
    On,
    /// It starts an Animwright that is no longer there.
    Broken,
}

#[derive(Debug, Serialize)]
pub struct Agent {
    pub id: Kind,
    pub name: &'static str,
    /// It seems to be installed.
    pub found: bool,
    pub state: State,
    /// It can be started in a terminal from here.
    pub launches: bool,
}

/// Where the agents keep their settings.
pub struct Computer {
    home: PathBuf,
    claude: PathBuf,
    codex: PathBuf,
    vscode: PathBuf,
    path: Vec<PathBuf>,
}

impl Computer {
    /// The computer of the person who runs this program.
    pub fn this() -> Option<Self> {
        let mut computer = Self::at(&std::env::home_dir()?);
        let set = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        if let Some(folder) = set("CLAUDE_CONFIG_DIR") {
            computer.claude = folder;
        }
        if let Some(folder) = set("CODEX_HOME") {
            computer.codex = folder;
        }
        if cfg!(windows)
            && let Some(folder) = set("APPDATA")
        {
            computer.vscode = folder.join("Code").join("User");
        }
        if let Some(path) = std::env::var_os("PATH") {
            computer.path.splice(0..0, std::env::split_paths(&path));
        }
        Some(computer)
    }

    /// A computer with this home folder and nothing set differently.
    pub fn at(home: &Path) -> Self {
        let vscode = if cfg!(target_os = "macos") {
            "Library/Application Support/Code/User"
        } else if cfg!(windows) {
            "AppData/Roaming/Code/User"
        } else {
            ".config/Code/User"
        };
        Self {
            home: home.to_owned(),
            claude: home.join(".claude"),
            codex: home.join(".codex"),
            vscode: home.join(vscode),
            path: launch::usual_folders(home),
        }
    }

    pub fn agents(&self) -> Vec<Agent> {
        Kind::ALL
            .into_iter()
            .map(|id| {
                let launches = id.command().is_some_and(|c| self.program(c).is_some());
                Agent {
                    id,
                    name: id.name(),
                    found: launches || self.settings(id).is_dir(),
                    state: self.state(id),
                    launches,
                }
            })
            .collect()
    }

    /// The folder that shows that the agent is or was here.
    fn settings(&self, kind: Kind) -> PathBuf {
        match kind {
            Kind::Claude => self.claude.clone(),
            Kind::Codex => self.codex.clone(),
            Kind::Cursor => self.home.join(".cursor"),
            Kind::Gemini => self.home.join(".gemini"),
            Kind::VsCode => self.vscode.clone(),
        }
    }

    /// The file that says how to start MCP servers.
    fn servers(&self, kind: Kind, name: &str) -> PathBuf {
        match kind {
            Kind::Claude => self.plugin(name).join(".mcp.json"),
            Kind::Codex => self.codex.join("config.toml"),
            Kind::Cursor | Kind::VsCode => self.settings(kind).join("mcp.json"),
            Kind::Gemini => self.settings(kind).join("settings.json"),
        }
    }

    /// Claude Code loads a folder here that has a plugin.json as a plugin, without a marketplace.
    fn plugin(&self, name: &str) -> PathBuf {
        self.claude.join("skills").join(name)
    }

    fn state(&self, kind: Kind) -> State {
        match self.registered(kind, NAME) {
            Ok(Some(program)) if program.is_file() => State::On,
            Ok(Some(_)) => State::Broken,
            // A file that cannot be read is explained when the person tries to connect.
            Ok(None) | Err(_) => State::Off,
        }
    }

    /// The program that the agent starts for the server of this name now.
    fn registered(&self, kind: Kind, name: &str) -> Result<Option<PathBuf>> {
        let path = self.servers(kind, name);
        let Some(text) = read(&path)? else { return Ok(None) };
        let command = if kind == Kind::Codex {
            let all = parse_toml(&path, &text)?;
            all.get("mcp_servers").and_then(|s| s.get(name)?.get("command")?.as_str()).map(PathBuf::from)
        } else {
            let all = parse_json(&path, &text)?;
            all.get(kind.list()).and_then(|s| s.get(name)?.get("command")?.as_str()).map(PathBuf::from)
        };
        Ok(command)
    }

    /// Makes the agent start `program` as its MCP server and know the skill. Everything else in its settings stays.
    pub fn connect(&self, kind: Kind, program: &Path) -> Result<()> {
        let text = program.to_string_lossy();
        // A disk image is gone after a restart, and macOS runs a fresh download from a random folder.
        if text.contains("/AppTranslocation/") || text.starts_with("/Volumes/Animwright") {
            return Err(Problem::Temporary(program.to_owned()));
        }
        if kind == Kind::Claude {
            self.write_plugin(&text)?;
            self.forget_old(kind);
            return Ok(());
        }
        let path = self.servers(kind, NAME);
        let old = read(&path)?.unwrap_or_default();
        let new = if kind == Kind::Codex {
            let mut all = parse_toml(&path, &old)?;
            let servers = all.entry("mcp_servers").or_insert_with(|| {
                let mut table = Table::new();
                table.set_implicit(true);
                Item::Table(table)
            });
            let servers = servers.as_table_like_mut().ok_or_else(|| odd(&path, "mcp_servers is not a table"))?;
            if servers.get(NAME).is_none() {
                servers.insert(NAME, Item::Table(Table::new()));
            }
            let server = servers.get_mut(NAME).and_then(Item::as_table_like_mut);
            let server = server.ok_or_else(|| odd(&path, "mcp_servers.animwright is not a table"))?;
            server.insert("command", value(text.as_ref()));
            server.insert("args", value(toml_edit::Array::from_iter(["mcp"])));
            all.to_string()
        } else {
            let mut all = parse_json(&path, &old)?;
            let servers = all.entry(kind.list()).or_insert_with(|| json!({}));
            let servers = servers.as_object_mut().ok_or_else(|| odd(&path, "the list of servers is not an object"))?;
            let server = servers.entry(NAME).or_insert_with(|| json!({}));
            let server = server.as_object_mut().ok_or_else(|| odd(&path, "animwright is not an object"))?;
            if matches!(kind, Kind::Cursor | Kind::VsCode) {
                server.insert("type".into(), "stdio".into());
            }
            server.insert("command".into(), text.as_ref().into());
            server.insert("args".into(), json!(["mcp"]));
            pretty(&all)
        };
        write(&path, new.as_bytes())?;
        if kind == Kind::Codex {
            self.write_skill(&self.codex_skill(NAME))?;
        }
        self.forget_old(kind);
        Ok(())
    }

    /// Takes away what `connect` wrote.
    pub fn disconnect(&self, kind: Kind) -> Result<()> {
        self.forget_old(kind);
        self.forget(kind, NAME)
    }

    /// Takes away every connection that starts `program` or one that is no longer there, for when Animwright is
    /// uninstalled. An agent that starts another Animwright, or a command that it finds by itself, keeps it.
    /// Returns those that were disconnected, and what had to stay.
    pub fn disconnect_all(&self, program: &Path) -> (Vec<Kind>, Vec<(Kind, Problem)>) {
        let (mut done, mut left) = (Vec::new(), Vec::new());
        let real = |path: &Path| path.canonicalize().unwrap_or_else(|_| path.to_owned());
        for kind in Kind::ALL {
            for name in [NAME, OLD_NAME] {
                match self.registered(kind, name) {
                    Ok(Some(command))
                        if real(&command) == real(program) || command.is_absolute() && !command.is_file() =>
                    {
                        match self.forget(kind, name) {
                            Ok(()) => done.push(kind),
                            Err(problem) => left.push((kind, problem)),
                        }
                    }
                    // A file that is not understood matters only if Animwright may be in it.
                    Err(problem) if self.mentions(kind, name) => left.push((kind, problem)),
                    Ok(_) | Err(_) => {}
                }
            }
        }
        done.dedup();
        (done, left)
    }

    fn mentions(&self, kind: Kind, name: &str) -> bool {
        read(&self.servers(kind, name)).ok().flatten().is_some_and(|text| text.contains(name))
    }

    /// The new connection works even if something of the old one has to stay, such as a linked folder.
    fn forget_old(&self, kind: Kind) {
        if matches!(self.registered(kind, OLD_NAME), Ok(Some(_))) {
            let _ = self.forget(kind, OLD_NAME);
        }
    }

    fn forget(&self, kind: Kind, name: &str) -> Result<()> {
        if kind == Kind::Claude {
            return remove_ours(&self.plugin(name));
        }
        let path = self.servers(kind, name);
        if let Some(old) = read(&path)? {
            // A file without Animwright in it is not written again, so that it keeps its own form.
            let new = if kind == Kind::Codex {
                let mut all = parse_toml(&path, &old)?;
                let servers = all.get_mut("mcp_servers").and_then(Item::as_table_like_mut);
                servers.and_then(|servers| servers.remove(name)).map(|_| all.to_string())
            } else {
                let mut all = parse_json(&path, &old)?;
                let servers = all.get_mut(kind.list()).and_then(Value::as_object_mut);
                // `remove` would move the last server into the gap.
                servers.and_then(|servers| servers.shift_remove(name)).map(|_| pretty(&all))
            };
            if let Some(new) = new {
                write(&path, new.as_bytes())?;
            }
        }
        if kind == Kind::Codex { remove_ours(&self.codex_skill(name)) } else { Ok(()) }
    }

    /// Brings connected agents up to date after Animwright was updated or moved. An agent that starts another
    /// Animwright that still exists keeps it.
    pub fn refresh(&self, program: &Path) {
        for kind in Kind::ALL {
            if matches!(self.registered(kind, OLD_NAME), Ok(Some(_))) {
                let _ = self.connect(kind, program);
                continue;
            }
            let Ok(Some(registered)) = self.registered(kind, NAME) else { continue };
            if registered == program || !registered.is_file() {
                // It is only a convenience: the panel shows an agent that is still broken.
                let _ = self.connect(kind, program);
            }
        }
    }

    /// Opens a terminal in the folder with the agent running in it.
    pub fn launch(&self, kind: Kind, folder: &Path) -> Result<()> {
        let program = kind.command().and_then(|c| self.program(c)).ok_or(Problem::NotFound(kind.name()))?;
        launch::terminal(&program, folder).map_err(Problem::Terminal)
    }

    fn program(&self, command: &str) -> Option<PathBuf> {
        launch::find(&self.path, command)
    }

    fn codex_skill(&self, name: &str) -> PathBuf {
        self.home.join(".agents").join("skills").join(name)
    }

    fn write_plugin(&self, program: &str) -> Result<()> {
        let folder = self.plugin(NAME);
        self.write_skill(&folder)?;
        let plugin = json!({
            "name": NAME,
            "description": "Make game animations with Animwright: the tools to see and check them, and the guide.",
            "version": env!("CARGO_PKG_VERSION"),
            "homepage": "https://github.com/KolyaSotnichenko/animwright",
            "license": "GPL-3.0-only",
        });
        write(&folder.join(".claude-plugin").join("plugin.json"), format!("{plugin:#}\n").as_bytes())?;
        let servers = json!({ "mcpServers": { NAME: { "command": program, "args": ["mcp"] } } });
        write(&folder.join(".mcp.json"), format!("{servers:#}\n").as_bytes())
    }

    fn write_skill(&self, folder: &Path) -> Result<()> {
        let files = all_files(&SKILL);
        if files.iter().all(|f| std::fs::read(folder.join(f.path())).is_ok_and(|old| old == f.contents()))
            && !folder.is_symlink()
        {
            // An agent may be reading it.
            return Ok(());
        }
        // Files of an older version must not stay.
        remove_ours(folder)?;
        for file in files {
            write(&folder.join(file.path()), file.contents())?;
        }
        Ok(())
    }
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Claude, Kind::Codex, Kind::Cursor, Kind::Gemini, Kind::VsCode];

    pub fn named(id: &str) -> Result<Self> {
        Ok(match id {
            "claude" => Kind::Claude,
            "codex" => Kind::Codex,
            "cursor" => Kind::Cursor,
            "gemini" => Kind::Gemini,
            "vscode" => Kind::VsCode,
            _ => return Err(Problem::Unknown(id.to_owned())),
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Kind::Claude => "Claude Code",
            Kind::Codex => "Codex",
            Kind::Cursor => "Cursor",
            Kind::Gemini => "Gemini CLI",
            Kind::VsCode => "VS Code",
        }
    }

    /// The command of an agent that lives in a terminal.
    fn command(self) -> Option<&'static str> {
        match self {
            Kind::Claude => Some("claude"),
            Kind::Codex => Some("codex"),
            Kind::Gemini => Some("gemini"),
            Kind::Cursor | Kind::VsCode => None,
        }
    }

    /// What the list of servers is called in its JSON.
    fn list(self) -> &'static str {
        if self == Kind::VsCode { "servers" } else { "mcpServers" }
    }
}

fn odd(path: &Path, why: &str) -> Problem {
    Problem::Unreadable { path: path.to_owned(), why: why.to_owned() }
}

fn parse_json(path: &Path, text: &str) -> Result<Map<String, Value>> {
    if text.trim().is_empty() {
        return Ok(Map::new());
    }
    serde_json::from_str(text).map_err(|e| odd(path, &e.to_string()))
}

fn parse_toml(path: &Path, text: &str) -> Result<DocumentMut> {
    text.parse().map_err(|e: toml_edit::TomlError| odd(path, e.message()))
}

fn pretty(all: &Map<String, Value>) -> String {
    format!("{:#}\n", Value::Object(all.clone()))
}

fn all_files<'a>(folder: &'a Dir<'a>) -> Vec<&'a include_dir::File<'a>> {
    folder.files().chain(folder.dirs().flat_map(all_files)).collect()
}

/// Deletes a folder with the Animwright skill in it. One that holds anything else is a reason to stop.
fn remove_ours(folder: &Path) -> Result<()> {
    let error = |error| Problem::File { path: folder.to_owned(), error };
    match std::fs::symlink_metadata(folder) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(error(e)),
        // Somebody who works on the skill may link to it, and their files must survive.
        Ok(data) if data.is_symlink() => return Err(Problem::Link(folder.to_owned())),
        Ok(_) => {}
    }
    let skill = read(&folder.join("SKILL.md"))?.unwrap_or_default();
    if !skill.lines().take(10).any(|l| [NAME, OLD_NAME].iter().any(|n| l.trim_end().strip_prefix("name: ") == Some(n)))
    {
        return Err(Problem::Foreign(folder.to_owned()));
    }
    std::fs::remove_dir_all(folder).map_err(error)
}
