use std::cell::RefCell;
use std::path::Path;
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{msg_send, MainThreadMarker, MainThreadOnly, Message};
use objc2_app_kit::{
    NSAnimatablePropertyContainer, NSAnimationContext, NSApplication, NSAutoresizingMaskOptions,
    NSBitmapImageRep, NSEvent, NSEventMask, NSEventModifierFlags, NSImage, NSScreen, NSView,
    NSWindow,
};
use objc2_core_graphics::CGImage;
use objc2_foundation::{NSContainsRect, NSData, NSInsetRect, NSPoint, NSRect, NSSize};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager as _, WebviewWindow};

use crate::{webkit, Shell};

const IMAGE: &str = "still.tiff";
const FACTS: &str = "still.json";
const READ_AT_MOST: Duration = Duration::from_millis(80);
const SAME_SITTING: Duration = Duration::from_secs((3 * 60 - 1) * 60);
const FADE_SECONDS: f64 = 0.12;

type Stamp = (u64, SystemTime);

#[derive(Serialize, Deserialize, PartialEq)]
struct Drawn {
    app: Option<Stamp>,
    lesson: Option<Stamp>,
    seen_ms: u64,
    size: (u32, u32),
    scale: f64,
    appearance: String,
}

#[derive(Serialize, Deserialize)]
struct Facts {
    frame: [f64; 4],
    drawn: Drawn,
}

pub struct Picture {
    facts: Facts,
    image: Retained<CGImage>,
}

unsafe impl Send for Picture {}

pub type Reading = Receiver<Option<Picture>>;

struct Cover {
    view: Retained<NSView>,
    typed: Rc<RefCell<Vec<Retained<NSEvent>>>>,
    listening: Option<Retained<AnyObject>>,
}

thread_local! {
    static COVER: RefCell<Option<Cover>> = const { RefCell::new(None) };
}

fn stamp(path: &Path) -> Option<Stamp> {
    let file = std::fs::metadata(path).ok()?;
    Some((file.len(), file.modified().ok()?))
}

fn drawn(window: &WebviewWindow) -> Option<Drawn> {
    let mtm = MainThreadMarker::new()?;
    let shell = window.state::<Shell>();
    let state = shell.manager.window_state()?;
    let active = state["active"].as_u64().unwrap_or(0) as usize;
    let folder = state["tabs"][active]["folder"].as_str();
    let look = NSApplication::sharedApplication(mtm).effectiveAppearance();
    Some(Drawn {
        app: stamp(&std::env::current_exe().ok()?),
        lesson: folder.and_then(|at| stamp(&shell.manager.transcript_file(Path::new(at)))),
        seen_ms: state["seen_ms"].as_u64()?,
        size: window.inner_size().ok()?.into(),
        scale: window.scale_factor().ok()?,
        appearance: look.name().to_string(),
    })
}

pub fn start_reading() -> Reading {
    let (tell, told) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(read());
    });
    told
}

fn read() -> Option<Picture> {
    let take = |name| {
        let path = mg_core::store::default_root().join(name);
        let bytes = std::fs::read(&path).ok();
        let _ = std::fs::remove_file(path);
        bytes
    };
    let (facts, image) = (take(FACTS)?, take(IMAGE)?);
    let decoded = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(&image))?;
    let _ = decoded.bitmapData();
    Some(Picture {
        facts: serde_json::from_slice(&facts).ok()?,
        image: decoded.CGImage()?,
    })
}

fn put_back(window: &NSWindow, [x, y, width, height]: [f64; 4]) {
    let frame = NSRect::new(NSPoint::new(x, y), NSSize::new(width, height));
    let fits = NSScreen::screens(window.mtm())
        .iter()
        .any(|screen| NSContainsRect(NSInsetRect(screen.visibleFrame(), -1.0, -1.0), frame));
    if fits {
        window.setFrame_display(frame, false);
    }
}

