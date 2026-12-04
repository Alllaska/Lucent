//! The app icon follows the dock theme: beige, the 8 matte icon-colour themes (obsidian … cerulean) and OLED black each have their
//! own icon (`scripts/gen-app-icons.py`, from the renders in design/logo/themes), every other theme shows beige. Applied
//! at run time to the tray icon and the windows' icon; the exe / installer icon stays the bundled beige one.
//! Theme ids match `APP_ICON_THEMES` in src/engine/ThemeEngine.ts.

use tauri::image::Image;
use tauri::{AppHandle, Manager, WebviewWindow};

macro_rules! themes {
    ($($id:literal),*) => {
        /// (theme id, 32 px tray PNG, 128 px window PNG); the first one is the default.
        static THEMES: &[(&str, &[u8], &[u8])] = &[$((
            $id,
            include_bytes!(concat!("../icons/themes/", $id, "/32x32.png")),
            include_bytes!(concat!("../icons/themes/", $id, "/128x128.png")),
        )),*];
    };
}
themes!("beige", "obsidian", "cobalt", "purple", "teal", "frost", "rose", "orange", "cerulean", "black");

/// The tray and window PNGs of `theme`; a theme without its own icon (glass, midnight, …) gets beige.
fn pngs(theme: &str) -> (&'static [u8], &'static [u8]) {
    let (_, tray, window) = THEMES.iter().find(|(id, ..)| *id == theme).unwrap_or(&THEMES[0]);
    (tray, window)
}

fn decode(png: &[u8]) -> Option<Image<'static>> {
    let rgba = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
    let (width, height) = rgba.dimensions();
    Some(Image::new_owned(rgba.into_raw(), width, height))
}

fn theme(app: &AppHandle) -> String {
    app.state::<crate::AppState>().settings.read().theme.clone()
}

/// The saved theme's icon on the tray and every open window: at startup and whenever the theme changes.
/// `set_icon` only sends WM_SETICON, it never rewrites the overlays' window styles.
pub fn apply(app: &AppHandle) {
    let (tray_png, window_png) = pngs(&theme(app));
    if let (Some(tray), Some(icon)) = (app.tray_by_id(crate::TRAY_ID), decode(tray_png)) {
        let _ = tray.set_icon(Some(icon));
    }
    if let Some(icon) = decode(window_png) {
        for window in app.webview_windows().into_values() {
            let _ = window.set_icon(icon.clone());
        }
    }
}

/// A window created after `apply` (Settings, picker, setup).
pub fn apply_to(window: &WebviewWindow) {
    if let Some(icon) = decode(pngs(&theme(window.app_handle())).1) {
        let _ = window.set_icon(icon);
    }
}

#[cfg(test)]
mod tests {
    use super::{THEMES, decode, pngs};

    #[test]
    fn every_theme_decodes_and_unknown_ids_fall_back_to_beige() {
        for (id, tray, window) in THEMES {
            assert_eq!(decode(tray).map(|i| (i.width(), i.height())), Some((32, 32)), "{id} tray");
            assert_eq!(decode(window).map(|i| (i.width(), i.height())), Some((128, 128)), "{id} window");
        }
        assert_eq!(pngs("nope").0, THEMES[0].1);
        assert_eq!(pngs("teal").1, THEMES[4].2);
        assert_ne!(pngs("teal").1, THEMES[0].2);
    }
}
