use gpui_kit::{App, FocusHandle, Window};

/// Trait for components that can participate in automatic navigation focus management.
pub trait NavFocusable {
    /// Returns the primary `FocusHandle` for this component.
    fn focus_handle(&self, _cx: &App) -> Option<FocusHandle> {
        None
    }
}

/// Helper extension trait to focus focusable entities or values.
pub trait WindowFocusExt {
    /// Requests focus on the given focusable target.
    fn focus_target<F: NavFocusable>(&mut self, target: &F, cx: &mut App) -> bool;
}

impl WindowFocusExt for Window {
    fn focus_target<F: NavFocusable>(&mut self, target: &F, cx: &mut App) -> bool {
        if let Some(handle) = target.focus_handle(cx) {
            self.focus(&handle, cx);
            true
        } else {
            false
        }
    }
}
