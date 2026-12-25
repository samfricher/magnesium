mod commands;
mod http;
mod pages;

use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use mg_core::agent::AgentEvent;
use mg_core::claude::ClaudeCode;
use mg_core::commands::Out;
use mg_core::{Manager, Store, files, visual};
use serde_json::{Value, json};

static LISTENING: Mutex<Vec<TcpStream>> = Mutex::new(Vec::new());

fn listening() -> MutexGuard<'static, Vec<TcpStream>> {
    LISTENING.lock().unwrap_or_else(|p| p.into_inner())
}

fn tell(said: &str) {
    let line = format!("data: {said}\n\n");
    listening().retain_mut(|page| page.write_all(line.as_bytes()).is_ok());
}

fn listen(mut page: TcpStream) -> io::Result<()> {
    let mut all = listening();
    page.set_nodelay(true)?;
    page.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\n\r\n:\n\n")?;
    all.push(page);
    Ok(())
}

fn answer(manager: &Manager, asked: &Value) {
    let id = &asked["id"];
    let cmd = asked["cmd"].as_str().unwrap_or_default();
    match commands::call(manager, cmd, &asked["args"]) {
        Ok(Out::Json(value)) => tell(&format!(r#"{{"id":{id},"value":{value}}}"#)),
        Ok(Out::Bytes(bytes)) => {
            tell(&json!({"id": id, "bytes": files::base64(&bytes)}).to_string());
        }
        Err(error) => tell(&json!({"id": id, "error": error}).to_string()),
    }
}

fn serve_page(
    mut stream: TcpStream,
    manager: &Manager,
    dist: &Path,
    frame: &str,
) -> io::Result<()> {
    let request = http::read(&stream)?;
    let here = stream.local_addr()?.to_string();
    let same_host = request.header("host") == Some(&here);
    let own_page = request.header("origin") == Some(&format!("http://{here}"));
    match (request.method.as_str(), request.path.as_str()) {
        _ if !same_host => http::respond(&mut stream, 403, &[], b""),
        ("GET", "/__headless/events") => listen(stream),
        ("GET", path) => match pages::find(dist, path, frame) {
            Some((headers, body)) => http::respond(&mut stream, 200, &headers, &body),
            None => http::respond(&mut stream, 404, &[], b""),
        },
        ("POST", "/__headless/ask") if own_page => {
            http::respond(&mut stream, 200, &[], b"")?;
            drop(stream);
            answer(manager, &serde_json::from_slice(&request.body)?);
            Ok(())
        }
        _ => http::respond(&mut stream, 403, &[], b""),
    }
}

fn serve_picture(mut stream: TcpStream, frame: &str) -> io::Result<()> {
    let request = http::read(&stream)?;
    let given = visual::serve(&request.path, frame);
    http::respond(&mut stream, given.status, &given.headers, &given.body)
}

fn flag(name: &str) -> Option<String> {
    std::env::args().skip_while(|arg| arg != name).nth(1)
}

fn main() -> io::Result<()> {
    let dist = flag("--dist")
        .map(PathBuf::from)
        .filter(|dist| dist.join("index.html").is_file())
        .expect("name the built pages with --dist <the folder that holds index.html>");
    let port = flag("--port").map_or(0, |port| port.parse().expect("--port takes a number"));
    let pages = TcpListener::bind(("127.0.0.1", port))?;
    let pictures = TcpListener::bind(("127.0.0.1", 0))?;
    let frame = format!("http://{}/", pictures.local_addr()?);

    mg_core::paths::warm_up();
    let hear = |event: AgentEvent| tell(&json!({"event": "agent", "payload": event}).to_string());
    let manager = Arc::new(Manager::new(
        Arc::new(Store::open()),
        Arc::new(ClaudeCode::default()),
        Arc::new(hear),
    ));

    println!("mg-headless http://{}/ frame {frame}", pages.local_addr()?);
    io::stdout().flush()?;
    std::thread::scope(|all| {
        all.spawn(|| manager.ask_models());
        all.spawn(|| {
            for stream in pictures.incoming().flatten() {
                all.spawn(|| serve_picture(stream, &frame));
            }
        });
        for stream in pages.incoming().flatten() {
            all.spawn(|| serve_page(stream, &manager, &dist, &frame));
        }
    });
    Ok(())
}
