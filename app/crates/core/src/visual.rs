pub const WINDOW: &str = "visual://localhost/";

const PAGE: &str = include_str!("../../../src-tauri/visual/frame.html");
const SCRIPT: &str = include_str!("../../../src-tauri/visual/frame.js");

pub struct Served {
    pub status: u16,
    pub headers: [(&'static str, String); 4],
    pub body: Vec<u8>,
}

pub fn serve(path: &str, base: &str) -> Served {
    let (status, kind, body) = match path {
        "/" => (200, "text/html", PAGE.replace(WINDOW, base)),
        "/frame.js" => (200, "text/javascript", SCRIPT.to_owned()),
        _ => (404, "text/plain", String::new()),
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
        body: body.into_bytes(),
    }
}
