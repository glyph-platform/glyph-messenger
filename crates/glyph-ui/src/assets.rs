use anyhow::anyhow;
use gpui::{AssetSource, Result, SharedString};
use std::borrow::Cow;

#[derive(rust_embed::RustEmbed)]
#[folder = "assets"]
#[include = "icons/**/*.svg"]
pub struct AllAssets;

impl AssetSource for AllAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path.is_empty() {
            return Ok(None);
        }
        Self::get(path)
            .map(|file| Some(file.data))
            .ok_or_else(|| anyhow!("could not find asset at path \"{}\"", path))
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        Ok(Self::iter()
            .filter_map(|name| name.starts_with(path).then(|| name.into()))
            .collect())
    }
}

pub use AllAssets as Assets;

#[macro_export]
macro_rules! icon_assets {
    ($vis:vis $name:ident, [$($icon:ident),* $(,)?]) => {
        #[derive(Clone, Copy, Debug, Default)]
        $vis struct $name;

        impl $name {
            pub fn load(&self, path: &str) -> $crate::gpui::Result<Option<::std::borrow::Cow<'static, [u8]>>> {
                $crate::assets::AllAssets.load(path)
            }

            pub fn list(&self, path: &str) -> $crate::gpui::Result<::std::vec::Vec<$crate::gpui::SharedString>> {
                $crate::assets::AllAssets.list(path)
            }
        }
    };
}

pub use crate::icon_assets;
