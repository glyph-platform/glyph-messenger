pub mod tokens;

use std::ops::Deref;
pub use tokens::{ThemeColors, ThemeRadius, ThemeTokens};
use gpui::{App, Context, Global, Pixels, Window, px};

use crate::primitives::traits::ThemeMode;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeAppearance {
    Light,
    #[default]
    Dark,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub appearance: ThemeAppearance,
    pub colors: ThemeColors,
    pub tokens: ThemeTokens,
    pub font_size: Pixels,
    pub radius: Pixels,
    pub radius_sm: Pixels,
    pub radius_md: Pixels,
    pub radius_lg: Pixels,
    pub radius_xl: Pixels,
    pub shadow: bool,
}

impl Deref for Theme {
    type Target = ThemeColors;

    #[inline(always)]
    fn deref(&self) -> &Self::Target {
        &self.colors
    }
}

impl Default for Theme {
    fn default() -> Self {
        Self::dark()
    }
}

impl Global for Theme {}

impl Theme {
    pub fn light() -> Self {
        let colors = ThemeColors::light();
        let tokens = ThemeTokens::from_colors(&colors);
        let radius = ThemeRadius::default();
        Self {
            appearance: ThemeAppearance::Light,
            colors,
            tokens,
            font_size: px(14.),
            radius: radius.md,
            radius_sm: radius.sm,
            radius_md: radius.md,
            radius_lg: radius.lg,
            radius_xl: radius.xl,
            shadow: true,
        }
    }

    pub fn dark() -> Self {
        let colors = ThemeColors::dark();
        let tokens = ThemeTokens::from_colors(&colors);
        let radius = ThemeRadius::default();
        Self {
            appearance: ThemeAppearance::Dark,
            colors,
            tokens,
            font_size: px(14.),
            radius: radius.md,
            radius_sm: radius.sm,
            radius_md: radius.md,
            radius_lg: radius.lg,
            radius_xl: radius.xl,
            shadow: true,
        }
    }

    pub fn global(cx: &App) -> &Self {
        cx.global::<Self>()
    }

    pub fn global_mut(cx: &mut App) -> &mut Self {
        if !cx.has_global::<Self>() {
            cx.set_global(Self::default());
        }
        cx.global_mut::<Self>()
    }

    pub fn set_global(cx: &mut App, theme: Self) {
        cx.set_global(theme);
    }

    pub fn sync_system_appearance(_window: Option<&mut Window>, cx: &mut App) {
        let theme = Self::dark();
        Self::set_global(cx, theme);
    }

    pub fn change(mode: ThemeMode, _window: Option<&mut Window>, cx: &mut App) {
        let theme = match mode {
            ThemeMode::Light => Self::light(),
            ThemeMode::Dark => Self::dark(),
        };
        Self::set_global(cx, theme);
    }

    pub fn sync_base(_cx: &mut App) {}
}

/// Helper trait to access current theme tokens ergonomically.
pub trait ActiveTheme {
    fn theme(&self) -> &Theme;
}

impl ActiveTheme for App {
    #[inline(always)]
    fn theme(&self) -> &Theme {
        Theme::global(self)
    }
}

impl<'a, T> ActiveTheme for Context<'a, T> {
    #[inline(always)]
    fn theme(&self) -> &Theme {
        Theme::global(self)
    }
}
