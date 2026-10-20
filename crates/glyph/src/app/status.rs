use gpui_kit::component::searchable_list::SearchableListItem;
use gpui_kit::component::{ActiveTheme, h_flex};
use gpui_kit::{
    AnyElement, App, Hsla, IntoElement, ParentElement, RenderOnce, SharedString, Styled, Window,
    div, px,
};
use strum::VariantArray;

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Default,
    strum::IntoStaticStr,
    strum::VariantArray,
)]
pub enum UserStatus {
    #[default]
    Online,
    Busy,
    Offline,
}

impl UserStatus {
    pub const ALL: [UserStatus; 3] = [Self::VARIANTS[0], Self::VARIANTS[1], Self::VARIANTS[2]];

    pub fn as_str(&self) -> &'static str {
        match self {
            UserStatus::Busy => "Занят",
            UserStatus::Online => "Онлайн",
            UserStatus::Offline => "Не в сети",
        }
    }

    pub fn color(&self, cx: &App) -> Hsla {
        match self {
            UserStatus::Busy => cx.theme().danger,
            UserStatus::Online => cx.theme().chart_bullish,
            UserStatus::Offline => cx.theme().muted_foreground,
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "занят" | "busy" => UserStatus::Busy,
            "не в сети" | "offline" => UserStatus::Offline,
            "онлайн" | "online" | "свободен" | "free" | "в сети" => {
                UserStatus::Online
            }
            _ => UserStatus::Online,
        }
    }

    pub fn is_generic(s: &str) -> bool {
        let trimmed = s.trim().to_lowercase();
        matches!(
            trimmed.as_str(),
            "" | "онлайн"
                | "online"
                | "в сети"
                | "свободен"
                | "free"
                | "не в сети"
                | "offline"
                | "занят"
                | "busy"
                | "отошёл"
                | "away"
        )
    }
}

#[derive(IntoElement)]
pub struct StatusDisplay(pub UserStatus);

impl RenderOnce for StatusDisplay {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        h_flex()
            .gap_2()
            .items_center()
            .child(div().size(px(8.)).rounded_full().bg(self.0.color(cx)))
            .child(self.0.as_str())
    }
}

impl SearchableListItem for UserStatus {
    type Value = Self;

    fn title(&self) -> SharedString {
        self.as_str().into()
    }

    fn display_title(&self) -> Option<AnyElement> {
        Some(StatusDisplay(*self).into_any_element())
    }

    fn render(&self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        StatusDisplay(*self)
    }

    fn value(&self) -> &Self::Value {
        self
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    pub fn test_user_status_all_and_from_str() {
        assert_eq!(UserStatus::ALL.len(), 3);
        assert_eq!(UserStatus::ALL[0], UserStatus::Online);
        assert_eq!(UserStatus::ALL[1], UserStatus::Busy);
        assert_eq!(UserStatus::ALL[2], UserStatus::Offline);

        assert_eq!(UserStatus::from_str("Онлайн"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("online"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("свободен"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("free"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("в сети"), UserStatus::Online);
        assert_eq!(UserStatus::from_str("Занят"), UserStatus::Busy);
        assert_eq!(UserStatus::from_str("busy"), UserStatus::Busy);
        assert_eq!(UserStatus::from_str("Не в сети"), UserStatus::Offline);
        assert_eq!(UserStatus::from_str("offline"), UserStatus::Offline);
        assert_eq!(UserStatus::from_str("unknown"), UserStatus::Online);
    }

    #[test]
    pub fn test_user_status_searchable_list_item() {
        let online = UserStatus::Online;
        let busy = UserStatus::Busy;
        let offline = UserStatus::Offline;

        assert_eq!(online.title(), "Онлайн");
        assert_eq!(busy.title(), "Занят");
        assert_eq!(offline.title(), "Не в сети");

        assert_eq!(*online.value(), UserStatus::Online);
        assert_eq!(*busy.value(), UserStatus::Busy);
        assert_eq!(*offline.value(), UserStatus::Offline);

        assert!(online.matches("он"));
        assert!(busy.matches("ЗАН"));
        assert!(!offline.matches("привет"));
    }

    #[test]
    pub fn test_user_status_is_generic() {
        assert!(UserStatus::is_generic(""));
        assert!(UserStatus::is_generic("   "));
        assert!(UserStatus::is_generic("Онлайн"));
        assert!(UserStatus::is_generic("online"));
        assert!(UserStatus::is_generic("В сети"));
        assert!(UserStatus::is_generic("Не в сети"));
        assert!(UserStatus::is_generic("offline"));
        assert!(UserStatus::is_generic("Занят"));
        assert!(UserStatus::is_generic("busy"));
        assert!(UserStatus::is_generic("Отошёл"));
        assert!(UserStatus::is_generic("away"));

        assert!(!UserStatus::is_generic("Работаю"));
        assert!(!UserStatus::is_generic("Пишу код"));
        assert!(!UserStatus::is_generic("AFK 15m"));
    }
}
