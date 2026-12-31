//! The same work as the commands, with pictures returned straight to the agent.

use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use animwright_autorig::Sight;
use animwright_engines::Engine as Game;
use animwright_project::{Author, Project, VariantFile, Variants, character_file, shelf};
use animwright_unreal::Options;
use anyhow::{Context, Result, bail};
use base64::Engine;
use image::codecs::jpeg::JpegEncoder;
use rmcp::handler::server::{router::tool::ToolRouter, wrapper::Parameters};
use rmcp::model::{CallToolResult, ContentBlock, ProgressNotificationParam, ServerCapabilities, ServerConfig};
use rmcp::service::RequestContext;
use rmcp::{RoleServer, ServerHandler, ServiceExt, schemars, tool, tool_handler, tool_router};
use serde::Deserialize;

use crate::progress::Watch;
use crate::{body, window, work};

const INSTRUCTIONS: &str = "Animwright turns poses written in a TOML file into a game animation. \
Edit the clip file yourself, then call `look` after every change: it returns pictures of the motion and its problems. \
Before writing or changing a clip, call `guide`, unless you have already read the skill named animwright: it is the same text. Call `feedback` to read what the person wants. \
A model without a skeleton needs `joints` and `bind` first. \
The person sees the motion only in the Animwright window. When a clip is ready, or they ask how to see or open it, call `show`: it opens the window on it. Never start the app in another way. They may be watching while you work, so say in `note` what you saw and changed. Keep the character in a folder that lasts, not in a temporary one. Paths may be relative to the folder the server was started in.";

