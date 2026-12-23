//! Makes the one file every program shows, `app/index.html`, out of Trunk's build in `dist/`.
//! The programs open the page from disk (`file://`), where a page may not fetch its WebAssembly, so the program code
//! travels inside the page as base64. Keeping the same file at the same place also keeps each user's saved planner.
//!
//!   trunk build --release && cargo run --release --bin bundle

use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// Where the AI Tutor may connect with the user's own key. Nothing else leaves the page.
const AI_HOSTS: &str = "https://api.anthropic.com https://api.openai.com https://generativelanguage.googleapis.com";

fn page(js: &str, css: &str, wasm: &[u8]) -> Result<String, String> {
    let js = js.replace("\r\n", "\n");
    if !js.contains("function __wbg_init(") {
        return Err("the generated script has no __wbg_init: wasm-bindgen changed its output".into());
    }
    if js.to_lowercase().contains("</script") || css.to_lowercase().contains("</style") {
        return Err("the build holds a closing tag that would cut the page in two".into());
    }
    let script = format!(
        "\n{js}\nconst b64 = atob(\"{}\");\nconst bytes = new Uint8Array(b64.length);\nfor (let i = 0; i < b64.length; i++) bytes[i] = b64.charCodeAt(i);\n__wbg_init({{ module_or_path: bytes }});\n",
        STANDARD.encode(wasm)
    );
    let hash = STANDARD.encode(Sha256::digest(script.as_bytes()));
    let csp = format!(
        "default-src 'none'; script-src 'sha256-{hash}' 'wasm-unsafe-eval'; style-src 'unsafe-inline'; img-src data: blob:; media-src blob:; connect-src {AI_HOSTS}; frame-src 'none'; object-src 'none'; base-uri 'none'; form-action 'none'"
    );
    Ok(format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width,initial-scale=1,viewport-fit=cover\">\n<meta http-equiv=\"Content-Security-Policy\" content=\"{csp}\">\n<title>Study Desk</title>\n<link rel=\"icon\" href=\"data:,\">\n<style>\n{css}</style>\n</head>\n<body>\n<script type=\"module\">{script}</script>\n</body>\n</html>\n"
    ))
}

/// The one file in `dist` with this ending.
fn only(dist: &Path, ending: &str) -> Result<PathBuf, String> {
    let mut found = std::fs::read_dir(dist)
        .map_err(|e| format!("{}: {e} (run `trunk build --release` first)", dist.display()))?
        .filter_map(|f| f.ok().map(|f| f.path()))
        .filter(|p| p.to_string_lossy().ends_with(ending));
    match (found.next(), found.next()) {
        (Some(p), None) => Ok(p),
        _ => Err(format!("expected exactly one {ending} file in {}", dist.display())),
    }
}

fn run() -> Result<(), String> {
    let ui = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dist = ui.join("dist");
    let read = |ending: &str| only(&dist, ending).and_then(|p| std::fs::read(&p).map_err(|e| format!("{}: {e}", p.display())));
    let text = |ending: &str| read(ending).and_then(|b| String::from_utf8(b).map_err(|e| e.to_string()));
    let html = page(&text(".js")?, &text(".css")?, &read(".wasm")?)?;
    let out = ui.join("../app/index.html");
    std::fs::write(&out, &html).map_err(|e| format!("{}: {e}", out.display()))?;
    println!("wrote app/index.html ({} bytes)", html.len());
    Ok(())
}

fn main() -> std::process::ExitCode {
    match run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_allows_only_its_own_script() {
        let html = page("async function __wbg_init(x) {}\r\n", "body{}", &[0, 1, 2]).unwrap();
        let script = html.split("<script type=\"module\">").nth(1).unwrap().split("</script>").next().unwrap();
        assert!(html.contains(&format!("'sha256-{}'", STANDARD.encode(Sha256::digest(script.as_bytes())))));
        assert!(!script.contains('\r') && script.contains("atob(\"AAEC\")"));
        assert!(!html.contains("script-src 'unsafe-inline'"));
    }

    #[test]
    fn a_build_that_would_break_the_page_is_refused() {
        assert!(page("function other() {}", "", &[]).is_err());
        assert!(page("async function __wbg_init(x) {} // </SCRIPT>", "", &[]).is_err());
        assert!(page("async function __wbg_init(x) {}", "a::after{content:'</style>'}", &[]).is_err());
    }
}
