use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, Render, Window, div,
};

use crate::focus::NavFocusable;
use crate::route::{NavEntry, RouteConfig};

/// Stack-based hierarchical navigator (`StackNavigator`).
///
/// Inspired by Kotlin Decompose's `StackNavigation`:
/// - Maintains a history stack of screen entries (`NavEntry<C, V>`).
/// - Manages subscription lifetimes automatically via RAII.
/// - Prevents duplicate top pushes and provides declarative reconciliation (`sync_stack`).
pub struct StackNavigator<C: RouteConfig, V: Render + 'static> {
    entries: Vec<NavEntry<C, V>>,
}

impl<C: RouteConfig, V: Render + 'static> Default for StackNavigator<C, V> {
    fn default() -> Self {
        Self::new_empty()
    }
}

impl<C: RouteConfig, V: Render + 'static> StackNavigator<C, V> {
    /// Creates an empty stack navigator.
    pub fn new_empty() -> Self {
        Self {
            entries: Vec::new(),
        }
    }

    /// Initializes a stack navigator with a root route.
    pub fn new<P: 'static, O: 'static>(
        root_config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) -> Self
    where
        V: EventEmitter<O>,
    {
        let mut navigator = Self::new_empty();
        navigator.push(root_config, cx, factory, on_output);
        navigator
    }

    /// Initializes a stack navigator with a root route without output events.
    pub fn new_simple<P: 'static>(
        root_config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
    ) -> Self {
        let mut navigator = Self::new_empty();
        navigator.push_simple(root_config, cx, factory);
        navigator
    }

    /// Pushes a new configuration onto the stack.
    ///
    /// - Safeguards against duplicate top entries (`current_config() == Some(&config)`).
    /// - Instantiates `Entity<V>` via the provided factory.
    /// - Automatically subscribes the parent to the child's `EventEmitter<O>` events.
    /// - Triggers `cx.notify()`.
    ///
    /// Returns `true` if pushed, `false` if rejected as a duplicate.
    pub fn push<P: 'static, O: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        mut on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) -> bool
    where
        V: EventEmitter<O>,
    {
        if self.current_config() == Some(&config) {
            return false;
        }

        let entity = cx.new(|cx| factory(&config, cx));
        let subscription = cx.subscribe(&entity, move |parent, child, event: &O, cx| {
            on_output(parent, child, event, cx);
        });

        self.entries
            .push(NavEntry::new(config, entity, Some(subscription)));
        cx.notify();
        true
    }

    /// Pushes a new configuration without subscribing to events.
    pub fn push_simple<P: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
    ) -> bool {
        if self.current_config() == Some(&config) {
            return false;
        }

        let entity = cx.new(|cx| factory(&config, cx));
        self.entries.push(NavEntry::new(config, entity, None));
        cx.notify();
        true
    }

    /// Pushes a new configuration and transfers focus to it.
    pub fn push_and_focus<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) -> bool
    where
        V: EventEmitter<O> + NavFocusable,
    {
        if self.push(config, cx, factory, on_output) {
            self.focus_active(window, cx);
            true
        } else {
            false
        }
    }

    /// Pushes a new configuration with access to `Window`.
    pub fn push_in<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Window, &mut Context<V>) -> V,
        mut on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Window, &mut Context<P>) + 'static,
    ) -> bool
    where
        V: EventEmitter<O>,
    {
        if self.current_config() == Some(&config) {
            return false;
        }

        let entity = cx.new(|cx| factory(&config, window, cx));
        let subscription = cx.subscribe_in(&entity, window, move |parent, child, event: &O, window, cx| {
            on_output(parent, child.clone(), event, window, cx);
        });

        self.entries
            .push(NavEntry::new(config, entity, Some(subscription)));
        cx.notify();
        true
    }

    /// Pushes a new configuration with `Window` access and transfers focus.
    pub fn push_and_focus_in<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Window, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Window, &mut Context<P>) + 'static,
    ) -> bool
    where
        V: EventEmitter<O> + NavFocusable,
    {
        if self.push_in(config, window, cx, factory, on_output) {
            self.focus_active(window, cx);
            true
        } else {
            false
        }
    }

    /// Pops the top screen from the stack if there is more than 1 screen.
    ///
    /// The popped `NavEntry` is dropped, immediately cancelling its subscription.
    /// Calls `cx.notify()`.
    /// Returns `true` if a screen was popped, `false` if at the root.
    pub fn pop<P: 'static>(&mut self, cx: &mut Context<P>) -> bool {
        if self.entries.len() > 1 {
            self.entries.pop();
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Pops the top screen and transfers focus to the new top screen.
    pub fn pop_and_focus<P: 'static>(&mut self, window: &mut Window, cx: &mut Context<P>) -> bool
    where
        V: NavFocusable,
    {
        if self.pop(cx) {
            self.focus_active(window, cx);
            true
        } else {
            false
        }
    }

    /// Replaces the top entry with a new configuration.
    pub fn replace_top<P: 'static, O: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) where
        V: EventEmitter<O>,
    {
        if !self.entries.is_empty() {
            self.entries.pop();
        }
        self.push(config, cx, factory, on_output);
    }

    /// Clears all screens from the stack.
    pub fn clear<P: 'static>(&mut self, cx: &mut Context<P>) {
        if !self.entries.is_empty() {
            self.entries.clear();
            cx.notify();
        }
    }

    /// Pops the top screen, allowing the stack to become empty if only 1 screen remains.
    pub fn pop_or_clear<P: 'static>(&mut self, cx: &mut Context<P>) -> bool {
        if !self.entries.is_empty() {
            self.entries.pop();
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Clears the entire stack and pushes the given configuration as the new root.
    pub fn clear_and_push<P: 'static, O: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) where
        V: EventEmitter<O>,
    {
        self.entries.clear();
        self.push(config, cx, factory, on_output);
    }

    /// Pops all screens down to the root screen.
    pub fn pop_to_root<P: 'static>(&mut self, cx: &mut Context<P>) -> bool {
        if self.entries.len() > 1 {
            self.entries.truncate(1);
            cx.notify();
            true
        } else {
            false
        }
    }

    /// Declarative reconciliation of the navigation stack.
    ///
    /// Accepts a target slice `&[C]`:
    /// - Reuses existing live `Entity<V>` (and their active subscriptions) for matching configs.
    /// - Creates only new entries for configs not previously present in the stack.
    /// - Drops removed entries, cancelling subscriptions via RAII.
    /// - Updates stack order to match `target`.
    pub fn sync_stack<P: 'static, O: 'static>(
        &mut self,
        target: &[C],
        cx: &mut Context<P>,
        mut factory: impl FnMut(&C, &mut Context<V>) -> V,
        on_output: impl Fn(&mut P, Entity<V>, &O, &mut Context<P>) + 'static + Clone,
    ) where
        V: EventEmitter<O>,
    {
        if target.is_empty() {
            self.entries.clear();
            cx.notify();
            return;
        }

        let mut old_entries = std::mem::take(&mut self.entries);
        let mut new_entries = Vec::with_capacity(target.len());

        for config in target {
            // Find existing matching entry by config
            if let Some(pos) = old_entries.iter().position(|e| &e.config == config) {
                new_entries.push(old_entries.swap_remove(pos));
            } else {
                // Instantiate new entity and subscribe
                let entity = cx.new(|cx| factory(config, cx));
                let cb = on_output.clone();
                let sub = cx.subscribe(&entity, move |parent, child, event: &O, cx| {
                    cb(parent, child, event, cx);
                });
                new_entries.push(NavEntry::new(config.clone(), entity, Some(sub)));
            }
        }

        self.entries = new_entries;
        cx.notify();
    }

    /// Requests focus on the currently active screen.
    pub fn focus_active(&self, window: &mut Window, cx: &mut App) -> bool
    where
        V: NavFocusable,
    {
        if let Some(entry) = self.entries.last() {
            if let Some(handle) = entry.entity.read(cx).focus_handle(cx) {
                window.focus(&handle, cx);
                return true;
            }
        }
        false
    }

    /// Returns `true` if there is a screen to pop back to.
    pub fn can_go_back(&self) -> bool {
        self.entries.len() > 1
    }

    /// Returns the configuration of the top screen.
    pub fn current_config(&self) -> Option<&C> {
        self.entries.last().map(|e| &e.config)
    }

    /// Returns the live entity of the top screen.
    pub fn active_entity(&self) -> Option<&Entity<V>> {
        self.entries.last().map(|e| &e.entity)
    }

    /// Returns the total number of screens in the stack.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns `true` if the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Returns a list of all route configurations currently in the stack.
    pub fn stack_configs(&self) -> Vec<C> {
        self.entries.iter().map(|e| e.config.clone()).collect()
    }

    /// Renders the currently active (top) screen of the stack.
    pub fn render_active(&self) -> AnyElement {
        if let Some(entry) = self.entries.last() {
            entry.entity.clone().into_any_element()
        } else {
            div().into_any_element()
        }
    }
}
