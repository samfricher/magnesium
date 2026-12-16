mod commands;
mod http;
mod pages;
mod ws;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use mg_core::agent::AgentEvent;
use mg_core::claude::ClaudeCode;
use mg_core::commands::Out;
use mg_core::direct::DirectTutor;
use mg_core::{Manager, Store, drive, visual};
use serde_json::{Value, json};

use commands::Host;

const CONFIG: &str = include_str!("../../../src-tauri/tauri.conf.json");
const SELFTEST_LIMIT: Duration = Duration::from_secs(240);

struct Served {
    dist: PathBuf,
    origin: String,
    frame: String,
    policy: String,
}

static CLIENTS: Mutex<Vec<Arc<ws::Writer>>> = Mutex::new(Vec::new());
static HOST: OnceLock<Host> = OnceLock::new();

fn broadcast(event: &str, payload: Value) {
    let text = json!({ "event": event, "payload": payload }).to_string();
    let mut clients = CLIENTS.lock().unwrap_or_else(|p| p.into_inner());
    clients.retain(|client| client.text(&text).is_ok());
}

fn refuse(why: String) -> ! {
    eprintln!("mg-headless: {why}");
    std::process::exit(1)
}

fn main() {
    drive::mark_start();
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
    let address = |listener: &TcpListener| {
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        format!("127.0.0.1:{port}")
    };
    let origin = address(&app);
    let frame = format!("http://{}", address(&frames));
    let policy = pages::check(&dist)
        .and_then(|()| pages::policy(CONFIG, &origin, &frame))
        .unwrap_or_else(|why| refuse(why));
    let served = Arc::new(Served {
        dist,
        origin,
        frame,
        policy,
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

fn serve_app(mut stream: TcpStream, served: &Served) {
    let Ok(request) = http::read_request(&mut stream) else {
        return;
    };
    if request.path == "/__ipc" {
        return socket(stream, &request, served);
    }
    if request.path == "/__headless/firstframe/held.js"
        && let Some(host) = HOST.get()
    {
        host.hold_first_frame();
        let headers = [("Content-Type", "text/javascript; charset=utf-8".to_owned())];
        let _ = http::respond(&mut stream, 200, &headers, b"");
        return;
    }
    let found = pages::find(&served.dist, &request.path, &served.frame);
    let (status, (kind, body)) = match (request.method.as_str(), found) {
        ("GET" | "HEAD", Some(found)) => (200, found),
        ("GET" | "HEAD", None) => (404, ("text/plain", Vec::new())),
        _ => (405, ("text/plain", Vec::new())),
    };
    let mut headers = vec![("Content-Type", kind.to_owned())];
    if kind.starts_with("text/html") {
        headers.push(("Content-Security-Policy", served.policy.clone()));
    }
    let _ = http::respond(&mut stream, status, &headers, &body);
}

fn serve_frame(mut stream: TcpStream, served: &Served) {
    let Ok(request) = http::read_request(&mut stream) else {
        return;
    };
    let given = visual::serve(&request.path, &format!("{}/", served.frame));
    let _ = http::respond(&mut stream, given.status, &given.headers, &given.body);
}

fn own_page(origin: Option<&str>, served: &str) -> bool {
    origin == Some(format!("http://{served}").as_str())
}

fn socket(mut stream: TcpStream, request: &http::Request, served: &Served) {
    let Some(key) = request
        .header("sec-websocket-key")
        .filter(|_| own_page(request.header("origin"), &served.origin))
    else {
        let _ = http::respond(&mut stream, 403, &[], b"");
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
    let cmd = asked["cmd"].as_str().unwrap_or_default();
    let Some(host) = HOST.get() else {
        return;
    };
    let reply = catch_unwind(AssertUnwindSafe(|| {
        commands::call(host, cmd, &asked["args"])
    }))
    .unwrap_or_else(|_| Err(format!("the command {cmd} panicked")));
    let _ = match reply {
        Ok(Out::Json(value)) => writer.text(&format!(r#"{{"id":{id},"ok":true,"value":{value}}}"#)),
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
