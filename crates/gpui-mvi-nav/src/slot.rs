use std::collections::VecDeque;

use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, Entity, EventEmitter, IntoElement, Render, Window, div,
};

use crate::focus::NavFocusable;
use crate::route::{NavEntry, RouteConfig};

/// Single-slot replaceable panel navigator with an LRU cache (`SlotNavigator`).
///
/// Designed for messenger chat rooms, editor tabs, and detail views:
/// - Maintains one active screen and a bounded LRU cache of recently visited screens.
/// - Preserves state, scroll position, input drafts, and background tasks for cached screens.
/// - When cache exceeds `capacity`, the least recently used `NavEntry` is evicted and dropped,
///   cancelling its subscription via RAII.
pub struct SlotNavigator<C: RouteConfig, V: Render + 'static> {
    active: Option<NavEntry<C, V>>,
    cache: VecDeque<NavEntry<C, V>>,
    capacity: usize,
}

impl<C: RouteConfig, V: Render + 'static> SlotNavigator<C, V> {
    /// Creates a new slot navigator with the specified LRU cache capacity.
    pub fn new(capacity: usize) -> Self {
        Self {
            active: None,
            cache: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    /// Activates a route configuration.
    ///
    /// - If `config` is already active, returns the existing entity.
    /// - If `config` exists in the LRU cache, promotes it to active (retaining state & scroll).
    /// - If `config` is not in cache, instantiates a new entity via `factory` and subscribes to events.
    /// - Moves previous active screen into LRU cache; evicts oldest if cache exceeds `capacity`.
    /// - Triggers `cx.notify()`.
    pub fn activate<P: 'static, O: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        mut on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) -> &Entity<V>
    where
        V: EventEmitter<O>,
    {
        // Check if already active
        if self.active.as_ref().map(|e| &e.config) == Some(&config) {
            return &self.active.as_ref().unwrap().entity;
        }

        // Check if present in LRU cache
        if let Some(pos) = self.cache.iter().position(|e| e.config == config) {
            let promoted = self.cache.remove(pos).unwrap();
            self.shelve_active();
            self.active = Some(promoted);
            cx.notify();
            return &self.active.as_ref().unwrap().entity;
        }

        // Not in cache: create fresh entity and subscribe
        self.shelve_active();

        let entity = cx.new(|cx| factory(&config, cx));
        let subscription = cx.subscribe(&entity, move |parent, child, event: &O, cx| {
            on_output(parent, child, event, cx);
        });

        self.active = Some(NavEntry::new(config, entity, Some(subscription)));
        cx.notify();
        &self.active.as_ref().unwrap().entity
    }

    /// Activates a route configuration with access to `Window`.
    pub fn activate_in<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Window, &mut Context<V>) -> V,
        mut on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Window, &mut Context<P>) + 'static,
    ) -> &Entity<V>
    where
        V: EventEmitter<O>,
    {
        if self.active.as_ref().map(|e| &e.config) == Some(&config) {
            return &self.active.as_ref().unwrap().entity;
        }

        if let Some(pos) = self.cache.iter().position(|e| e.config == config) {
            let promoted = self.cache.remove(pos).unwrap();
            self.shelve_active();
            self.active = Some(promoted);
            cx.notify();
            return &self.active.as_ref().unwrap().entity;
        }

        self.shelve_active();

        let entity = cx.new(|cx| factory(&config, window, cx));
        let subscription = cx.subscribe_in(&entity, window, move |parent, child, event: &O, window, cx| {
            on_output(parent, child.clone(), event, window, cx);
        });

        self.active = Some(NavEntry::new(config, entity, Some(subscription)));
        cx.notify();
        &self.active.as_ref().unwrap().entity
    }

    /// Activates a route configuration with access to `Window` and transfers keyboard focus.
    pub fn activate_and_focus_in<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Window, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Window, &mut Context<P>) + 'static,
    ) -> &Entity<V>
    where
        V: EventEmitter<O> + NavFocusable,
    {
        self.activate_in(config, window, cx, factory, on_output);
        self.focus_active(window, cx);
        &self.active.as_ref().unwrap().entity
    }

    /// Activates a route configuration without subscribing to events.
    pub fn activate_simple<P: 'static>(
        &mut self,
        config: C,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
    ) -> &Entity<V> {
        if self.active.as_ref().map(|e| &e.config) == Some(&config) {
            return &self.active.as_ref().unwrap().entity;
        }

        if let Some(pos) = self.cache.iter().position(|e| e.config == config) {
            let promoted = self.cache.remove(pos).unwrap();
            self.shelve_active();
            self.active = Some(promoted);
            cx.notify();
            return &self.active.as_ref().unwrap().entity;
        }

        self.shelve_active();

        let entity = cx.new(|cx| factory(&config, cx));
        self.active = Some(NavEntry::new(config, entity, None));
        cx.notify();
        &self.active.as_ref().unwrap().entity
    }

    /// Activates a route and transfers focus to it.
    pub fn activate_and_focus<P: 'static, O: 'static>(
        &mut self,
        config: C,
        window: &mut Window,
        cx: &mut Context<P>,
        factory: impl FnOnce(&C, &mut Context<V>) -> V,
        on_output: impl FnMut(&mut P, Entity<V>, &O, &mut Context<P>) + 'static,
    ) -> &Entity<V>
    where
        V: EventEmitter<O> + NavFocusable,
    {
        self.activate(config, cx, factory, on_output);
        self.focus_active(window, cx);
        &self.active.as_ref().unwrap().entity
    }

    /// Shelves the current active entry into the LRU cache.
    fn shelve_active(&mut self) {
        if let Some(old_active) = self.active.take() {
            if self.capacity > 0 {
                if self.cache.len() >= self.capacity {
                    // Evict oldest (back of the queue), dropping entry and its subscription
                    self.cache.pop_back();
                }
                self.cache.push_front(old_active);
            }
        }
    }

    /// Clears the active slot (closing the current screen) without clearing the LRU cache.
    pub fn clear<P: 'static>(&mut self, cx: &mut Context<P>) {
        if self.active.take().is_some() {
            cx.notify();
        }
    }

    /// Clears both the active screen and the entire LRU cache.
    pub fn clear_all<P: 'static>(&mut self, cx: &mut Context<P>) {
        self.active = None;
        self.cache.clear();
        cx.notify();
    }

    /// Returns the currently active route configuration.
    pub fn active_config(&self) -> Option<&C> {
        self.active.as_ref().map(|e| &e.config)
    }

    /// Returns the currently active entity.
    pub fn active_entity(&self) -> Option<&Entity<V>> {
        self.active.as_ref().map(|e| &e.entity)
    }

    /// Returns the number of cached screens in the LRU cache.
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Returns the configurations of all cached screens.
    pub fn cached_configs(&self) -> Vec<C> {
        self.cache.iter().map(|e| e.config.clone()).collect()
    }

    /// Returns `true` if the given config is active or in the cache.
    pub fn contains(&self, config: &C) -> bool {
        self.active_config() == Some(config) || self.cache.iter().any(|e| &e.config == config)
    }

    /// Requests focus on the currently active screen.
    pub fn focus_active(&self, window: &mut Window, cx: &mut App) -> bool
    where
        V: NavFocusable,
    {
        if let Some(active) = &self.active {
            if let Some(handle) = active.entity.read(cx).focus_handle(cx) {
                window.focus(&handle, cx);
                return true;
            }
        }
        false
    }

    /// Renders the active screen, or an empty container if no screen is active.
    pub fn render(&self) -> AnyElement {
        if let Some(active) = &self.active {
            active.entity.clone().into_any_element()
        } else {
            div().into_any_element()
        }
    }

    /// Renders the active screen, or executes the `fallback` closure if no screen is active.
    pub fn render_or_else<E: IntoElement>(&self, fallback: impl FnOnce() -> E) -> AnyElement {
        if let Some(active) = &self.active {
            active.entity.clone().into_any_element()
        } else {
            fallback().into_any_element()
        }
    }
}
