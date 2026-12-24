use objc2::msg_send;
use objc2::runtime::AnyClass;
use objc2_app_kit::{NSColor, NSWorkspace};
use objc2_foundation::{ns_string, NSNumber};
use serde::{Deserialize, Serialize};
use tauri::window::{Effect, EffectsBuilder};
use tauri::{Theme, WebviewWindow};

use crate::{plain, webkit};

#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Material {
    Frosted,
    Liquid,
}

#[derive(Serialize)]
pub struct GlassState {
    can: bool,
    liquid: bool,
    reduce: bool,
}

#[tauri::command]
pub fn glass_state() -> GlassState {
    let workspace = NSWorkspace::sharedWorkspace();
    GlassState {
        can: true,
        liquid: AnyClass::get(c"NSGlassEffectView").is_some(),
        reduce: workspace.accessibilityDisplayShouldReduceTransparency()
            || workspace.accessibilityDisplayShouldIncreaseContrast(),
    }
}

#[tauri::command]
pub fn set_glass(
    window: WebviewWindow,
    material: Option<Material>,
    dark: Option<bool>,
) -> Result<(), String> {
    let Some(material) = material else {
        plain(window.set_effects(None))?;
        clear(&window, false)?;
        return plain(window.set_theme(None));
    };
    plain(window.set_theme(dark.map(|dark| if dark { Theme::Dark } else { Theme::Light })))?;
    clear(&window, true)?;
    let glass = match material {
        Material::Frosted => Effect::LiquidGlassRegular,
        Material::Liquid => Effect::LiquidGlassClear,
    };
    let effects = EffectsBuilder::new()
        .effect(glass)
        .effect(Effect::UnderWindowBackground);
    plain(window.set_effects(effects.build()))
}

fn clear(window: &WebviewWindow, see_through: bool) -> Result<(), String> {
    webkit::on_view(window, move |view, window| {
        let ground = if see_through {
            NSColor::clearColor()
        } else {
            NSColor::windowBackgroundColor()
        };
        window.setOpaque(!see_through);
        window.setBackgroundColor(Some(&ground));
        let draws = NSNumber::new_bool(!see_through);
        let _: () =
            unsafe { msg_send![view, setValue: &*draws, forKey: ns_string!("drawsBackground")] };
    })
}
