mod commands;
mod harness;
mod http;
mod ws;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use mg_core::agent::AgentEvent;
use mg_core::claude::ClaudeCode;
use mg_core::direct::DirectTutor;
use mg_core::{Manager, Store};
use serde_json::{Value, json};

use commands::{Host, Out};

const FRAME_PAGE: &str = include_str!("../../../src-tauri/visual/frame.html");
const FRAME_SCRIPT: &str = include_str!("../../../src-tauri/visual/frame.js");
const SHIM: &str = include_str!("shim.js");
const SELFTEST_LIMIT: Duration = Duration::from_secs(240);

struct Served {
    dist: PathBuf,
    origin: String,
    frame: String,
}

static CLIENTS: Mutex<Vec<Arc<ws::Writer>>> = Mutex::new(Vec::new());
static HOST: OnceLock<Host> = OnceLock::new();

fn broadcast(event: &str, payload: Value) {
    let text = json!({ "event": event, "payload": payload }).to_string();
    let mut clients = CLIENTS.lock().unwrap_or_else(|p| p.into_inner());
    clients.retain(|client| client.text(&text).is_ok());
}

fn main() {
    harness::mark_start();
    let mut dist = None;
    let mut port = 0u16;
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--dist" => dist = args.next().map(PathBuf::from),
            "--port" => port = args.next().and_then(|p| p.parse().ok()).unwrap_or(0),
            other => {
                eprintln!("mg-headless: unknown argument {other}");
                std::process::exit(64);
            }
        }
    }
    let Some(dist) = dist.filter(|d| d.join("index.html").is_file()) else {
        eprintln!("mg-headless: name the built pages with --dist <dir holding index.html>");
        std::process::exit(64);
    };

    let app = TcpListener::bind(("127.0.0.1", port)).expect("the pages' port could not be opened");
    let frames =
        TcpListener::bind(("127.0.0.1", 0)).expect("the pictures' port could not be opened");
    let served = Arc::new(Served {
        dist,
        origin: format!(
            "127.0.0.1:{}",
            app.local_addr().map(|a| a.port()).unwrap_or(0)
        ),
        frame: format!(
            "http://127.0.0.1:{}",
            frames.local_addr().map(|a| a.port()).unwrap_or(0)
        ),
    });

    mg_core::paths::warm_up();
    let store = Arc::new(Store::open());
    let manager = Manager::new(
        Arc::clone(&store),
        Arc::new(ClaudeCode::new()),
        Arc::new(move |event: AgentEvent| {
            broadcast("agent", serde_json::to_value(event).unwrap_or(Value::Null));
        }),
    )
    .with_direct(Arc::new(DirectTutor::new()));
    if HOST.set(Host::new(manager)).is_err() {
        unreachable!();
    }
    std::thread::spawn(|| {
        if let Some(host) = HOST.get() {
            host.manager.ask_models();
        }
    });
    if let Some(path) = std::env::var_os(commands::SELFTEST_ENV).filter(|p| !p.is_empty()) {
        std::thread::spawn(move || {
            std::thread::sleep(SELFTEST_LIMIT);
            let _ = std::fs::write(&path, r#"{"ok":false,"error":"the page never reported"}"#);
            if let Some(host) = HOST.get() {
                host.exit(1);
            }
        });
    }

    let frame_served = Arc::clone(&served);
    std::thread::spawn(move || {
        for stream in frames.incoming().flatten() {
            let served = Arc::clone(&frame_served);
            std::thread::spawn(move || serve_frame(stream, &served));
        }
    });

    println!(
        "mg-headless http://{}/ frame {}/",
        served.origin, served.frame
    );
    let _ = std::io::stdout().flush();
    for stream in app.incoming().flatten() {
        let served = Arc::clone(&served);
        std::thread::spawn(move || serve_app(stream, &served));
    }
}

fn page_policy(served: &Served) -> String {
    format!(
        "default-src 'self'; script-src 'self'; worker-src 'self' blob:; frame-src {frame}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; connect-src 'self' ws://{origin}",
        frame = served.frame,
        origin = served.origin,
    )
}

