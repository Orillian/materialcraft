//! Headless MaterialCraft command line: inspect, script, cook, export and render packages, and serve agents over MCP or JSON lines. Never opens a window
#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]

use std::sync::{Arc, Mutex};

use materialcraft_automation::agents::{self, WhenAppClosed};
use materialcraft_automation::security::{client_token, server_token};
use materialcraft_automation::{AuthorizedWorkspace, BridgeClient, Filesystem, Headless, MaterialCraftMcp, RenderOptions, rpc};
use serde_json::{Value, json};

const USAGE: &str = "\
materialcraft-cli: headless MaterialCraft

USAGE:
  materialcraft-cli --version
  materialcraft-cli info <project | material.mcmat | sample>
      JSON graph inspection, or the published interface of a .mcmat.
  materialcraft-cli publish <project.sbs | project.mcraft> <out.mcmat> --graph <SBS-path | index>
      Publish the selected material graph with its reachable source dependencies.
  materialcraft-cli commands [--filter <text>]
      List the engine commands (id, label, params).
  materialcraft-cli nodes [--filter <text>] [--category <text>]
      List the node library (ids, ports, parameters).
  materialcraft-cli run <input> <command-id> [params-json] [-o <out.sbs>]
      Run one command and print its JSON result; -o saves the package.
  materialcraft-cli batch <script.json>
      Run [{\"id\", \"params\"}, ...] or {\"open\": <input>, \"steps\": [...], \"save\": <out.sbs>}.
  materialcraft-cli new <template> <out.sbs> [--size <px>] [--name <name>]
      A new package with one graph from a template (empty, pbr, atomics).
  materialcraft-cli cook <input> [--graph <graph>] [--set <id>=<value>]... [--input <id>=<image>]... [--preset <name>] [--size <px|WxH>] [--full]
      Print the published outputs, sizes and means for a material, or an authoring graph inspection.
  materialcraft-cli export <input> <dir> [--graph <SBS path or index>] [--set <input>=<value>]... [--format <ext>]
                   [--depth 8|16|32] [--size <px|WxH>] [--pattern <p>] [--profile maps|materialx]
                   [--preset <name>] [--input <id>=<image>]...
      Write output images, or material.mtlx and its baked textures with --profile materialx.
      --normal-format opengl|directx requires --profile maps|materialx and declares the input convention.
      --graph-path <SBS path> selects a literal path, including numeric names, instead of --graph.
      Named profiles choose their own format and filenames; omit --format and --pattern.
      --displacement-scale <units> scales signed MaterialX displacement (default 1).
  materialcraft-cli render <input> <out.png> [--size <W>x<H>] [--view 3d|2d] [--scene <id>] [--node <id>]
                   [--yaw <deg>] [--pitch <deg>] [--graph <index>] [--set <input>=<value>]... [--full]
                   [--tiling <n>] [--hq [--displacement <radii>]]
      Render the material on a 3D scene (rounded_cube, cube, sphere, cylinder, plane, torus,
      material_ball), or one node's output (--view 2d), to PNG. No GPU needed. The height output
      raises the surface; --hq is a beauty render with a finer mesh, ambient occlusion and a key light.
  materialcraft-cli mcp [--headless] [--when-closed launch|headless|error] [--read-root <dir>] [--write-root <dir>]
      MCP server on stdio. While agents may use MaterialCraft (Edit > Preferences > AI Agents > Let AI agents use this window;
      with the suite's AI-MCP flag, ArtCraft Launcher > Settings > AI agents instead),
      each tool call goes to the open window, found by itself: no port or token to configure. Its files are opened and saved only in the agent folders of Edit > Preferences
      > AI Agents (Documents/ArtCraft/Agents/MaterialCraft by default; the roots do not change them,
      they replace them only in a session without a window). While MaterialCraft is closed, that page's choice (or --when-closed) decides: open it, work
      without a window, or report an error. Otherwise, and with --headless, a session without a window,
      with file access only below the roots. --automation-read-root / --automation-write-root are the
      same as --read-root / --write-root (mcp and serve). `--bridge <port> [--token <token>]` (drive
      `materialcraft --control <port>`) is deprecated and goes away in the next release.
  materialcraft-cli serve [--port <port>] [--read-root <dir>] [--write-root <dir>]
      JSON lines ({\"id\",\"method\",\"params\"}) on stdio, or on 127.0.0.1:<port> with a token.

<input> is an .sbs, .mcraft, .mcmat or `sample` (the built-in atomic sample). Packages save as native SBS. --set gives a graph input a value
(JSON, e.g. `--set roughness=0.4 --set tint=\"#aa7744\"`) before cooking. See docs/control-protocol.md.

Single commands cook on the CPU by default. Batches and servers select eligible GPU filters automatically.
Set MATERIALCRAFT_COMPUTE=auto to enable automatic selection for one command, gpu to prefer eligible GPU
filters even on smaller jobs, or cpu to force CPU cooking.
";

/// (name, flags taking a value, bare flags)
const SUBCOMMANDS: &[(&str, &[&str], &[&str])] = &[
    ("info", &[], &[]),
    ("publish", &["--graph", "--graph-path"], &[]),
    ("commands", &["--filter"], &[]),
    ("nodes", &["--filter", "--category"], &[]),
    ("run", &["-o"], &[]),
    ("batch", &[], &[]),
    ("new", &["--size", "--name"], &[]),
    ("cook", &["--graph", "--graph-path", "--set", "--size", "--input", "--preset"], &["--full"]),
    (
        "export",
        &[
            "--graph",
            "--graph-path",
            "--set",
            "--format",
            "--depth",
            "--size",
            "--pattern",
            "--profile",
            "--input",
            "--preset",
            "--out",
            "--displacement-scale",
            "--normal-format",
        ],
        &[],
    ),
    (
        "render",
        &["--size", "--view", "--scene", "--node", "--yaw", "--pitch", "--graph", "--graph-path", "--set", "--tiling", "--displacement"],
        &["--full", "--hq"],
    ),
    ("mcp", &["--bridge", "--token", "--when-closed", "--read-root", "--write-root", "--automation-read-root", "--automation-write-root"], &["--headless"]),
    ("serve", &["--port", "--read-root", "--write-root", "--automation-read-root", "--automation-write-root"], &[]),
];

/// (alias, flag): the `--automation-*-root` spelling the other crafting apps use, stored under the
/// short name so the last root given wins whichever spelling it used.
const ALIASES: &[(&str, &str)] = &[("--automation-read-root", "--read-root"), ("--automation-write-root", "--write-root")];

struct Args {
    pos: Vec<String>,
    flags: Vec<(String, Option<String>)>,
}

impl Args {
    fn get(&self, k: &str) -> Option<&str> {
        self.flags.iter().rev().find(|(f, _)| f == k).and_then(|(_, v)| v.as_deref())
    }
    fn has(&self, k: &str) -> bool {
        self.flags.iter().any(|(f, _)| f == k)
    }
    fn num<T: std::str::FromStr>(&self, k: &str) -> Result<Option<T>, String> {
        self.get(k).map(|v| v.parse().map_err(|_| format!("{k}: `{v}` is not a valid number"))).transpose()
    }
    fn pos(&self, n: usize, what: &str) -> Result<&str, String> {
        self.pos.get(n).map(String::as_str).ok_or_else(|| format!("missing {what}"))
    }
}

fn parse(cmd: &str, raw: &[String]) -> Result<Args, String> {
    let (_, valued, bare) = SUBCOMMANDS.iter().find(|(n, ..)| *n == cmd).ok_or_else(|| format!("unknown command `{cmd}`\n\n{USAGE}"))?;
    let mut a = Args { pos: Vec::new(), flags: Vec::new() };
    let mut it = raw.iter();
    while let Some(x) = it.next() {
        if valued.contains(&x.as_str()) {
            let v = it.next().ok_or_else(|| format!("{x} needs a value"))?;
            let name = ALIASES.iter().find(|(alias, _)| alias == x).map_or(x.as_str(), |(_, flag)| flag);
            a.flags.push((name.to_string(), Some(v.clone())));
        } else if bare.contains(&x.as_str()) {
            a.flags.push((x.clone(), None));
        } else if x.starts_with('-') && x.len() > 1 && x.parse::<f64>().is_err() {
            return Err(format!("unknown option `{x}` for `{cmd}`"));
        } else {
            a.pos.push(x.clone());
        }
    }
    Ok(a)
}

fn version() -> String {
    let sha = env!("MATERIALCRAFT_BUILD_SHA");
    let short = sha.get(..7).unwrap_or(sha);
    let date = env!("MATERIALCRAFT_BUILD_DATE");
    if short.is_empty() {
        format!("materialcraft-cli {}", materialcraft_engine::VERSION)
    } else {
        format!("materialcraft-cli {} ({short} {date})", materialcraft_engine::VERSION)
    }
}

fn print(v: &Value) {
    println!("{}", serde_json::to_string_pretty(v).unwrap_or_else(|e| format!("{{\"error\": \"{e}\"}}")));
}

/// Open `--graph` and apply every `--set <input>=<value>` (the value is JSON, else a string)
fn select_graph(h: &mut Headless, a: &Args) -> Result<(), String> {
    if let Some(g) = selected_graph(a)? {
        h.command_run("graph.open", json!({"graph": g})).map_err(|e| e.to_string())?;
    }
    for (_, v) in a.flags.iter().filter(|(f, _)| f == "--set") {
        let (id, value) = v.as_deref().and_then(|v| v.split_once('=')).ok_or("--set is <input>=<value>")?;
        let value = serde_json::from_str(value).unwrap_or_else(|_| Value::String(value.into()));
        h.command_run("graph.exposed.set", json!({"id": id, "value": value})).map_err(|e| format!("--set {id}: {e}"))?;
    }
    Ok(())
}

fn selected_graph(a: &Args) -> Result<Option<Value>, String> {
    match (a.get("--graph"), a.get("--graph-path")) {
        (Some(_), Some(_)) => Err("use either --graph or --graph-path, not both".into()),
        (_, Some(path)) => Ok(Some(json!(path))),
        (Some(selector), None) => Ok(Some(graph_selector(selector))),
        (None, None) => Ok(None),
    }
}

fn graph_selector(selector: &str) -> Value {
    selector.parse::<u64>().map_or_else(|_| json!(selector), |index| json!(index))
}

fn output_size(size: &str) -> Result<Value, String> {
    let pixels = |side: &str| side.parse::<u32>().map_err(|_| "--size expects pixels or WIDTHxHEIGHT".to_string());
    match size.split_once('x') {
        Some((width, height)) => Ok(json!([pixels(width)?, pixels(height)?])),
        None => Ok(json!(pixels(size)?)),
    }
}

fn cook_parameters(a: &Args) -> Result<Value, String> {
    let mut values = serde_json::Map::new();
    let mut inputs = serde_json::Map::new();
    for (flag, value) in &a.flags {
        if flag != "--set" && flag != "--input" {
            continue;
        }

        let (id, value) =
            value.as_deref().and_then(|v| v.split_once('=')).filter(|(id, _)| !id.is_empty()).ok_or_else(|| format!("{flag} expects identifier=value"))?;
        if flag == "--set" {
            values.insert(id.to_string(), serde_json::from_str(value).unwrap_or_else(|_| json!(value)));
        } else {
            inputs.insert(id.to_string(), json!(value));
        }
    }
    let graph = selected_graph(a)?;
    Ok(json!({"graph":graph,"size":a.get("--size").map(output_size).transpose()?,"preset":a.get("--preset"),"values":values,"inputs":inputs}))
}

fn published(path: &str) -> bool {
    std::path::Path::new(path).extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("mcmat"))
}

/// The Launcher's Nightly protocol belongs to the GUI only, and is refused before any parsing.
fn nightly_protocol_argument(args: &[String]) -> Option<&str> {
    args.iter().map(String::as_str).find(|arg| ["--launch-profile", "--profile-root"].iter().any(|flag| *arg == *flag || arg.starts_with(&format!("{flag}="))))
}

fn main() {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if let Some(argument) = nightly_protocol_argument(&raw) {
        eprintln!("materialcraft-cli: {argument} is the MaterialCraft Nightly GUI's protocol; this tool has no such channel");
        std::process::exit(2);
    }
    let code = match raw.first().map(String::as_str) {
        None | Some("-h" | "--help" | "help") => {
            print!("{USAGE}");
            0
        }
        Some("-V" | "--version") => {
            println!("{}", version());
            0
        }
        Some(cmd) => match parse(cmd, raw.get(1..).unwrap_or(&[])).and_then(|a| run(cmd, &a)) {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("materialcraft-cli: {e}");
                1
            }
        },
    };
    std::process::exit(code);
}

fn run(cmd: &str, a: &Args) -> Result<(), String> {
    let open = |input: &str| -> Result<Headless, String> {
        let mut session = Headless::default_session();

        // A batch can reuse its device. A single command pays for opening and dropping it
        if cmd != "batch" {
            session.cook_resources.gpu_filters = matches!(std::env::var("MATERIALCRAFT_COMPUTE").as_deref(), Ok("gpu" | "auto"));
        }

        let mut h = Headless::new(session, Filesystem::TrustedLocal);
        if input != "sample" {
            h.load(input).map_err(|e| e.to_string())?;
        }

        Ok(h)
    };

    match cmd {
        "info" => {
            let input = a.pos(0, "<input>")?;
            let mut h = open(input)?;
            print(&if published(input) { h.command_run("material.info", Value::Null).map_err(|e| e.to_string())? } else { h.inspect() });
        }
        "commands" => {
            let h = open("sample")?;
            print(&h.command_list(a.get("--filter")));
        }
        "nodes" => {
            let mut h = open("sample")?;
            print(&h.command_run("library.list", json!({"filter": a.get("--filter"), "category": a.get("--category")})).map_err(|e| e.to_string())?);
        }
        "run" => {
            let mut h = open(a.pos(0, "<input>")?)?;
            let id = a.pos(1, "<command-id>")?;
            let params: Value = match a.pos.get(2) {
                Some(p) => serde_json::from_str(p).map_err(|e| format!("params: {e}"))?,
                None => Value::Null,
            };

            print(&h.command_run(id, params).map_err(|e| e.to_string())?);
            if let Some(out) = a.get("-o") {
                h.save(Some(out)).map_err(|e| e.to_string())?;
            }
        }
        "batch" => {
            let text = std::fs::read_to_string(a.pos(0, "<script.json>")?).map_err(|e| e.to_string())?;
            let script: Value = serde_json::from_str(&text).map_err(|e| format!("script: {e}"))?;
            let (input, steps, save) = match &script {
                Value::Array(s) => ("sample", s.clone(), None),
                obj => (
                    obj.get("open").and_then(Value::as_str).unwrap_or("sample"),
                    obj.get("steps").and_then(Value::as_array).cloned().unwrap_or_default(),
                    obj.get("save").and_then(Value::as_str),
                ),
            };

            let mut h = open(input)?;
            let r = h.batch(&steps);
            print(&r);
            if !r["failed"].is_null() {
                return Err("the batch stopped at an error".into());
            }

            if let Some(out) = save {
                h.save(Some(out)).map_err(|e| e.to_string())?;
            }
        }
        "new" => {
            let tpl = a.pos(0, "<template>")?;
            let out = a.pos(1, "<out.sbs>")?;
            let mut h = open("sample")?;
            h.command_run("file.newPackage", json!({"name": a.get("--name").unwrap_or("Untitled package")})).map_err(|e| e.to_string())?;
            h.command_run("file.new", json!({"template": tpl, "size": a.num::<u64>("--size")?.unwrap_or(1024), "name": a.get("--name")}))
                .map_err(|e| e.to_string())?;
            h.command_run("graph.delete", json!({"graph": 0})).map_err(|e| e.to_string())?;
            print(&h.save(Some(out)).map_err(|e| e.to_string())?);
        }
        "publish" => {
            let mut h = open(a.pos(0, "<project>")?)?;
            let graph = selected_graph(a)?.ok_or("publish requires --graph <SBS path or index> or --graph-path <SBS path>")?;
            print(&h.export_material(&json!({"path":a.pos(1,"<out.mcmat>")?, "graph":graph})).map_err(|e| e.to_string())?);
        }
        "cook" => {
            let input = a.pos(0, "<input>")?;
            let mut h = open(input)?;
            if published(input) || ["--size", "--input", "--preset"].iter().any(|flag| a.has(flag)) {
                print(&h.command_run("material.cook", cook_parameters(a)?).map_err(|e| e.to_string())?);
            } else {
                select_graph(&mut h, a)?;
                print(&h.command_run("graph.cook", json!({"full":a.has("--full")})).map_err(|e| e.to_string())?);
            }
        }
        "export" => {
            let mut h = open(a.pos(0, "<input>")?)?;
            let mut p = cook_parameters(a)?;
            p["dir"] = json!(a.get("--out").or_else(|| a.pos.get(1).map(String::as_str)).ok_or("export requires an output directory")?);
            p["format"] = json!(a.get("--format"));
            p["depth"] = json!(a.num::<u32>("--depth")?);
            p["pattern"] = json!(a.get("--pattern"));
            p["profile"] = json!(a.get("--profile"));
            p["normalFormat"] = json!(a.get("--normal-format"));
            if let Some(scale) = a.num::<f64>("--displacement-scale")? {
                p["displacementScale"] = serde_json::Number::from_f64(scale).ok_or("--displacement-scale must be finite")?.into();
            }

            print(&h.export(&p).map_err(|e| e.to_string())?);
        }
        "render" => {
            let mut h = open(a.pos(0, "<input>")?)?;
            select_graph(&mut h, a)?;
            let out = a.pos(1, "<out.png>")?;
            let (w, hh) = match a.get("--size") {
                Some(s) => {
                    let (w, h) = s.split_once('x').ok_or("--size is <W>x<H>")?;
                    (Some(w.parse::<u32>().map_err(|_| "bad --size width")?), Some(h.parse::<u32>().map_err(|_| "bad --size height")?))
                }
                None => (None, None),
            };

            let o = RenderOptions {
                view: a.get("--view").map(str::to_string),
                width: w,
                height: hh,
                yaw: a.num("--yaw")?,
                pitch: a.num("--pitch")?,
                scene: a.get("--scene").map(str::to_string),
                node: a.num("--node")?,
                port: None,
                full: a.has("--full"),
                tiling: a.num("--tiling")?,
                hq: a.has("--hq"),
                displacement: a.num("--displacement")?,
            };

            let r = h.render_png(&o).map_err(|e| e.to_string())?;
            materialcraft_engine::formats::write_atomic(std::path::Path::new(out), &r.png).map_err(|e| e.to_string())?;
            print(&json!({"path": out, "width": r.width, "height": r.height}));
        }
        "mcp" => {
            let rt = tokio::runtime::Runtime::new().map_err(|e| e.to_string())?;
            let server = match mcp_mode(a, window_reachable())? {
                McpMode::Bridge(port) => {
                    eprintln!("{BRIDGE_DEPRECATED}");
                    let token = client_token(port, a.get("--token").map(str::to_string)).map_err(|e| e.to_string())?;
                    MaterialCraftMcp::bridge(BridgeClient::new(port, token))
                }
                McpMode::Live(when_closed) => MaterialCraftMcp::live(live_config(a, when_closed)?),
                McpMode::Headless => {
                    if a.get("--read-root").is_none() || a.get("--write-root").is_none() {
                        return Err("headless MCP requires both --automation-read-root and --automation-write-root".into());
                    }
                    MaterialCraftMcp::headless(Headless::new(Headless::default_session(), workspace(a)?))
                }
            };

            rt.block_on(server.serve_stdio()).map_err(|e| e.to_string())?;
        }
        "serve" => {
            let h = Arc::new(Mutex::new(Headless::new(Headless::default_session(), workspace(a)?)));
            match a.num::<u16>("--port")? {
                Some(port) => {
                    // Bind first: a port in use must not replace its server's token file, and port 0's token file is named after the port actually picked
                    let listener = rpc::bind_tcp(port).map_err(|e| e.to_string())?;
                    let addr = listener.local_addr().map_err(|e| e.to_string())?;
                    let (token, file) = server_token(addr.port()).map_err(|e| e.to_string())?;
                    eprintln!("materialcraft-cli: serving JSON lines on {addr}");
                    if let Some(f) = &file {
                        eprintln!("materialcraft-cli: token in {}", f.display());
                    }
                    rpc::serve_listener(listener, h, token).map_err(|e| e.to_string())?;
                }
                None => rpc::serve_lines(&h, std::io::stdin().lock(), std::io::stdout().lock()).map_err(|e| e.to_string())?,
            }
        }
        other => return Err(format!("unknown command `{other}`")),
    }
    Ok(())
}

/// What `--bridge` says on stderr while it still works.
const BRIDGE_DEPRECATED: &str = "materialcraft-cli: `mcp --bridge` is deprecated and goes away in the next release: turn on Edit > Preferences > AI Agents > Let AI agents use this window in MaterialCraft (with the suite's AI-MCP flag, ArtCraft Launcher > Settings > AI agents instead) and run plain `materialcraft-cli mcp`, which finds the open window by itself";

/// How `mcp` serves.
#[derive(Debug, PartialEq)]
enum McpMode {
    /// An app started with `materialcraft --control <port>` (deprecated)
    Bridge(u16),
    /// The open window while agents may use it, otherwise headless, with the closed-app override
    Live(Option<WhenAppClosed>),
    /// A session without a window
    Headless,
}

/// `mcp`'s mode: `--bridge` (deprecated) an app started with `--control`; plain `mcp` where agents
/// can reach the open window (`window`) the live client; `--headless`, and plain `mcp` without the
/// window, a session without one.
fn mcp_mode(a: &Args, window: bool) -> Result<McpMode, String> {
    let when_closed =
        a.get("--when-closed").map(|v| WhenAppClosed::parse(v).ok_or_else(|| format!("--when-closed: `{v}` is not launch, headless or error"))).transpose()?;
    if let Some(port) = a.num::<u16>("--bridge")? {
        if a.has("--headless") || when_closed.is_some() {
            return Err("--bridge drives one app started with --control; it takes neither --headless nor --when-closed".into());
        }
        return Ok(McpMode::Bridge(port));
    }
    if window && !a.has("--headless") {
        return Ok(McpMode::Live(when_closed));
    }
    if when_closed.is_some() {
        return Err(
            "--when-closed decides what happens while MaterialCraft is closed, and this session works without a window (--headless, or no settings folder)"
                .into(),
        );
    }
    Ok(McpMode::Headless)
}

/// Whether plain `mcp` can find the open window: the app has a settings folder to publish its
/// connection in. Whether agents may use it (the launcher's switch with the suite's AI-MCP flag,
/// Let AI agents use this window without it) is read again on every tool call; while they may not, tools run
/// without a window over the command's roots, as `mcp` always did.
fn window_reachable() -> bool {
    agents::settings_dir().is_some()
}

/// Plain `mcp`: the app's settings folder (its connection file, token and agent settings), the
/// closed-app override, the app beside this CLI to start, and the command's roots for a session
/// without the window.
fn live_config(a: &Args, when_closed: Option<WhenAppClosed>) -> Result<materialcraft_automation::live::LiveConfig, String> {
    let dir = agents::settings_dir().ok_or("can't find MaterialCraft's settings folder (no home folder; set MATERIALCRAFT_DATA_DIR)")?;
    // As a headless `mcp` always did: roots that can't be opened stop the start, before the server
    // answers anything, rather than at the first call that would fall back to them.
    workspace(a)?;
    let mut config = materialcraft_automation::live::LiveConfig::new(dir);
    config.when_closed = when_closed;
    config.read_root = a.get("--read-root").map(std::path::PathBuf::from);
    config.write_root = a.get("--write-root").map(std::path::PathBuf::from);
    config.launch = std::env::current_exe().ok().and_then(|exe| agents::launcher(&exe));
    Ok(config)
}

/// File access for servers: none without roots, else only below them
fn workspace(a: &Args) -> Result<Filesystem, String> {
    let (r, w) = (a.get("--read-root"), a.get("--write-root"));
    if r.is_none() && w.is_none() {
        return Ok(Filesystem::Denied);
    }
    let ws = AuthorizedWorkspace::new(r.map(std::path::Path::new), w.map(std::path::Path::new)).map_err(|e| e.to_string())?;
    Ok(Filesystem::Workspace(ws))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn graph_paths_remain_literal_even_when_numeric() {
        let a = parse("publish", &strings(&["--graph-path", "1"])).unwrap();
        assert_eq!(selected_graph(&a).unwrap(), Some(json!("1")));
        let a = parse("publish", &strings(&["--graph", "1"])).unwrap();
        assert_eq!(selected_graph(&a).unwrap(), Some(json!(1)));
        let a = parse("publish", &strings(&["--graph", "1", "--graph-path", "1"])).unwrap();
        assert!(selected_graph(&a).is_err());
    }

    #[test]
    fn automation_root_flags_are_aliases_of_the_short_ones() {
        for cmd in ["mcp", "serve"] {
            let a = parse(cmd, &strings(&["--automation-read-root", "/r", "--automation-write-root", "/w"])).unwrap();
            assert_eq!((a.get("--read-root"), a.get("--write-root")), (Some("/r"), Some("/w")), "{cmd}");
            let a = parse(cmd, &strings(&["--read-root", "/r", "--write-root", "/w"])).unwrap();
            assert_eq!((a.get("--read-root"), a.get("--write-root")), (Some("/r"), Some("/w")), "{cmd}");
        }
    }

    #[test]
    fn the_last_root_flag_wins_whatever_its_spelling() {
        let a = parse("mcp", &strings(&["--read-root", "/a", "--automation-read-root", "/b"])).unwrap();
        assert_eq!(a.get("--read-root"), Some("/b"));
        let a = parse("mcp", &strings(&["--automation-write-root", "/a", "--write-root", "/b"])).unwrap();
        assert_eq!(a.get("--write-root"), Some("/b"));
    }

    /// `mcp`'s window options: plain `mcp` uses the open window only where agents can reach it, and
    /// `--headless` never; `--when-closed` takes one of the three choices and only means something for
    /// a session that may use the window; `--bridge` takes neither, and still works for one release.
    #[test]
    fn mcp_chooses_the_window_only_where_agents_can_reach_it() {
        let mode = |args: &[&str], window: bool| mcp_mode(&parse("mcp", &strings(args)).unwrap(), window);
        assert_eq!(mode(&[], true), Ok(McpMode::Live(None)));
        assert_eq!(mode(&["--when-closed", "error"], true), Ok(McpMode::Live(Some(WhenAppClosed::Error))));
        assert_eq!(mode(&["--read-root", "/r", "--write-root", "/w"], true), Ok(McpMode::Live(None)), "the roots replace the agent folders");
        assert_eq!(mode(&[], false), Ok(McpMode::Headless));
        assert_eq!(mode(&["--headless"], true), Ok(McpMode::Headless));
        assert_eq!(mode(&["--bridge", "7979"], true), Ok(McpMode::Bridge(7979)));

        assert!(mode(&["--when-closed", "later"], true).unwrap_err().contains("launch, headless or error"));
        for (args, window) in [(&["--when-closed", "launch"][..], false), (&["--headless", "--when-closed", "error"][..], true)] {
            assert!(mode(args, window).unwrap_err().contains("--when-closed"), "{args:?}");
        }
        for args in [&["--bridge", "7979", "--headless"][..], &["--bridge", "7979", "--when-closed", "headless"][..]] {
            assert!(mode(args, true).unwrap_err().contains("--bridge"), "{args:?}");
        }
        assert!(BRIDGE_DEPRECATED.contains("deprecated") && BRIDGE_DEPRECATED.contains("AI agents"));
    }

    #[test]
    fn automation_root_flags_need_a_value_and_stay_unknown_elsewhere() {
        assert!(parse("mcp", &strings(&["--automation-read-root"])).is_err());
        assert!(parse("cook", &strings(&["--automation-read-root", "/r"])).is_err());
    }

    #[test]
    fn the_launcher_nightly_protocol_is_refused_before_any_subcommand() {
        let args = |values: &[&str]| values.iter().map(|value| value.to_string()).collect::<Vec<_>>();
        for values in [
            vec!["--launch-profile", "nightly-v1", "--profile-root", "/tmp/profile", "--version"],
            vec!["--profile-root=/tmp/profile", "--version"],
            vec!["--launch-profile=nightly-v1"],
            vec!["info", "--launch-profile", "nightly-v1"],
        ] {
            assert!(nightly_protocol_argument(&args(&values)).is_some(), "{values:?}");
        }
        assert_eq!(nightly_protocol_argument(&args(&["info", "sample"])), None);
        assert_eq!(nightly_protocol_argument(&args(&["--version"])), None);
        assert_eq!(nightly_protocol_argument(&args(&["run", "--profile", "x"])), None, "only the exact protocol flags");
    }
}
