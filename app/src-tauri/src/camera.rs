use serde::{Deserialize, Serialize};
use serde_json::Value;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Deserialize)]
pub struct Pick {
    device: String,
    action: String,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug, Serialize)]
pub struct Device {
    device: String,
    actions: Vec<String>,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Clone, Debug)]
struct Place {
    folder: Option<String>,
    group: String,
    tab: Option<String>,
}

#[tauri::command(async)]
pub fn camera_devices(app: tauri::AppHandle) -> Vec<Device> {
    mac::devices(&app)
}

#[tauri::command]
pub async fn take_photo(
    app: tauri::AppHandle,
    x: f64,
    y: f64,
    folder: Option<String>,
    group: String,
    pick: Option<Pick>,
    tab: Option<String>,
) -> Result<Vec<String>, String> {
    let place = Place { folder, group, tab };
    tauri::async_runtime::spawn_blocking(move || mac::take(&app, (x, y), pick, place))
        .await
        .map_err(|_| "The photo could not be taken.".to_owned())?
}

#[tauri::command(async)]
pub fn harness_camera(app: tauri::AppHandle, ask: Value) -> Result<Value, String> {
    if !crate::harness::driven() && !crate::selftest() {
        return Err("the harness is off".into());
    }
    mac::harness(&app, &ask)
}

#[cfg(not(target_os = "macos"))]
mod mac {
    use serde_json::Value;
    use tauri::AppHandle;

    use super::{Device, Pick, Place};

    pub fn devices(_app: &AppHandle) -> Vec<Device> {
        Vec::new()
    }

    pub fn take(
        _app: &AppHandle,
        _at: (f64, f64),
        _pick: Option<Pick>,
        _place: Place,
    ) -> Result<Vec<String>, String> {
        Err("Photos from an iPhone or iPad can be taken on a Mac only.".into())
    }

    pub fn harness(_app: &AppHandle, _ask: &Value) -> Result<Value, String> {
        Err("on the Mac only".into())
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::cell::{Cell, RefCell};
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::mpsc::{self, RecvTimeoutError, SendError, Sender};
    use std::sync::OnceLock;
    use std::time::{Duration, Instant};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Imp, Method, NSObject, ProtocolObject, Sel};
    use objc2::{
        define_class, msg_send, sel, ClassType, DefinedClass, MainThreadMarker, MainThreadOnly,
    };
    use objc2_app_kit::{
        NSApplication, NSMenu, NSMenuItem, NSMenuItemImportFromDeviceIdentifier, NSPasteboard,
        NSPasteboardItem, NSPasteboardWriting, NSServicesMenuRequestor,
        NSUserInterfaceItemIdentification, NSView, NSWindow,
    };
    use objc2_foundation::{
        NSArray, NSData, NSObjectProtocol, NSPoint, NSRunLoopCommonModes, NSString,
    };
    use serde::Serialize;
    use serde_json::{json, Value};
    use tauri::{AppHandle, Emitter, Manager as _};

    use super::{Device, Pick, Place};
    use crate::{harness, Shell};

    const LONGEST: Duration = Duration::from_secs(15 * 60);
    const POLL: Duration = Duration::from_secs(1);
    const GONE_FOR: u32 = 3;
    const RETRY_AFTER_S: f64 = 0.05;
    const RETRIES: u32 = 40;
    const NO_DEVICE: &str = "No iPhone or iPad is near enough to take the photo. It needs to be signed in to your Apple Account, with Wi-Fi and Bluetooth on.";
    const UNREADABLE: &str = "The photo from your iPhone or iPad came in a form that cannot be kept. Take it again, or attach it as a file.";
    const PDF_TYPES: [&str; 2] = ["com.adobe.pdf", "Apple PDF pasteboard type"];
    const IMAGE_TYPES: [(&str, &str); 7] = [
        ("public.heic", "heic"),
        ("public.heif", "heif"),
        ("public.jpeg", "jpg"),
        ("public.png", "png"),
        ("Apple PNG pasteboard type", "png"),
        ("public.tiff", "tiff"),
        ("NeXT TIFF v4.0 pasteboard type", "tiff"),
    ];
    const ASKED_KEPT: usize = 200;

    struct Picture {
        name: String,
        bytes: Vec<u8>,
    }

    enum Outcome {
        Fired,
        Taken(Vec<Picture>),
        Dismissed,
        Failed(String),
    }

    struct Waiting {
        id: u64,
        reply: Sender<Outcome>,
    }

    struct Probe {
        close_after_ms: u64,
        chosen: bool,
        no_menu: bool,
    }

