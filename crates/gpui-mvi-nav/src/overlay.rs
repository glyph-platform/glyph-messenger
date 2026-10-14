use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle,
    IntoElement, ParentElement, Render, Styled, Window, div, rgba,
};

use crate::focus::NavFocusable;
use crate::route::{NavEntry, RouteConfig};

/// Modal overlay navigator for dialogs, sheets, and popups (`OverlayNavigator`).
///
/// Features:
/// - Supports stacked modal dialogs.
/// - Automatically captures focus on presentation and restores previous focus on dismissal.
/// - Provides backdrop dimming layer with outside-click dismissal.
/// - Automatically cancels child subscriptions when dismissed via RAII.
pub struct OverlayNavigator<C: RouteConfig, V: Render + 'static> {
    entries: Vec<NavEntry<C, V>>,
    saved_focus: Option<FocusHandle>,
}

impl<C: RouteConfig, V: Render + 'static> Default for OverlayNavigator<C, V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C: RouteConfig, V: Render + 'static> OverlayNavigator<C, V> {
    /// Creates an empty overlay navigator.
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            saved_focus: None,
        }
    }

    /// Presents a new modal dialog on top of the overlay stack.
    pub fn present<P: 'static, O: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        mut on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) where
        V: EventEmitter<O>,
    {
        let entity = cx.new(|cx| factory(&config, cx));
        let subscription = cx.subscribe(&entity, move |parent, child, event: &O, cx| {
            on_output(parent, child, event, cx);
        });

        self.entries
            .push(NavEntry::new(config, entity, Some(subscription)));
        cx.notify();
    }

    /// Presents a modal dialog and transfers keyboard focus to it.
    ///
    /// Saves the current focused element to restore it once the overlay stack is dismissed.
    pub fn present_and_focus<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) where
        V: EventEmitter<O> + NavFocusable,
    {
        if self.saved_focus.is_none() {
            self.saved_focus = window.focused(cx);
        }

        self.present(config, cx, factory, on_output);

        if let Some(top) = self.entries.last() {
            if let Some(handle) = top.entity.read(cx).focus_handle(cx) {
                window.focus(&handle, cx);
            }
        }
    }

    /// Presents a new modal dialog with access to `Window`.
    pub fn present_in<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Window, &mut Context<V>) -> V,
        mut on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) where
        V: EventEmitter<O>,
    {
        let entity = cx.new(|cx| factory(&config, window, cx));
        let subscription = cx.subscribe(&entity, move |parent, child, event: &O, cx| {
            on_output(parent, child, event, cx);
        });

        self.entries
            .push(NavEntry::new(config, entity, Some(subscription)));
        cx.notify();
    }

    /// Presents a modal dialog with `Window` access and transfers keyboard focus.
    pub fn present_and_focus_in<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Window, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) where
        V: EventEmitter<O> + NavFocusable,
    {
        if self.saved_focus.is_none() {
            self.saved_focus = window.focused(cx);
        }

        self.present_in(config, window, cx, factory, on_output);

        if let Some(top) = self.entries.last() {
            if let Some(handle) = top.entity.read(cx).focus_handle(cx) {
                window.focus(&handle, cx);
            }
        }
    }

    /// Dismisses the top-most modal overlay.
    ///
    /// Returns `true` if an overlay was dismissed, `false` if the stack was empty.
    pub fn dismiss_top<P: 'static>(&mut self, cx: &mut Context<P>) -> bool {
        if self.entries.pop().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Dismisses the top modal and restores focus to the previously focused element
    /// once the overlay stack is completely cleared.
    pub fn dismiss_top_and_restore_focus<P: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<P>,
    ) -> bool {
        let dismissed = self.dismiss_top(cx);
        if dismissed && self.entries.is_empty() {
            if let Some(handle) = self.saved_focus.take() {
                window.focus(&handle, cx);
            }
        }
        dismissed
    }

    /// Dismisses all overlays matching the specified configuration.
    pub fn dismiss_by_config<P: 'static>(&mut self, config: &C, cx: &mut Context<P>) -> bool {
        let initial_len = self.entries.len();
        self.entries.retain(|e| &e.config != config);
        if self.entries.len() != initial_len {
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Dismisses all open overlays.
    pub fn dismiss_all<P: 'static>(&mut self, cx: &mut Context<P>) {
        if !self.entries.is_empty() {
            self.entries.clear();
            self.saved_focus = None;
            cx.notify();
        }
    }

    /// Returns `true` if at least one overlay is presented.
    pub fn is_presented(&self) -> bool {
        !self.entries.is_empty()
    }

    /// Returns `true` if no overlay is currently presented.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns the configuration of the top modal.
    pub fn top_config(&self) -> Option<&C> {
        self.entries.last().map(|e| &e.config)
    }

    /// Returns the entity of the top modal.
    pub fn top_entity(&self) -> Option<&Entity<V>> {
        self.entries.last().map(|e| &e.entity)
    }

    /// Total number of stacked overlays.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Renders the modal overlay layer:
    /// - Dimmed semi-transparent backdrop.
    /// - Centered modal container with click-propagation protection.
    /// - Optional dismiss-on-backdrop callback.
    pub fn render_overlay(
        &self,
        on_dismiss_backdrop: Option<impl Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    ) -> Option<AnyElement> {
        let top_entry = self.entries.last()?;
        let child_element = top_entry.entity.clone();

        let mut backdrop = div()
            .id("modal-backdrop")
            .absolute()
            .inset_0()
            .bg(rgba(0x00000080))
            .flex()
            .items_center()
            .justify_center();

        if let Some(on_dismiss) = on_dismiss_backdrop {
            backdrop = backdrop.on_click(on_dismiss);
        }

        // Inner card stops event bubbling to backdrop
        let modal_card = div()
            .id("modal-card-content")
            .on_click(|_event, _window, cx| {
                cx.stop_propagation();
            })
            .child(child_element);

        Some(backdrop.child(modal_card).into_any_element())
    }
}
