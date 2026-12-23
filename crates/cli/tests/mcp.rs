//! Talks to the real program the way an agent does.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use serde_json::{Value, json};

struct Agent {
    program: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
    id: u64,
}

impl Agent {
    fn connect() -> (Self, Value) {
        let mut program = Command::new(env!("CARGO_BIN_EXE_aviato"))
            .arg("mcp")
            .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/knight"))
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

#[test]
fn an_agent_can_look_check_and_vary() {
    let (mut agent, hello) = Agent::connect();
    assert_eq!(hello["serverInfo"]["name"], "aviato");
    let tools = agent.ask("tools/list", json!({}));
    let mut names: Vec<_> = tools["tools"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(names, ["check", "guide", "look", "rig", "vary"]);

    let look = agent.call("look", json!({"character": "character.toml", "clip": "attack.toml"}));
    assert_eq!(look["isError"], false);
    assert_eq!(look["content"][0]["mimeType"], "image/jpeg");
    assert!(look["content"][0]["data"].as_str().unwrap().starts_with("/9j/"));
    assert!(look["content"][1]["text"].as_str().unwrap().starts_with("ok   attack"));

    let check = agent.call("check", json!({"character": "character.toml", "clips": ["idle.toml", "death.toml"]}));
    let text = check["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("ok   idle") && text.contains("ok   death"), "{text}");

    let out = std::env::temp_dir().join(format!("aviato-mcp-{}", std::process::id()));
    let vary = agent.call(
        "vary",
        json!({"character": "character.toml", "clip": "attack.toml", "out": out, "count": 40, "keep": 2}),
    );
    assert_eq!(vary["content"][0]["type"], "image");
    assert!(out.join("1.toml").exists() && out.join("2.toml").exists() && !out.join("3.toml").exists());
    std::fs::remove_dir_all(out).unwrap();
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
