//! 测试构建中的 UI 元素观察元数据。
//!
//! `gpui-base` 的元素快照提供路径、角色、边界与可见性，但不暴露渲染时计算出的
//! 字号、字重或祖先 content mask。这里在应用自行观察的元素外再加一层透明包装，
//! 仅在测试构建中采集这些事实，供无头 manifest 与指标门禁使用；普通构建直接
//! 返回原元素，不增加运行时包装。

#[cfg(not(test))]
pub(crate) trait UiObservationExt: Sized {
    fn observed_ui(self) -> Self {
        self
    }
}

#[cfg(not(test))]
impl<E> UiObservationExt for E {}

#[cfg(test)]
use std::{cell::RefCell, collections::HashMap};

#[cfg(test)]
use gpui_kit::base::{ObservedElement, TestSupportExt as _};
#[cfg(test)]
use gpui_kit::{
    AnyElement, App, Bounds, Element, ElementId, FocusHandle, GlobalElementId, Hitbox,
    InspectorElementId, InteractiveElement, Interactivity, LayoutId, ParentElement, Pixels,
    StatefulInteractiveElement, StyleRefinement, Styled, Window,
};

#[cfg(test)]
use super::metrics::ClipBounds;

/// 测试构建中观察到的元素渲染元数据。
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ElementObservation {
    pub(crate) font_size: Option<f32>,
    pub(crate) font_weight: Option<f32>,
    /// 应用于元素自身、来自祖先（含窗口）的 content mask。
    pub(crate) clip_bounds: Option<ClipBounds>,
    /// 应用于元素子树的 content mask，包含元素自身的 `overflow_hidden`。
    pub(crate) descendant_clip_bounds: Option<ClipBounds>,
}

#[cfg(test)]
thread_local! {
    static ELEMENT_OBSERVATIONS: RefCell<HashMap<String, ElementObservation>> =
        RefCell::new(HashMap::new());
}

#[cfg(test)]
pub(crate) fn reset_element_observations() {
    ELEMENT_OBSERVATIONS.with(|observations| observations.borrow_mut().clear());
}

#[cfg(test)]
pub(crate) fn snapshot_element_observations() -> HashMap<String, ElementObservation> {
    ELEMENT_OBSERVATIONS.with(|observations| observations.borrow().clone())
}

#[cfg(test)]
fn record_element_observation(path: String, observation: ElementObservation) {
    ELEMENT_OBSERVATIONS.with(|observations| {
        observations.borrow_mut().insert(path, observation);
    });
}

#[cfg(test)]
fn clip_bounds(bounds: Bounds<Pixels>) -> ClipBounds {
    ClipBounds {
        x: bounds.origin.x.as_f32(),
        y: bounds.origin.y.as_f32(),
        width: bounds.size.width.as_f32(),
        height: bounds.size.height.as_f32(),
    }
}

#[cfg(test)]
fn global_element_path(id: &GlobalElementId) -> String {
    id.iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
pub(crate) trait UiObservationExt:
    Element<PrepaintState = Option<Hitbox>> + InteractiveElement + Sized
{
    fn observed_ui(self) -> ObservedUi<ObservedElement<Self>> {
        ObservedUi::new(self.test_support())
    }
}

#[cfg(test)]
impl<E> UiObservationExt for E where E: Element<PrepaintState = Option<Hitbox>> + InteractiveElement {}

/// 透明转发元素：保留 gpui-base 的观察能力，并额外记录样式和裁剪元数据。
#[cfg(test)]
pub(crate) struct ObservedUi<E> {
    inner: E,
}

#[cfg(test)]
impl<E> ObservedUi<E> {
    fn new(inner: E) -> Self {
        Self { inner }
    }
}

#[cfg(test)]
impl<E: Element + InteractiveElement> Element for ObservedUi<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        Element::id(&self.inner)
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.inner
            .prepaint(id, inspector, bounds, layout, window, cx)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(id) = id {
            // 元素自身的 paint 尚未压入它自己的 overflow mask；此刻读到的正是
            // 祖先与窗口施加给该元素的裁剪区域。
            let ancestor_clip = window.content_mask().bounds;
            // 用元素自身样式补齐字号/字重；未显式设置时继承当前窗口文本样式。
            let style = self
                .inner
                .interactivity()
                .compute_style(Some(id), None, window, cx);
            let inherited = window.text_style();
            let font_size = style
                .text_style()
                .and_then(|text| text.font_size)
                .unwrap_or(inherited.font_size)
                .to_pixels(window.rem_size())
                .as_f32();
            let font_weight = style
                .text_style()
                .and_then(|text| text.font_weight)
                .unwrap_or(inherited.font_weight)
                .0;
            let descendant_clip = style
                .overflow_mask(bounds, window.rem_size())
                .map(|mask| mask.bounds.intersect(&ancestor_clip))
                .unwrap_or(ancestor_clip);
            record_element_observation(
                global_element_path(id),
                ElementObservation {
                    font_size: Some(font_size),
                    font_weight: Some(font_weight),
                    clip_bounds: Some(clip_bounds(ancestor_clip)),
                    descendant_clip_bounds: Some(clip_bounds(descendant_clip)),
                },
            );
        }
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }

    fn a11y_role(&self) -> Option<gpui_kit::Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut gpui_kit::accesskit::Node) {
        self.inner.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut gpui_kit::A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}

#[cfg(test)]
impl<E> Styled for ObservedUi<E>
where
    E: Element + InteractiveElement + Styled,
{
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

#[cfg(test)]
impl<E> InteractiveElement for ObservedUi<E>
where
    E: Element + InteractiveElement,
{
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }

    fn track_focus(mut self, focus: &FocusHandle) -> Self {
        self.inner = self.inner.track_focus(focus);
        self
    }
}

#[cfg(test)]
impl<E> ParentElement for ObservedUi<E>
where
    E: Element + InteractiveElement + ParentElement,
{
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(elements);
    }
}

#[cfg(test)]
impl<E> StatefulInteractiveElement for ObservedUi<E> where
    E: Element + InteractiveElement + StatefulInteractiveElement
{
}
