#[cfg(target_os = "macos")]
const NEAR_60: &str = "PreferPageRenderingUpdatesNear60FPSEnabled";

#[cfg(target_os = "macos")]
pub fn full_rate(window: &tauri::WebviewWindow) {
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{msg_send, sel};

    let _ = window.with_webview(move |webview| {
        let view: &AnyObject = unsafe { &*(webview.inner() as *const AnyObject) };
        let Some(class) = AnyClass::get(c"WKPreferences") else {
            return;
        };
        let config: *mut AnyObject = unsafe { msg_send![view, configuration] };
        let Some(config) = (unsafe { config.as_ref() }) else {
            return;
        };
        let prefs: *mut AnyObject = unsafe { msg_send![config, preferences] };
        let Some(prefs) = (unsafe { prefs.as_ref() }) else {
            return;
        };
        let meta = class.metaclass();
        let own = prefs.class();
        let done = if meta.responds_to(sel!(_features))
            && own.responds_to(sel!(_setEnabled:forFeature:))
        {
            let features: *mut AnyObject = unsafe { msg_send![class, _features] };
            find(features).map(|feature| {
                let _: () = unsafe { msg_send![prefs, _setEnabled: Bool::NO, forFeature: feature] };
            })
        } else if meta.responds_to(sel!(_internalDebugFeatures))
            && own.responds_to(sel!(_setEnabled:forInternalDebugFeature:))
        {
            let features: *mut AnyObject = unsafe { msg_send![class, _internalDebugFeatures] };
            find(features).map(|feature| {
                let _: () = unsafe {
                    msg_send![prefs, _setEnabled: Bool::NO, forInternalDebugFeature: feature]
                };
            })
        } else {
            None
        };
        crate::harness::note(if done.is_some() {
            "page rendering at the display's rate"
        } else {
            "page rendering left near 60 fps"
        });
    });

    fn find<'a>(features: *mut AnyObject) -> Option<&'a AnyObject> {
        use objc2_foundation::NSString;
        let features = unsafe { features.as_ref() }?;
        let count: usize = unsafe { msg_send![features, count] };
        (0..count).find_map(|at| {
            let feature: *mut AnyObject = unsafe { msg_send![features, objectAtIndex: at] };
            let feature = unsafe { feature.as_ref() }?;
            if !feature.class().responds_to(sel!(key)) {
                return None;
            }
            let key: *mut NSString = unsafe { msg_send![feature, key] };
            let key = unsafe { key.as_ref() }?;
            (key.to_string() == NEAR_60).then_some(feature)
        })
    }
}

#[cfg(not(target_os = "macos"))]
pub fn full_rate(_window: &tauri::WebviewWindow) {}
