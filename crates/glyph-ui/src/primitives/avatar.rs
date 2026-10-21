use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, App, Hsla, ImageSource, IntoElement, ParentElement, Pixels, Refineable, RenderOnce,
    SharedString, StyleRefinement, Styled, StyledImage, Window, div, img, px,
};

use crate::theme::ActiveTheme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresenceStatus {
    Online,
    Away,
    Busy,
    Offline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AvatarSize {
    Xs,  // 20px
    Sm,  // 24px
    Md,  // 32px (default)
    Lg,  // 40px
    Xl,  // 48px
    Xxl, // 64px
    Custom(u32),
}

impl AvatarSize {
    pub fn to_pixels(self) -> Pixels {
        match self {
            Self::Xs => px(20.),
            Self::Sm => px(24.),
            Self::Md => px(32.),
            Self::Lg => px(40.),
            Self::Xl => px(48.),
            Self::Xxl => px(64.),
            Self::Custom(val) => px(val as f32),
        }
    }

    pub fn dot_size(self) -> Pixels {
        match self {
            Self::Xs | Self::Sm => px(6.),
            Self::Md => px(8.),
            Self::Lg | Self::Xl => px(10.),
            Self::Xxl => px(12.),
            Self::Custom(val) => px((val as f32 * 0.25).max(6.)),
        }
    }
}

impl From<Pixels> for AvatarSize {
    fn from(px: Pixels) -> Self {
        AvatarSize::Custom(f32::from(px) as u32)
    }
}

/// Modern Shadcn-style Avatar with Presence support for Glyph.
#[derive(IntoElement)]
pub struct Avatar {
    image: Option<ImageSource>,
    fallback: Option<SharedString>,
    size: AvatarSize,
    presence: Option<PresenceStatus>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl Avatar {
    pub fn new() -> Self {
        Self {
            image: None,
            fallback: None,
            size: AvatarSize::Md,
            presence: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    pub fn image(mut self, src: impl Into<ImageSource>) -> Self {
        self.image = Some(src.into());
        self
    }

    pub fn fallback(mut self, text: impl Into<SharedString>) -> Self {
        self.fallback = Some(text.into());
        self
    }

    pub fn name(self, name: impl Into<SharedString>) -> Self {
        self.fallback(name)
    }

    pub fn size(mut self, size: impl Into<AvatarSize>) -> Self {
        self.size = size.into();
        self
    }

    pub fn xs(self) -> Self {
        self.size(AvatarSize::Xs)
    }

    pub fn sm(self) -> Self {
        self.size(AvatarSize::Sm)
    }

    pub fn md(self) -> Self {
        self.size(AvatarSize::Md)
    }

    pub fn lg(self) -> Self {
        self.size(AvatarSize::Lg)
    }

    pub fn xl(self) -> Self {
        self.size(AvatarSize::Xl)
    }

    pub fn xsmall(self) -> Self {
        self.size(AvatarSize::Xs)
    }

    pub fn small(self) -> Self {
        self.size(AvatarSize::Sm)
    }

    pub fn medium(self) -> Self {
        self.size(AvatarSize::Md)
    }

    pub fn large(self) -> Self {
        self.size(AvatarSize::Lg)
    }

    pub fn xxl(self) -> Self {
        self.size(AvatarSize::Xxl)
    }

    pub fn presence(mut self, status: Option<PresenceStatus>) -> Self {
        self.presence = status;
        self
    }
}

impl Default for Avatar {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for Avatar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Avatar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for Avatar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let px_size = self.size.to_pixels();

        let avatar_circle = if let Some(src) = self.image {
            div()
                .size(px_size)
                .rounded_full()
                .overflow_hidden()
                .bg(theme.muted)
                .child(img(src).size(px_size).object_fit(gpui::ObjectFit::Cover))
        } else {
            let initials = self.fallback.unwrap_or_else(|| "?".into());
            div()
                .size(px_size)
                .rounded_full()
                .bg(theme.muted)
                .text_color(theme.muted_foreground)
                .font_weight(gpui::FontWeight::MEDIUM)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .child(initials)
        };

        let container = div()
            .relative()
            .size(px_size)
            .flex_shrink_0()
            .map(|mut el| {
                el.style().refine(&self.style);
                el
            })
            .child(avatar_circle);

        if let Some(presence) = self.presence {
            let dot_color: Hsla = match presence {
                PresenceStatus::Online => theme.presence_online,
                PresenceStatus::Away => theme.presence_away,
                PresenceStatus::Busy => theme.presence_busy,
                PresenceStatus::Offline => theme.presence_offline,
            };

            let dot_size = self.size.dot_size();

            container.child(
                div()
                    .absolute()
                    .bottom_0()
                    .right_0()
                    .size(dot_size)
                    .rounded_full()
                    .bg(dot_color)
                    .border_1()
                    .border_color(theme.background),
            )
        } else {
            container
        }
    }
}
