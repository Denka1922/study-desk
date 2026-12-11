//! Runs an AI command-line tool the student already has installed, in its read-only one-shot mode.
//! Tools come only from cli-tools.json; the page can name one by id but never supplies a command or a path.
//! The prompt always goes through standard input; the arguments are fixed text. Port of desktop/ai/cli.js.

use super::error::AiError;
use super::localchat::{Reply, Usage};
use super::usage::estimate_tokens;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const TOOLS_JSON: &str = include_str!("../../data/cli-tools.json");

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub id: String,
    pub name: String,
    pub binaries: Vec<String>,
    pub data_goes: String,
    pub install: String,
    pub login: String,
    pub build_args: String,
}

pub fn load_tools() -> Vec<Tool> {
    serde_json::from_str(TOOLS_JSON).expect("the shipped tool list is valid JSON")
}

// ---- how each tool is asked for a plain answer with no file edits, no commands and no approval questions ----------

struct Invocation {
    args: Vec<String>,
    env: Vec<(&'static str, &'static str)>,
    output_file: Option<PathBuf>,
}

fn strs(a: &[&str]) -> Vec<String> {
    a.iter().map(|s| s.to_string()).collect()
}

fn build_invocation(tool: &Tool, scratch: &Path) -> Result<Invocation, AiError> {
    Ok(match tool.build_args.as_str() {
        // Codex: read-only sandbox, non-interactive exec; the last message is written to answer.txt in the scratch folder.
        "codex" => Invocation {
            args: strs(&["exec", "--sandbox", "read-only", "--skip-git-repo-check", "--ephemeral", "--ignore-rules", "--ignore-user-config", "--color", "never", "--json", "-o", "answer.txt", "-"]),
            env: vec![],
            output_file: Some(scratch.join("answer.txt")),
        },
        // Gemini CLI: plan mode is read-only; -p holds a fixed instruction and the real prompt arrives on stdin.
        "gemini" => Invocation {
            args: strs(&["--approval-mode", "plan", "--skip-trust", "-o", "json", "-p", "Follow the instructions given on standard input and reply with the answer only."]),
            env: vec![],
            output_file: None,
        },
        // goose: chat-only mode (no tools, no file changes), no saved session, no extensions.
        "goose" => Invocation { args: strs(&["run", "-i", "-", "--no-session", "--no-profile", "--quiet"]), env: vec![("GOOSE_MODE", "chat")], output_file: None },
        _ => return Err(AiError::bad("Unknown tool.")),
    })
}

// ---- finding and starting programs ------------------------------------------------------------------------------

