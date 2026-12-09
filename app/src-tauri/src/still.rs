use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tauri::{AppHandle, Manager as _, Runtime};

use crate::Shell;

const QUIT_ANYWAY: Duration = Duration::from_millis(600);

pub fn quit<R: Runtime>(app: &AppHandle<R>) {
    let done = Arc::new(AtomicBool::new(false));
    let finish = {
        let app = app.clone();
        let done = Arc::clone(&done);
        move || {
            if !done.swap(true, Ordering::SeqCst) {
                app.state::<Shell>().manager.shut_down();
                app.exit(0);
            }
        }
    };
    let late = finish.clone();
    std::thread::spawn(move || {
        std::thread::sleep(QUIT_ANYWAY);
        late();
    });
    let drawn = crate::reveal::shown() && !crate::glass::glassy();
    if !drawn || !mac::save(app, finish.clone()) {
        finish();
    }
}

pub use mac::{cover, start_reading, uncover};

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::ptr::NonNull;
    use std::sync::mpsc::{self, Receiver};
    use std::sync::Mutex;
    use std::time::{Instant, UNIX_EPOCH};

    use block2::RcBlock;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2::{msg_send, MainThreadMarker, MainThreadOnly, Message};
    use objc2_app_kit::{
        NSAnimatablePropertyContainer, NSAnimationContext, NSAppearanceNameAqua,
        NSAppearanceNameDarkAqua, NSApplication, NSAutoresizingMaskOptions, NSBitmapImageFileType,
        NSBitmapImageRep, NSEvent, NSEventMask, NSEventModifierFlags, NSImage, NSScreen, NSView,
        NSWindow, NSWindowOrderingMode, NSWindowStyleMask,
    };
    use objc2_core_graphics::CGImage;
    use objc2_foundation::{NSArray, NSData, NSDictionary, NSPoint, NSRect, NSSize};
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use super::*;
    use crate::harness;

    const IMAGE: &str = "still.png";
    const FACTS: &str = "still.json";
    const SITTING_GAP_MS: i64 = 3 * 60 * 60 * 1000;
    const GAP_MARGIN_MS: i64 = 60 * 1000;

    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    struct Facts {
        build: String,
        frame: [f64; 4],
        content: [f64; 2],
        scale: f64,
        dark: bool,
        seen_ms: i64,
        front: Option<Stamp>,
    }

    #[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
    struct Stamp {
        len: u64,
        modified_ns: u128,
    }

    fn root() -> PathBuf {
        mg_core::store::default_root()
    }

    fn build() -> String {
        std::env::current_exe()
            .and_then(|exe| exe.metadata())
            .map(|meta| {
                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
                    .map_or(0, |since| since.as_nanos());
                format!("{}-{modified}", meta.len())
            })
            .unwrap_or_default()
    }

    fn stamp(path: &Path) -> Option<Stamp> {
        let meta = std::fs::metadata(path).ok()?;
        let modified_ns = meta
            .modified()
            .ok()?
            .duration_since(UNIX_EPOCH)
            .ok()?
            .as_nanos();
        Some(Stamp {
            len: meta.len(),
            modified_ns,
        })
    }

    fn seen_ms(state: &Value) -> Option<i64> {
        let current = state.get("v").and_then(Value::as_i64) == Some(1)
            && state.get("homes").and_then(Value::as_bool) == Some(true);
        current
            .then(|| state.get("seen_ms").and_then(Value::as_i64))
            .flatten()
    }

    fn front_folder(state: &Value) -> Option<String> {
        let tabs = state.get("tabs")?.as_array()?;
        let active = state.get("active").and_then(Value::as_u64).unwrap_or(0) as usize;
        tabs.get(active)?.get("folder")?.as_str().map(str::to_owned)
    }

    fn front<R: Runtime>(app: &AppHandle<R>, state: &Value) -> Option<Stamp> {
        let folder = front_folder(state)?;
        let file = app
            .state::<Shell>()
            .manager
            .transcript_file(Path::new(&folder));
        stamp(&file)
    }

    fn still_current<R: Runtime>(app: &AppHandle<R>, facts: &Facts) -> bool {
        if crate::initial_folder().is_some() || facts.build != build() {
            return false;
        }
        let Some(state) = app.state::<Shell>().manager.window_state() else {
            return false;
        };
        let Some(seen) = seen_ms(&state) else {
            return false;
        };
        let now = now_ms();
        seen == facts.seen_ms
            && now - seen < SITTING_GAP_MS - GAP_MARGIN_MS
            && front(app, &state) == facts.front
    }

    fn now_ms() -> i64 {
        std::time::SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_millis() as i64)
    }

    struct Loaded {
        facts: Facts,
        image: Retained<CGImage>,
    }

    unsafe impl Send for Loaded {}

    static READING: Mutex<Option<Receiver<Option<Loaded>>>> = Mutex::new(None);

    thread_local! {
        static COVER: RefCell<Option<Retained<NSView>>> = const { RefCell::new(None) };
        static TYPED: RefCell<Vec<Retained<NSEvent>>> = const { RefCell::new(Vec::new()) };
        static LISTENING: RefCell<Option<Retained<AnyObject>>> = const { RefCell::new(None) };
    }

    fn hold_keys() {
        let block = RcBlock::new(|event: NonNull<NSEvent>| -> *mut NSEvent {
            let event = unsafe { event.as_ref() };
            let held = NSEventModifierFlags::Command | NSEventModifierFlags::Control;
            if event.modifierFlags().intersects(held) {
                return event as *const NSEvent as *mut NSEvent;
            }
            TYPED.with(|typed| typed.borrow_mut().push(event.retain()));
            std::ptr::null_mut()
        });
        let listening = unsafe {
            NSEvent::addLocalMonitorForEventsMatchingMask_handler(
                NSEventMask::KeyDown | NSEventMask::KeyUp,
                &block,
            )
        };
        LISTENING.with(|slot| *slot.borrow_mut() = listening);
    }

    fn give_keys(mtm: MainThreadMarker) {
        if let Some(listening) = LISTENING.with(|slot| slot.borrow_mut().take()) {
            unsafe { NSEvent::removeMonitor(&listening) };
        }
        let typed = TYPED.with(|typed| std::mem::take(&mut *typed.borrow_mut()));
        let app = NSApplication::sharedApplication(mtm);
        for event in typed.iter().rev() {
            app.postEvent_atStart(event, true);
        }
    }

    pub fn start_reading() {
        let (send, receive) = mpsc::channel();
        if let Ok(mut reading) = READING.lock() {
            *reading = Some(receive);
        }
        std::thread::spawn(move || {
            let _ = send.send(read());
        });
    }

    fn read() -> Option<Loaded> {
        let root = root();
        let facts = std::fs::read(root.join(FACTS));
        let image = std::fs::read(root.join(IMAGE));
        let _ = std::fs::remove_file(root.join(FACTS));
        let _ = std::fs::remove_file(root.join(IMAGE));
        let facts: Facts = serde_json::from_slice(&facts.ok()?).ok()?;
        let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&image.ok()?))?;
        let _ = rep.bitmapData();
        let image = rep.CGImage()?;
        Some(Loaded { facts, image })
    }

    fn ns_window<R: Runtime>(window: &tauri::WebviewWindow<R>) -> Option<&NSWindow> {
        let pointer = window.ns_window().ok()?;
        Some(unsafe { &*(pointer as *const NSWindow) })
    }

    fn dark(mtm: MainThreadMarker) -> bool {
        let names =
            unsafe { NSArray::from_slice(&[NSAppearanceNameAqua, NSAppearanceNameDarkAqua]) };
        NSApplication::sharedApplication(mtm)
            .effectiveAppearance()
            .bestMatchFromAppearancesWithNames(&names)
            .is_some_and(|name| &*name == unsafe { NSAppearanceNameDarkAqua })
    }

    fn rect(frame: [f64; 4]) -> NSRect {
        NSRect::new(
            NSPoint::new(frame[0], frame[1]),
            NSSize::new(frame[2], frame[3]),
        )
    }

    fn on_a_screen(mtm: MainThreadMarker, frame: NSRect) -> bool {
        NSScreen::screens(mtm).iter().any(|screen| {
            let seen = screen.visibleFrame();
            frame.origin.x >= seen.origin.x - 1.0
                && frame.origin.y >= seen.origin.y - 1.0
                && frame.origin.x + frame.size.width <= seen.origin.x + seen.size.width + 1.0
                && frame.origin.y + frame.size.height <= seen.origin.y + seen.size.height + 1.0
        })
    }

    pub fn cover<R: Runtime>(app: &AppHandle<R>, window: &tauri::WebviewWindow<R>) -> bool {
        let started = Instant::now();
        let receive = READING.lock().ok().and_then(|mut reading| reading.take());
        let Some(loaded) = receive
            .and_then(|receive| receive.recv_timeout(Duration::from_millis(80)).ok())
            .flatten()
        else {
            return false;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(ns_window) = ns_window(window) else {
            return false;
        };
        let facts = &loaded.facts;
        let frame = rect(facts.frame);
        if on_a_screen(mtm, frame) {
            ns_window.setFrame_display(frame, false);
        }
        if !still_current(app, facts) {
            harness::note("saved image out of date");
            return false;
        }
        let Some(content) = ns_window.contentView() else {
            return false;
        };
        let bounds = content.bounds();
        let size_held = (bounds.size.width - facts.content[0]).abs() < 0.5
            && (bounds.size.height - facts.content[1]).abs() < 0.5;
        if !size_held || ns_window.backingScaleFactor() != facts.scale || dark(mtm) != facts.dark {
            harness::note("saved image does not fit the window");
            return false;
        }
        let view = NSView::initWithFrame(NSView::alloc(mtm), bounds);
        view.setWantsLayer(true);
        let Some(layer) = view.layer() else {
            return false;
        };
        let contents: &AnyObject =
            unsafe { &*(Retained::as_ptr(&loaded.image) as *const AnyObject) };
        unsafe { layer.setContents(Some(contents)) };
        layer.setContentsScale(facts.scale);
        view.setFrame(bounds);
        view.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        content.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Above, None);
        COVER.with(|cover| *cover.borrow_mut() = Some(view));
        hold_keys();
        harness::note(&format!(
            "saved image placed in {} ms",
            started.elapsed().as_millis()
        ));
        true
    }

    pub fn uncover() {
        let Some(view) = COVER.with(|cover| cover.borrow_mut().take()) else {
            return;
        };
        let Some(mtm) = MainThreadMarker::new() else {
            view.removeFromSuperview();
            return;
        };
        give_keys(mtm);
        NSAnimationContext::beginGrouping();
        let context = NSAnimationContext::currentContext();
        context.setDuration(0.12);
        let fading = view.clone();
        let gone = RcBlock::new(move || fading.removeFromSuperview());
        context.setCompletionHandler(Some(&gone));
        view.animator().setAlphaValue(0.0);
        NSAnimationContext::endGrouping();
        harness::note("saved image removed");
    }

    pub fn save<R: Runtime>(app: &AppHandle<R>, then: impl Fn() + Clone + Send + 'static) -> bool {
        let Some(mtm) = MainThreadMarker::new() else {
            return false;
        };
        let Some(window) = app.get_webview_window("main") else {
            return false;
        };
        let Some(ns_window) = ns_window(&window) else {
            return false;
        };
        let drawn = COVER.with(|cover| cover.borrow().is_none());
        let full_screen = ns_window
            .styleMask()
            .contains(NSWindowStyleMask::FullScreen);
        if !drawn || full_screen || !ns_window.isVisible() || ns_window.isMiniaturized() {
            return false;
        }
        let Some(state) = app.state::<Shell>().manager.window_state() else {
            return false;
        };
        let Some(seen) = seen_ms(&state) else {
            return false;
        };
        let Some(content) = ns_window.contentView() else {
            return false;
        };
        let frame = ns_window.frame();
        let bounds = content.bounds();
        let facts = Facts {
            build: build(),
            frame: [
                frame.origin.x,
                frame.origin.y,
                frame.size.width,
                frame.size.height,
            ],
            content: [bounds.size.width, bounds.size.height],
            scale: ns_window.backingScaleFactor(),
            dark: dark(mtm),
            seen_ms: seen,
            front: front(app, &state),
        };
        let root = root();
        let taken = window.with_webview(move |webview| {
            let view: &AnyObject = unsafe { &*(webview.inner() as *const AnyObject) };
            let started = Instant::now();
            let block = RcBlock::new(move |image: *mut NSImage, _error: *mut AnyObject| {
                if let Some(image) = unsafe { image.as_ref() } {
                    write(&root, &facts, image, started);
                }
                then();
            });
            let _: () = unsafe {
                msg_send![
                    view,
                    takeSnapshotWithConfiguration: std::ptr::null_mut::<AnyObject>(),
                    completionHandler: &*block
                ]
            };
        });
        taken.is_ok()
    }

    fn write(root: &Path, facts: &Facts, image: &NSImage, started: Instant) {
        let Some(tiff) = image.TIFFRepresentation() else {
            return;
        };
        let Some(rep) = NSBitmapImageRep::imageRepWithData(&tiff) else {
            return;
        };
        let png = unsafe {
            rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new())
        };
        let Some(png) = png else {
            return;
        };
        let Ok(facts_text) = serde_json::to_vec(facts) else {
            return;
        };
        let partial = root.join(format!("{IMAGE}.partial"));
        if std::fs::write(&partial, png.to_vec()).is_err()
            || std::fs::rename(&partial, root.join(IMAGE)).is_err()
        {
            return;
        }
        let _ = std::fs::write(root.join(FACTS), facts_text);
        harness::note(&format!(
            "saved image {}x{} px, {} KB, in {} ms",
            rep.pixelsWide(),
            rep.pixelsHigh(),
            png.len() / 1024,
            started.elapsed().as_millis()
        ));
    }
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use super::*;

    pub fn start_reading() {}

    pub fn cover<R: Runtime>(_app: &AppHandle<R>, _window: &tauri::WebviewWindow<R>) -> bool {
        false
    }

    pub fn uncover() {}

    pub fn save<R: Runtime>(
        _app: &AppHandle<R>,
        _then: impl Fn() + Clone + Send + 'static,
    ) -> bool {
        false
    }
}
