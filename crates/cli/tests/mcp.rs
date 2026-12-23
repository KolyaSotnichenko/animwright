//! Talks to the real program the way an agent does.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use aviato_project::{Mark, Project};
use serde_json::{Value, json};

const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight");

struct Agent {
    program: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Agent {
    fn connect() -> (Self, Value) {
        Self::connect_in(Path::new(EXAMPLE))
    }

    fn connect_in(folder: &Path) -> (Self, Value) {
        let mut program = Command::new(env!("CARGO_BIN_EXE_aviato"))
            .arg("mcp")
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (input, output) = (program.stdin.take().unwrap(), BufReader::new(program.stdout.take().unwrap()));
        let mut agent = Self { program, input, output, id: 0 };
        let hello = agent.ask(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}),
        );
        agent.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        (agent, hello)
    }

    fn send(&mut self, message: &Value) {
        writeln!(self.input, "{message}").unwrap();
    }

    fn ask(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        self.send(&json!({"jsonrpc": "2.0", "id": self.id, "method": method, "params": params}));
        loop {
            let mut line = String::new();
            assert!(self.output.read_line(&mut line).unwrap() > 0, "the server closed the connection");
            let answer: Value = serde_json::from_str(&line).unwrap();
            if answer["id"] == self.id {
                assert!(answer.get("error").is_none(), "{answer}");
                return answer["result"].clone();
            }
        }
    }

    fn call(&mut self, tool: &str, arguments: Value) -> Value {
        self.ask("tools/call", json!({"name": tool, "arguments": arguments}))
    }
}

impl Drop for Agent {
    fn drop(&mut self) {
        let _ = self.program.kill();
        let _ = self.program.wait();
    }
}

fn copy() -> tempfile::TempDir {
    let folder = tempfile::tempdir().unwrap();
    for name in ["Knight.glb", "character.toml", "attack.toml", "idle.toml", "death.toml"] {
        std::fs::copy(Path::new(EXAMPLE).join(name), folder.path().join(name)).unwrap();
    }
    folder
}

#[test]
fn an_agent_can_look_check_and_vary() {
    let folder = copy();
    let (mut agent, hello) = Agent::connect_in(folder.path());
    assert_eq!(hello["serverInfo"]["name"], "aviato");
    let tools = agent.ask("tools/list", json!({}));
    let mut names: Vec<_> = tools["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "align",
            "check",
            "close_mark",
            "cut",
            "feedback",
            "from_video",
            "guide",
            "look",
            "pose",
            "rig",
            "sprites",
            "vary"
        ]
    );

    let look = agent.call("look", json!({"character": "character.toml", "clip": "attack.toml"}));
    assert_eq!(look["isError"], false);
    assert_eq!(look["content"][0]["mimeType"], "image/jpeg");
    assert!(look["content"][0]["data"].as_str().unwrap().starts_with("/9j/"));
    assert!(look["content"][1]["text"].as_str().unwrap().starts_with("ok   attack"));

    let check = agent.call("check", json!({"character": "character.toml", "clips": ["idle.toml", "death.toml"]}));
    let text = check["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("ok   idle") && text.contains("ok   death"), "{text}");

    let out = folder.path().join("tries");
    let vary = agent.call(
        "vary",
        json!({"character": "character.toml", "clip": "attack.toml", "out": out, "count": 40, "keep": 2}),
    );
    assert_eq!(vary["content"][0]["type"], "image");
    assert!(out.join("1.toml").exists() && out.join("2.toml").exists() && !out.join("3.toml").exists());

    let project = Project::open(folder.path()).unwrap();
    assert_eq!(project.history("attack.toml").unwrap().versions.len(), 1);
    assert_eq!(project.variants("attack.toml").unwrap().unwrap().items.len(), 2);
    assert_eq!(project.activity().unwrap().agent, "test");
}

