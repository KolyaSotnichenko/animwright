//! The same work as the commands, with pictures returned straight to the agent.

use std::io::Cursor;
use std::path::PathBuf;

use anyhow::{Context, Result};
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig};
use rmcp::{ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;

use crate::work;

const INSTRUCTIONS: &str = "Aviato turns poses written in a TOML file into a game animation. \
Edit the clip file yourself, then call `look` after every change: it returns pictures of the motion and its problems. \
Call `guide` before writing or changing a clip. Paths may be relative to the folder the server was started in.";

#[derive(Deserialize, schemars::JsonSchema)]
struct RigInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LookInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Path to the clip.
    clip: PathBuf,
    /// Path to an earlier version of the clip. It is drawn as a blue shape behind.
    before: Option<PathBuf>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CheckInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Paths to the clips.
    clips: Vec<PathBuf>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct VaryInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Path to a clip with at least one [[vary]] section.
    clip: PathBuf,
    /// Folder for the variants. 1.toml, 2.toml and so on in it are overwritten.
    out: PathBuf,
    /// How many variants to try, up to 5000. 300 if left out.
    #[schemars(range(min = 1, max = 5000))]
    count: Option<usize>,
    /// How many to show, up to 9. 6 if left out.
    #[schemars(range(min = 1, max = 9))]
    keep: Option<usize>,
    /// Another number gives other variants.
    seed: Option<u64>,
}

#[derive(Clone)]
struct Server {
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl Server {
    #[tool(
        description = "How to make a good clip: order of work, file format, all channels, common mistakes. Read it first.",
        annotations(read_only_hint = true)
    )]
    async fn guide(&self) -> String {
        work::guide().to_owned()
    }

    #[tool(description = "Show the bones and sizes of a character.", annotations(read_only_hint = true))]
    async fn rig(&self, Parameters(input): Parameters<RigInput>) -> CallToolResult {
        run(move || Ok(vec![ContentBlock::text(work::describe_rig(&work::load_rig(&input.character)?))])).await
    }

    #[tool(
        description = "See a clip: pictures of the whole motion from two sides, the strike frame by frame, the weapon path and speed, and every problem with its frames. Call it after each change.",
        annotations(read_only_hint = true)
    )]
    async fn look(&self, Parameters(input): Parameters<LookInput>) -> CallToolResult {
        run(move || {
            let rig = work::load_rig(&input.character)?;
            let look = work::look(&rig, &input.clip, input.before.as_deref())?;
            Ok(vec![picture(&look.sheet)?, ContentBlock::text(look.report)])
        })
        .await
    }

    #[tool(
        description = "Check a whole set of clips against their requirements, without pictures.",
        annotations(read_only_hint = true)
    )]
    async fn check(&self, Parameters(input): Parameters<CheckInput>) -> CallToolResult {
        run(move || {
            let rig = work::load_rig(&input.character)?;
            let mut reports = Vec::new();
            for path in &input.clips {
                let (clip, report) = work::check_clip(&rig, path)?;
                reports.push(work::describe_report(&clip, &report));
            }
            Ok(vec![ContentBlock::text(reports.join("\n"))])
        })
        .await
    }

    #[tool(
        description = "Try hundreds of variants of what [[vary]] allows, throw out the broken ones, and show the most different of the rest, one per row. Choose by eye.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn vary(&self, Parameters(input): Parameters<VaryInput>) -> CallToolResult {
        run(move || {
            let rig = work::load_rig(&input.character)?;
            let count = input.count.unwrap_or(300).clamp(1, 5000);
            let keep = input.keep.unwrap_or(6).clamp(1, 9);
            let varied = work::vary(&rig, &input.clip, &input.out, count, keep, input.seed.unwrap_or(1))?;
            let mut content = Vec::new();
            if let Some(sheet) = &varied.sheet {
                content.push(picture(sheet)?);
            }
            content.push(ContentBlock::text(varied.summary));
            Ok(content)
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "aviato".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }
}

/// Runs the work away from the connection. A mistake in a file is an answer the
/// agent can act on, not a broken call.
async fn run(work: impl FnOnce() -> Result<Vec<ContentBlock>> + Send + 'static) -> CallToolResult {
    match tokio::task::spawn_blocking(work).await {
        Ok(Ok(content)) => CallToolResult::success(content),
        Ok(Err(error)) => CallToolResult::error(vec![ContentBlock::text(format!("{error:#}"))]),
        Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("Aviato failed: {error}"))]),
    }
}

fn picture(sheet: &image::RgbImage) -> Result<ContentBlock> {
    let mut bytes = Cursor::new(Vec::new());
    JpegEncoder::new_with_quality(&mut bytes, 90).encode_image(sheet).context("cannot encode the picture")?;
    Ok(ContentBlock::image(base64::engine::general_purpose::STANDARD.encode(bytes.into_inner()), "image/jpeg"))
}

pub fn serve() -> Result<()> {
    tokio::runtime::Runtime::new()?.block_on(async {
        let server = Server { tool_router: Server::tool_router() };
        server.serve(rmcp::transport::stdio()).await?.waiting().await?;
        Ok(())
    })
}