/// Looks for `name` in the folders of `path_env`. `exists` says whether a file is there.
pub fn resolve_binary(name: &str, path_env: &str, platform: &str, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    let win = platform == "win32";
    let sep = if win { ';' } else { ':' };
    let join = if win { '\\' } else { '/' };
    let names: Vec<String> = if win { ["exe", "cmd", "bat", "com"].iter().map(|e| format!("{name}.{e}")).collect() } else { vec![name.to_string()] };
    for dir in path_env.split(sep).map(|d| d.trim_matches('"')).filter(|d| !d.is_empty()) {
        for n in &names {
            let f = if dir.ends_with(join) { format!("{dir}{n}") } else { format!("{dir}{join}{n}") };
            if exists(&f) {
                return Some(f);
            }
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub file: String,
    pub args: Vec<String>,
    /// the arguments are one finished command line that must not be quoted again (Windows `.cmd` shims)
    pub verbatim: bool,
}

fn safe_arg(a: &str) -> bool {
    !a.is_empty() && a.chars().all(|c| c.is_alphanumeric() && c.is_ascii() || " _.,:=/\\-".contains(c))
}

/// npm installs tools on Windows as .cmd shims, which can only run through cmd.exe. That is safe here only because
/// every argument is fixed text (checked) and the prompt never appears on the command line.
pub fn windows_command(file: &str, args: &[String]) -> Result<Plan, AiError> {
    let lower = file.to_ascii_lowercase();
    if !(lower.ends_with(".cmd") || lower.ends_with(".bat")) {
        return Ok(Plan { file: file.into(), args: args.to_vec(), verbatim: false });
    }
    if file.contains(['%', '"', '\r', '\n']) {
        return Err(AiError::bad("The tool is installed in a folder whose name is unsafe to start from the app (unsafe path)."));
    }
    if !args.iter().all(|a| safe_arg(a)) {
        return Err(AiError::bad("Unsafe tool argument."));
    }
    let shown: Vec<String> = args.iter().map(|a| if a.contains(char::is_whitespace) { format!("\"{a}\"") } else { a.clone() }).collect();
    let line = format!("\"{file}\" {}", shown.join(" "));
    Ok(Plan { file: "cmd.exe".into(), args: vec!["/d".into(), "/s".into(), "/c".into(), format!("\"{line}\"")], verbatim: true })
}

/// An app started from Finder or the Dock gets a tiny PATH (/usr/bin:/bin:...), but tools such as Codex, Gemini and goose
/// are normally installed in Homebrew, npm, nvm or similar folders. Look there too (after the real PATH, never before it).
pub fn augment_path(path_env: &str, platform: &str, home: Option<&str>, list_dir: &dyn Fn(&str) -> Vec<String>) -> String {
    if platform == "win32" {
        return path_env.to_string();
    }
    let mut list: Vec<String> = path_env.split(':').filter(|d| !d.is_empty()).map(String::from).collect();
    let mut extra = vec!["/opt/homebrew/bin".to_string(), "/usr/local/bin".to_string()];
    if let Some(h) = home.filter(|h| !h.is_empty()) {
        for d in [".local/bin", ".npm-global/bin", ".bun/bin", ".cargo/bin", ".volta/bin"] {
            extra.push(format!("{h}/{d}"));
        }
        let num = |v: &str| -> Vec<u64> { v.trim_start_matches('v').split('.').map(|n| n.parse().unwrap_or(0)).collect() };
        let mut versions: Vec<String> = list_dir(&format!("{h}/.nvm/versions/node")).into_iter().filter(|v| v.strip_prefix('v').is_some_and(|r| r.starts_with(|c: char| c.is_ascii_digit()))).collect();
        versions.sort_by(|a, b| {
            let (x, y) = (num(a), num(b));
            (0..3).map(|i| y.get(i).unwrap_or(&0).cmp(x.get(i).unwrap_or(&0))).find(|o| o.is_ne()).unwrap_or(std::cmp::Ordering::Equal)
        });
        for v in versions {
            extra.push(format!("{h}/.nvm/versions/node/{v}/bin"));
        }
    }
    for d in extra {
        if !list.contains(&d) {
            list.push(d);
        }
    }
    list.join(":")
}

fn default_path() -> String {
    let platform = super::hardware::platform_word();
    let raw = std::env::var("PATH").or_else(|_| std::env::var("Path")).unwrap_or_default();
    let home = std::env::var("HOME").ok();
    augment_path(&raw, platform, home.as_deref(), &|d| std::fs::read_dir(d).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect()).unwrap_or_default())
}

/// The tool's PATH: the folders it was found on first, then everything the app itself has.
fn merge_path(first: &str, second: &str) -> String {
    let mut out: Vec<&str> = first.split(':').filter(|d| !d.is_empty()).collect();
    for d in second.split(':').filter(|d| !d.is_empty()) {
        if !out.contains(&d) {
            out.push(d);
        }
    }
    out.join(":")
}

fn is_file(f: &str) -> bool {
    std::fs::metadata(f).map(|m| m.is_file()).unwrap_or(false)
}

fn start_process(bin: &str, args: &[String], scratch: &Path, extra_env: &[(&str, &str)], path_env: Option<&str>) -> Result<Child, AiError> {
    let platform = super::hardware::platform_word();
    let mut cmd;
    if platform == "win32" {
        let plan = windows_command(bin, args)?;
        cmd = Command::new(&plan.file);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            if plan.verbatim {
                for a in &plan.args {
                    cmd.raw_arg(a);
                }
            } else {
                cmd.args(&plan.args);
            }
            cmd.creation_flags(0x0800_0000); // no console window
        }
        #[cfg(not(windows))]
        cmd.args(&plan.args);
    } else {
        cmd = Command::new(bin);
        cmd.args(args);
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0); // its own group, so the whole tree can be ended
        }
        if let Some(p) = path_env {
            cmd.env("PATH", merge_path(p, &std::env::var("PATH").unwrap_or_default()));
        }
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.env("NO_COLOR", "1").current_dir(scratch).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.spawn().map_err(|e| AiError::new(if e.kind() == std::io::ErrorKind::NotFound { "nocli" } else { "bad" }, format!("could not be started: {e}")))
}

