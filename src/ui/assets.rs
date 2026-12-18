//! The icons, built into the binary.

use std::borrow::Cow;

use gpui::{AssetSource, Result, SharedString};

pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        let bytes: &[u8] = match path {
            "icons/preview.svg" => include_bytes!("../../assets/icons/preview.svg"),
            "icons/save.svg" => include_bytes!("../../assets/icons/save.svg"),
            "icons/open.svg" => include_bytes!("../../assets/icons/open.svg"),
            "icons/font.svg" => include_bytes!("../../assets/icons/font.svg"),
            _ => return Ok(None),
        };
        Ok(Some(Cow::Borrowed(bytes)))
    }

    fn list(&self, _: &str) -> Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}