#[derive(Deserialize, schemars::JsonSchema)]
struct GuideInput {
    /// Part of the guide: "moves", "creatures", "objects", "details", "autorig", "unreal", "godot", "unity", "glb", "sprites", "parts" or "align". The main part, which says when to read the others, if left out.
    topic: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct RigInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct JointsInput {
    /// Path to a GLB without a skeleton, or to its .rig.toml.
    model: PathBuf,
    /// "biped", the default, or "creature" for any other body. Only for the first call on a model.
    kind: Option<String>,
    /// Replace all joints with a new guess, for example after changing `facing`.
    guess: Option<bool>,
    /// What to look at closely: a joint, a soft place, or a place as "left,forward,up".
    near: Option<String>,
    /// Sides to look from: "front", "back", "left", "right", "top", "bottom". Front and right if left out,
    /// or all four sides around if the file has regions.
    from: Option<Vec<String>>,
    /// Hide everything nearer to the viewer than this, in percent on the ruler that points at the viewer:
    /// with from = ["top"] and 40 you see the legs from above, cut open at that height.
    cut: Option<f64>,
    /// Show the model alone, without joints and the colours of its regions.
    plain: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct BindInput {
    /// Path to the .rig.toml that `joints` made.
    rig: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct LookInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Path to the clip.
    clip: PathBuf,
    /// Path to an earlier version of the clip. It is drawn as a blue shape behind.
    before: Option<PathBuf>,
    /// Side of the character to look from, besides the front: "right", the default, "left", "back", or "top" for the view from above.
    /// Choose the one where nothing hides the limb that matters.
    side: Option<String>,
    /// Look closely at one part: "face", "hand_r", "hand_l", "cloth", or what is around a joint, such as "chest",
    /// "hips" or "upper_arm_r". The picture moves with it.
    /// Fingers and faces are too small to judge without it.
    zoom: Option<String>,
    /// Show only these frames, twice as large. Up to four.
    #[schemars(length(max = 4))]
    frames: Option<Vec<usize>>,
    /// One or two sentences for the person: what you saw last time and what you changed because of it.
    /// Write in the person's language.
    note: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct UnrealInput {
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Folder to write to. Not the game's Content folder: Unreal keeps its own copies.
    out: PathBuf,
    /// Paths to the clips. Without it, every clip that the person accepted.
    clips: Option<Vec<PathBuf>>,
    /// Unreal folder for the assets, such as "/Game/Characters/Knight".
    to: Option<String>,
    /// Skeleton that an earlier export of this character made in the Unreal project, such as
    /// "/Game/Characters/Knight/SK_Knight_Skeleton". Then only animations are imported.
    skeleton: Option<String>,
    /// Export clips that the person has not accepted too. Only if they asked for it.
    drafts: Option<bool>,
    /// Let the root bone carry a character that travels. On by default.
    root_motion: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct UnrealSpritesInput {
    /// Folder with the sprite sheets, each a .png with its .json.
    folder: PathBuf,
    /// Unreal folder for the assets, such as "/Game/Sprites/Knight".
    to: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ExportInput {
    /// "godot", "unity", or "glb" for any other engine.
    engine: String,
    /// Path to the character.toml beside the model.
    character: PathBuf,
    /// Folder to write to, one for each character. For Godot and Unity it must be inside the game's project.
    out: PathBuf,
    /// Paths to the clips. Without it, every clip that the person accepted.
    clips: Option<Vec<PathBuf>>,
    /// Export clips that the person has not accepted too. Only if they asked for it.
    drafts: Option<bool>,
    /// Let the root bone carry a character that travels. On by default.
    root_motion: Option<bool>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ExportSpritesInput {
    /// "godot" or "unity". Any other engine reads the sheets as they are.
    engine: String,
    /// Folder with the sprite sheets, each a .png with its .json, inside the game's project.
    folder: PathBuf,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct ImportedInput {
    /// The folder that `unreal`, `export` or one of their sprite tools prepared.
    out: PathBuf,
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
struct ShowInput {
    /// Path to the character.toml, or to the folder that it is in.
    character: PathBuf,
    /// Path to the clip that the person should see first. The last one you worked on if left out.
    clip: Option<PathBuf>,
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
}

#[tool_router]
impl Server {
    #[tool(
        description = "How to make a good clip: order of work, file format, all channels, common mistakes. Read it first, unless you have read the animwright skill. With `topic`, one part in detail, such as recipes for moves.",
        annotations(read_only_hint = true)
    )]
    async fn guide(&self, Parameters(input): Parameters<GuideInput>) -> CallToolResult {
        run(move || Ok(vec![ContentBlock::text(work::guide(input.topic.as_deref())?)])).await
    }

    #[tool(
        description = "Show the parts, sizes and channels of a character or an object.",
        annotations(read_only_hint = true)
    )]
    async fn rig(&self, Parameters(input): Parameters<RigInput>) -> CallToolResult {
        run(move || {
            let character = character_file(&input.character);
            let mut text = work::describe(&character)?;
            if let Some(project) = Project::of_character(&character) {
                text.push_str(&window::advice(&project));
            }
            Ok(vec![ContentBlock::text(text)])
        })
        .await
    }

    #[tool(
        description = "See a model that has no skeleton, from any side, with rulers, its joints, and the regions of its skin that move by themselves, such as hair and sleeves. The first call writes a .rig.toml beside it, with guessed joints: named ones for a two-legged body, and for a creature the middle of every limb, tail and wing, which you name and correct. Edit that file and call it again. Read the guide's topic autorig first.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn joints(&self, Parameters(input): Parameters<JointsInput>) -> CallToolResult {
        run(move || {
            let kind = body::kind(input.kind.as_deref())?;
            let sight = Sight {
                near: input.near,
                from: body::sides(input.from.map(|f| f.join(",")).as_deref())?,
                cut: input.cut,
                plain: input.plain.unwrap_or(false),
            };
            shown(body::joints(&input.model, kind, input.guess.unwrap_or(false), &sight)?)
        })
        .await
    }

    #[tool(
        description = "Give the model the skeleton marked in its .rig.toml. It writes a new GLB, leaves the original alone, and shows the result in test poses with the places where the skin tears.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn bind(
        &self,
        Parameters(input): Parameters<BindInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let done = Arc::new(AtomicU32::new(0));
        let seen = done.clone();
        let watch = tell(&context, 100.0, move || f64::from(seen.load(Ordering::Relaxed)));
        run(move || {
            let _watch = watch;
            shown(body::bind(&input.rig, &|part| done.store((part * 100.0) as u32, Ordering::Relaxed))?)
        })
        .await
    }

    #[tool(
        description = "See a clip: pictures of the whole motion from two sides, the strike frame by frame, the path and speed of what strikes, and every problem with its frames. Call it after each change. It also keeps this version, and the person sees it in the Animwright window.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn look(
        &self,
        Parameters(input): Parameters<LookInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        run(move || {
            let note = input.note.unwrap_or_default();
            let character = character_file(&input.character);
            let place = place(&character, &input.clip);
            let look = work::look_at(
                &character,
                &input.clip,
                input.before.as_deref(),
                work::side(input.side.as_deref())?,
                work::zoom(input.zoom.as_deref())?,
                &input.frames.unwrap_or_default(),
            )?;
            let mut text = look.report;
            if let Some((project, clip)) = place {
                text.push_str(&kept(keep_look(&project, &clip, &agent, &note)));
                text.push_str(&reminder(&project, &clip));
            }
            Ok(vec![picture(&look.sheet)?, ContentBlock::text(text)])
        })
        .await
    }

    #[tool(
        description = "Show the person your work: opens the Animwright window on this character and clip, or turns the open window to it. Call it when a clip is ready to be seen, and whenever they ask to see it or how to open it. It answers whether they see it now.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn show(
        &self,
        Parameters(input): Parameters<ShowInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        run(move || {
            let file = character_file(&input.character);
            let project = project(&file)?;
            let last = || project.activity().ok()?.clip.and_then(|clip| project.clip_path(&clip).ok());
            let clip = input.clip.or_else(|| last().filter(|path| path.is_file()));
            let name = clip.as_ref().and_then(|path| project.clip_name(path));
            let _ = shelf::shown(project.root(), &agent, name.as_deref());
            Ok(vec![ContentBlock::text(window::show(&file, clip.as_deref())?)])
        })
        .await
    }

