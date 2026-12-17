use std::path::{Path, PathBuf};

use mg_core::visual;
use serde_json::Value;

use crate::http;

const SHIM: &str = include_str!("shim.js");
const HELD: &str = "firstframe://localhost/";

pub fn policy(config: &str, origin: &str, frame: &str) -> Result<String, String> {
    let config: Value = serde_json::from_str(config).map_err(|error| error.to_string())?;
    let real = config["app"]["security"]["csp"]
        .as_str()
        .ok_or("the window's config names no policy for its page")?;
    let socket = format!("ws://{origin}");
    let swaps = [
        ("firstframe:", None),
        ("visual:", Some(frame)),
        ("ipc:", Some(socket.as_str())),
        ("http://ipc.localhost", None),
    ];
    let mut unseen = swaps.map(|(name, _)| name).to_vec();
    let mut parts = Vec::new();
    for part in real.split(';') {
        let mut words = part.split_whitespace();
        let mut kept = Vec::from_iter(words.next());
        for word in words {
            if let Some((name, swap)) = swaps.iter().find(|(name, _)| *name == word) {
                unseen.retain(|left| left != name);
                kept.extend(swap);
            } else if word.starts_with('\'') || matches!(word, "data:" | "blob:") {
                kept.push(word);
            } else {
                return Err(format!(
                    "the window's policy allows {word}, which this host has no stand-in for"
                ));
            }
        }
        parts.push(kept.join(" "));
    }
    if unseen.is_empty() {
        Ok(parts.join("; "))
    } else {
        Err(format!(
            "the window's policy no longer names {}",
            unseen.join(", ")
        ))
    }
}

fn is_script(file: &Path) -> bool {
    file.extension().is_some_and(|kind| kind == "js")
}

fn scripts_naming_the_frame(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            found.extend(scripts_naming_the_frame(&path)?);
        } else if is_script(&path) && std::fs::read_to_string(&path)?.contains(visual::WINDOW) {
            found.push(path);
        }
    }
    Ok(found)
}

pub fn check(dist: &Path) -> Result<(), String> {
    let page =
        std::fs::read_to_string(dist.join("index.html")).map_err(|error| error.to_string())?;
    if !page.contains(HELD) {
        return Err(format!("the built page no longer names {HELD}"));
    }
    let scripts = scripts_naming_the_frame(dist).map_err(|error| error.to_string())?;
    if scripts.len() != 1 {
        return Err(format!(
            "{} must be named in exactly one built script, and it is in {}: {scripts:?}",
            visual::WINDOW,
            scripts.len()
        ));
    }
    Ok(())
}

pub fn find(dist: &Path, path: &str, frame: &str) -> Option<(&'static str, Vec<u8>)> {
    if path == "/__headless/shim.js" {
        return Some((http::kind_of(Path::new(path)), SHIM.into()));
    }
    let file = http::inside(dist, if path == "/" { "index.html" } else { path })?;
    let mut body = std::fs::read(&file).ok()?;
    if file == dist.join("index.html") {
        body = String::from_utf8(body)
            .ok()?
            .replacen(
                "<head>",
                "<head>\n    <script src=\"/__headless/shim.js\"></script>",
                1,
            )
            .replace(HELD, "/__headless/firstframe/")
            .into();
    } else if is_script(&file) {
        body = String::from_utf8(body)
            .ok()?
            .replace(visual::WINDOW, &format!("{frame}/"))
            .into();
    }
    Some((http::kind_of(&file), body))
}

#[cfg(test)]
mod tests {
    use super::policy;

    const CONFIG: &str = include_str!("../../../src-tauri/tauri.conf.json");
    const ORIGIN: &str = "127.0.0.1:5000";
    const FRAME: &str = "http://127.0.0.1:5001";

    #[test]
    fn the_page_has_the_windows_policy_with_this_hosts_addresses() {
        assert_eq!(
            policy(CONFIG, ORIGIN, FRAME).unwrap(),
            "default-src 'self'; script-src 'self'; worker-src 'self' blob:; frame-src http://127.0.0.1:5001; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' ws://127.0.0.1:5000"
        );
    }

    #[test]
    fn a_policy_this_host_cannot_stand_in_for_is_refused() {
        let more = CONFIG.replace("frame-src visual:", "frame-src visual: other:");
        let error = policy(&more, ORIGIN, FRAME).unwrap_err();
        assert!(error.contains("allows other:"), "{error}");
        let less = CONFIG.replace("script-src 'self' firstframe:", "script-src 'self'");
        let error = policy(&less, ORIGIN, FRAME).unwrap_err();
        assert!(error.contains("no longer names firstframe:"), "{error}");
    }
}
