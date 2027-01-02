use std::cell::RefCell;
use std::path::PathBuf;

use mg_core::Manager;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadOnly;
use objc2_app_kit::NSSharingServicePicker;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL};
use tauri::{Manager as _, WebviewWindow};

use crate::webkit;

thread_local! {
    static OPEN: RefCell<Option<Retained<NSSharingServicePicker>>> = const { RefCell::new(None) };
}

#[tauri::command(async)]
pub fn share_file(
    window: WebviewWindow,
    folder: PathBuf,
    path: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let manager = window.state::<Manager>();
    let file = manager.shareable_at(&folder, &path)?;
    webkit::on_view(&window, move |view, _| {
        let file = NSURL::fileURLWithPath(&NSString::from_str(&file.to_string_lossy()));
        let files = NSArray::from_slice(&[&*file as &AnyObject]);
        let picker = unsafe { NSSharingServicePicker::initWithItems(view.mtm().alloc(), &files) };
        let from = NSRect::new(
            NSPoint::new(x, y),
            NSSize::new(width.max(1.0), height.max(1.0)),
        );
        picker.showRelativeToRect_ofView_preferredEdge(from, view, NSRectEdge::MinY);
        OPEN.set(Some(picker));
    })
}
