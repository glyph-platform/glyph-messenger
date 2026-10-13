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
    pub state: AppState,
    pub commands: mpsc::Sender<AppCommand>,

    // GPUI entity handles needed for presentation and effects
    pub search: Entity<InputState>,
    pub composer: Entity<TextareaState>,
    pub messages_scroller: Entity<MessageScrollerState>,
    pub ticket_input: Entity<InputState>,
    pub profile_name: Entity<InputState>,
    pub profile_bio: Entity<InputState>,
    pub group_title: Entity<InputState>,
    pub call_model: Entity<CallViewModel>,
    pub call_window: Option<AnyWindowHandle>,

    pub _tray: Option<TrayItem>,
    pub _subscriptions: Vec<Subscription>,
}

impl Store {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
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
        subscriptions: Vec<Subscription>,
    ) -> Self {
        Self {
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
            _tray: None,
            _subscriptions: subscriptions,
        }
    }

    /// Process an intent through the reducer and return the resulting effects.
    pub fn process_intent(&mut self, intent: Intent) -> Vec<Effect> {
        reduce(&mut self.state, intent)
    }
}