    #[tool(
        description = "Check a whole set of clips against their requirements, without pictures.",
        annotations(read_only_hint = true)
    )]
    async fn check(&self, Parameters(input): Parameters<CheckInput>) -> CallToolResult {
        run(move || {
            let figure = work::Figure::load(&character_file(&input.character))?;
            let reports = input.clips.iter().map(|path| Ok(figure.check(path)?.text)).collect::<Result<Vec<_>>>()?;
            Ok(vec![ContentBlock::text(reports.join("\n"))])
        })
        .await
    }

    #[tool(
        description = "Try hundreds of variants of what [[vary]] allows, throw out the broken ones, and show the most different of the rest, one per row. Choose by eye. The person sees them in the Animwright window and may choose too. Each try simulates the cloth again: 100 tries of the example knight, who has a cape, take about 5 seconds on 4 cores, so 300, the default, take about 15 seconds and 5000 several minutes. A heavier character takes longer.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn vary(
        &self,
        Parameters(input): Parameters<VaryInput>,
        context: RequestContext<RoleServer>,
    ) -> CallToolResult {
        let agent = agent(&context);
        let count = input.count.unwrap_or(300).clamp(1, work::MOST_TRIES);
        let tried = Arc::new(AtomicUsize::new(0));
        let seen = tried.clone();
        let watch = tell(&context, count as f64, move || seen.load(Ordering::Relaxed) as f64);
        run(move || {
            let character = character_file(&input.character);
            let figure = work::Figure::load(&character)?;
            let keep = input.keep.unwrap_or(6).clamp(1, work::MOST_KEPT);
            let place = place(&character, &input.clip);
            let mut lost = None;
            if let Some((project, clip)) = &place {
                lost = project.report_activity(&agent, "vary", Some(clip.clone()), "").err();
            }
            let seed = input.seed.unwrap_or(1);
            let varied = work::vary(&figure, &input.clip, &input.out, count, keep, seed, &|| {
                tried.fetch_add(1, Ordering::Relaxed);
            })?;
            drop(watch);
            let mut text = varied.summary;
            if let Some((project, clip)) = place {
                if !varied.items.is_empty() {
                    let (tried, passed) = (varied.tried, varied.passed);
                    let offered = offer(&project, &clip, &agent, varied.items, tried, passed);
                    lost = lost.or(offered.err());
                }
                if let Some(error) = lost {
                    text.push_str(&kept(Err(error)));
                }
                text.push_str(&reminder(&project, &clip));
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
        description = "Write the accepted clips for Unreal Engine 5.8: GLB files and a script that imports them with notifies for strikes and steps and a montage for each clip that does not loop. A clip is accepted only by the person, with the Accept button in the window: `show` it and ask them.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn unreal(&self, Parameters(input): Parameters<UnrealInput>) -> CallToolResult {
        run(move || {
            let options = Options {
                to: input.to,
                skeleton: input.skeleton,
                root_motion: input.root_motion.unwrap_or(true),
                drafts: input.drafts.unwrap_or(false),
            };
            let clips = input.clips.unwrap_or_default();
            let character = character_file(&input.character);
            let exported = animwright_unreal::export(&character, &clips, &input.out, &options)?;
            Ok(vec![ContentBlock::text(exported.summary())])
        })
        .await
    }

    #[tool(
        description = "Add a script to a folder of sprite sheets that imports them into Unreal Engine 5.8 as sprites and flipbooks for Paper2D.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn unreal_sprites(&self, Parameters(input): Parameters<UnrealSpritesInput>) -> CallToolResult {
        run(move || Ok(vec![ContentBlock::text(work::unreal_sprites(&input.folder, input.to.as_deref())?)])).await
    }

    #[tool(
        description = "Write the accepted clips for Godot 4 or Unity 6, into the game's project, or as one GLB for any other engine. Loops and events of strikes and steps are included. A clip is accepted only by the person, with the Accept button in the window: `show` it and ask them. For Unreal use `unreal`.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn export(&self, Parameters(input): Parameters<ExportInput>) -> CallToolResult {
        run(move || {
            let options = animwright_engines::Options {
                root_motion: input.root_motion.unwrap_or(true),
                drafts: input.drafts.unwrap_or(false),
            };
            let clips = input.clips.unwrap_or_default();
            let engine = Game::named(&input.engine)?;
            let character = character_file(&input.character);
            let exported = animwright_engines::export(engine, &character, &clips, &input.out, &options)?;
            Ok(vec![ContentBlock::text(exported.summary())])
        })
        .await
    }

    #[tool(
        description = "Make a folder of sprite sheets inside a Godot or Unity project ready to use: a scene or prefab with every clip and direction, and events of strikes and steps.",
        annotations(read_only_hint = false, destructive_hint = false)
    )]
    async fn export_sprites(&self, Parameters(input): Parameters<ExportSpritesInput>) -> CallToolResult {
        run(move || {
            let ready = animwright_engines::export_sprites(Game::named(&input.engine)?, &input.folder)?;
            Ok(vec![ContentBlock::text(ready.summary())])
        })
        .await
    }

    #[tool(
        description = "Read what the game engine made of an export, after it has imported it: assets, events, and how far each joint is from where it should be.",
        annotations(read_only_hint = true)
    )]
    async fn imported(&self, Parameters(input): Parameters<ImportedInput>) -> CallToolResult {
        run(move || {
            let found = work::imported(&input.out)?;
            Ok(vec![ContentBlock::text(found.map_or(work::NOT_IMPORTED.to_owned(), |(_, text)| text))])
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
            let told = project.report_activity(&agent, "close_mark", Some(mark.clip), &input.answer);
            let left = project.marks()?.iter().filter(|m| m.answer.is_none()).count();
            let mut text = format!("closed, {left} left");
            if let Err(error) = told {
                text.push_str(&format!("\nthe window could not be told about it: {error:#}"));
            }
            Ok(vec![ContentBlock::text(text)])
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
            let character = character_file(&input.character);
            let made = work::sprites(&character, &input.clip, input.out.as_deref())?;
            let mut text = made.report;
            if let Some((project, clip)) = place(&character, &input.clip) {
                if let Err(error) = project.report_activity(&agent, "sprites", Some(clip.clone()), "") {
                    text.push_str(&format!("\nthe window could not be told about it: {error:#}"));
                }
                text.push_str(&reminder(&project, &clip));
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
            let made = work::cut_parts(&character_file(&input.character), &input.out, input.height.unwrap_or(256))?;
            Ok(vec![ContentBlock::text(made)])
        })
        .await
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info.name = "animwright".into();
        info.server_info.version = env!("CARGO_PKG_VERSION").into();
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }
}