    #[derive(Default)]
    struct Kept {
        takers: Vec<Retained<Taker>>,
        host: Option<Retained<NSMenuItem>>,
        magic: Option<Retained<NSMenuItem>>,
        retired: Vec<Retained<NSMenuItem>>,
        armed: bool,
        waiting: Option<Waiting>,
        probe: Option<Probe>,
        seen: Value,
        asked: Vec<Value>,
        panels: Vec<String>,
    }

    thread_local! {
        static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
    }

    static NEXT: AtomicU64 = AtomicU64::new(0);
    static TAKEN_OVER: AtomicBool = AtomicBool::new(false);
    static ORIGINAL: OnceLock<Imp> = OnceLock::new();
    static APP: OnceLock<AppHandle> = OnceLock::new();

    type Requestor = unsafe extern "C-unwind" fn(
        *mut AnyObject,
        Sel,
        *mut NSString,
        *mut NSString,
    ) -> *mut AnyObject;

    struct TakerIvars {
        id: u64,
        place: Place,
        held: RefCell<Option<Vec<Picture>>>,
        tries: Cell<u32>,
    }

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "MagnesiumPhotoTaker"]
        #[ivars = TakerIvars]
        struct Taker;

        unsafe impl NSObjectProtocol for Taker {}

        unsafe impl NSServicesMenuRequestor for Taker {
            #[unsafe(method(readSelectionFromPasteboard:))]
            fn read_selection(&self, pasteboard: &NSPasteboard) -> bool {
                let pictures = pictures_in(pasteboard);
                harness::note(&format!(
                    "camera: {} picture(s) arrived for take {}",
                    pictures.len(),
                    self.ivars().id
                ));
                arrive(self, pictures)
            }

            #[unsafe(method(writeSelectionToPasteboard:types:))]
            fn write_selection(&self, _pasteboard: &NSPasteboard, _types: &NSArray<NSString>) -> bool {
                false
            }
        }

        impl Taker {
            #[unsafe(method(validRequestorForSendType:returnType:))]
            fn valid_requestor(&self, send: Option<&NSString>, ret: Option<&NSString>) -> *mut AnyObject {
                answer_as_taker(self, send, ret)
            }

            #[unsafe(method(closeMenu:))]
            fn close_menu(&self, menu: &NSMenu) {
                closed_by_harness(menu)
            }

            #[unsafe(method(arriveHeld:))]
            fn arrive_held(&self, _nothing: Option<&AnyObject>) {
                let held = self.ivars().held.borrow_mut().take();
                if let Some(pictures) = held {
                    arrive(self, pictures);
                }
            }
        }
    );

    impl Taker {
        fn new(mtm: MainThreadMarker, id: u64, place: Place) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(TakerIvars {
                id,
                place,
                held: RefCell::new(None),
                tries: Cell::new(0),
            });
            unsafe { msg_send![super(this), init] }
        }
    }

    fn accepts(kind: &NSString) -> bool {
        let kind = kind.to_string();
        PDF_TYPES.contains(&kind.as_str()) || IMAGE_TYPES.iter().any(|(name, _)| *name == kind)
    }

    fn taker_pointer() -> Option<*mut AnyObject> {
        KEPT.with(|kept| {
            let kept = kept.try_borrow().ok()?;
            kept.takers
                .last()
                .map(|taker| Retained::as_ptr(taker) as *mut AnyObject)
        })
    }

    fn armed() -> bool {
        KEPT.with(|kept| kept.try_borrow().map(|kept| kept.armed).unwrap_or(false))
    }

    fn set_armed(on: bool) -> bool {
        KEPT.with(|kept| {
            kept.try_borrow_mut()
                .map(|mut kept| std::mem::replace(&mut kept.armed, on))
                .unwrap_or(false)
        })
    }

    fn remember_asked(
        by: &str,
        send: Option<&NSString>,
        ret: Option<&NSString>,
        answer: *mut AnyObject,
        webview: *const AnyObject,
    ) {
        if !harness::driven() {
            return;
        }
        let answered = name_of(answer, webview);
        KEPT.with(|kept| {
            if let Ok(mut kept) = kept.try_borrow_mut() {
                if kept.asked.len() < ASKED_KEPT {
                    kept.asked.push(json!({
                        "asked": by,
                        "send": send.map(|s| s.to_string()),
                        "return": ret.map(|r| r.to_string()),
                        "answer": answered,
                    }));
                }
            }
        });
    }

    fn answer_as_taker(
        taker: &Taker,
        send: Option<&NSString>,
        ret: Option<&NSString>,
    ) -> *mut AnyObject {
        let answer = if send.is_none() && ret.is_some_and(accepts) {
            taker as *const Taker as *mut AnyObject
        } else {
            std::ptr::null_mut()
        };
        remember_asked("taker", send, ret, answer, std::ptr::null());
        answer
    }

    unsafe extern "C-unwind" fn web_requestor(
        this: *mut AnyObject,
        cmd: Sel,
        send: *mut NSString,
        ret: *mut NSString,
    ) -> *mut AnyObject {
        let (send_ref, ret_ref) = unsafe { (send.as_ref(), ret.as_ref()) };
        let ours = send_ref.is_none() && ret_ref.is_some_and(accepts) && armed();
        let answer = match (ours, taker_pointer(), ORIGINAL.get()) {
            (true, Some(taker), _) => taker,
            (_, _, Some(original)) => {
                let original = unsafe { std::mem::transmute::<Imp, Requestor>(*original) };
                unsafe { original(this, cmd, send, ret) }
            }
            _ => std::ptr::null_mut(),
        };
        remember_asked("web view", send_ref, ret_ref, answer, this);
        answer
    }

    fn take_over(webview: &NSView) {
        if TAKEN_OVER.swap(true, Ordering::SeqCst) {
            return;
        }
        let name = sel!(validRequestorForSendType:returnType:);
        let class: &AnyClass = unsafe { msg_send![webview, class] };
        let Some(method) = class.instance_method(name) else {
            return;
        };
        let _ = ORIGINAL.set(method.implementation());
        let types = unsafe { objc2::ffi::method_getTypeEncoding(method as *const Method) };
        let ours: Requestor = web_requestor;
        let _ = unsafe {
            objc2::ffi::class_replaceMethod(
                class as *const AnyClass as *mut AnyClass,
                name,
                std::mem::transmute::<Requestor, Imp>(ours),
                types,
            )
        };
        harness::note(&format!(
            "camera: {} answers for photos while one is being taken",
            class.name().to_string_lossy()
        ));
    }

    struct Ctx {
        mtm: MainThreadMarker,
        webview: Retained<NSView>,
        window: Retained<NSWindow>,
    }

    fn install(mtm: MainThreadMarker, webview: *mut c_void, window: *mut c_void) -> Option<Ctx> {
        let webview: Retained<NSView> = unsafe { Retained::retain(webview as *mut NSView) }?;
        let window: Retained<NSWindow> = unsafe { Retained::retain(window as *mut NSWindow) }?;
        let first = KEPT.with(|kept| kept.borrow().takers.is_empty());
        if first {
            let types: Vec<Retained<NSString>> = PDF_TYPES
                .iter()
                .copied()
                .chain(IMAGE_TYPES.iter().map(|(name, _)| *name))
                .map(NSString::from_str)
                .collect();
            NSApplication::sharedApplication(mtm).registerServicesMenuSendTypes_returnTypes(
                &NSArray::new(),
                &NSArray::from_retained_slice(&types),
            );
            let idle = Taker::new(
                mtm,
                0,
                Place {
                    folder: None,
                    group: "attached".into(),
                    tab: None,
                },
            );
            KEPT.with(|kept| kept.borrow_mut().takers.push(idle));
        }
        take_over(&webview);
        Some(Ctx {
            mtm,
            webview,
            window,
        })
    }

    fn on_main<T: Send + 'static>(
        app: &AppHandle,
        work: impl FnOnce(&Ctx) -> T + Send + 'static,
    ) -> Result<T, String> {
        let _ = APP.set(app.clone());
        let window = app
            .get_webview_window("main")
            .ok_or("The window is not open.")?;
        let (tx, rx) = mpsc::channel();
        window
            .with_webview(move |webview| {
                let Some(mtm) = MainThreadMarker::new() else {
                    return;
                };
                if let Some(ctx) = install(mtm, webview.inner(), webview.ns_window()) {
                    let _ = tx.send(work(&ctx));
                }
            })
            .map_err(|e| e.to_string())?;
        rx.recv()
            .map_err(|_| "The window could not be reached.".to_owned())
    }

    fn in_bar(bar: &NSMenu, item: &NSMenuItem) -> bool {
        bar.itemArray()
            .iter()
            .any(|each| std::ptr::eq(&*each, item))
    }

    fn fresh_host(mtm: MainThreadMarker) -> (Retained<NSMenuItem>, Retained<NSMenuItem>) {
        let magic = NSMenuItem::new(mtm);
        magic.setTitle(&NSString::from_str("Import from iPhone or iPad"));
        magic.setIdentifier(Some(unsafe { NSMenuItemImportFromDeviceIdentifier }));
        let inner = NSMenu::new(mtm);
        inner.addItem(&magic);
        let host = NSMenuItem::new(mtm);
        host.setTitle(&NSString::from_str("Camera"));
        host.setSubmenu(Some(&inner));
        host.setHidden(true);
        (host, magic)
    }

    fn host(mtm: MainThreadMarker) -> Option<Retained<NSMenuItem>> {
        let app = NSApplication::sharedApplication(mtm);
        let main = app.mainMenu()?;
        let made = KEPT.with(|kept| {
            let kept = kept.borrow();
            kept.host.clone().zip(kept.magic.clone())
        });
        if let Some((host, magic)) = made {
            if in_bar(&main, &host) {
                return Some(magic);
            }
        }
        let (host, magic) = fresh_host(mtm);
        main.addItem(&host);
        app.setMainMenu(None);
        app.setMainMenu(Some(&main));
        KEPT.with(|kept| {
            let mut kept = kept.borrow_mut();
            let old = [kept.host.replace(host), kept.magic.replace(magic.clone())];
            kept.retired.extend(old.into_iter().flatten());
        });
        harness::note("camera: Continuity Camera's item put in the menu bar, hidden");
        Some(magic)
    }

    fn offered(mtm: MainThreadMarker) -> Option<Retained<NSMenu>> {
        let magic = host(mtm)?;
        let before = set_armed(true);
        let devices = magic.submenu();
        if let Some(devices) = &devices {
            devices.update();
        }
        set_armed(before);
        devices
    }

    struct Section {
        device: String,
        actions: Vec<(isize, String)>,
    }

    fn heads_a_section(item: &NSMenuItem, first: bool) -> bool {
        let header = item.respondsToSelector(sel!(isSectionHeader)) && item.isSectionHeader();
        header || (!item.isEnabled() && (first || item.action().is_none()))
    }

    fn sections(menu: &NSMenu) -> Vec<Section> {
        let mut found: Vec<Section> = Vec::new();
        let mut current: Option<Section> = None;
        for (index, item) in menu.itemArray().iter().enumerate() {
            if item.isSeparatorItem() {
                found.extend(current.take().filter(|s| !s.actions.is_empty()));
                continue;
            }
            if item.isHidden() {
                continue;
            }
            let title = item.title().to_string();
            if heads_a_section(&item, current.is_none()) {
                found.extend(current.take().filter(|s| !s.actions.is_empty()));
                current = Some(Section {
                    device: title,
                    actions: Vec::new(),
                });
                continue;
            }
            let section = current.get_or_insert_with(|| Section {
                device: String::new(),
                actions: Vec::new(),
            });
            if item.action().is_some() {
                section.actions.push((index as isize, title));
            }
        }
        found.extend(current.filter(|s| !s.actions.is_empty()));
        found
    }

    pub fn devices(app: &AppHandle) -> Vec<Device> {
        on_main(app, |ctx| {
            offered(ctx.mtm)
                .map(|menu| {
                    sections(&menu)
                        .into_iter()
                        .map(|section| Device {
                            device: section.device,
                            actions: section
                                .actions
                                .into_iter()
                                .map(|(_, title)| title)
                                .collect(),
                        })
                        .collect()
                })
                .unwrap_or_default()
        })
        .unwrap_or_default()
    }

    fn finish(id: u64, outcome: Outcome) -> bool {
        let waiting = KEPT.with(|kept| {
            let mut kept = kept.borrow_mut();
            if kept.waiting.as_ref().is_some_and(|w| w.id == id) {
                kept.armed = false;
                kept.waiting.take()
            } else {
                None
            }
        });
        match waiting {
            Some(waiting) => {
                let _ = waiting.reply.send(outcome);
                true
            }
            None => false,
        }
    }

    fn start(
        ctx: &Ctx,
        id: u64,
        at: (f64, f64),
        pick: Option<Pick>,
        place: Place,
        reply: Sender<Outcome>,
    ) {
        let older = KEPT.with(|kept| kept.borrow_mut().waiting.take());
        if let Some(older) = older {
            let _ = older.reply.send(Outcome::Dismissed);
        }
        let webview_first = ctx.window.firstResponder().is_some_and(|first| {
            std::ptr::eq(
                Retained::as_ptr(&first).cast::<NSView>(),
                Retained::as_ptr(&ctx.webview),
            )
        });
        if !webview_first {
            ctx.window.makeFirstResponder(Some(&ctx.webview));
        }
        let taker = Taker::new(ctx.mtm, id, place);
        let probe = KEPT.with(|kept| {
            let mut kept = kept.borrow_mut();
            kept.armed = true;
            kept.waiting = Some(Waiting {
                id,
                reply: reply.clone(),
            });
            kept.takers.push(taker.clone());
            kept.probe.take()
        });
        if probe.as_ref().is_some_and(|probe| probe.no_menu) {
            harness::note("camera: the harness took the place of the device menu");
            let _ = reply.send(Outcome::Fired);
            return;
        }
        let Some(devices) = offered(ctx.mtm) else {
            finish(id, Outcome::Failed(NO_DEVICE.into()));
            return;
        };
        let found = sections(&devices);
        if found.is_empty() {
            finish(id, Outcome::Failed(NO_DEVICE.into()));
            return;
        }
        if let Some(pick) = pick {
            let index = found
                .iter()
                .filter(|section| section.device == pick.device)
                .flat_map(|section| section.actions.iter())
                .find(|(_, title)| *title == pick.action)
                .map(|(index, _)| *index);
            match index {
                Some(index) => {
                    let _ = reply.send(Outcome::Fired);
                    harness::note(&format!("camera: {} on {}", pick.action, pick.device));
                    devices.performActionForItemAtIndex(index);
                }
                None => {
                    finish(
                        id,
                        Outcome::Failed(format!("{} is no longer near this Mac.", pick.device)),
                    );
                }
            }
            return;
        }
        let point = if ctx.webview.isFlipped() {
            NSPoint::new(at.0, at.1)
        } else {
            NSPoint::new(at.0, ctx.webview.bounds().size.height - at.1)
        };
        let trailing: Vec<Retained<NSMenuItem>> = devices
            .itemArray()
            .to_vec()
            .into_iter()
            .rev()
            .take_while(|item| item.isSeparatorItem())
            .filter(|item| !item.isHidden())
            .collect();
        for item in &trailing {
            item.setHidden(true);
        }
        if let Some(probe) = &probe {
            let modes = NSArray::from_slice(&[unsafe { NSRunLoopCommonModes }]);
            let delay = probe.close_after_ms as f64 / 1000.0;
            let _: () = unsafe {
                msg_send![&*taker, performSelector: sel!(closeMenu:), withObject: &*devices, afterDelay: delay, inModes: &*modes]
            };
            KEPT.with(|kept| {
                kept.borrow_mut().seen = json!({
                    "at": [point.x, point.y],
                    "page_at": [at.0, at.1],
                    "flipped": ctx.webview.isFlipped(),
                });
            });
        }
        let chosen =
            devices.popUpMenuPositioningItem_atLocation_inView(None, point, Some(&ctx.webview));
        for item in &trailing {
            item.setHidden(false);
        }
        if chosen || probe.is_some_and(|probe| probe.chosen) {
            let _ = reply.send(Outcome::Fired);
        } else {
            finish(id, Outcome::Dismissed);
        }
    }

    fn panel_shown(ctx: &Ctx) -> Vec<String> {
        NSApplication::sharedApplication(ctx.mtm)
            .windows()
            .iter()
            .filter(|window| window.isVisible())
            .filter(|window| !std::ptr::eq(Retained::as_ptr(window), Retained::as_ptr(&ctx.window)))
            .map(|window| window.class().name().to_string_lossy().into_owned())
            .filter(|name| !name.contains("Menu") && !name.contains("ToolTip"))
            .collect()
    }

    pub fn take(
        app: &AppHandle,
        at: (f64, f64),
        pick: Option<Pick>,
        place: Place,
    ) -> Result<Vec<String>, String> {
        let id = NEXT.fetch_add(1, Ordering::SeqCst) + 1;
        let (tx, rx) = mpsc::channel();
        let keep_place = place.clone();
        on_main(app, move |ctx| start(ctx, id, at, pick, keep_place, tx))?;
        let began = Instant::now();
        let mut fired = false;
        let mut seen = false;
        let mut gone = 0;
        let mut giving_up = false;
        loop {
            match rx.recv_timeout(POLL) {
                Ok(Outcome::Taken(pictures)) => return kept_for(app, &place, &pictures),
                Ok(Outcome::Dismissed) => return Ok(Vec::new()),
                Ok(Outcome::Failed(why)) => return Err(why),
                Ok(Outcome::Fired) => fired = true,
                Err(RecvTimeoutError::Disconnected) => return Ok(Vec::new()),
                Err(RecvTimeoutError::Timeout) if giving_up => return Ok(Vec::new()),
                Err(RecvTimeoutError::Timeout) => {
                    let late = began.elapsed() > LONGEST;
                    if fired && !late {
                        let panels = on_main(app, panel_shown).unwrap_or_default();
                        if panels.is_empty() {
                            gone += u32::from(seen);
                        } else {
                            if !seen {
                                harness::note(&format!("camera: waiting with {panels:?} open"));
                                let names = panels.clone();
                                let _ = on_main(app, move |_| {
                                    KEPT.with(|kept| kept.borrow_mut().panels = names)
                                });
                            }
                            seen = true;
                            gone = 0;
                        }
                    }
                    if late || gone >= GONE_FOR {
                        giving_up = true;
                        harness::note("camera: no photo came; given up");
                        on_main(app, move |_| finish(id, Outcome::Dismissed))?;
                    }
                }
            }
        }
    }

    fn keep(shell: &Shell, place: &Place, pictures: &[Picture]) -> (Vec<String>, Option<String>) {
        let folder = place
            .folder
            .as_deref()
            .filter(|f| !f.is_empty())
            .map(Path::new);
        let mut paths = Vec::new();
        let mut problems: Vec<String> = Vec::new();
        for picture in pictures {
            match shell
                .manager
                .attach_bytes_at(folder, &picture.name, &picture.bytes, &place.group)
            {
                Ok(path) => paths.push(path),
                Err(e) => {
                    let why = e.to_string();
                    if !problems.contains(&why) {
                        problems.push(why);
                    }
                }
            }
        }
        let error = (!problems.is_empty()).then(|| problems.join(" "));
        (paths, error)
    }

    fn kept_for(
        app: &AppHandle,
        place: &Place,
        pictures: &[Picture],
    ) -> Result<Vec<String>, String> {
        let (paths, error) = keep(&app.state::<Shell>(), place, pictures);
        match error {
            None => Ok(paths),
            Some(why) if paths.is_empty() => Err(why),
            Some(why) => {
                tell(app, place, Vec::new(), Some(why));
                Ok(paths)
            }
        }
    }

    #[derive(Clone, Serialize)]
    struct Arrived {
        paths: Vec<String>,
        folder: Option<String>,
        group: String,
        tab: Option<String>,
        error: Option<String>,
    }

    fn tell(app: &AppHandle, place: &Place, paths: Vec<String>, error: Option<String>) {
        let _ = app.emit(
            "photos",
            Arrived {
                paths,
                folder: place.folder.clone(),
                group: place.group.clone(),
                tab: place.tab.clone(),
                error,
            },
        );
    }

    fn pictures_in(pasteboard: &NSPasteboard) -> Vec<Picture> {
        let data =
            |found: Option<Retained<NSData>>| found.map(|d| d.to_vec()).filter(|b| !b.is_empty());
        let items = pasteboard
            .pasteboardItems()
            .map(|items| items.to_vec())
            .unwrap_or_default();
        let scan = items
            .iter()
            .find_map(|item| {
                PDF_TYPES
                    .iter()
                    .find_map(|kind| data(item.dataForType(&NSString::from_str(kind))))
            })
            .or_else(|| {
                PDF_TYPES
                    .iter()
                    .find_map(|kind| data(pasteboard.dataForType(&NSString::from_str(kind))))
            });
        if let Some(bytes) = scan {
            return vec![Picture {
                name: "Scan.pdf".into(),
                bytes,
            }];
        }
        let best = |read: &dyn Fn(&NSString) -> Option<Retained<NSData>>| {
            IMAGE_TYPES.iter().find_map(|(kind, ext)| {
                data(read(&NSString::from_str(kind))).map(|bytes| Picture {
                    name: format!("Photo.{ext}"),
                    bytes,
                })
            })
        };
        let pictures: Vec<Picture> = items
            .iter()
            .filter_map(|item| best(&|kind| item.dataForType(kind)))
            .collect();
        if pictures.is_empty() {
            best(&|kind| pasteboard.dataForType(kind))
                .into_iter()
                .collect()
        } else {
            pictures
        }
    }

    fn hold_for_later(taker: &Taker, pictures: Vec<Picture>) {
        let ivars = taker.ivars();
        ivars.tries.set(ivars.tries.get() + 1);
        let mut held = ivars.held.borrow_mut();
        if let Some(earlier) = held.as_mut() {
            earlier.extend(pictures);
            return;
        }
        *held = Some(pictures);
        drop(held);
        let modes = NSArray::from_slice(&[unsafe { NSRunLoopCommonModes }]);
        let nothing: Option<&AnyObject> = None;
        let _: () = unsafe {
            msg_send![taker, performSelector: sel!(arriveHeld:), withObject: nothing, afterDelay: RETRY_AFTER_S, inModes: &*modes]
        };
    }

    fn arrive(taker: &Taker, pictures: Vec<Picture>) -> bool {
        let ivars = taker.ivars();
        let readable = !pictures.is_empty();
        let claimed = KEPT.with(|kept| {
            kept.try_borrow_mut().ok().map(|mut kept| {
                if kept.waiting.as_ref().is_some_and(|w| w.id == ivars.id) {
                    kept.armed = false;
                    kept.waiting.take()
                } else {
                    None
                }
            })
        });
        let pictures = match claimed {
            None if ivars.tries.get() < RETRIES => {
                hold_for_later(taker, pictures);
                return readable;
            }
            None => pictures,
            Some(Some(waiting)) => {
                let outcome = if readable {
                    Outcome::Taken(pictures)
                } else {
                    Outcome::Failed(UNREADABLE.into())
                };
                match waiting.reply.send(outcome) {
                    Ok(()) => {
                        ivars.tries.set(0);
                        return readable;
                    }
                    Err(SendError(Outcome::Taken(pictures))) => pictures,
                    Err(_) => Vec::new(),
                }
            }
            Some(None) => pictures,
        };
        ivars.tries.set(0);
        late(ivars.place.clone(), pictures)
    }

    fn late(place: Place, pictures: Vec<Picture>) -> bool {
        let Some(app) = APP.get().cloned() else {
            return false;
        };
        let readable = !pictures.is_empty();
        harness::note("camera: a picture came after its take ended; kept for its tab");
        std::thread::spawn(move || {
            let (paths, error) = if pictures.is_empty() {
                (Vec::new(), Some(UNREADABLE.to_owned()))
            } else {
                keep(&app.state::<Shell>(), &place, &pictures)
            };
            tell(&app, &place, paths, error);
        });
        readable
    }

    fn describe(menu: &NSMenu) -> Value {
        Value::from(
            menu.itemArray()
                .iter()
                .map(|item| {
                    json!({
                        "title": item.title().to_string(),
                        "enabled": item.isEnabled(),
                        "hidden": item.isHidden(),
                        "separator": item.isSeparatorItem(),
                        "action": item.action().map(|a| a.name().to_string_lossy().into_owned()),
                    })
                })
                .collect::<Vec<_>>(),
        )
    }

    fn closed_by_harness(menu: &NSMenu) {
        let items = describe(menu);
        harness::note(&format!("camera: menu shown with {items}"));
        KEPT.with(|kept| {
            if let Ok(mut kept) = kept.try_borrow_mut() {
                kept.seen["items"] = items;
                kept.seen["size"] = json!([menu.size().width, menu.size().height]);
            }
        });
        menu.cancelTracking();
    }

    fn name_of(answer: *mut AnyObject, webview: *const AnyObject) -> Value {
        if answer.is_null() {
            return Value::Null;
        }
        if std::ptr::eq(answer as *const AnyObject, webview) {
            return "web view".into();
        }
        let class = unsafe { &*answer }.class();
        if class == Taker::class() {
            let taker = unsafe { &*(answer as *const Taker) };
            return json!({ "taker": taker.ivars().id, "tab": taker.ivars().place.tab });
        }
        class.name().to_string_lossy().into_owned().into()
    }

    fn deliver(
        ctx: &Ctx,
        bytes: Vec<u8>,
        kind: &str,
        to: &str,
        tab: Option<String>,
    ) -> Result<Value, String> {
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        pasteboard.clearContents();
        let data = NSData::with_bytes(&bytes);
        let put = |types: &[&str]| -> Retained<NSPasteboardItem> {
            let item = NSPasteboardItem::new();
            for kind in types {
                item.setData_forType(&data, &NSString::from_str(kind));
            }
            item
        };
        let items = match kind {
            "png" => vec![put(&["public.png"])],
            "jpeg" => vec![put(&["public.jpeg"])],
            "heif" => vec![put(&["public.heif"])],
            "tiff" => vec![put(&["public.tiff"])],
            "pdf" => vec![put(&["com.adobe.pdf"])],
            "png+tiff" => vec![put(&["public.png", "public.tiff"])],
            "two" => vec![put(&["public.png"]), put(&["public.png"])],
            "pdf+png" => vec![put(&["com.adobe.pdf"]), put(&["public.png"])],
            "text" => vec![put(&["public.utf8-plain-text"])],
            other => return Err(format!("no such kind: {other}")),
        };
        let writers: Vec<Retained<ProtocolObject<dyn NSPasteboardWriting>>> = items
            .into_iter()
            .map(ProtocolObject::from_retained)
            .collect();
        if !pasteboard.writeObjects(&NSArray::from_retained_slice(&writers)) {
            return Err("the pasteboard was not written".into());
        }
        let types: Vec<String> = pasteboard
            .types()
            .map(|types| types.iter().map(|t| t.to_string()).collect())
            .unwrap_or_default();
        let taken: bool = match to {
            "web view" => unsafe {
                msg_send![&*ctx.webview, readSelectionFromPasteboard: &*pasteboard]
            },
            _ => {
                let taker = KEPT
                    .with(|kept| {
                        let kept = kept.borrow();
                        match &tab {
                            Some(tab) => kept
                                .takers
                                .iter()
                                .rev()
                                .find(|taker| taker.ivars().place.tab.as_ref() == Some(tab))
                                .cloned(),
                            None => kept.takers.last().cloned(),
                        }
                    })
                    .ok_or("no taker")?;
                unsafe { msg_send![&*taker, readSelectionFromPasteboard: &*pasteboard] }
            }
        };
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
        Ok(json!({ "taken": taken, "types": types }))
    }

    pub fn harness(app: &AppHandle, ask: &Value) -> Result<Value, String> {
        let op = ask["op"].as_str().unwrap_or_default().to_owned();
        match op.as_str() {
            "probe" => {
                let close_after_ms = ask["close_after_ms"].as_u64().unwrap_or(1500);
                let chosen = ask["chosen"].as_bool().unwrap_or(false);
                let no_menu = ask["no_menu"].as_bool().unwrap_or(false);
                on_main(app, move |_| {
                    KEPT.with(|kept| {
                        let mut kept = kept.borrow_mut();
                        kept.probe = Some(Probe {
                            close_after_ms,
                            chosen,
                            no_menu,
                        });
                        kept.seen = Value::Null;
                        kept.asked.clear();
                        kept.panels.clear();
                    });
                    Value::Null
                })
            }
            "seen" => on_main(app, |ctx| {
                let bar = NSApplication::sharedApplication(ctx.mtm).mainMenu();
                KEPT.with(|kept| {
                    let kept = kept.borrow();
                    let in_menu_bar = match (&bar, &kept.host) {
                        (Some(bar), Some(host)) => in_bar(bar, host),
                        _ => false,
                    };
                    let waiting = kept.waiting.as_ref().map(|w| w.id);
                    let waiting_tab = kept
                        .takers
                        .iter()
                        .find(|taker| Some(taker.ivars().id) == waiting)
                        .and_then(|taker| taker.ivars().place.tab.clone());
                    let takes: Vec<Value> = kept
                        .takers
                        .iter()
                        .map(|taker| {
                            let ivars = taker.ivars();
                            json!({
                                "id": ivars.id,
                                "tab": ivars.place.tab,
                                "folder": ivars.place.folder,
                                "group": ivars.place.group,
                            })
                        })
                        .collect();
                    json!({
                        "menu": kept.seen.clone(),
                        "asked": kept.asked.clone(),
                        "panels": kept.panels.clone(),
                        "armed": kept.armed,
                        "waiting": waiting.is_some(),
                        "waiting_tab": waiting_tab,
                        "takes": takes,
                        "host_in_menu_bar": in_menu_bar,
                        "host_hidden": kept.host.as_ref().map(|h| h.isHidden()),
                        "hosts_retired": kept.retired.len() / 2,
                    })
                })
            }),
            "requestor" => {
                let kind = ask["type"].as_str().unwrap_or("public.png").to_owned();
                let arm = ask["armed"].as_bool().unwrap_or(false);
                on_main(app, move |ctx| {
                    let before = set_armed(arm);
                    let none: Option<&NSString> = None;
                    let kind = NSString::from_str(&kind);
                    let answer: *mut AnyObject = unsafe {
                        msg_send![&*ctx.webview, validRequestorForSendType: none, returnType: Some(&*kind)]
                    };
                    set_armed(before);
                    let first = ctx
                        .window
                        .firstResponder()
                        .map(|first| first.class().name().to_string_lossy().into_owned());
                    let webview = Retained::as_ptr(&ctx.webview) as *const AnyObject;
                    json!({ "answer": name_of(answer, webview), "first_responder": first })
                })
            }
            "deliver" => {
                let path = ask["path"].as_str().unwrap_or_default().to_owned();
                let kind = ask["kind"].as_str().unwrap_or("png").to_owned();
                let to = ask["to"].as_str().unwrap_or("taker").to_owned();
                let tab = ask["tab"].as_str().map(str::to_owned);
                let bytes = if kind == "text" {
                    b"not a photo".to_vec()
                } else {
                    std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?
                };
                on_main(app, move |ctx| deliver(ctx, bytes, &kind, &to, tab))?
            }
            "give_up" => on_main(app, |_| {
                let waiting = KEPT.with(|kept| kept.borrow().waiting.as_ref().map(|w| w.id));
                let given_up = waiting.is_some_and(|id| finish(id, Outcome::Dismissed));
                json!({ "given_up": given_up })
            }),
            "replace_bar" => on_main(app, |ctx| {
                let ns = NSApplication::sharedApplication(ctx.mtm);
                let host = KEPT.with(|kept| kept.borrow().host.clone());
                let Some(old) = ns.mainMenu() else {
                    return Value::Null;
                };
                let fresh = NSMenu::new(ctx.mtm);
                for item in old.itemArray().to_vec() {
                    if host
                        .as_deref()
                        .is_some_and(|host| std::ptr::eq(host, &*item))
                    {
                        continue;
                    }
                    old.removeItem(&item);
                    fresh.addItem(&item);
                }
                ns.setMainMenu(Some(&fresh));
                json!({ "items": fresh.numberOfItems() })
            }),
            other => Err(format!("no such camera op: {other}")),
        }
    }
}
