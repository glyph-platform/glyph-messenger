//! Professional v2 proportions, shared by navigation and pane allocation.
use gpui::{Pixels, Window};
pub(crate) fn navigation_is_expanded(window: &Window, preference: Option<bool>) -> bool {
    preference.unwrap_or_else(|| window.viewport_size().width >= window.rem_size() * 76.)
}
pub(crate) fn navigation_width(window: &Window, preference: Option<bool>) -> Pixels {
    window.rem_size()
        * if navigation_is_expanded(window, preference) { 192. / 14. } else { 64. / 14. }
}
