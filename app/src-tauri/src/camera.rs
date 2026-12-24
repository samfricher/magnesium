use std::cell::{Cell, OnceCell};
use std::sync::OnceLock;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Imp, Method, NSObject, Sel};
use objc2::{define_class, msg_send, sel, DefinedClass, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSApplication, NSMenu, NSMenuItem, NSMenuItemImportFromDeviceIdentifier, NSPasteboard,
    NSServicesMenuRequestor, NSUserInterfaceItemIdentification, NSView,
};
use objc2_foundation::{NSArray, NSObjectProtocol, NSPoint, NSString};
use tauri::async_runtime::{channel, Sender};
use tauri::{State, WebviewWindow};

use crate::{plain, webkit, Shell};

const NO_DEVICE: &str = "No iPhone or iPad is near enough to take the photo. It needs to be signed in to your Apple Account, with Wi-Fi and Bluetooth on.";
const UNREADABLE: &str = "The photo from your iPhone or iPad came in a form that cannot be kept. Take it again, or attach it as a file.";
const NAMED_BY_TYPE: [(&str, &str); 6] = [
    ("com.adobe.pdf", "Scan.pdf"),
    ("public.heic", "Photo.heic"),
    ("public.heif", "Photo.heif"),
    ("public.jpeg", "Photo.jpg"),
    ("public.png", "Photo.png"),
    ("public.tiff", "Photo.tiff"),
];
const OLD_TYPE_NAMES: [&str; 3] = [
    "Apple PDF pasteboard type",
    "Apple PNG pasteboard type",
    "NeXT TIFF v4.0 pasteboard type",
];

struct Picture {
    name: &'static str,
    bytes: Vec<u8>,
}

type Taken = Result<Vec<Picture>, String>;

type Requestor = unsafe extern "C-unwind" fn(
    *mut AnyObject,
    Sel,
    *mut NSString,
    *mut NSString,
) -> *mut AnyObject;

static WEBKITS_OWN: OnceLock<Requestor> = OnceLock::new();

thread_local! {
    static IMPORT: OnceCell<Retained<NSMenuItem>> = const { OnceCell::new() };
    static TAKER: Cell<Option<&'static Taker>> = const { Cell::new(None) };
    static ARMED: Cell<bool> = const { Cell::new(false) };
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "MagnesiumPhotoTaker"]
    #[ivars = Sender<Taken>]
    struct Taker;

    unsafe impl NSObjectProtocol for Taker {}

    unsafe impl NSServicesMenuRequestor for Taker {
        #[unsafe(method(readSelectionFromPasteboard:))]
        fn read_selection(&self, pasteboard: &NSPasteboard) -> bool {
            if TAKER.get().is_some_and(|taker| std::ptr::eq(taker, self)) {
                ARMED.set(false);
            }
            let pictures = pictures_in(pasteboard);
            let readable = !pictures.is_empty();
            let taken = if readable { Ok(pictures) } else { Err(UNREADABLE.into()) };
            let _ = self.ivars().try_send(taken);
            readable
        }

        #[unsafe(method(writeSelectionToPasteboard:types:))]
        fn write_selection(&self, _pasteboard: &NSPasteboard, _types: &NSArray<NSString>) -> bool {
            false
        }
    }

    impl Taker {
        #[unsafe(method(validRequestorForSendType:returnType:))]
        fn valid_requestor(&self, send: Option<&NSString>, wanted: Option<&NSString>) -> *mut AnyObject {
            if takes(send, wanted) {
                self as *const Taker as *mut AnyObject
            } else {
                std::ptr::null_mut()
            }
        }
    }
);

fn set_taker(mtm: MainThreadMarker, reply: Sender<Taken>) {
    let taker = Taker::alloc(mtm).set_ivars(reply);
    let taker: Retained<Taker> = unsafe { msg_send![super(taker), init] };
    let kept_for_appkit = unsafe { &*Retained::into_raw(taker) };
    TAKER.set(Some(kept_for_appkit));
}

