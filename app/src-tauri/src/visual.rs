use std::borrow::Cow;

use tauri::http::{Request, Response, StatusCode};

pub const SCHEME: &str = "visual";

const PAGE: &str = include_str!("../../src/visual/frame.html");
const SCRIPT: &str = include_str!("../../src/visual/frame.js");
const POLICY: &str = "default-src 'none'; script-src visual://localhost/frame.js; worker-src blob:; base-uri 'none'; form-action 'none'; sandbox allow-scripts";

#[cfg(debug_assertions)]
fn script() -> Cow<'static, str> {
    std::env::var_os("MAGNESIUM_APP_VISUAL_FRAME")
        .and_then(|path| std::fs::read_to_string(path).ok())
        .map_or(Cow::Borrowed(SCRIPT), Cow::Owned)
}

#[cfg(not(debug_assertions))]
fn script() -> Cow<'static, str> {
    Cow::Borrowed(SCRIPT)
}

pub fn serve(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let (status, kind, body) = match request.uri().path() {
        "/" => (StatusCode::OK, "text/html", Cow::Borrowed(PAGE)),
        "/frame.js" => (StatusCode::OK, "text/javascript", script()),
        _ => (StatusCode::NOT_FOUND, "text/plain", Cow::Borrowed("")),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", format!("{kind}; charset=utf-8"))
        .header("Content-Security-Policy", POLICY)
        .header("X-Content-Type-Options", "nosniff")
        .header("Referrer-Policy", "no-referrer")
        .body(body.into_owned().into_bytes())
        .unwrap_or_default()
}

#[cfg(target_os = "macos")]
pub fn close_message_channel(window: &tauri::WebviewWindow) {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSString;

    let _ = window.with_webview(|webview| {
        let view: &AnyObject = unsafe { &*(webview.inner() as *const AnyObject) };
        let config: *mut AnyObject = unsafe { msg_send![view, configuration] };
        let Some(config) = (unsafe { config.as_ref() }) else {
            return;
        };
        let content: *mut AnyObject = unsafe { msg_send![config, userContentController] };
        let Some(content) = (unsafe { content.as_ref() }) else {
            return;
        };
        let name = NSString::from_str("ipc");
        let _: () = unsafe { msg_send![content, removeScriptMessageHandlerForName: &*name] };
    });
}

#[cfg(not(target_os = "macos"))]
pub fn close_message_channel(_window: &tauri::WebviewWindow) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn asked(uri: &str) -> Response<Vec<u8>> {
        serve(&Request::builder().uri(uri).body(Vec::new()).unwrap())
    }

    #[test]
    fn the_frame_is_served_with_a_policy_that_reaches_nothing() {
        for uri in ["visual://localhost/", "visual://localhost/frame.js"] {
            let given = asked(uri);
            assert_eq!(given.status(), StatusCode::OK);
            let policy = given.headers()["Content-Security-Policy"].to_str().unwrap();
            assert!(policy.starts_with("default-src 'none';"));
            assert!(policy.ends_with("sandbox allow-scripts"));
            for opened in ["unsafe", "connect-src", "allow-same-origin", "*", "data:"] {
                assert!(!policy.contains(opened), "{opened}");
            }
        }
        assert_eq!(
            asked("visual://localhost/kit.js").status(),
            StatusCode::NOT_FOUND
        );
    }

    #[test]
    fn the_page_may_frame_only_the_visual_scheme_and_runs_no_inline_script() {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let policy = config["app"]["security"]["csp"].as_str().unwrap();
        let named = |name: &str| {
            policy
                .split(';')
                .map(str::trim)
                .find(|part| part.starts_with(name))
                .unwrap()
                .to_owned()
        };
        assert_eq!(named("frame-src "), "frame-src visual:");
        assert_eq!(named("script-src "), "script-src 'self' firstframe:");
    }
}