fn serve_app(mut stream: TcpStream, served: &Served) {
    let Ok(request) = http::read_request(&mut stream) else {
        return;
    };
    if request.path == "/__ipc" {
        return socket(stream, &request, served);
    }
    if request.method != "GET" && request.method != "HEAD" {
        let _ = http::respond(&mut stream, 405, "text/plain", &[], b"");
        return;
    }
    let path = request.path.as_str();
    if path == "/__headless/shim.js" {
        let body = SHIM.replace("__FRAME__", &format!("{}/", served.frame));
        let _ = http::respond(
            &mut stream,
            200,
            "text/javascript; charset=utf-8",
            &[],
            body.as_bytes(),
        );
        return;
    }
    if path == "/__headless/firstframe/held.js" {
        if let Some(host) = HOST.get() {
            host.hold_first_frame();
        }
        let _ = http::respond(&mut stream, 200, "text/javascript; charset=utf-8", &[], b"");
        return;
    }
    if path == "/" || path == "/index.html" {
        let Ok(page) = std::fs::read_to_string(served.dist.join("index.html")) else {
            let _ = http::respond(&mut stream, 404, "text/plain", &[], b"");
            return;
        };
        let page = page
            .replacen(
                "<head>",
                "<head>\n    <script src=\"/__headless/shim.js\"></script>",
                1,
            )
            .replace("firstframe://localhost/", "/__headless/firstframe/");
        let policy = page_policy(served);
        let _ = http::respond(
            &mut stream,
            200,
            "text/html; charset=utf-8",
            &[("Content-Security-Policy", policy)],
            page.as_bytes(),
        );
        return;
    }
    match http::inside(&served.dist, path).filter(|file| file.is_file()) {
        Some(file) => match std::fs::read(&file) {
            Ok(body) => {
                let _ = http::respond(&mut stream, 200, http::kind_of(&file), &[], &body);
            }
            Err(_) => {
                let _ = http::respond(&mut stream, 404, "text/plain", &[], b"");
            }
        },
        None => {
            let _ = http::respond(&mut stream, 404, "text/plain", &[], b"");
        }
    }
}

fn serve_frame(mut stream: TcpStream, served: &Served) {
    let Ok(request) = http::read_request(&mut stream) else {
        return;
    };
    let policy = format!(
        "default-src 'none'; script-src {frame}/frame.js; worker-src blob:; base-uri 'none'; form-action 'none'; sandbox allow-scripts",
        frame = served.frame
    );
    let headers = [
        ("Content-Security-Policy", policy),
        ("Referrer-Policy", "no-referrer".to_owned()),
    ];
    match request.path.as_str() {
        "/" => {
            let page = FRAME_PAGE.replace("visual://localhost/frame.js", "/frame.js");
            let _ = http::respond(
                &mut stream,
                200,
                "text/html; charset=utf-8",
                &headers,
                page.as_bytes(),
            );
        }
        "/frame.js" => {
            let script = std::env::var_os("MAGNESIUM_APP_VISUAL_FRAME")
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_else(|| FRAME_SCRIPT.to_owned());
            let _ = http::respond(
                &mut stream,
                200,
                "text/javascript; charset=utf-8",
                &headers,
                script.as_bytes(),
            );
        }
        _ => {
            let _ = http::respond(&mut stream, 404, "text/plain; charset=utf-8", &headers, b"");
        }
    }
}

fn own_page(origin: Option<&str>, served: &str) -> bool {
    origin == Some(format!("http://{served}").as_str())
}

fn socket(mut stream: TcpStream, request: &http::Request, served: &Served) {
    let Some(key) = request
        .header("sec-websocket-key")
        .filter(|_| own_page(request.header("origin"), &served.origin))
    else {
        let _ = http::respond(&mut stream, 403, "text/plain", &[], b"");
        return;
    };
    let answer = format!(
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {}\r\n\r\n",
        ws::accept_key(key)
    );
    if stream.write_all(answer.as_bytes()).is_err() {
        return;
    }
    let _ = stream.set_nodelay(true);
    let Ok(out) = stream.try_clone() else {
        return;
    };
    let writer = Arc::new(ws::Writer::new(out));
    CLIENTS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .push(Arc::clone(&writer));
    while let Ok(Some(message)) = ws::read(&mut stream, &writer) {
        let ws::Message::Text(text) = message else {
            continue;
        };
        let Ok(asked) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let writer = Arc::clone(&writer);
        std::thread::spawn(move || answer_one(&writer, asked));
    }
    CLIENTS
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .retain(|client| !Arc::ptr_eq(client, &writer));
}

fn answer_one(writer: &ws::Writer, asked: Value) {
    let id = asked["id"].as_u64().unwrap_or(0);
    let cmd = asked["cmd"].as_str().unwrap_or_default().to_owned();
    let args = asked.get("args").cloned().unwrap_or(Value::Null);
    let Some(host) = HOST.get() else {
        return;
    };
    let reply = catch_unwind(AssertUnwindSafe(|| commands::call(host, &cmd, &args)))
        .unwrap_or_else(|_| Err(format!("the command {cmd} panicked")));
    let _ = match reply {
        Ok(Out::Json(value)) => {
            writer.text(&json!({ "id": id, "ok": true, "value": value }).to_string())
        }
        Ok(Out::Bytes(bytes)) => {
            let mut framed = (id as u32).to_be_bytes().to_vec();
            framed.extend_from_slice(&bytes);
            writer.binary(&framed)
        }
        Err(error) => writer.text(&json!({ "id": id, "ok": false, "error": error }).to_string()),
    };
}

#[cfg(test)]
mod tests {
    use super::own_page;

    #[test]
    fn only_the_hosts_own_page_may_open_the_socket() {
        assert!(own_page(Some("http://127.0.0.1:5000"), "127.0.0.1:5000"));
        assert!(!own_page(Some("http://127.0.0.1:5001"), "127.0.0.1:5000"));
        assert!(!own_page(Some("http://localhost:5000"), "127.0.0.1:5000"));
        assert!(!own_page(Some("null"), "127.0.0.1:5000"));
        assert!(!own_page(None, "127.0.0.1:5000"));
    }
}