fn type_names() -> impl Iterator<Item = &'static str> {
    let named = NAMED_BY_TYPE.iter().map(|(kind, _)| *kind);
    named.chain(OLD_TYPE_NAMES)
}

fn takes(send: Option<&NSString>, wanted: Option<&NSString>) -> bool {
    let wanted = wanted.map(NSString::to_string);
    send.is_none() && wanted.is_some_and(|wanted| type_names().any(|kind| kind == wanted))
}

fn pictures_in(pasteboard: &NSPasteboard) -> Vec<Picture> {
    let items = pasteboard.pasteboardItems();
    let items = items.iter().flat_map(|items| items.iter());
    let pictures = items.filter_map(|item| {
        NAMED_BY_TYPE.iter().find_map(|(kind, name)| {
            let bytes = item.dataForType(&NSString::from_str(kind))?.to_vec();
            (!bytes.is_empty()).then_some(Picture { name, bytes })
        })
    });
    pictures.collect()
}

unsafe extern "C-unwind" fn requestor(
    view: *mut AnyObject,
    cmd: Sel,
    send: *mut NSString,
    wanted: *mut NSString,
) -> *mut AnyObject {
    let ours = ARMED.get() && unsafe { takes(send.as_ref(), wanted.as_ref()) };
    match (TAKER.get().filter(|_| ours), WEBKITS_OWN.get()) {
        (Some(taker), _) => taker as *const Taker as *mut AnyObject,
        (None, Some(own)) => unsafe { own(view, cmd, send, wanted) },
        (None, None) => std::ptr::null_mut(),
    }
}

fn answer_for(view: &NSView) {
    let name = sel!(validRequestorForSendType:returnType:);
    let class: &AnyClass = unsafe { msg_send![view, class] };
    let Some(method) = class.instance_method(name) else {
        return;
    };
    unsafe {
        let own = std::mem::transmute::<Imp, Requestor>(method.implementation());
        let _ = WEBKITS_OWN.set(own);
        objc2::ffi::class_replaceMethod(
            class as *const AnyClass as *mut AnyClass,
            name,
            std::mem::transmute::<Requestor, Imp>(requestor),
            objc2::ffi::method_getTypeEncoding(method as *const Method),
        );
    }
}

fn import_item(view: &NSView) -> Option<Retained<NSMenuItem>> {
    let made = IMPORT.with(|item| item.get().cloned());
    if made.is_some() {
        return made;
    }
    let mtm = view.mtm();
    let app = NSApplication::sharedApplication(mtm);
    let bar = app.mainMenu()?;
    let kinds: Vec<_> = type_names().map(NSString::from_str).collect();
    app.registerServicesMenuSendTypes_returnTypes(
        &NSArray::new(),
        &NSArray::from_retained_slice(&kinds),
    );
    if TAKER.get().is_none() {
        set_taker(mtm, channel(1).0);
    }
    answer_for(view);
    let import = NSMenuItem::new(mtm);
    import.setTitle(&NSString::from_str("Import from iPhone or iPad"));
    import.setIdentifier(Some(unsafe { NSMenuItemImportFromDeviceIdentifier }));
    let inner = NSMenu::new(mtm);
    inner.addItem(&import);
    let hidden = NSMenuItem::new(mtm);
    hidden.setTitle(&NSString::from_str("Camera"));
    hidden.setSubmenu(Some(&inner));
    hidden.setHidden(true);
    bar.addItem(&hidden);
    app.setMainMenu(None);
    app.setMainMenu(Some(&bar));
    IMPORT.with(|item| item.set(import.clone())).ok()?;
    Some(import)
}

fn device_menu(view: &NSView) -> Option<Retained<NSMenu>> {
    let import = import_item(view)?;
    let before = ARMED.replace(true);
    let devices = import.submenu();
    if let Some(devices) = &devices {
        devices.update();
    }
    ARMED.set(before);
    devices
}

