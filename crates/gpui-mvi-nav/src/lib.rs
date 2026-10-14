//! # gpui-mvi-nav
//!
//! Declarative, hierarchical navigation for GPUI with MVI (Model-View-Intent)
//! and Feature-Sliced Design (FSD) architecture.
//!
//! Inspired by:
//! - **Kotlin Decompose**: Clean separation between serializable/type-safe `Config`
//!   and live component instances (`Entity<V>`) in memory.
//! - **The Composable Architecture (TCA)**: Unidirectional data flow where children
//!   communicate with parent coordinators exclusively via semantic `Output` events.

pub mod focus;
pub mod mvi;
pub mod overlay;
pub mod route;
pub mod router_macro;
pub mod showcase;
pub mod slot;
pub mod stack;

pub use focus::{NavFocusable, WindowFocusExt};
pub use mvi::{Dispatcher, MviComponent, MviContextExt};
pub use overlay::OverlayNavigator;
pub use route::{NavEntry, RouteConfig};
pub use slot::SlotNavigator;
pub use stack::StackNavigator;
