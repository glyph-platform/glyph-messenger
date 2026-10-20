use gpui::{Hsla, Pixels, hsla, px};

/// Complete set of semantic design tokens matching modern shadcn/ui.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeColors {
    // Base surfaces
    pub background: Hsla,
    pub foreground: Hsla,
    pub card: Hsla,
    pub card_foreground: Hsla,
    pub popover: Hsla,
    pub popover_foreground: Hsla,

    // Primary & Secondary actions
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub secondary: Hsla,
    pub secondary_foreground: Hsla,
    pub secondary_hover: Hsla,

    // Muted & Accent states
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub accent_foreground: Hsla,

    // Destructive / Danger
    pub destructive: Hsla,
    pub destructive_foreground: Hsla,
    pub danger: Hsla,
    pub danger_foreground: Hsla,
    pub danger_active: Hsla,

    // Status & Warnings
    pub warning: Hsla,
    pub chart_bullish: Hsla,
    pub success: Hsla,

    // Borders, Inputs & Focus Rings
    pub border: Hsla,
    pub input: Hsla,
    pub ring: Hsla,
    pub selection: Hsla,

    // Dedicated Modern Shadcn Sidebar tokens
    pub sidebar_background: Hsla,
    pub sidebar_foreground: Hsla,
    pub sidebar_primary: Hsla,
    pub sidebar_primary_foreground: Hsla,
    pub sidebar_accent: Hsla,
    pub sidebar_accent_foreground: Hsla,
    pub sidebar_border: Hsla,
    pub sidebar_ring: Hsla,

    // Messenger presence tokens
    pub presence_online: Hsla,
    pub presence_away: Hsla,
    pub presence_busy: Hsla,
    pub presence_offline: Hsla,
}

impl ThemeColors {
    /// Modern Shadcn Neutral/Zinc Light Palette
    pub fn light() -> Self {
        let destructive = hsla(0., 0.842, 0.602, 1.0);
        let destructive_foreground = hsla(0., 0., 0.98, 1.0);
        let online = hsla(142.1 / 360., 0.762, 0.363, 1.0);
        let away = hsla(37.7 / 360., 0.921, 0.502, 1.0);

        Self {
            background: hsla(0., 0., 1.0, 1.0),
            foreground: hsla(240. / 360., 0.10, 0.039, 1.0),
            card: hsla(0., 0., 1.0, 1.0),
            card_foreground: hsla(240. / 360., 0.10, 0.039, 1.0),
            popover: hsla(0., 0., 1.0, 1.0),
            popover_foreground: hsla(240. / 360., 0.10, 0.039, 1.0),

            primary: hsla(240. / 360., 0.059, 0.10, 1.0),
            primary_foreground: hsla(0., 0., 0.98, 1.0),
            secondary: hsla(240. / 360., 0.048, 0.959, 1.0),
            secondary_foreground: hsla(240. / 360., 0.059, 0.10, 1.0),
            secondary_hover: hsla(240. / 360., 0.048, 0.90, 1.0),

            muted: hsla(240. / 360., 0.048, 0.959, 1.0),
            muted_foreground: hsla(240. / 360., 0.038, 0.461, 1.0),
            accent: hsla(240. / 360., 0.048, 0.959, 1.0),
            accent_foreground: hsla(240. / 360., 0.059, 0.10, 1.0),

            destructive,
            destructive_foreground,
            danger: destructive,
            danger_foreground: destructive_foreground,
            danger_active: hsla(0., 0.842, 0.50, 1.0),

            warning: away,
            chart_bullish: online,
            success: online,

            border: hsla(240. / 360., 0.059, 0.90, 1.0),
            input: hsla(240. / 360., 0.059, 0.90, 1.0),
            ring: hsla(240. / 360., 0.059, 0.10, 1.0),
            selection: hsla(217. / 360., 0.91, 0.60, 0.25),

            // Sidebar
            sidebar_background: hsla(0., 0., 0.98, 1.0),
            sidebar_foreground: hsla(240. / 360., 0.053, 0.261, 1.0),
            sidebar_primary: hsla(240. / 360., 0.059, 0.10, 1.0),
            sidebar_primary_foreground: hsla(0., 0., 0.98, 1.0),
            sidebar_accent: hsla(240. / 360., 0.048, 0.959, 1.0),
            sidebar_accent_foreground: hsla(240. / 360., 0.059, 0.10, 1.0),
            sidebar_border: hsla(220. / 360., 0.13, 0.91, 1.0),
            sidebar_ring: hsla(217.2 / 360., 0.912, 0.598, 1.0),

            // Presence
            presence_online: online,
            presence_away: away,
            presence_busy: destructive,
            presence_offline: hsla(240. / 360., 0.038, 0.461, 1.0),
        }
    }

