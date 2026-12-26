use tauri::http::{Request, Response};

pub fn serve(request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let given = mg_core::visual::serve(request.uri().path(), mg_core::visual::WINDOW);
    let mut response = Response::builder().status(given.status);
    for (name, value) in given.headers {
        response = response.header(name, value);
    }
    response.body(given.body).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drawing_reaches_nothing_outside_its_frame() {
        for uri in ["visual://localhost/", "visual://localhost/frame.js"] {
            let given = serve(&Request::builder().uri(uri).body(Vec::new()).unwrap());
            let policy = given.headers()["Content-Security-Policy"].to_str().unwrap();
            assert!(policy.starts_with("default-src 'none';"));
            assert!(policy.ends_with("sandbox allow-scripts"));
            for opened in ["unsafe", "connect-src", "allow-same-origin", "*", "data:"] {
                assert!(!policy.contains(opened), "{opened}");
            }
        }
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let page = config["app"]["security"]["csp"].as_str().unwrap();
        assert!(page.contains("; script-src 'self' firstframe:;"));
        assert!(page.contains("; frame-src visual:;"));
    }
}
