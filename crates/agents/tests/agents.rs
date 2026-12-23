use std::fs;
use std::path::{Path, PathBuf};

use animwright_agents::{Computer, Kind, Problem, State};
use tempfile::TempDir;

struct Home {
    folder: TempDir,
    program: PathBuf,
}

impl Home {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("My Apps/animwright-app");
        fs::create_dir(program.parent().unwrap()).unwrap();
        fs::write(&program, "").unwrap();
        Self { folder, program }
    }

    fn computer(&self) -> Computer {
        Computer::at(self.folder.path())
    }

    fn put(&self, path: &str, text: &str) {
        let path = self.folder.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn get(&self, path: &str) -> String {
        fs::read_to_string(self.folder.path().join(path)).unwrap()
    }

    fn state(&self, kind: Kind) -> State {
        self.computer().agents().into_iter().find(|a| a.id == kind).unwrap().state
    }
}

#[test]
fn every_agent_connects_and_disconnects() {
    let home = Home::new();
    for kind in Kind::ALL {
        assert_eq!(home.state(kind), State::Off, "{kind:?}");
        // Twice, as when the person presses the button again.
        home.computer().connect(kind, &home.program).unwrap();
        home.computer().connect(kind, &home.program).unwrap();
        assert_eq!(home.state(kind), State::On, "{kind:?}");
        home.computer().disconnect(kind).unwrap();
        assert_eq!(home.state(kind), State::Off, "{kind:?}");
    }
}

#[test]
fn an_agent_is_found_by_its_settings() {
    let home = Home::new();
    home.put(".cursor/argv.json", "{}");
    let found = |kind| home.computer().agents().into_iter().find(|a| a.id == kind).unwrap().found;
    assert!(found(Kind::Cursor));
    assert!(!found(Kind::VsCode));
}

#[test]
fn claude_gets_the_server_and_the_skill_as_one_plugin() {
    let home = Home::new();
    home.computer().connect(Kind::Claude, &home.program).unwrap();
    assert!(home.get(".claude/skills/animwright/.claude-plugin/plugin.json").contains("\"name\": \"animwright\""));
    assert_eq!(
        home.get(".claude/skills/animwright/SKILL.md"),
        fs::read_to_string("../../skills/animwright/SKILL.md").unwrap()
    );
    let servers: serde_json::Value = serde_json::from_str(&home.get(".claude/skills/animwright/.mcp.json")).unwrap();
    assert_eq!(servers["mcpServers"]["animwright"]["command"], home.program.to_str().unwrap());
}

#[test]
fn other_settings_stay_as_they_were() {
    let home = Home::new();
    let codex = "# mine\nmodel = \"x\" # fast\n\n[mcp_servers.other]\ncommand = \"o\"\n";
    home.put(".codex/config.toml", codex);
    let gemini = "{\n  \"zeta\": 1,\n  \"mcpServers\": {\n    \"other\": {\n      \"command\": \"o\"\n    },\n    \"last\": {}\n  },\n  \"alpha\": 2\n}\n";
    home.put(".gemini/settings.json", gemini);
    for kind in [Kind::Codex, Kind::Gemini] {
        home.computer().connect(kind, &home.program).unwrap();
    }
    assert!(home.get(".codex/config.toml").starts_with(codex));
    for kind in [Kind::Codex, Kind::Gemini] {
        home.computer().disconnect(kind).unwrap();
    }
    assert_eq!(home.get(".codex/config.toml"), codex);
    assert_eq!(home.get(".gemini/settings.json"), gemini);
}

#[test]
fn settings_that_cannot_be_read_are_not_touched() {
    let home = Home::new();
    home.put(".gemini/settings.json", "{ // a remark\n}");
    let result = home.computer().connect(Kind::Gemini, &home.program);
    assert!(matches!(result, Err(Problem::Unreadable { .. })));
    assert_eq!(home.get(".gemini/settings.json"), "{ // a remark\n}");
}

#[test]
fn a_skill_of_somebody_else_is_not_deleted() {
    let home = Home::new();
    home.put(".claude/skills/animwright/SKILL.md", "---\nname: flying\n---\n");
    assert!(matches!(home.computer().connect(Kind::Claude, &home.program), Err(Problem::Foreign(_))));
    assert!(matches!(home.computer().disconnect(Kind::Claude), Err(Problem::Foreign(_))));
    assert_eq!(home.get(".claude/skills/animwright/SKILL.md"), "---\nname: flying\n---\n");
}

#[test]
fn a_moved_app_is_found_again_and_another_one_is_kept() {
    let home = Home::new();
    let moved = home.folder.path().join("animwright-app");
    home.computer().connect(Kind::Codex, &home.program).unwrap();
    fs::write(&moved, "").unwrap();
    home.computer().refresh(&moved);
    assert!(home.get(".codex/config.toml").contains("My Apps"));
    fs::remove_file(&home.program).unwrap();
    assert_eq!(home.state(Kind::Codex), State::Broken);
    home.computer().refresh(&moved);
    assert_eq!(home.state(Kind::Codex), State::On);
    // Nothing was connected here, so nothing appears.
    assert_eq!(home.state(Kind::Claude), State::Off);
}

#[test]
fn an_app_in_a_temporary_place_is_not_connected() {
    let home = Home::new();
    for place in [
        "/Volumes/Animwright/Animwright.app/Contents/MacOS/animwright-app",
        "/private/var/folders/x/AppTranslocation/1/animwright-app",
    ] {
        let result = home.computer().connect(Kind::Claude, Path::new(place));
        assert!(matches!(result, Err(Problem::Temporary(_))));
    }
    assert_eq!(home.state(Kind::Claude), State::Off);
}

#[test]
fn an_agent_connected_under_the_old_name_is_moved_to_the_new_one() {
    let home = Home::new();
    let skill = "---\nname: aviato\n---\n";
    home.put(".claude/skills/aviato/SKILL.md", skill);
    home.put(".claude/skills/aviato/.mcp.json", r#"{"mcpServers":{"aviato":{"command":"/old","args":["mcp"]}}}"#);
    home.put(".agents/skills/aviato/SKILL.md", skill);
    home.put(".codex/config.toml", "model = \"x\"\n\n[mcp_servers.aviato]\ncommand = \"/old\"\nargs = [\"mcp\"]\n");
    home.put(".cursor/mcp.json", r#"{"mcpServers":{"aviato":{"command":"/old"},"other":{"command":"o"}}}"#);
    home.computer().refresh(&home.program);
    for kind in [Kind::Claude, Kind::Codex, Kind::Cursor] {
        assert_eq!(home.state(kind), State::On);
    }
    assert!(!home.folder.path().join(".claude/skills/aviato").exists());
    assert!(!home.folder.path().join(".agents/skills/aviato").exists());
    for file in [".codex/config.toml", ".cursor/mcp.json"] {
        assert!(!home.get(file).contains("aviato"), "{}", home.get(file));
    }
    assert!(home.get(".codex/config.toml").contains("model = \"x\""));
    assert!(home.get(".cursor/mcp.json").contains("\"other\""));
    // Nothing was connected here, so nothing appears.
    assert_eq!(home.state(Kind::Gemini), State::Off);
}