/// Tells a client that asked for it how far a tool is, out of `total`. Only when it takes a while.
fn tell(context: &RequestContext<RoleServer>, total: f64, done: impl Fn() -> f64 + Send + 'static) -> Option<Watch> {
    let token = context.meta.get_progress_token()?;
    let peer = context.peer.clone();
    let runtime = tokio::runtime::Handle::current();
    Some(Watch::new(move |_| {
        let told = ProgressNotificationParam::new(token.clone(), done()).with_total(total);
        let peer = peer.clone();
        // A client that is gone does not need to know.
        drop(runtime.spawn(async move { drop(peer.notify_progress(told).await) }));
    }))
}

fn agent(context: &RequestContext<RoleServer>) -> String {
    context.client_info().map(|i| i.title.unwrap_or(i.name)).unwrap_or_default()
}

fn project(character: &Path) -> Result<Project> {
    match Project::of_character(&character_file(character)) {
        Some(project) => Ok(project),
        None => bail!("{} is not a file named {}", character.display(), animwright_project::CHARACTER),
    }
}

/// Where to keep what the person can see. A clip outside the character's folder works, but is not kept.
fn place(character: &Path, clip: &Path) -> Option<(Project, String)> {
    let project = Project::of_character(character)?;
    let clip = project.clip_name(clip)?;
    Some((project, clip))
}

