use std::fmt::Debug;
use std::hash::Hash;

use gpui_kit::{Entity, Subscription};

/// Marker trait for route configurations.
///
/// Route configs must be lightweight, cloneable, equatable, and hashable
/// (analogous to Kotlin Decompose serializable Configs).
pub trait RouteConfig: Clone + PartialEq + Eq + Hash + Debug + 'static {}

impl<T> RouteConfig for T where T: Clone + PartialEq + Eq + Hash + Debug + 'static {}

/// An active navigation record holding a route configuration and its live component instance.
///
/// # RAII Lifetime Guarantee
/// `_subscription` stores the parent's event subscription to the child's `Output` events.
/// When `NavEntry` is popped or evicted from a navigator, dropping `NavEntry` drops
/// `_subscription`, instantly cancelling the listener.
pub struct NavEntry<C, V> {
    pub config: C,
    pub entity: Entity<V>,
    pub _subscription: Option<Subscription>,
}

impl<C, V> NavEntry<C, V> {
    /// Creates a new navigation entry.
    pub fn new(config: C, entity: Entity<V>, subscription: Option<Subscription>) -> Self {
        Self {
            config,
            entity,
            _subscription: subscription,
        }
    }

    /// Read-only access to the route configuration.
    pub fn config(&self) -> &C {
        &self.config
    }

    /// Read-only access to the live entity.
    pub fn entity(&self) -> &Entity<V> {
        &self.entity
    }

    /// Replaces the active subscription.
    pub fn set_subscription(&mut self, subscription: Option<Subscription>) {
        self._subscription = subscription;
    }
}

impl<C: Debug, V: 'static> Debug for NavEntry<C, V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NavEntry")
            .field("config", &self.config)
            .field("entity", &self.entity.entity_id())
            .finish()
    }
}
