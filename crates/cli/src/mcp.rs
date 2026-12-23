//! The same work as the commands, with pictures returned straight to the agent.

use std::collections::HashMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use aviato_project::{Author, Project, Variants};
use aviato_video::{Imported, Request};
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, ContentBlock, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;

use crate::work;

const INSTRUCTIONS: &str = "Aviato turns poses written in a TOML file into a game animation. \
Edit the clip file yourself, then call `look` after every change: it returns pictures of the motion and its problems. \
Call `guide` before writing or changing a clip, and `feedback` to read what the person wants. \
The person may be watching in the Aviato window, so say in `note` what you saw and changed. Paths may be relative to the folder the server was started in.";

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
    /// Side of the character to look from, besides the front: "right", the default, or "left".
    /// Choose the one where nothing hides the limb that matters.
    side: Option<String>,
    /// Show only these frames, twice as large. Up to four.
    #[schemars(length(max = 4))]
    frames: Option<Vec<usize>>,
    /// One or two sentences for the person: what you saw last time and what you changed because of it.
    /// Write in the person's language.
    note: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct PoseInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Path to the clip.
    clip: PathBuf,
    /// Up to eight frames.
    #[schemars(length(min = 1, max = 8))]
    frames: Vec<usize>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct VideoInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Path to the video. One person, best with the whole body in the picture and a still camera.
    video: PathBuf,
    /// Path of the new clip, beside the character or in its `clips` folder.
    clip: PathBuf,
    /// Second of the video to start at.
    start: Option<f64>,
    /// Seconds to take, up to 60. Take only the move that is needed.
    duration: Option<f64>,
    /// How many times slower than real life the video plays: 2 for half speed. The clip plays at real speed.
    slowed: Option<f64>,
    /// Whether to use the legs. If left out, they are used when they are in the picture most of the time.
    whole_body: Option<bool>,
    /// Set it if the camera moves or turns.
    moving_camera: Option<bool>,
    /// Degrees to turn the person to the left. They already face the way they look at the start.
    turn: Option<f64>,
    /// Folder of GEM-X. Needed once.
    gemx: Option<PathBuf>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct FeedbackInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CloseMarkInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Number of the mark, from `feedback`.
    id: u32,
    /// What you did about it, in one sentence, in the person's language.
    answer: String,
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

#[derive(Deserialize, schemars::JsonSchema)]
struct SpritesInput {
    /// Path to the character.toml.
    character: PathBuf,
    /// Path to the clip.
    clip: PathBuf,
    /// Folder for the PNG and the JSON. The folder `sprites` beside the character if left out.
    out: Option<PathBuf>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct AlignInput {
    /// Path to the TOML file that says which pictures to put in line.
    job: PathBuf,
    /// Folder for the PNG and the JSON. The folder `sprites` beside the job if left out.
    out: Option<PathBuf>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct CutInput {
    /// Path to the character.toml beside the 3D model.
    character: PathBuf,
    /// New folder for the 2D character.
    out: PathBuf,
    /// Height of the standing character in pixels. 256 if left out.
    height: Option<u32>,
}

#[derive(Clone)]
struct Server {
    tool_router: ToolRouter<Self>,
    videos: Videos,
}

/// Videos at work, by project and clip.
type Videos = Arc<Mutex<HashMap<(PathBuf, String), JoinHandle<Result<Imported>>>>>;

/// Agents give up on a tool that is silent for about a minute.
const PATIENCE: Duration = Duration::from_secs(45);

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
        run(move || Ok(vec![ContentBlock::text(work::Figure::load(&input.character)?.describe())])).await
    }