fn kill_tree(child: &mut Child) {
    let pid = child.id();
    if cfg!(windows) {
        let _ = Command::new("taskkill").args(["/pid", &pid.to_string(), "/T", "/F"]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    } else {
        let _ = Command::new("kill").args(["-9", "--", &format!("-{pid}")]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    }
    let _ = child.kill();
}

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Detected {
    pub id: String,
    pub name: String,
    pub found: bool,
    pub version: Option<String>,
    pub data_goes: String,
    pub install: String,
    pub login: String,
}

fn first_line_of_version(file: &str) -> Option<String> {
    let scratch = std::env::temp_dir();
    let mut child = start_process(file, &["--version".to_string()], &scratch, &[], None).ok()?;
    drop(child.stdin.take());
    let mut out = child.stdout.take()?;
    let reader = std::thread::spawn(move || {
        let mut s = String::new();
        let _ = out.by_ref().take(64 * 1024).read_to_string(&mut s);
        s
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(30)),
            _ => {
                kill_tree(&mut child);
                let _ = child.wait();
                break;
            }
        }
    }
    let text = reader.join().ok()?;
    text.lines().next().map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
}

/// Which of the known tools are installed. `path_env` None means this program's own search path.
pub fn detect_tools(path_env: Option<&str>) -> Vec<Detected> {
    let path = path_env.map(String::from).unwrap_or_else(default_path);
    let platform = super::hardware::platform_word();
    load_tools()
        .into_iter()
        .map(|t| {
            let file = resolve_binary(&t.binaries[0], &path, platform, &is_file);
            let version = file.as_deref().and_then(first_line_of_version);
            Detected { id: t.id, name: t.name, found: file.is_some(), version, data_goes: t.data_goes, install: t.install, login: t.login }
        })
        .collect()
}

// ---- reading the answer -----------------------------------------------------------------------------------------

fn parse_result(tool: &Tool, stdout: &str, output_file: Option<&Path>) -> (String, Option<Usage>) {
    match tool.build_args.as_str() {
        "codex" => {
            let text = output_file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default().trim().to_string();
            let mut usage = None;
            for ev in stdout.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
                let u = if ev["usage"].is_object() { &ev["usage"] } else { &ev["msg"]["usage"] };
                if let (Some(i), Some(o)) = (u["input_tokens"].as_u64(), u["output_tokens"].as_u64()) {
                    usage = Some(Usage { input: i, output: o, estimated: false });
                }
            }
            (text, usage)
        }
        "gemini" => {
            let json = match (stdout.find('{'), stdout.rfind('}')) {
                (Some(a), Some(b)) if b > a => serde_json::from_str::<Value>(&stdout[a..=b]).ok(),
                _ => None,
            };
            let Some(j) = json else { return (String::new(), None) };
            let (mut i, mut o, mut seen) = (0u64, 0u64, false);
            if let Some(models) = j["stats"]["models"].as_object() {
                for m in models.values() {
                    if let (Some(p), Some(c)) = (m["tokens"]["prompt"].as_u64(), m["tokens"]["candidates"].as_u64()) {
                        i += p;
                        o += c;
                        seen = true;
                    }
                }
            }
            (j["response"].as_str().unwrap_or("").trim().to_string(), seen.then_some(Usage { input: i, output: o, estimated: false }))
        }
        _ => (stdout.trim().to_string(), None),
    }
}

fn mentions_rate_limit(s: &str) -> bool {
    s.match_indices("rate").any(|(i, _)| {
        let rest = &s[i + 4..];
        rest.starts_with("limit") || rest.chars().next().is_some_and(|c| rest[c.len_utf8()..].starts_with("limit"))
    }) || ["429", "quota", "too many requests", "usage limit"].iter().any(|k| s.contains(k))
}

