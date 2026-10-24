pub mod call;
pub mod chat;
pub mod inspector;
pub mod layout;
pub mod navigation_rail;
pub mod sidebar;
pub mod title_bar;

#[allow(unused_imports)]
pub use navigation_rail as activity_bar;

#[allow(unused_imports)]
pub use call::*;
#[allow(unused_imports)]
pub use chat::*;
#[allow(unused_imports)]
pub use inspector::*;
#[allow(unused_imports)]
pub use layout::*;
#[allow(unused_imports)]
pub use sidebar::*;
#[allow(unused_imports)]
pub use title_bar::*;

// Backward-compatibility re-exports
#[allow(unused_imports)]
pub use call::indicator as call_indicator;
#[allow(unused_imports)]
pub use chat as conversation;
#[allow(unused_imports)]
pub use chat::composer;
#[allow(unused_imports)]
pub use chat::header as chat_header;
#[allow(unused_imports)]
pub use chat::message_item;
#[allow(unused_imports)]
pub use title_bar as title_bar_capsule;
#[allow(unused_imports)]
pub use title_bar::TitleBarCapsule;
