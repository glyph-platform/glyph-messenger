use glyph_core::AppCommand;
use gpui_kit::component::input::{InputState, TextareaState};
use gpui_kit::component::message_scroller::MessageScrollerState;
use gpui_kit::{AnyWindowHandle, Entity, Subscription};
use tokio::sync::mpsc;
use tray_item::TrayItem;

use crate::app::mvi::effect::Effect;
use crate::app::mvi::intent::Intent;
use crate::app::mvi::model::AppState;
use crate::app::mvi::reducer::reduce;
use crate::call_window::CallViewModel;

/// The Store holds the single source of truth (`AppState`) and GPUI stateful entities.
pub struct Store {
    pub db: glyph_core::Store,
    pub state: AppState,
    pub commands: mpsc::Sender<AppCommand>,

    // GPUI entity handles needed for presentation and effects
    pub search: Entity<InputState>,
    pub composer: Entity<TextareaState>,
    pub messages_scroller: Entity<MessageScrollerState>,
    #[allow(dead_code)]
    pub ticket_input: Entity<InputState>,
    #[allow(dead_code)]
    pub profile_name: Entity<InputState>,
    #[allow(dead_code)]
    pub profile_bio: Entity<InputState>,
    #[allow(dead_code)]
    pub group_title: Entity<InputState>,
    pub call_model: Entity<CallViewModel>,
    pub call_window: Option<AnyWindowHandle>,
    pub overlay: gpui_mvi_nav::OverlayNavigator<
        crate::app::routes::DialogRoute,
        crate::app::dialogs::DialogHost,
    >,
    pub chat_slot: gpui_mvi_nav::SlotNavigator<
        crate::app::routes::ChatRoomRoute,
        crate::app::components::chat::ChatRoomFeature,
    >,
    pub sidebar: Entity<crate::app::components::sidebar::SidebarFeature>,
    pub inspector_stack: gpui_mvi_nav::StackNavigator<
        crate::app::routes::InspectorRoute,
        crate::app::components::inspector::InspectorHost,
    >,

    pub _tray: Option<TrayItem>,
    pub _subscriptions: Vec<Subscription>,
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: glyph_core::Store,
        state: AppState,
        commands: mpsc::Sender<AppCommand>,
        search: Entity<InputState>,
        composer: Entity<TextareaState>,
        messages_scroller: Entity<MessageScrollerState>,
        ticket_input: Entity<InputState>,
        profile_name: Entity<InputState>,
        profile_bio: Entity<InputState>,
        group_title: Entity<InputState>,
        call_model: Entity<CallViewModel>,
        sidebar: Entity<crate::app::components::sidebar::SidebarFeature>,
        subscriptions: Vec<Subscription>,
    ) -> Self {
        Self {
            db,
            state,
            commands,
            search,
            composer,
            messages_scroller,
            ticket_input,
            profile_name,
            profile_bio,
            group_title,
            call_model,
            call_window: None,
            overlay: gpui_mvi_nav::OverlayNavigator::new(),
            chat_slot: gpui_mvi_nav::SlotNavigator::new(8),
            sidebar,
            inspector_stack: gpui_mvi_nav::StackNavigator::new_empty(),
            _tray: None,
            _subscriptions: subscriptions,
        }
    }

    /// Process an intent through the reducer and return the resulting effects.
    pub fn process_intent(&mut self, intent: Intent) -> Vec<Effect> {
        reduce(&mut self.state, intent)
    }
}