#[test]
fn an_agent_makes_sprites_and_a_character_of_parts() {
    let folder = copy();
    let (mut agent, _) = Agent::connect_in(folder.path());
    let text = |answer: &Value, i: usize| answer["content"][i]["text"].as_str().unwrap().to_owned();
    std::fs::write(folder.path().join("sprites.toml"), "size = 64\nframes = 6\n").unwrap();
    let made = agent.call("sprites", json!({"character": "character.toml", "clip": "attack.toml"}));
    assert_eq!(made["content"][0]["type"], "image", "{made}");
    assert!(text(&made, 1).contains("8 direction(s), 6 frames"), "{made}");
    assert!(folder.path().join("sprites/attack.png").exists() && folder.path().join("sprites/attack.json").exists());

    let cut = agent.call("cut", json!({"character": "character.toml", "out": "flat", "height": 64}));
    assert!(text(&cut, 0).contains("limb leg_r"), "{cut}");
    let clip = "name = \"nod\"\nframes = 8\n[[key]]\nframe = 0\n[key.set]\nhead = 0\n[[key]]\nframe = 8\n[key.set]\nhead = 20\n";
    std::fs::write(folder.path().join("flat/nod.toml"), clip).unwrap();
    let look = agent.call("look", json!({"character": "flat/character.toml", "clip": "flat/nod.toml"}));
    assert!(text(&look, 1).starts_with("ok   nod"), "{look}");
    std::fs::write(folder.path().join("flat/nod.toml"), clip.replace("head", "tail")).unwrap();
    let wrong = agent.call("look", json!({"character": "flat/character.toml", "clip": "flat/nod.toml"}));
    assert!(wrong["isError"] == true && text(&wrong, 0).contains("no \"tail\""), "{wrong}");
}

#[test]
fn a_mistake_is_explained_and_the_server_keeps_running() {
    let (mut agent, _) = Agent::connect();
    let wrong = agent.call("look", json!({"character": "character.toml", "clip": "missing.toml"}));
    assert_eq!(wrong["isError"], true);
    assert!(wrong["content"][0]["text"].as_str().unwrap().contains("cannot read missing.toml"));
    let guide = agent.call("guide", json!({}));
    assert!(guide["content"][0]["text"].as_str().unwrap().starts_with("# Making an animation"));
}

#[test]
fn an_agent_reads_and_closes_the_marks_of_the_person() {
    let folder = copy();
    let project = Project::open(folder.path()).unwrap();
    let mark = Mark {
        id: 0,
        clip: "attack.toml".into(),
        frame: 12,
        part: Some("hand_r".into()),
        phase: Some("hit".into()),
        text: "reach further".into(),
        answer: None,
    };
    project.add_mark(mark).unwrap();
    project.hold(true).unwrap();
    let (mut agent, _) = Agent::connect_in(folder.path());
    let look = agent.call("look", json!({"character": "character.toml", "clip": "attack.toml", "note": "first"}));
    let text = look["content"][1]["text"].as_str().unwrap();
    assert!(text.contains("1 open mark") && text.contains("STOP HERE"), "{text}");
    assert_eq!(project.history("attack.toml").unwrap().versions[0].note, "first");

    let feedback = agent.call("feedback", json!({"character": "character.toml"}));
    let text = feedback["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("mark 1: attack.toml, frame 12 (hit), hand_r: reach further"), "{text}");
    agent.call("close_mark", json!({"character": "character.toml", "id": 1, "answer": "reaches"}));
    assert_eq!(project.marks().unwrap()[0].answer.as_deref(), Some("reaches"));
}

#[test]
fn an_agent_hears_why_a_video_cannot_be_used() {
    let folder = copy();
    std::fs::write(folder.path().join("a.mp4"), "").unwrap();
    std::fs::create_dir(folder.path().join("empty")).unwrap();
    let (mut agent, _) = Agent::connect_in(folder.path());
    let input = json!({"character": "character.toml", "video": "a.mp4", "clip": "new.toml", "gemx": "empty"});
    for _ in 0..2 {
        let answer = agent.call("from_video", input.clone());
        assert_eq!(answer["isError"], true);
        let text = answer["content"][0]["text"].as_str().unwrap();
        assert!(text.contains("not a folder with an installed GEM-X"), "{text}");
    }
    let pose = agent.call("pose", json!({"character": "character.toml", "clip": "attack.toml", "frames": [12]}));
    let text = pose["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("# frame 12") && text.contains("reach_r = "), "{text}");
}