/// Keeps the clip as a version and tells the window. Says where the versions are.
fn keep_look(project: &Project, clip: &str, agent: &str, note: &str) -> Result<String> {
    let number = project.record(clip, Author::Agent, note)?;
    project.report_activity(agent, "look", Some(clip.to_owned()), note)?;
    // Only a convenience for the launch screen.
    let _ = shelf::note(project.root(), agent, Some(clip));
    let mut text = format!("\nkept as version {number}: {}", project.version_path(clip, number)?.display());
    if number > 1 {
        text.push_str(&format!("\nthe one before: {}", project.version_path(clip, number - 1)?.display()));
    }
    Ok(text)
}

/// Offers the variants to the person, in the window.
fn offer(
    project: &Project,
    clip: &str,
    agent: &str,
    mut items: Vec<VariantFile>,
    tried: usize,
    passed: usize,
) -> Result<()> {
    let from = Some(project.record(clip, Author::Agent, "")?);
    for item in &mut items {
        item.file = item.file.canonicalize()?;
    }
    project.set_variants(&Variants { clip: clip.to_owned(), from, tried, passed, items })?;
    project.report_activity(agent, "varied", Some(clip.to_owned()), "")
}

/// The pictures and the report are worth having even when nothing can be written beside the character.
fn kept(result: Result<String>) -> String {
    result.unwrap_or_else(|error| {
        format!("\nversions could not be kept, so the person does not see this in the window: {error:#}")
    })
}

/// What the agent should not miss while it works on something else.
fn reminder(project: &Project, clip: &str) -> String {
    let mut text = String::new();
    match project.marks() {
        Ok(marks) => {
            let open = marks.iter().filter(|m| m.clip == clip && m.answer.is_none()).count();
            if open > 0 {
                text.push_str(&format!("\nthe person has {open} open mark(s) on this clip, read them with `feedback`"));
            }
        }
        // A missing folder was said already, a damaged file of marks must not go unnoticed.
        Err(error) => text.push_str(&format!("\nthe marks of the person could not be read: {error:#}")),
    }
    text.push_str(&window::advice(project));
    if project.on_hold() {
        text.push_str("\nTHE PERSON ASKED YOU TO STOP HERE: change nothing more, say where you are and wait for them");
    }
    text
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
        Err(error) => CallToolResult::error(vec![ContentBlock::text(format!("Animwright failed: {error}"))]),
    }
}

fn shown(result: body::Picture) -> Result<Vec<ContentBlock>> {
    Ok(vec![picture(&result.image)?, ContentBlock::text(result.text)])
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
