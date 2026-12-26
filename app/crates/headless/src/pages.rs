use std::path::{Component, Path};

use mg_core::visual;
use serde_json::Value;

const CONFIG: &str = include_str!("../../../src-tauri/tauri.conf.json");
const SHIM: &str = include_str!("shim.js");
const HELD: &str = "firstframe://localhost/held.js";

pub type Found = (Vec<(&'static str, String)>, Vec<u8>);

fn policy(frame: &str) -> String {
    let config: Value = serde_json::from_str(CONFIG).expect("the window's config is JSON");
    config["app"]["security"]["csp"]
        .as_str()
        .expect("the window's config names a policy for its page")
        .replace(" firstframe:", "")
        .replace("visual:", frame)
        .replace(" ipc: http://ipc.localhost", "")
}

pub fn find(dist: &Path, path: &str, frame: &str) -> Option<Found> {
    let kind = |kind: &str| vec![("Content-Type", kind.to_owned())];
    let script = || kind("text/javascript; charset=utf-8");
    match path {
        "/" => {
            let shim = r#"<head><script src="/__headless/shim.js"></script>"#;
            let page = std::fs::read_to_string(dist.join("index.html")).ok()?;
            let page = page
                .replacen("<head>", shim, 1)
                .replace(HELD, "/__headless/held.js");
            let mut headers = kind("text/html; charset=utf-8");
            headers.push(("Content-Security-Policy", policy(frame)));
            return Some((headers, page.into()));
        }
        "/__headless/shim.js" => return Some((script(), SHIM.into())),
        "/__headless/held.js" => return Some((script(), Vec::new())),
        _ => {}
    }
    let path = Path::new(path.trim_start_matches('/'));
    if !path
        .components()
        .all(|part| matches!(part, Component::Normal(_)))
    {
        return None;
    }
    let file = dist.join(path);
    match path.extension()?.to_str()? {
        "js" | "mjs" => {
            let text = std::fs::read_to_string(file).ok()?;
            Some((script(), text.replace(visual::WINDOW, frame).into()))
        }
        "css" => Some((kind("text/css; charset=utf-8"), std::fs::read(file).ok()?)),
        "woff2" => Some((kind("font/woff2"), std::fs::read(file).ok()?)),
        _ => None,
    }
}
