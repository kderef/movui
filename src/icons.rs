//! Lucide icons (assets/icons, ISC license), built into the binary.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString, Svg, prelude::*, svg};

macro_rules! icons {
    ($($name:literal),* $(,)?) => {
        &[$((concat!("icons/", $name, ".svg"), include_bytes!(concat!("../assets/icons/", $name, ".svg")))),*]
    };
}

const ICONS: &[(&str, &[u8])] = icons![
    "arrow-down-to-line",
    "arrow-right",
    "ban",
    "circle-check",
    "circle-x",
    "clock",
    "file",
    "file-text",
    "folder",
    "folder-input",
    "folder-open",
    "loader",
    "play",
    "refresh-cw",
    "scroll-text",
    "settings",
    "square",
    "timer",
    "trash",
    "triangle-alert",
];

/// Lets gpui load the icons above by path, e.g. `icons/folder.svg`.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICONS
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, data)| Cow::Borrowed(*data)))
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(ICONS.iter().map(|(p, _)| (*p).into()).collect())
    }
}

/// A 16px icon. gpui needs an explicit color, it isn't inherited from the parent.
pub fn icon(name: &'static str, color: u32) -> Svg {
    svg()
        .path(format!("icons/{name}.svg"))
        .size_4()
        .flex_none()
        .text_color(gpui::rgb(color))
}
