//! Talks to the real program the way an agent does.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use animwright_project::{Mark, Project};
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
        let mut program = Command::new(env!("CARGO_BIN_EXE_animwright"))
            .arg("mcp")
            .current_dir(folder)
            .env("ANIMWRIGHT_SETTINGS", folder.join("settings"))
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
    assert_eq!(hello["serverInfo"]["name"], "animwright");
    let tools = agent.ask("tools/list", json!({}));
    let mut names: Vec<_> = tools["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    let expected = "align bind check close_mark cut export export_sprites feedback guide imported joints look rig show sprites unreal unreal_sprites vary";
    assert_eq!(names.join(" "), expected);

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
    let ranges = "[[vary]]\nname = \"deep\"\nchange = \"add\"\nrange = [-10, 30]\nkeys = [8]\nchannels = [\"head\"]\n";
    std::fs::write(folder.path().join("flat/nod.toml"), format!("{clip}{ranges}")).unwrap();
    let out = folder.path().join("tries");
    let vary = agent.call(
        "vary",
        json!({"character": "flat/character.toml", "clip": "flat/nod.toml", "out": out, "count": 20, "keep": 2}),
    );
    assert_eq!(vary["content"][0]["type"], "image", "{vary}");
    assert!(out.join("1.toml").exists() && out.join("2.toml").exists());
    let project = Project::open(&folder.path().join("flat")).unwrap();
    assert_eq!(project.variants("nod.toml").unwrap().unwrap().items.len(), 2);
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
    let moves = agent.call("guide", json!({"topic": "moves"}));
    assert!(moves["content"][0]["text"].as_str().unwrap().starts_with("# Recipes for moves"));
    let unknown = agent.call("guide", json!({"topic": "dance"}));
    assert_eq!(unknown["isError"], true);
    assert!(unknown["content"][0]["text"].as_str().unwrap().contains("moves, creatures, objects"));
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
fn an_agent_gives_a_skeleton_to_a_model() {
    let folder = tempfile::tempdir().unwrap();
    std::fs::copy(Path::new(EXAMPLE).join("Knight.glb"), folder.path().join("hero.glb")).unwrap();
    std::fs::write(
        folder.path().join("hero.rig.toml"),
        "model = \"hero.glb\"\noutput = \"hero-rigged.glb\"\nreplace_skeleton = true\n\
         hide = [\"1H_Sword\", \"1H_Sword_Offhand\", \"2H_Sword\", \"Badge_Shield\", \"Rectangle_Shield\", \
         \"Round_Shield\", \"Spike_Shield\"]\n",
    )
    .unwrap();
    let (mut agent, _) = Agent::connect_in(folder.path());
    let text = |answer: &Value| answer["content"][1]["text"].as_str().unwrap().to_owned();

    let joints = agent.call("joints", json!({"model": "hero.glb"}));
    assert_eq!(joints["content"][0]["mimeType"], "image/jpeg");
    assert!(text(&joints).contains("not marked yet: hips"), "{joints}");
    assert_eq!(agent.call("bind", json!({"rig": "hero.rig.toml"}))["isError"], true);
    let joints = agent.call("joints", json!({"model": "hero.glb", "guess": true, "near": "hand_l"}));
    assert!(text(&joints).contains("go on with `bind`"), "{}", text(&joints));

    let bind = agent.call("bind", json!({"rig": "hero.rig.toml"}));
    assert_eq!(bind["content"][0]["mimeType"], "image/jpeg");
    assert!(text(&bind).contains("can be animated now"), "{}", text(&bind));
    let rig = agent.call("rig", json!({"character": "character.toml"}));
    assert!(rig["content"][0]["text"].as_str().unwrap().contains("upperarm_l"), "{rig}");
}

#[test]
fn the_usage_page_lists_the_tools_that_there_are() {
    let (mut agent, _) = Agent::connect();
    let tools = agent.ask("tools/list", json!({}));
    let mut offered: Vec<_> = tools["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    offered.sort_unstable();
    let page = include_str!("../../../docs/usage.md");
    let sentence = page.split_once("The agent gets these tools:").expect("the list in docs/usage.md").1;
    // Names are what stands between backticks.
    let mut listed: Vec<_> = sentence.split('.').next().unwrap().split('`').skip(1).step_by(2).collect();
    listed.sort_unstable();
    assert_eq!(listed, offered);
}

#[test]
fn pictures_come_back_when_versions_cannot_be_kept() {
    let folder = copy();
    // A file where the folder of the versions belongs stops every user, also the one who may write anywhere.
    std::fs::write(folder.path().join(".animwright"), "").unwrap();
    let (mut agent, _) = Agent::connect_in(folder.path());
    let lost = "versions could not be kept";
    let look = agent.call("look", json!({"character": ".", "clip": "attack.toml"}));
    assert_eq!(look["isError"], false, "{look}");
    assert_eq!(look["content"][0]["type"], "image");
    let text = look["content"][1]["text"].as_str().unwrap();
    assert!(text.starts_with("ok   attack") && text.contains(lost), "{text}");

    let vary = agent.call("vary", json!({"character": ".", "clip": "attack.toml", "out": "tries", "count": 20}));
    assert_eq!(vary["isError"], false, "{vary}");
    assert_eq!(vary["content"][0]["type"], "image");
    assert!(vary["content"][1]["text"].as_str().unwrap().contains(lost), "{vary}");

    std::fs::write(folder.path().join("sprites.toml"), "size = 64\nframes = 4\n").unwrap();
    let sprites = agent.call("sprites", json!({"character": ".", "clip": "attack.toml"}));
    assert_eq!(sprites["isError"], false, "{sprites}");
    assert!(sprites["content"][1]["text"].as_str().unwrap().contains("could not be told"), "{sprites}");
}

#[test]
fn a_folder_stands_for_its_character() {
    let folder = copy();
    let (mut agent, _) = Agent::connect_in(folder.path());
    for (tool, arguments) in [
        ("rig", json!({"character": "."})),
        ("check", json!({"character": ".", "clips": ["attack.toml"]})),
        ("look", json!({"character": ".", "clip": "attack.toml"})),
        ("feedback", json!({"character": "."})),
        ("cut", json!({"character": ".", "out": "flat", "height": 64})),
    ] {
        let answer = agent.call(tool, arguments);
        assert_eq!(answer["isError"], false, "{tool}: {answer}");
    }
    assert_eq!(Project::open(folder.path()).unwrap().history("attack.toml").unwrap().versions.len(), 1);
}

#[test]
fn an_agent_that_asks_is_told_how_far_the_variants_are() {
    let folder = copy();
    let (mut agent, _) = Agent::connect_in(folder.path());
    agent.id += 1;
    let arguments = json!({"character": "character.toml", "clip": "attack.toml", "out": "tries", "count": 200});
    agent.send(&json!({"jsonrpc": "2.0", "id": agent.id, "method": "tools/call",
        "params": {"name": "vary", "arguments": arguments, "_meta": {"progressToken": "t"}}}));
    let mut told = 0;
    loop {
        let mut line = String::new();
        assert!(agent.output.read_line(&mut line).unwrap() > 0, "the server closed the connection");
        let answer: Value = serde_json::from_str(&line).unwrap();
        if answer["method"] == "notifications/progress" {
            assert_eq!(answer["params"]["progressToken"], "t");
            assert_eq!(answer["params"]["total"], 200.0);
            told += 1;
        }
        if answer["id"] == agent.id {
            assert_ne!(answer["result"]["isError"], true, "{answer}");
            break;
        }
    }
    assert!(told > 0, "no progress was told");
}

/// What an agent tries out in a temporary folder is not offered on the person's launch screen, unless
/// the agent shows it.
#[cfg(unix)]
#[test]
fn a_temporary_character_is_listed_only_when_shown() {
    use std::os::unix::fs::PermissionsExt;
    let folder = copy();
    let place = folder.path();
    // Beside a copy of the program stands a window that only says that it shows.
    let program = place.join("animwright");
    std::fs::copy(env!("CARGO_BIN_EXE_animwright"), &program).unwrap();
    let window = place.join("animwright-app");
    std::fs::write(
        &window,
        "#!/bin/sh\nmkdir -p \"$1/.animwright\"\necho 99999999999999 > \"$1/.animwright/shown.json\"\n",
    )
    .unwrap();
    std::fs::set_permissions(&window, std::fs::Permissions::from_mode(0o755)).unwrap();
    let listed = || {
        let text = std::fs::read_to_string(place.join("settings/made.json")).unwrap_or_default();
        text.contains("\"shown\":true")
    };
    let nothing = || !place.join("settings/made.json").exists();
    let command = |args: &[&str]| {
        let done = Command::new(&program)
            .args(args)
            .current_dir(place)
            .env("ANIMWRIGHT_SETTINGS", place.join("settings"))
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };

    let (mut agent, _) = Agent::connect_in(place);
    let looked = agent.call("look", json!({"character": "character.toml", "clip": "attack.toml"}));
    assert_ne!(looked["isError"], true, "{looked}");
    command(&["look", "character.toml", "attack.toml", "look.png"]);
    assert!(nothing());
    command(&["show", "character.toml", "attack.toml"]);
    assert!(listed());

    std::fs::remove_file(place.join("settings/made.json")).unwrap();
    let mut shown = Command::new(&program)
        .arg("mcp")
        .current_dir(place)
        .env("ANIMWRIGHT_SETTINGS", place.join("settings"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = shown.stdin.take().unwrap();
    let mut output = BufReader::new(shown.stdout.take().unwrap());
    for message in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "1"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "show", "arguments": {"character": "character.toml"}}}),
    ] {
        writeln!(input, "{message}").unwrap();
    }
    let mut line = String::new();
    while !line.contains("\"id\":2") {
        line.clear();
        assert!(output.read_line(&mut line).unwrap() > 0);
    }
    let _ = shown.kill();
    let _ = shown.wait();
    assert!(listed(), "{line}");
}
