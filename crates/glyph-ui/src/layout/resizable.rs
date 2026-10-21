use std::rc::Rc;
use gpui::{
    AnyElement, App, Entity, IntoElement, ParentElement, Pixels, RenderOnce,
    SharedString, Styled, Window, div,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeHandleState {
    Idle,
    Hovered,
    Pressed,
    Dragging,
}

impl ResizeHandleState {
    pub fn is_active(&self) -> bool {
        matches!(self, Self::Pressed | Self::Dragging)
    }
}

pub struct ResizeHandleContext {
    pub state: ResizeHandleState,
}

impl ResizeHandleContext {
    pub fn is_active(&self) -> bool {
        self.state.is_active()
    }
}

pub type ResizeHandleRenderer =
    Rc<dyn Fn(&ResizeHandleContext, &mut Window, &mut App) -> Option<AnyElement>>;

#[derive(Clone, Debug, Default)]
pub struct ResizableState {
    sizes: Vec<Pixels>,
}

impl ResizableState {
    pub fn new(sizes: Vec<Pixels>) -> Self {
        Self { sizes }
    }

    pub fn sizes(&self) -> &Vec<Pixels> {
        &self.sizes
    }
}

#[derive(IntoElement)]
pub struct ResizablePanel {
    child: Option<AnyElement>,
    size: Option<Pixels>,
}

impl ResizablePanel {
    pub fn new() -> Self {
        Self {
            child: None,
            size: None,
        }
    }

    pub fn child(mut self, el: impl IntoElement) -> Self {
        self.child = Some(el.into_any_element());
        self
    }

    pub fn size(mut self, size: Pixels) -> Self {
        self.size = Some(size);
        self
    }

    pub fn size_range(self, _range: std::ops::Range<Pixels>) -> Self {
        self
    }
}

impl Default for ResizablePanel {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for ResizablePanel {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut el = div().flex().flex_col();
        if let Some(size) = self.size {
            el = el.w(size).flex_shrink_0();
        } else {
            el = el.flex_1().h_full();
        }
        el.children(self.child)
    }
}

pub fn resizable_panel() -> ResizablePanel {
    ResizablePanel::new()
}

#[derive(IntoElement)]
pub struct ResizablePanelGroup {
    children: Vec<ResizablePanel>,
}

impl ResizablePanelGroup {
    pub fn new() -> Self {
        Self {
            children: Vec::new(),
        }
    }

    pub fn child(mut self, panel: ResizablePanel) -> Self {
        self.children.push(panel);
        self
    }

    pub fn with_handle_appearance(self, _renderer: ResizeHandleRenderer) -> Self {
        self
    }

    pub fn on_resize<F>(self, _listener: F) -> Self
    where
        F: Fn(&Entity<ResizableState>, &mut Window, &mut App) + 'static,
    {
        self
    }
}

impl Default for ResizablePanelGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl RenderOnce for ResizablePanelGroup {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div().size_full().flex().flex_row().children(self.children)
    }
}

pub fn h_resizable(_id: impl Into<SharedString>) -> ResizablePanelGroup {
    ResizablePanelGroup::new()
}

pub fn v_resizable(_id: impl Into<SharedString>) -> ResizablePanelGroup {
    ResizablePanelGroup::new()
}
