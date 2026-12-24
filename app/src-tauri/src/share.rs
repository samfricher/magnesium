use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadOnly;
use objc2_app_kit::NSSharingServicePicker;
use objc2_foundation::{NSArray, NSPoint, NSRect, NSRectEdge, NSSize, NSString, NSURL};
use tauri::{State, WebviewWindow};

use crate::{plain, webkit, Shell};

thread_local! {
    static OPEN: RefCell<Option<Retained<NSSharingServicePicker>>> = const { RefCell::new(None) };
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)]
pub fn share_file(
    window: WebviewWindow,
    shell: State<'_, Shell>,
    folder: Option<String>,
    path: String,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Result<(), String> {
    let file = plain(
        shell
            .manager
            .shareable_at(mg_core::commands::named(&folder), &path),
    )?;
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
