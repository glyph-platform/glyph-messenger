use std::ops::Range;
use std::rc::Rc;

use gpui::prelude::*;
use gpui::{
    AnyElement, App, Context, ElementId, Entity, FollowMode, Hsla, IntoElement, ListAlignment,
    ListState, ParentElement, Refineable, RenderOnce, SharedString, StyleRefinement, Styled,
    Window, div, list, px,
};

const LIST_OVERDRAW: gpui::Pixels = px(400.);

pub struct MessageScrollerState {
    list_state: ListState,
}

impl MessageScrollerState {
    pub fn new(item_count: usize, cx: &mut Context<Self>) -> Self {
        let list_state = ListState::new(item_count, ListAlignment::Top, LIST_OVERDRAW);
        list_state.set_follow_mode(FollowMode::Tail);

        let weak_state = cx.weak_entity();
        list_state.set_scroll_handler(move |_, _, cx| {
            let weak_state = weak_state.clone();
            cx.defer(move |cx| {
                let _ = weak_state.update(cx, |_, cx| cx.notify());
            });
        });

        Self { list_state }
    }

    pub fn item_count(&self) -> usize {
        self.list_state.item_count()
    }

    pub fn is_scrolled_up(&self) -> bool {
        self.list_state.max_offset_for_scrollbar().y > px(0.)
            && !self.list_state.is_following_tail()
            && !self.list_state.is_scrolled_to_end().unwrap_or(false)
    }

    pub fn is_following_tail(&self) -> bool {
        self.list_state.is_following_tail()
    }

    pub fn reset(&mut self, item_count: usize, cx: &mut Context<Self>) {
        self.list_state.reset(item_count);
        self.list_state.set_follow_mode(FollowMode::Tail);
        cx.notify();
    }

    pub fn splice(
        &mut self,
        old_range: Range<usize>,
        count: usize,
        cx: &mut Context<Self>,
    ) -> bool {
        let item_count = self.list_state.item_count();
        if old_range.start > item_count || old_range.end > item_count {
            return false;
        }

        let neighbor = old_range.start.checked_sub(1);
        self.list_state.splice(old_range, count);

        if let Some(last) = self.list_state.item_count().checked_sub(1) {
            self.list_state.remeasure_items(last..last + 1);
            if let Some(neighbor) = neighbor.filter(|n| *n != last) {
                self.list_state.remeasure_items(neighbor..neighbor + 1);
            }
        }

        cx.notify();
        true
    }

    pub fn append(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        let item_count = self.list_state.item_count();
        self.splice(item_count..item_count, count, cx)
    }

    pub fn prepend(&mut self, count: usize, cx: &mut Context<Self>) -> bool {
        self.splice(0..0, count, cx)
    }

    pub fn remeasure(&mut self, cx: &mut Context<Self>) {
        let item_count = self.list_state.item_count();
        if item_count > 0 {
            self.list_state.remeasure_items(0..item_count);
            cx.notify();
        }
    }

    pub fn remeasure_items(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.list_state.remeasure_items(range);
        cx.notify();
    }

    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.list_state.set_follow_mode(FollowMode::Tail);
        self.list_state.scroll_to_end();
        cx.notify();
    }

    pub fn scroll_to_end(&mut self, cx: &mut Context<Self>) {
        self.scroll_to_bottom(cx);
    }
}

pub type MessageScrollerItemRenderer =
    Rc<dyn Fn(usize, &mut Window, &mut App) -> AnyElement + 'static>;

#[derive(IntoElement)]
pub struct MessageScroller {
    id: ElementId,
    state: Entity<MessageScrollerState>,
    item_renderer: MessageScrollerItemRenderer,
    jump_button: bool,
    jump_button_label: Option<SharedString>,
    bottom_fade: Option<Hsla>,
    style: StyleRefinement,
}

impl MessageScroller {
    pub fn new(
        id: impl Into<ElementId>,
        state: Entity<MessageScrollerState>,
        item_renderer: impl Fn(usize, &mut Window, &mut App) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            state,
            item_renderer: Rc::new(item_renderer),
            jump_button: true,
            jump_button_label: None,
            bottom_fade: None,
            style: StyleRefinement::default(),
        }
    }

    pub fn jump_button(mut self, jump: bool) -> Self {
        self.jump_button = jump;
        self
    }

    pub fn with_jump_button_label(mut self, label: impl Into<SharedString>) -> Self {
        self.jump_button_label = Some(label.into());
        self
    }

    pub fn with_bottom_fade(mut self, color: impl Into<Hsla>) -> Self {
        self.bottom_fade = Some(color.into());
        self
    }

    pub fn with_row_style(self, _style: StyleRefinement) -> Self {
        self
    }
}

impl Styled for MessageScroller {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for MessageScroller {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = self.state.clone();
        let renderer = self.item_renderer.clone();

        div()
            .id(self.id)
            .map(|mut el| {
                el.style().refine(&self.style);
                el
            })
            .size_full()
            .relative()
            .child(
                list(state.read(cx).list_state.clone(), move |index, window, cx| {
                    renderer(index, window, cx)
                })
                .size_full(),
            )
    }
}
