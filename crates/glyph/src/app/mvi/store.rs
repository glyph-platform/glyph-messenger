use glyph_core::AppCommand;
use gpui::{AnyWindowHandle, Entity, Subscription};
use lawn_ui::input::InputState;
use tokio::sync::mpsc;
use tray_item::TrayItem;

use crate::app::mvi::effect::Effect;
use crate::app::mvi::intent::Intent;
use crate::app::mvi::model::AppState;
use crate::app::mvi::reducer::reduce;
use crate::call_window::CallViewModel;

/// The Store holds the single source of truth (`AppState`) and GPUI stateful entities.
pub struct Store {
    pub queries: glyph_core::ReadModel,
    pub state: AppState,
    pub commands: mpsc::Sender<AppCommand>,

    // GPUI entity handles needed for presentation and effects
    pub search: Entity<InputState>,
    pub call_model: Entity<CallViewModel>,
    pub call_window: Option<AnyWindowHandle>,
    pub overlay: gpui_transit::OverlayNavigator<
        crate::app::routes::DialogRoute,
        crate::app::dialogs::DialogHost,
    >,
    pub chat_slot: gpui_transit::SlotNavigator<
        crate::app::routes::ChatRoomRoute,
        crate::app::features::chat_room::ChatRoomFeature,
    >,
    pub sidebar: Entity<crate::app::features::chat_list::SidebarFeature>,
    pub inspector_stack: gpui_transit::StackNavigator<
        crate::app::routes::InspectorRoute,
        crate::app::features::inspector::InspectorHost,
    >,

    pub _tray: Option<TrayItem>,
    pub _subscriptions: Vec<Subscription>,
}

impl Store {
    pub fn new(
        queries: glyph_core::ReadModel,
        state: AppState,
        commands: mpsc::Sender<AppCommand>,
        search: Entity<InputState>,
        call_model: Entity<CallViewModel>,
        sidebar: Entity<crate::app::features::chat_list::SidebarFeature>,
        subscriptions: Vec<Subscription>,
    ) -> Self {
        Self {
            queries,
            state,
            commands,
            search,
            call_model,
            call_window: None,
            overlay: gpui_transit::OverlayNavigator::new(),
            chat_slot: gpui_transit::SlotNavigator::new(8),
            sidebar,
            inspector_stack: gpui_transit::StackNavigator::new_empty(),
            _tray: None,
            _subscriptions: subscriptions,
        }
    }

    /// Process an intent through the reducer and return the resulting effects.
    pub fn process_intent(&mut self, intent: Intent) -> Vec<Effect> {
        reduce(&mut self.state, intent)
    }
}
