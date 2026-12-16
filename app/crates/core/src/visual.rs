use std::borrow::Cow;

pub const WINDOW: &str = "visual://localhost/";

const PAGE: &str = include_str!("../../../src-tauri/visual/frame.html");
const SCRIPT: &str = include_str!("../../../src-tauri/visual/frame.js");

pub struct Served {
    pub status: u16,
    pub headers: [(&'static str, String); 4],
    pub body: Vec<u8>,
}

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

pub fn serve(path: &str, base: &str) -> Served {
    let (status, kind, body) = match path {
        "/" => (200, "text/html", PAGE.replace(WINDOW, base).into()),
        "/frame.js" => (200, "text/javascript", script()),
        _ => (404, "text/plain", Cow::Borrowed("")),
    };
    let policy = format!(
        "default-src 'none'; script-src {base}frame.js; worker-src blob:; base-uri 'none'; form-action 'none'; sandbox allow-scripts"
    );
    Served {
        status,
        headers: [
            ("Content-Type", format!("{kind}; charset=utf-8")),
            ("Content-Security-Policy", policy),
            ("X-Content-Type-Options", "nosniff".into()),
            ("Referrer-Policy", "no-referrer".into()),
        ],
        body: body.into_owned().into_bytes(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_is_served_the_page_as_it_is_written() {
        assert_eq!(serve("/", WINDOW).body, PAGE.as_bytes());
    }

    #[test]
    fn another_host_gives_the_frame_its_own_address_in_the_page_and_the_policy() {
        let given = serve("/", "http://127.0.0.1:5000/");
        let page = String::from_utf8(given.body).unwrap();
        for text in [&page, &given.headers[1].1] {
            assert!(text.contains("http://127.0.0.1:5000/frame.js"), "{text}");
            assert!(!text.contains("visual:"), "{text}");
        }
    }
}