    /// Modern Shadcn Neutral/Zinc Dark Palette
    pub fn dark() -> Self {
        let destructive = hsla(0., 0.628, 0.306, 1.0);
        let destructive_foreground = hsla(0., 0., 0.98, 1.0);
        let online = hsla(142.1 / 360., 0.762, 0.363, 1.0);
        let away = hsla(37.7 / 360., 0.921, 0.502, 1.0);

        Self {
            background: hsla(240. / 360., 0.10, 0.039, 1.0),
            foreground: hsla(0., 0., 0.98, 1.0),
            card: hsla(240. / 360., 0.10, 0.039, 1.0),
            card_foreground: hsla(0., 0., 0.98, 1.0),
            popover: hsla(240. / 360., 0.10, 0.039, 1.0),
            popover_foreground: hsla(0., 0., 0.98, 1.0),

            primary: hsla(0., 0., 0.98, 1.0),
            primary_foreground: hsla(240. / 360., 0.059, 0.10, 1.0),
            secondary: hsla(240. / 360., 0.037, 0.159, 1.0),
            secondary_foreground: hsla(0., 0., 0.98, 1.0),
            secondary_hover: hsla(240. / 360., 0.037, 0.22, 1.0),

            muted: hsla(240. / 360., 0.037, 0.159, 1.0),
            muted_foreground: hsla(240. / 360., 0.05, 0.649, 1.0),
            accent: hsla(240. / 360., 0.037, 0.159, 1.0),
            accent_foreground: hsla(0., 0., 0.98, 1.0),

            destructive,
            destructive_foreground,
            danger: destructive,
            danger_foreground: destructive_foreground,
            danger_active: hsla(0., 0.628, 0.25, 1.0),

            warning: away,
            chart_bullish: online,
            success: online,

            border: hsla(240. / 360., 0.037, 0.159, 1.0),
            input: hsla(240. / 360., 0.037, 0.159, 1.0),
            ring: hsla(240. / 360., 0.049, 0.839, 1.0),
            selection: hsla(217. / 360., 0.91, 0.60, 0.35),

            // Sidebar
            sidebar_background: hsla(240. / 360., 0.059, 0.10, 1.0),
            sidebar_foreground: hsla(240. / 360., 0.048, 0.959, 1.0),
            sidebar_primary: hsla(224.3 / 360., 0.763, 0.48, 1.0),
            sidebar_primary_foreground: hsla(0., 0., 1.0, 1.0),
            sidebar_accent: hsla(240. / 360., 0.037, 0.159, 1.0),
            sidebar_accent_foreground: hsla(240. / 360., 0.048, 0.959, 1.0),
            sidebar_border: hsla(240. / 360., 0.037, 0.159, 1.0),
            sidebar_ring: hsla(217.2 / 360., 0.912, 0.598, 1.0),

            // Presence
            presence_online: online,
            presence_away: away,
            presence_busy: destructive,
            presence_offline: hsla(240. / 360., 0.05, 0.649, 1.0),
        }
    }
}

/// Border radius scale matching shadcn/ui.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeRadius {
    pub none: Pixels,
    pub sm: Pixels,
    pub md: Pixels,
    pub lg: Pixels,
    pub xl: Pixels,
    pub full: Pixels,
}

impl Default for ThemeRadius {
    fn default() -> Self {
        Self {
            none: px(0.),
            sm: px(4.),
            md: px(6.),
            lg: px(8.),
            xl: px(12.),
            full: px(9999.),
        }
    }
}

impl From<ThemeRadius> for Pixels {
    fn from(r: ThemeRadius) -> Self {
        r.md
    }
}

/// Grouped tokens for sidebar and surface components.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ThemeTokens {
    pub sidebar: Hsla,
    pub sidebar_accent: Hsla,
    pub sidebar_border: Hsla,
    pub sidebar_foreground: Hsla,
    pub sidebar_primary: Hsla,
}

impl ThemeTokens {
    pub fn from_colors(c: &ThemeColors) -> Self {
        Self {
            sidebar: c.sidebar_background,
            sidebar_accent: c.sidebar_accent,
            sidebar_border: c.sidebar_border,
            sidebar_foreground: c.sidebar_foreground,
            sidebar_primary: c.sidebar_primary,
        }
    }
}


impl From<ThemeRadius> for gpui::AbsoluteLength {
    fn from(r: ThemeRadius) -> Self {
        r.md.into()
    }
}
