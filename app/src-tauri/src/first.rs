use std::sync::Mutex;
use std::time::Duration;

use tauri::http::Response;
use tauri::UriSchemeResponder;

use crate::harness;

pub const SCHEME: &str = "firstframe";
const AT_MOST: Duration = Duration::from_millis(500);

static HELD: Mutex<Vec<UriSchemeResponder>> = Mutex::new(Vec::new());

pub fn hold(responder: UriSchemeResponder) {
    HELD.lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(responder);
    std::thread::spawn(|| {
        std::thread::sleep(AT_MOST);
        release("first frame let go after waiting");
    });
}

fn release(why: &str) {
    let held = std::mem::take(&mut *HELD.lock().unwrap_or_else(|poisoned| poisoned.into_inner()));
    if held.is_empty() {
        return;
    }
    harness::note(why);
    for responder in held {
        let empty = Response::builder()
            .header("Content-Type", "text/javascript")
            .header("Access-Control-Allow-Origin", "*")
            .body(Vec::new())
            .unwrap_or_default();
        responder.respond(empty);
    }
}

#[tauri::command]
pub fn first_frame() {
    release("first frame let go by the page");
}

#[cfg(test)]
mod tests {
    #[test]
    fn releasing_with_nothing_held_does_nothing() {
        super::release("nothing held");
        assert!(super::HELD.lock().unwrap().is_empty());
    }
}
