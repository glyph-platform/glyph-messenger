pub mod app_ext;
pub mod composer;
pub mod empty_state;
pub mod header;
pub mod message_item;
pub mod room;
mod search;

pub use app_ext::*;
pub use room::*;

#[allow(unused_imports)]
pub use composer::*;
#[allow(unused_imports)]
pub use empty_state::*;
#[allow(unused_imports)]
pub use header::*;
#[allow(unused_imports)]
pub use message_item::*;

use gpui::{AnyElement, Context, Window};

use crate::app::state::GlyphApp;

impl GlyphApp {
    /// Renders the conversation view using `SlotNavigator` (LRU cached isolated chat rooms).
    ///
    /// If no chat room is active, falls back to the empty state.
    pub fn render_conversation(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(active_chat) = self.active_chat() {
            let active_id = active_chat.id;
            if self.store.chat_slot.active_config().map(|r| r.0) != Some(active_id) {
                self.activate_chat_room(active_id, window, cx);
            }
        } else {
            self.store.chat_slot.clear(cx);
        }

        self.store.chat_slot.render_or_else(|| self.render_empty_state(cx))
    }
}