fn mentions_login(s: &str) -> bool {
    ["not logged in", "login", "log in", "signin", "sign in", "unauthorized", "unauthorised", "authenticat", "api key", "credential", "401"].iter().any(|k| s.contains(k))
}

fn failure(tool: &Tool, code: Option<i32>, stderr: &str, stdout: &str) -> AiError {
    let head: String = stdout.chars().take(2000).collect();
    let hay = format!("{stderr}\n{head}").to_lowercase();
    if mentions_login(&hay) {
        return AiError::new("auth", format!("{} is asking for a login. {}", tool.name, tool.login));
    }
    if mentions_rate_limit(&hay) {
        return AiError::new("rate", format!("{} says you reached its usage limit. Wait a little and try again.", tool.name));
    }
    let line = |s: &str| s.lines().map(str::trim).find(|l| !l.is_empty()).map(String::from);
    let first = line(stderr).or_else(|| line(stdout)).unwrap_or_else(|| format!("it stopped with code {}", code.map(|c| c.to_string()).unwrap_or_else(|| "?".into())));
    AiError::bad(format!("{} did not finish: {}", tool.name, first.chars().take(300).collect::<String>()))
}

pub struct Run<'a> {
    pub tool_id: &'a str,
    pub prompt: &'a str,
    pub cancel: &'a AtomicBool,
    pub path_env: Option<&'a str>,
    pub scratch_root: Option<&'a Path>,
    pub timeout: Duration,
    pub max_output: usize,
}

impl<'a> Run<'a> {
    pub fn new(tool_id: &'a str, prompt: &'a str, cancel: &'a AtomicBool) -> Self {
        Run { tool_id, prompt, cancel, path_env: None, scratch_root: None, timeout: Duration::from_secs(5 * 60), max_output: 2 * 1024 * 1024 }
    }
}

