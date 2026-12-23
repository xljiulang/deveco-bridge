use tauri::image::Image;

const APP_ICON_PNG: &[u8] = include_bytes!("../icons/icon.png");
const _: &str = env!("DEVECO_BRIDGE_ICON_FINGERPRINT");

pub fn load() -> tauri::Result<Image<'static>> {
    Image::from_bytes(APP_ICON_PNG)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UI_APP_ICON_PNG: &[u8] = include_bytes!("../../ui/src/assets/app-icon.png");

    #[test]
    fn icon_decodes_and_matches_the_sidebar_logo() {
        let icon = load().expect("application icon should decode");

        assert_eq!((icon.width(), icon.height()), (512, 512));
        assert_eq!(APP_ICON_PNG, UI_APP_ICON_PNG);
        let pixels = icon.rgba();
        assert_eq!(pixels[3], 0, "rounded corner should be transparent");
        assert_eq!(
            pixels[(256 * 512 + 256) * 4 + 3],
            255,
            "icon center should remain opaque"
        );
    }
}
