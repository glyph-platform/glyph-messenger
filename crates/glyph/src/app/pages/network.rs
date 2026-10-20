use gpui_kit::assets::IconName;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::empty::{
    Empty, EmptyDescription, EmptyHeader, EmptyMedia, EmptyMediaVariant, EmptyTitle,
};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, StyledExt, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, InteractiveElement, IntoElement, ParentElement, Styled, Window, div,
    prelude::*, px,
};

use crate::app::mvi::Intent;
use crate::app::state::GlyphApp;

impl GlyphApp {
    /// Renders the P2P Mesh & Diagnostics dashboard.
    pub fn render_network_page(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let endpoint_short = if self.endpoint_short.is_empty() {
            "Неизвестно".to_string()
        } else {
            self.endpoint_short.clone()
        };
        let endpoint_full = self
            .endpoint_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| "Не подключен".to_string());
        let online_peers_count = self.online.len();
        let total_contacts = self.contacts.len();

        let header = h_flex()
            .id("network-page-header")
            .h(px(52.))
            .px_6()
            .items_center()
            .justify_between()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .child(
                h_flex()
                    .gap_3()
                    .items_center()
                    .child(
                        div()
                            .text_base()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("P2P Сеть и топология"),
                    )
                    .child(
                        Badge::new()
                            .child(format!("Онлайн: {}", online_peers_count)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("btn-network-copy-ticket")
                            .outline()
                            .small()
                            .icon(IconName::Copy)
                            .label("Скопировать тикет")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.dispatch(Intent::CopyTicket, window, cx);
                            })),
                    )
                    .child(
                        Button::new("btn-network-add-peer")
                            .primary()
                            .small()
                            .icon(IconName::UserPlus)
                            .label("Подключить узел")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_add_contact(window, cx);
                            })),
                    ),
            );

        // Node Info Card
        let node_card = v_flex()
            .p_4()
            .gap_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().tokens.sidebar)
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child("Локальный узел (Iroh Node)"),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .size(px(8.))
                                    .rounded_full()
                                    .bg(cx.theme().chart_bullish),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Работает (P2P Mesh)"),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_2()
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Короткий ID:"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().foreground)
                                    .child(endpoint_short),
                            ),
                    )
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Полный открытый ключ (Node ID):"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().primary)
                                    .child(endpoint_full),
                            ),
                    )
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child("Статус синхронизации данных:"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().foreground)
                                    .child(format!("{:?}", self.sync_status)),
                            ),
                    ),
            );

        // Peers List
        let peers_section = v_flex()
            .flex_1()
            .gap_3()
            .child(
                h_flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .text_color(cx.theme().foreground)
                            .child(format!("Известные пиры ({})", total_contacts)),
                    ),
            );

        let peers_list = if self.contacts.is_empty() {
            Empty::new()
                .header(
                    EmptyHeader::new()
                        .media(
                            EmptyMedia::new()
                                .with_variant(EmptyMediaVariant::Icon)
                                .child(
                                    Icon::new(IconName::Globe)
                                        .small()
                                        .text_color(cx.theme().muted_foreground),
                                ),
                        )
                        .title(EmptyTitle::new().child("Нет подключенных узлов"))
                        .description(EmptyDescription::new().child(
                            "Поделитесь своим тикетом или введите тикет контакта, чтобы начать P2P-обмен.",
                        )),
                )
                .child(
                    Button::new("btn-network-add-first-peer")
                        .primary()
                        .label("Добавить первый узел")
                        .icon(IconName::UserPlus)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.open_add_contact(window, cx);
                        })),
                )
                .into_any_element()
        } else {
            let mut items = v_flex().gap_2();
            for contact in &self.contacts {
                let peer_id = contact.endpoint_id;
                let is_online = self.online.contains(&peer_id);
                let name = if !contact.display_name.trim().is_empty() {
                    contact.display_name.clone()
                } else {
                    format!("Узел {}", &contact.endpoint_id.to_string()[..8])
                };

                let item = h_flex()
                    .p_3()
                    .items_center()
                    .justify_between()
                    .rounded(cx.theme().radius)
                    .border_1()
                    .border_color(cx.theme().border)
                    .bg(cx.theme().background)
                    .child(
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(
                                div()
                                    .size(px(10.))
                                    .rounded_full()
                                    .bg(if is_online {
                                        cx.theme().chart_bullish
                                    } else {
                                        cx.theme().muted_foreground.opacity(0.4)
                                    }),
                            )
                            .child(
                                v_flex()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_medium()
                                            .text_color(cx.theme().foreground)
                                            .child(name),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(peer_id.to_string()),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                Button::new(format!("chat-peer-{}", peer_id))
                                    .ghost()
                                    .small()
                                    .icon(IconName::MessagesSquare)
                                    .label("Чат")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch(
                                            Intent::StartChatWithContact(peer_id),
                                            window,
                                            cx,
                                        );
                                    })),
                            )
                            .child(
                                Button::new(format!("call-peer-{}", peer_id))
                                    .ghost()
                                    .small()
                                    .icon(IconName::Phone)
                                    .label("Вызов")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.dispatch(
                                            Intent::StartChatWithContact(peer_id),
                                            window,
                                            cx,
                                        );
                                        this.dispatch(
                                            Intent::StartCall { video: false },
                                            window,
                                            cx,
                                        );
                                    })),
                            ),
                    );
                items = items.child(item);
            }
            items.into_any_element()
        };

        let body = v_flex()
            .id("network-body-scroll")
            .flex_1()
            .p_6()
            .gap_6()
            .overflow_y_scroll()
            .child(node_card)
            .child(peers_section.child(peers_list));

        v_flex()
            .id("network-page-container")
            .size_full()
            .bg(cx.theme().background)
            .child(header)
            .child(body)
            .into_any_element()
    }
}