    #[tool(
        description = "See a clip: pictures of the whole motion from two sides, the strike frame by frame, the path and speed of what strikes, and every problem with its frames. Call it after each change. It also keeps this version, and the person sees it in the Aviato window.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn look(
        &self,
        Parameters(input): Parameters<LookInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        run(move || look(&agent, "look", &input)).await
    }

    #[tool(
        description = "Read the value of every channel at some frames, keys and recorded motion together. Copy from it what a new key should change.",
        annotations(read_only_hint = true)
    )]
    async fn pose(&self, Parameters(input): Parameters<PoseInput>) -> CallToolResult {
        run(move || {
            let rig = work::load_rig(&input.character)?;
            Ok(vec![ContentBlock::text(work::describe_pose(&rig, &input.clip, &input.frames)?)])
        })
        .await
    }

    #[tool(
        description = "Make a clip from a video of a person: the motion is carried over to the character, and keys change it from there. It takes a minute or more, so if it answers that it is still working, call it again with the same input. Only for characters with two legs. Needs GEM-X on this computer; without it, put the video into the clip as [reference] and pose after it.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn from_video(
        &self,
        Parameters(input): Parameters<VideoInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        let videos = self.videos.clone();
        run(move || from_video(&agent, &videos, input)).await
    }

    #[tool(
        description = "Check a whole set of clips against their requirements, without pictures.",
        annotations(read_only_hint = true)
    )]
    async fn check(&self, Parameters(input): Parameters<CheckInput>) -> CallToolResult {
        run(move || {
            let figure = work::Figure::load(&input.character)?;
            let reports = input.clips.iter().map(|path| Ok(figure.check(path)?.text)).collect::<Result<Vec<_>>>()?;
            Ok(vec![ContentBlock::text(reports.join("\n"))])
        })
        .await
    }

    #[tool(
        description = "Try hundreds of variants of what [[vary]] allows, throw out the broken ones, and show the most different of the rest, one per row. Choose by eye. The person sees them in the Aviato window and may choose too.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn vary(
        &self,
        Parameters(input): Parameters<VaryInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        run(move || {
            let rig = work::load_rig(&input.character)?;
            let count = input.count.unwrap_or(300).clamp(1, 5000);
            let keep = input.keep.unwrap_or(6).clamp(1, 9);
            let place = place(&input.character, &input.clip);
            if let Some((project, clip)) = &place {
                project.report_activity(&agent, "vary", Some(clip.clone()), "")?;
            }
            let varied = work::vary(&rig, &input.clip, &input.out, count, keep, input.seed.unwrap_or(1))?;
            let mut text = varied.summary;
            if let Some((project, clip)) = place {
                if !varied.items.is_empty() {
                    let from = Some(project.record(&clip, Author::Agent, "")?);
                    let mut items = varied.items;
                    for item in &mut items {
                        item.file = item.file.canonicalize()?;
                    }
                    let (tried, passed) = (varied.tried, varied.passed);
                    project.set_variants(&Variants { clip: clip.clone(), from, tried, passed, items })?;
                    project.report_activity(&agent, "varied", Some(clip.clone()), "")?;
                }
                text.push_str(&reminder(&project, &clip)?);
            }
            let mut content = Vec::new();
            if let Some(sheet) = &varied.sheet {
                content.push(picture(sheet)?);
            }
            content.push(ContentBlock::text(text));
            Ok(content)
        })
        .await
    }

    #[tool(
        description = "Read what the person wants: their open marks on exact frames and body parts, variants they turned down, and what they like in motion. Call it before new work and when they ask you to work through their marks.",
        annotations(read_only_hint = true)
    )]
    async fn feedback(&self, Parameters(input): Parameters<FeedbackInput>) -> CallToolResult {
        run(move || Ok(vec![ContentBlock::text(feedback(&project(&input.character)?)?)])).await
    }

    #[tool(
        description = "Close a mark after you fixed it and looked at the result.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn close_mark(
        &self,
        Parameters(input): Parameters<CloseMarkInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        run(move || {
            let project = project(&input.character)?;
            let mark = project.answer_mark(input.id, &input.answer)?;
            project.report_activity(&agent, "close_mark", Some(mark.clip), &input.answer)?;
            let left = project.marks()?.iter().filter(|m| m.answer.is_none()).count();
            Ok(vec![ContentBlock::text(format!("closed, {left} left"))])
        })
        .await
    }

    #[tool(
        description = "Turn a finished clip into sprites for a 2D game: a 3D clip from up to 8 directions, or a clip of a character made of parts. Writes a PNG atlas and a JSON, and shows every frame. Size, frames, directions, tilt and pixel style are in sprites.toml beside the character, see `guide`.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn sprites(
        &self,
        Parameters(input): Parameters<SpritesInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        run(move || {
            let made = work::sprites(&input.character, &input.clip, input.out.as_deref())?;
            let mut text = made.report;
            if let Some((project, clip)) = place(&input.character, &input.clip) {
                project.report_activity(&agent, "sprites", Some(clip.clone()), "")?;
                text.push_str(&reminder(&project, &clip)?);
            }
            Ok(vec![picture(&made.sheet)?, ContentBlock::text(text)])
        })
        .await
    }

    #[tool(
        description = "Put ready-made sprites in line, so that the character does not tremble: drawn or generated frames, or a sheet of them. Needs a small job file, see `guide`. Writes a PNG atlas and a JSON, and shows all frames over each other before and after.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn align(&self, Parameters(input): Parameters<AlignInput>) -> CallToolResult {
        run(move || {
            let made = work::align_sprites(&input.job, input.out.as_deref())?;
            Ok(vec![picture(&made.sheet)?, ContentBlock::text(made.report)])
        })
        .await
    }

    #[tool(
        description = "Make a 2D character of separate parts from a two-legged 3D model: a PNG for each part and a character.toml, ready for `look`.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn cut(&self, Parameters(input): Parameters<CutInput>) -> CallToolResult {
        run(move || {
            let made = work::cut_parts(&input.character, &input.out, input.height.unwrap_or(256))?;
            Ok(vec![ContentBlock::text(made)])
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

fn look(agent: &str, tool: &str, input: &LookInput) -> Result<Vec<ContentBlock>> {
    let note = input.note.as_deref().unwrap_or_default();
    let place = place(&input.character, &input.clip);
    let look = work::Figure::load(&input.character)?.look(
        &input.clip,
        input.before.as_deref(),
        work::side(input.side.as_deref())?,
        input.frames.as_deref().unwrap_or_default(),
    )?;
    let mut text = look.report;
    if let Some((project, clip)) = place {
        let number = project.record(&clip, Author::Agent, note)?;
        project.report_activity(agent, tool, Some(clip.clone()), note)?;
        text.push_str(&format!("\nkept as version {number}: {}", project.version_path(&clip, number)?.display()));
        if number > 1 {
            text.push_str(&format!("\nthe one before: {}", project.version_path(&clip, number - 1)?.display()));
        }
        text.push_str(&reminder(&project, &clip)?);
    }
    Ok(vec![picture(&look.sheet)?, ContentBlock::text(text)])
}

/// Starts the work, or waits for work that was started by an earlier call.
fn from_video(agent: &str, videos: &Videos, input: VideoInput) -> Result<Vec<ContentBlock>> {
    let project = project(&input.character)?;
    let clip = aviato_video::clip_name(&project, &input.clip)?;
    let request = Request {
        character: input.character,
        video: input.video,
        clip: input.clip,
        start: input.start.unwrap_or(0.0),
        duration: input.duration,
        slowed: input.slowed,
        whole_body: input.whole_body,
        moving_camera: input.moving_camera.unwrap_or(false),
        turn: input.turn.unwrap_or(0.0),
        gemx: input.gemx,
        motion: None,
    };
    let key = (project.root().to_owned(), clip.clone());
    let lock = || videos.lock().unwrap_or_else(|e| e.into_inner());
    {
        let mut videos = lock();
        if !videos.contains_key(&key) {
            if project.video_job(&clip)?.working() {
                bail!("another program is already making {clip} from a video, wait for it");
            }
            project.report_activity(agent, "from_video", Some(clip.clone()), "")?;
            let (request, watched) = (request.clone(), project.clone());
            let work = move || aviato_video::import(&request, &mut |_| !watched.on_hold());
            videos.insert(key.clone(), std::thread::spawn(work));
        }
    }
    let until = Instant::now() + PATIENCE;
    while lock().get(&key).is_some_and(|work| !work.is_finished()) {
        if Instant::now() > until {
            let job = project.video_job(&clip)?;
            let seconds = aviato_project::now().saturating_sub(job.started) / 1000;
            return Ok(vec![ContentBlock::text(format!(
                "still working, {seconds} s so far: {}. Call from_video again with the same input to go on waiting",
                job.stage
            ))]);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let Some(work) = lock().remove(&key) else { bail!("another call already took the result, use `look`") };
    let Ok(made) = work.join() else { bail!("the work on the video broke off") };
    let made = made?;
    let text = work::describe_import(&request, &made);
    let input = LookInput {
        character: request.character,
        clip: request.clip,
        before: None,
        side: None,
        frames: None,
        note: None,
    };
    let mut content = vec![ContentBlock::text(text)];
    content.extend(look(agent, "from_video", &input)?);
    Ok(content)
}

fn agent(context: &RequestContext<RoleServer>) -> String {
    context.client_info().map(|i| i.title.unwrap_or(i.name)).unwrap_or_default()
}

fn project(character: &Path) -> Result<Project> {
    match Project::of_character(character) {
        Some(project) => Ok(project),
        None => bail!("{} is not a file named {}", character.display(), aviato_project::CHARACTER),
    }
}

/// Where to keep what the person can see. A clip outside the character's folder works, but is not kept.
fn place(character: &Path, clip: &Path) -> Option<(Project, String)> {
    let project = Project::of_character(character)?;
    let clip = project.clip_name(clip)?;
    Some((project, clip))
}

/// What the agent should not miss while it works on something else.
fn reminder(project: &Project, clip: &str) -> Result<String> {
    let mut text = String::new();
    let open = project.marks()?.iter().filter(|m| m.clip == clip && m.answer.is_none()).count();
    if open > 0 {
        text.push_str(&format!("\nthe person has {open} open mark(s) on this clip, read them with `feedback`"));
    }
    if project.on_hold() {
        text.push_str("\nTHE PERSON ASKED YOU TO STOP HERE: change nothing more, say where you are and wait for them");
    }
    Ok(text)
}

fn feedback(project: &Project) -> Result<String> {
    let mut lines = Vec::new();
    for mark in project.marks()?.iter().filter(|m| m.answer.is_none()) {
        let part = mark.part.as_deref().unwrap_or("whole pose");
        let phase = mark.phase.as_ref().map(|p| format!(" ({p})")).unwrap_or_default();
        lines.push(format!("mark {}: {}, frame {}{phase}, {part}: {}", mark.id, mark.clip, mark.frame, mark.text));
    }
    if lines.is_empty() {
        lines.push("no open marks".into());
    }
    for clip in project.clips()? {
        if let Some(accepted) = project.history(&clip)?.accepted {
            lines.push(format!("{clip}: the person accepted version {accepted}, change it only if they ask"));
        }
        for item in project.variants(&clip)?.into_iter().flat_map(|v| v.items) {
            if let Some(why) = item.rejected {
                let values: Vec<String> = item.values.iter().map(|(name, v)| format!("{name} {v:.2}")).collect();
                lines.push(format!("{clip}: the person turned down the variant with {}: {why}", values.join(", ")));
            }
        }
    }
    for taste in project.taste()? {
        lines.push(format!("the person {}: {}", if taste.liked { "likes" } else { "does not like" }, taste.text));
    }
    if project.on_hold() {
        lines.push("the person asked you to stop: wait for them".into());
    }
    Ok(lines.join("\n"))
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
        let server = Server { tool_router: Server::tool_router(), videos: Videos::default() };
        server.serve(rmcp::transport::stdio()).await?.waiting().await?;
        Ok(())
    })
}