fn make_scratch(root: &Path) -> Result<PathBuf, AiError> {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let dir = root.join(format!("studydesk-cli-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    std::fs::create_dir_all(&dir).map_err(|_| AiError::bad("The tool could not be started: no temporary folder."))?;
    Ok(dir)
}

pub fn run_cli(r: &Run) -> Result<Reply, AiError> {
    let tools = load_tools();
    let tool = tools.iter().find(|t| t.id == r.tool_id).ok_or_else(|| AiError::bad("Unknown AI tool."))?;
    let path = r.path_env.map(String::from).unwrap_or_else(default_path);
    let platform = super::hardware::platform_word();
    let bin = resolve_binary(&tool.binaries[0], &path, platform, &is_file).ok_or_else(|| AiError::new("nocli", format!("{} was not found on this device. {}", tool.name, tool.install)))?;
    if r.cancel.load(Ordering::SeqCst) {
        return Err(AiError::new("cancelled", "Cancelled."));
    }
    let root = r.scratch_root.map(Path::to_path_buf).unwrap_or_else(std::env::temp_dir);
    let scratch = make_scratch(&root)?;
    let result = run_in(r, tool, &bin, &path, &scratch);
    let _ = std::fs::remove_dir_all(&scratch);
    result
}

fn run_in(r: &Run, tool: &Tool, bin: &str, path: &str, scratch: &Path) -> Result<Reply, AiError> {
    let inv = build_invocation(tool, scratch)?;
    let mut child = start_process(bin, &inv.args, scratch, &inv.env, Some(path)).map_err(|e| AiError::new(e.kind, format!("{} {}", tool.name, e.message)))?;

    // the prompt goes in through standard input; the program may exit before reading everything
    if let Some(mut stdin) = child.stdin.take() {
        let prompt = r.prompt.as_bytes().to_vec();
        std::thread::spawn(move || {
            let _ = stdin.write_all(&prompt);
        });
    }
    let flood = Arc::new(AtomicBool::new(false));
    let out = Arc::new(Mutex::new(Vec::<u8>::new()));
    let err = Arc::new(Mutex::new(Vec::<u8>::new()));
    let mut readers = Vec::new();
    if let Some(mut so) = child.stdout.take() {
        let (out, flood, max) = (out.clone(), flood.clone(), r.max_output);
        readers.push(std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = so.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut o = out.lock().unwrap_or_else(|e| e.into_inner());
                if o.len() + n > max {
                    flood.store(true, Ordering::SeqCst);
                    break;
                }
                o.extend_from_slice(&buf[..n]);
            }
        }));
    }
    if let Some(mut se) = child.stderr.take() {
        let err = err.clone();
        readers.push(std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            while let Ok(n) = se.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let mut e = err.lock().unwrap_or_else(|e| e.into_inner());
                if e.len() < 64 * 1024 {
                    e.extend_from_slice(&buf[..n]);
                }
            }
        }));
    }

    let deadline = Instant::now() + r.timeout;
    let mut why: Option<&str> = None;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break Some(st),
            Ok(None) => {}
            Err(_) => break None,
        }
        why = if r.cancel.load(Ordering::SeqCst) {
            Some("cancelled")
        } else if Instant::now() >= deadline {
            Some("timeout")
        } else if flood.load(Ordering::SeqCst) {
            Some("flood")
        } else {
            None
        };
        if why.is_some() {
            kill_tree(&mut child);
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(30));
    };
    if why.is_none() && flood.load(Ordering::SeqCst) {
        why = Some("flood");
    }
    for h in readers {
        let _ = h.join();
    }
    match why {
        Some("cancelled") => return Err(AiError::new("cancelled", "Cancelled.")),
        Some("timeout") => return Err(AiError::new("timeout", format!("{} took too long to answer, so it was stopped.", tool.name))),
        Some(_) => return Err(AiError::bad(format!("{} sent a reply that was too long, so it was stopped.", tool.name))),
        None => {}
    }
    let stdout = String::from_utf8_lossy(&out.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
    let stderr = String::from_utf8_lossy(&err.lock().unwrap_or_else(|e| e.into_inner())).into_owned();
    let Some(status) = status else { return Err(AiError::bad(format!("{} did not finish: it could not be watched.", tool.name))) };
    if !status.success() {
        return Err(failure(tool, status.code(), &stderr, &stdout));
    }
    let (text, usage) = parse_result(tool, &stdout, inv.output_file.as_deref());
    if text.is_empty() {
        return Err(AiError::bad("The AI sent an empty reply. Try again."));
    }
    let usage = usage.unwrap_or_else(|| Usage { input: estimate_tokens(r.prompt), output: estimate_tokens(&text), estimated: true });
    Ok(Reply { text, cut: false, usage })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(id: &str) -> Tool {
        load_tools().into_iter().find(|t| t.id == id).unwrap()
    }

    #[test]
    fn the_shipped_tool_list_has_the_three_tools() {
        let ids: Vec<String> = load_tools().into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["codex", "gemini", "goose"]);
    }

    #[test]
    fn each_tool_runs_read_only_and_never_puts_the_prompt_on_the_command_line() {
        let s = Path::new("/scratch");
        let codex = build_invocation(&tool("codex"), s).unwrap();
        assert!(codex.args.windows(2).any(|w| w == ["--sandbox", "read-only"]));
        assert_eq!(codex.args.last().unwrap(), "-");
        assert_eq!(codex.output_file.unwrap(), s.join("answer.txt"));
        let gemini = build_invocation(&tool("gemini"), s).unwrap();
        assert!(gemini.args.windows(2).any(|w| w == ["--approval-mode", "plan"]));
        let goose = build_invocation(&tool("goose"), s).unwrap();
        assert_eq!(goose.env, vec![("GOOSE_MODE", "chat")]);
        let mut bogus = tool("goose");
        bogus.build_args = "evil".into();
        assert!(build_invocation(&bogus, s).is_err());
    }

    #[test]
    fn binaries_are_found_by_platform_rules() {
        let have = |f: &str| f == "/opt/bin/codex" || f == "C:\\npm\\codex.cmd";
        assert_eq!(resolve_binary("codex", "/usr/bin::/opt/bin", "linux", &have).as_deref(), Some("/opt/bin/codex"));
        assert_eq!(resolve_binary("codex", "/usr/bin:/opt/bin/", "darwin", &have).as_deref(), Some("/opt/bin/codex"));
        assert_eq!(resolve_binary("codex", "C:\\Windows;\"C:\\npm\"", "win32", &have).as_deref(), Some("C:\\npm\\codex.cmd"));
        assert_eq!(resolve_binary("gemini", "/usr/bin:/opt/bin", "linux", &have), None);
        assert_eq!(resolve_binary("codex", "", "linux", &have), None);
    }

    #[test]
    fn a_cmd_shim_runs_through_cmd_exe_only_with_fixed_text() {
        let plain = windows_command("C:\\tools\\goose.exe", &strs(&["run", "-i", "-"])).unwrap();
        assert_eq!(plain, Plan { file: "C:\\tools\\goose.exe".into(), args: strs(&["run", "-i", "-"]), verbatim: false });
        let shim = windows_command("C:\\npm\\codex.cmd", &strs(&["exec", "--sandbox", "read-only", "-p", "two words"])).unwrap();
        assert_eq!(shim.file, "cmd.exe");
        assert!(shim.verbatim);
        assert_eq!(shim.args[..3], strs(&["/d", "/s", "/c"])[..]);
        assert_eq!(shim.args[3], "\"\"C:\\npm\\codex.cmd\" exec --sandbox read-only -p \"two words\"\"");
        assert!(windows_command("C:\\a%b\\x.cmd", &strs(&["x"])).is_err());
        assert!(windows_command("C:\\a\"b\\x.cmd", &strs(&["x"])).is_err());
        assert!(windows_command("C:\\x.cmd", &strs(&["a & calc"])).is_err());
        assert!(windows_command("C:\\x.cmd", &strs(&["$(evil)"])).is_err());
        // an .exe never goes through cmd.exe, so its arguments are not restricted
        assert!(windows_command("C:\\x.exe", &strs(&["a & calc"])).is_ok());
    }

    #[test]
    fn the_search_path_gains_the_usual_install_folders_after_the_real_one() {
        let nvm = |d: &str| if d == "/home/u/.nvm/versions/node" { strs(&["v18.2.0", "v20.11.1", "v9.0.0", "notes.txt"]) } else { vec![] };
        let p = augment_path("/usr/bin:/bin:/usr/local/bin", "darwin", Some("/home/u"), &nvm);
        let parts: Vec<&str> = p.split(':').collect();
        assert_eq!(&parts[..3], ["/usr/bin", "/bin", "/usr/local/bin"]);
        assert!(parts.contains(&"/opt/homebrew/bin") && parts.contains(&"/home/u/.cargo/bin"));
        assert_eq!(parts.iter().filter(|d| **d == "/usr/local/bin").count(), 1);
        let nodes: Vec<&&str> = parts.iter().filter(|d| d.contains(".nvm")).collect();
        assert_eq!(nodes, [&"/home/u/.nvm/versions/node/v20.11.1/bin", &"/home/u/.nvm/versions/node/v18.2.0/bin", &"/home/u/.nvm/versions/node/v9.0.0/bin"]);
        assert_eq!(augment_path("C:\\a;C:\\b", "win32", Some("C:\\u"), &nvm), "C:\\a;C:\\b");
        assert_eq!(merge_path("/found:/usr/bin", "/usr/bin:/bin"), "/found:/usr/bin:/bin");
    }

    #[test]
    fn answers_and_token_counts_are_read_from_each_tools_output() {
        let t = tempfile::tempdir().unwrap();
        let f = t.path().join("answer.txt");
        std::fs::write(&f, "  The answer  \n").unwrap();
        let events = "not json\n{\"type\":\"x\",\"usage\":{\"input_tokens\":10,\"output_tokens\":4}}\n{\"msg\":{\"usage\":{\"input_tokens\":20,\"output_tokens\":6}}}\n";
        let (text, usage) = parse_result(&tool("codex"), events, Some(&f));
        assert_eq!(text, "The answer");
        assert_eq!(usage, Some(Usage { input: 20, output: 6, estimated: false }));
        assert_eq!(parse_result(&tool("codex"), "", Some(&t.path().join("none.txt"))), (String::new(), None));

        let g = "Loaded.\n{\"response\":\" Hi \",\"stats\":{\"models\":{\"a\":{\"tokens\":{\"prompt\":5,\"candidates\":2}},\"b\":{\"tokens\":{\"prompt\":7,\"candidates\":1}}}}}\nbye";
        let (text, usage) = parse_result(&tool("gemini"), g, None);
        assert_eq!(text, "Hi");
        assert_eq!(usage, Some(Usage { input: 12, output: 3, estimated: false }));
        assert_eq!(parse_result(&tool("gemini"), "no json here", None), (String::new(), None));

        assert_eq!(parse_result(&tool("goose"), "  plain \n", None), ("plain".into(), None));
    }

    #[test]
    fn failures_are_sorted_into_login_limit_or_plain() {
        let t = tool("codex");
        assert_eq!(failure(&t, Some(1), "Error: Not logged in", "").kind, "auth");
        assert!(failure(&t, Some(1), "please sign in", "").message.contains("codex login"));
        assert_eq!(failure(&t, Some(1), "HTTP 401", "").kind, "auth");
        assert_eq!(failure(&t, Some(1), "You hit the rate limit", "").kind, "rate");
        assert_eq!(failure(&t, Some(1), "rate_limit exceeded", "").kind, "rate");
        assert_eq!(failure(&t, Some(1), "error 429", "").kind, "rate");
        assert_eq!(failure(&t, Some(1), "Quota exhausted", "").kind, "rate");
        let plain = failure(&t, Some(2), "\n  something broke\nmore", "");
        assert_eq!((plain.kind, plain.message.as_str()), ("bad", "OpenAI Codex CLI did not finish: something broke"));
        assert!(failure(&t, Some(7), "", "").message.ends_with("it stopped with code 7"));
        assert_eq!(failure(&t, Some(1), "", "stdout text").message, "OpenAI Codex CLI did not finish: stdout text");
        assert!(failure(&t, Some(1), &"x".repeat(900), "").message.len() < 340);
    }

    #[cfg(unix)]
    mod fake_tools {
        use super::*;
        use std::os::unix::fs::PermissionsExt;

        fn install(dir: &Path, name: &str, script: &str) {
            let f = dir.join(name);
            std::fs::write(&f, format!("#!/bin/sh\n{script}\n")).unwrap();
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap();
        }

        fn run(dir: &Path, id: &str, prompt: &str, cancel: &AtomicBool, timeout: Duration) -> Result<Reply, AiError> {
            let mut r = Run::new(id, prompt, cancel);
            let path = dir.to_string_lossy().into_owned();
            r.path_env = Some(&path);
            r.scratch_root = Some(dir);
            r.timeout = timeout;
            run_cli(&r)
        }

        fn quiet() -> AtomicBool {
            AtomicBool::new(false)
        }

        #[test]
        fn goose_gets_the_prompt_on_stdin_and_fixed_arguments() {
            let t = tempfile::tempdir().unwrap();
            install(t.path(), "goose", "echo \"args: $@ mode=$GOOSE_MODE\"; cat");
            let r = run(t.path(), "goose", "What is 2+2?", &quiet(), Duration::from_secs(10)).unwrap();
            assert!(r.text.starts_with("args: run -i - --no-session --no-profile --quiet mode=chat"), "{}", r.text);
            assert!(r.text.ends_with("What is 2+2?"));
            assert!(r.usage.estimated && !r.cut);
            // the scratch folder is gone afterwards
            let left: Vec<_> = std::fs::read_dir(t.path()).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("studydesk-cli-")).collect();
            assert!(left.is_empty());
        }

        #[test]
        fn codex_writes_its_answer_file_and_reports_real_usage() {
            let t = tempfile::tempdir().unwrap();
            install(t.path(), "codex", "cat > /dev/null; echo 'Four' > answer.txt; echo '{\"usage\":{\"input_tokens\":9,\"output_tokens\":2}}'");
            let r = run(t.path(), "codex", "2+2?", &quiet(), Duration::from_secs(10)).unwrap();
            assert_eq!(r.text, "Four");
            assert_eq!(r.usage, Usage { input: 9, output: 2, estimated: false });
        }

        #[test]
        fn a_missing_tool_is_nocli_with_install_help() {
            let t = tempfile::tempdir().unwrap();
            let e = run(t.path(), "gemini", "x", &quiet(), Duration::from_secs(5)).unwrap_err();
            assert_eq!(e.kind, "nocli");
            assert!(e.message.contains("npm install -g @google/gemini-cli"));
            assert_eq!(run(t.path(), "unknown", "x", &quiet(), Duration::from_secs(5)).unwrap_err().kind, "bad");
        }

        #[test]
        fn a_tool_that_asks_for_a_login_or_fails_is_reported() {
            let t = tempfile::tempdir().unwrap();
            install(t.path(), "gemini", "cat >/dev/null; echo 'Error: not logged in' >&2; exit 1");
            let e = run(t.path(), "gemini", "x", &quiet(), Duration::from_secs(10)).unwrap_err();
            assert_eq!(e.kind, "auth");
            install(t.path(), "goose", "cat >/dev/null; echo 'disk exploded' >&2; exit 4");
            let e = run(t.path(), "goose", "x", &quiet(), Duration::from_secs(10)).unwrap_err();
            assert_eq!((e.kind, e.message.as_str()), ("bad", "goose did not finish: disk exploded"));
            install(t.path(), "goose", "cat >/dev/null");
            assert!(run(t.path(), "goose", "x", &quiet(), Duration::from_secs(10)).unwrap_err().message.contains("empty reply"));
        }

        #[test]
        fn a_slow_tool_times_out_and_its_children_are_ended() {
            let t = tempfile::tempdir().unwrap();
            let marker = t.path().join("child-alive");
            install(t.path(), "goose", &format!("(sleep 1.5; echo alive > {}) &\nsleep 30", marker.display()));
            let started = Instant::now();
            let e = run(t.path(), "goose", "x", &quiet(), Duration::from_millis(500)).unwrap_err();
            assert_eq!(e.kind, "timeout");
            assert!(started.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(2000));
            assert!(!marker.exists(), "the helper the tool started was ended with it");
        }

        #[test]
        fn cancelling_stops_the_tool_quickly() {
            let t = tempfile::tempdir().unwrap();
            install(t.path(), "goose", "sleep 30");
            let cancel = Arc::new(AtomicBool::new(false));
            let c2 = cancel.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(300));
                c2.store(true, Ordering::SeqCst);
            });
            let started = Instant::now();
            let e = run(t.path(), "goose", "x", &cancel, Duration::from_secs(60)).unwrap_err();
            assert_eq!(e.kind, "cancelled");
            assert!(started.elapsed() < Duration::from_secs(3));
            assert_eq!(run(t.path(), "goose", "x", &AtomicBool::new(true), Duration::from_secs(5)).unwrap_err().kind, "cancelled");
        }

        #[test]
        fn a_tool_that_floods_its_output_is_stopped() {
            let t = tempfile::tempdir().unwrap();
            install(t.path(), "goose", "cat >/dev/null; yes aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa");
            let cancel = quiet();
            let mut r = Run::new("goose", "x", &cancel);
            let path = t.path().to_string_lossy().into_owned();
            r.path_env = Some(&path);
            r.scratch_root = Some(t.path());
            r.max_output = 100_000;
            r.timeout = Duration::from_secs(20);
            let e = run_cli(&r).unwrap_err();
            assert_eq!(e.kind, "bad");
            assert!(e.message.contains("too long"));
        }

        #[test]
        fn detection_reports_found_tools_with_their_version() {
            let t = tempfile::tempdir().unwrap();
            install(t.path(), "goose", "echo 'goose 1.2.3'; echo second");
            let path = t.path().to_string_lossy().into_owned();
            let d = detect_tools(Some(&path));
            let goose = d.iter().find(|x| x.id == "goose").unwrap();
            assert!(goose.found);
            assert_eq!(goose.version.as_deref(), Some("goose 1.2.3"));
            let codex = d.iter().find(|x| x.id == "codex").unwrap();
            assert!(!codex.found && codex.version.is_none());
            assert_eq!(codex.data_goes, "cloud");
            assert!(codex.install.starts_with("Install Node.js"));
        }
    }
}