fn actions(devices: &NSMenu) -> Vec<String> {
    let items = devices.itemArray().to_vec();
    let sections = items.split(|item| item.isSeparatorItem());
    let actions = sections.flat_map(|section| {
        let shown = section.iter().filter(|item| !item.isHidden());
        shown.enumerate().filter(|(at, item)| {
            let heading = *at == 0 && !item.isEnabled();
            !heading && item.action().is_some()
        })
    });
    actions.map(|(_, item)| item.title().to_string()).collect()
}

#[tauri::command(async)]
pub fn camera_devices(window: WebviewWindow) -> Result<Vec<String>, String> {
    webkit::ask_view(&window, |view| {
        device_menu(view).map(|devices| actions(&devices))
    })
    .map(Option::unwrap_or_default)
}

fn choose_from(devices: &NSMenu, view: &NSView, at: NSPoint) -> bool {
    let last = devices.itemArray().to_vec().into_iter().rev();
    let trailing: Vec<_> = last.take_while(|item| item.isSeparatorItem()).collect();
    trailing.iter().for_each(|item| item.setHidden(true));
    let chosen = devices.popUpMenuPositioningItem_atLocation_inView(None, at, Some(view));
    trailing.iter().for_each(|item| item.setHidden(false));
    chosen
}

fn open_menu(view: &NSView, at: NSPoint, reply: Sender<Taken>) {
    set_taker(view.mtm(), reply.clone());
    ARMED.set(true);
    let devices = device_menu(view).filter(|devices| !actions(devices).is_empty());
    let nothing_to_wait_for = match devices {
        Some(devices) if choose_from(&devices, view, at) => return,
        Some(_) => Ok(Vec::new()),
        None => Err(NO_DEVICE.into()),
    };
    ARMED.set(false);
    let _ = reply.try_send(nothing_to_wait_for);
}

#[tauri::command]
pub async fn take_photo(
    window: WebviewWindow,
    shell: State<'_, Shell>,
    x: f64,
    y: f64,
    folder: Option<String>,
    group: String,
) -> Result<Vec<String>, String> {
    let (reply, mut taken) = channel(1);
    webkit::on_view(&window, move |view, window| {
        window.makeFirstResponder(Some(view));
        open_menu(view, NSPoint::new(x, y), reply);
    })?;
    let pictures = taken.recv().await.unwrap_or(Ok(Vec::new()))?;
    let folder = mg_core::commands::named(&folder);
    let keep = |picture: Picture| {
        shell
            .manager
            .attach_bytes_at(folder, picture.name, &picture.bytes, &group)
    };
    plain(pictures.into_iter().map(keep).collect())
}

#[cfg(test)]
mod tests {
    use objc2::runtime::ProtocolObject;
    use objc2_app_kit::{NSPasteboardItem, NSPasteboardWriting};
    use objc2_foundation::NSData;

    use super::*;

    fn arriving(types: &[&str]) -> Vec<(&'static str, Vec<u8>)> {
        let items = types.iter().map(|kind| {
            let item = NSPasteboardItem::new();
            item.setData_forType(&NSData::with_bytes(b"picture"), &NSString::from_str(kind));
            ProtocolObject::<dyn NSPasteboardWriting>::from_retained(item)
        });
        let pasteboard = NSPasteboard::pasteboardWithUniqueName();
        pasteboard.clearContents();
        assert!(pasteboard.writeObjects(&NSArray::from_retained_slice(&items.collect::<Vec<_>>())));
        let pictures = pictures_in(&pasteboard);
        let _: () = unsafe { msg_send![&*pasteboard, releaseGlobally] };
        let named = pictures.into_iter().map(|each| (each.name, each.bytes));
        named.collect()
    }

    #[test]
    fn every_photo_and_scan_that_arrives_is_read_under_its_own_kind_of_name() {
        for (kind, name) in NAMED_BY_TYPE {
            assert_eq!(arriving(&[kind]), [(name, b"picture".to_vec())]);
        }
        assert_eq!(arriving(&["public.png", "public.jpeg"]).len(), 2);
        assert!(arriving(&["public.utf8-plain-text"]).is_empty());
    }
}
