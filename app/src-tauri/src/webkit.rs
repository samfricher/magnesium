use tauri::WebviewWindow;

#[cfg(target_os = "macos")]
pub use mac::*;

#[cfg(target_os = "linux")]
pub fn prepare(window: &WebviewWindow) {
    use webkit2gtk::{UserContentManagerExt as _, WebViewExt as _};

    let _ = window.with_webview(|webview| {
        if let Some(content) = webview.inner().user_content_manager() {
            content.unregister_script_message_handler("ipc");
        }
    });
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn prepare(_window: &WebviewWindow) {}

#[cfg(not(target_os = "macos"))]
#[tauri::command]
pub fn visual_memory() {}

#[cfg(target_os = "macos")]
mod mac {
    use std::sync::mpsc;

    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, sel};
    use objc2_app_kit::{NSView, NSWindow};
    use objc2_foundation::{ns_string, NSArray, NSString};

    use super::WebviewWindow;

    pub fn on_view(
        window: &WebviewWindow,
        work: impl FnOnce(&NSView, &NSWindow) + Send + 'static,
    ) -> Result<(), String> {
        window
            .with_webview(move |webview| {
                let view = unsafe { &*(webview.inner() as *const NSView) };
                let window = unsafe { &*(webview.ns_window() as *const NSWindow) };
                work(view, window);
            })
            .map_err(|error| error.to_string())
    }

    pub fn ask_view<T: Send + 'static>(
        window: &WebviewWindow,
        work: impl FnOnce(&NSView) -> T + Send + 'static,
    ) -> Option<T> {
        let (tell, told) = mpsc::channel();
        on_view(window, move |view, _| {
            let _ = tell.send(work(view));
        })
        .ok()?;
        told.recv().ok()
    }

    pub fn draw_unseen(view: &NSView, on: bool) {
        if view
            .class()
            .responds_to(sel!(_setWindowOcclusionDetectionEnabled:))
        {
            let _: () = unsafe { msg_send![view, _setWindowOcclusionDetectionEnabled: !on] };
        }
    }

    fn draw_at_full_rate(preferences: &AnyObject) {
        let class = preferences.class();
        if !class.metaclass().responds_to(sel!(_features))
            || !class.responds_to(sel!(_setEnabled:forFeature:))
        {
            return;
        }
        let features: Retained<NSArray<AnyObject>> = unsafe { msg_send![class, _features] };
        for feature in features {
            if !feature.class().responds_to(sel!(key)) {
                return;
            }
            let key: Retained<NSString> = unsafe { msg_send![&feature, key] };
            if key.to_string() == "PreferPageRenderingUpdatesNear60FPSEnabled" {
                let _: () =
                    unsafe { msg_send![preferences, _setEnabled: false, forFeature: &*feature] };
            }
        }
    }

    pub fn prepare(window: &WebviewWindow) {
        let _ = on_view(window, |view, _| unsafe {
            draw_unseen(view, true);
            let page: Retained<AnyObject> = msg_send![view, configuration];
            let preferences: Retained<AnyObject> = msg_send![&page, preferences];
            draw_at_full_rate(&preferences);
            let messages: Retained<AnyObject> = msg_send![&page, userContentController];
            let _: () = msg_send![&messages, removeScriptMessageHandlerForName: ns_string!("ipc")];
        });
    }

    #[tauri::command]
    pub async fn visual_memory(window: WebviewWindow) -> Option<u64> {
        let process: i32 = ask_view(&window, |view| {
            if view.class().responds_to(sel!(_webProcessIdentifier)) {
                unsafe { msg_send![view, _webProcessIdentifier] }
            } else {
                0
            }
        })
        .filter(|process| *process > 0)?;
        let mut used = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
        let read = unsafe {
            libc::proc_pid_rusage(process, libc::RUSAGE_INFO_V4, used.as_mut_ptr().cast())
        };
        (read == 0).then(|| unsafe { used.assume_init() }.ri_phys_footprint)
    }
}