pub fn cover(window: &WebviewWindow, reading: Reading) -> Option<()> {
    let Picture { facts, image } = reading.recv_timeout(READ_AT_MOST).ok()??;
    let ns_window = unsafe { &*(window.ns_window().ok()? as *const NSWindow) };
    put_back(ns_window, facts.frame);
    let seen = UNIX_EPOCH + Duration::from_millis(facts.drawn.seen_ms);
    let recent = seen.elapsed().map_or(true, |since| since < SAME_SITTING);
    if !recent || crate::initial_folder().is_some() || drawn(window)? != facts.drawn {
        return None;
    }
    let content = ns_window.contentView()?;
    let view = NSView::initWithFrame(NSView::alloc(content.mtm()), content.bounds());
    view.setWantsLayer(true);
    let layer = view.layer()?;
    let image: &CGImage = &image;
    unsafe { layer.setContents(Some(image.as_ref())) };
    layer.setContentsScale(facts.drawn.scale);
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    content.addSubview(&view);
    let typed = Rc::default();
    let listening = hold_keys(Rc::clone(&typed));
    COVER.set(Some(Cover {
        view,
        typed,
        listening,
    }));
    Some(())
}

fn hold_keys(typed: Rc<RefCell<Vec<Retained<NSEvent>>>>) -> Option<Retained<AnyObject>> {
    let hold = RcBlock::new(move |event: NonNull<NSEvent>| -> *mut NSEvent {
        let shortcut = NSEventModifierFlags::Command | NSEventModifierFlags::Control;
        let key = unsafe { event.as_ref() };
        if key.modifierFlags().intersects(shortcut) {
            return event.as_ptr();
        }
        typed.borrow_mut().push(key.retain());
        std::ptr::null_mut()
    });
    let keys = NSEventMask::KeyDown | NSEventMask::KeyUp;
    unsafe { NSEvent::addLocalMonitorForEventsMatchingMask_handler(keys, &hold) }
}

pub fn uncover() {
    let Some(cover) = COVER.take() else {
        return;
    };
    if let Some(listening) = &cover.listening {
        unsafe { NSEvent::removeMonitor(listening) };
    }
    let app = NSApplication::sharedApplication(cover.view.mtm());
    for event in cover.typed.take().iter().rev() {
        app.postEvent_atStart(event, true);
    }
    let fading = cover.view.clone();
    let gone = RcBlock::new(move || fading.removeFromSuperview());
    NSAnimationContext::beginGrouping();
    let fade = NSAnimationContext::currentContext();
    fade.setDuration(FADE_SECONDS);
    fade.setCompletionHandler(Some(&gone));
    cover.view.animator().setAlphaValue(0.0);
    NSAnimationContext::endGrouping();
}

pub fn keep(app: &AppHandle, then: fn(&AppHandle)) -> Option<()> {
    let window = crate::window::main(app)?;
    let ns_window = unsafe { &*(window.ns_window().ok()? as *const NSWindow) };
    let hidden = !ns_window.isVisible() || ns_window.isMiniaturized();
    let glass = !ns_window.isOpaque();
    if hidden || glass || window.is_fullscreen().unwrap_or(true) {
        return None;
    }
    let NSRect { origin, size } = ns_window.frame();
    let facts = Facts {
        frame: [origin.x, origin.y, size.width, size.height],
        drawn: drawn(&window)?,
    };
    let app = app.clone();
    webkit::on_view(&window, move |view, _| {
        let done = RcBlock::new(move |image: *mut NSImage, _error: *mut AnyObject| {
            if let Some(image) = unsafe { image.as_ref() } {
                write(&facts, image);
            }
            then(&app);
        });
        let as_drawn: Option<&AnyObject> = None;
        let _: () = unsafe {
            msg_send![view, takeSnapshotWithConfiguration: as_drawn, completionHandler: &*done]
        };
    })
    .ok()
}

fn write(facts: &Facts, image: &NSImage) -> Option<()> {
    let root = mg_core::store::default_root();
    let facts = serde_json::to_vec(facts).ok()?;
    std::fs::write(root.join(IMAGE), image.TIFFRepresentation()?.to_vec()).ok()?;
    std::fs::write(root.join(FACTS), facts).ok()
}
