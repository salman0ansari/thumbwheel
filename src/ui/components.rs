//! Small, Zed-flavoured controls built from plain GPUI elements.

use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Hsla, IntoElement, ParentElement, SharedString,
    Stateful, Styled, Window, div, prelude::*, px, rgb_to_hsla,
};

use super::theme::Theme;

type Handler = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

fn handler(f: impl Fn(&mut Window, &mut App) + 'static) -> Handler {
    Box::new(move |_, window, cx| f(window, cx))
}

/// An on/off switch.
pub fn switch(
    id: impl Into<ElementId>,
    on: bool,
    enabled: bool,
    theme: &Theme,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let track = if on { theme.accent } else { theme.track_off };
    let mut element = div()
        .id(id.into())
        .flex_none()
        .w(px(30.))
        .h(px(18.))
        .p(px(2.))
        .rounded_full()
        .bg(track)
        .flex()
        .when(on, |d| d.justify_end())
        .child(
            div()
                .size(px(14.))
                .rounded_full()
                .bg(theme.knob)
                .shadow_sm(),
        );
    if enabled {
        element = element
            .cursor_pointer()
            .hover(|s| s.opacity(0.9))
            .on_click(handler(on_toggle));
    } else {
        element = element.opacity(0.5);
    }
    element
}

/// A compact icon-sized button with a single glyph.
fn glyph_button(
    id: impl Into<ElementId>,
    glyph: &'static str,
    enabled: bool,
    theme: &Theme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let element = div()
        .id(id.into())
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .text_sm()
        .text_color(theme.text_muted)
        .child(glyph);
    if enabled {
        let hover = theme.hover;
        let active = theme.active;
        let text = theme.text;
        element
            .cursor_pointer()
            .hover(move |s| s.bg(hover).text_color(text))
            .active(move |s| s.bg(active))
            .on_click(handler(on_click))
    } else {
        element.opacity(0.35)
    }
}

/// `[ − ] value [ + ]`
pub fn stepper(
    id: &'static str,
    value: impl Into<SharedString>,
    can_decrease: bool,
    can_increase: bool,
    theme: &Theme,
    on_decrease: impl Fn(&mut Window, &mut App) + 'static,
    on_increase: impl Fn(&mut Window, &mut App) + 'static,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border_strong)
        .bg(theme.background)
        .child(glyph_button(
            (id, 0usize),
            "−",
            can_decrease,
            theme,
            on_decrease,
        ))
        .child(
            div()
                .min_w(px(64.))
                .text_center()
                .text_sm()
                .text_color(theme.text)
                .child(value.into()),
        )
        .child(glyph_button(
            (id, 1usize),
            "+",
            can_increase,
            theme,
            on_increase,
        ))
}

/// A row of mutually exclusive options.
pub fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, &'static str)],
    selected: T,
    theme: &Theme,
    on_select: impl Fn(T, &mut Window, &mut App) + Clone + 'static,
) -> Div {
    div()
        .flex()
        .flex_none()
        .gap(px(2.))
        .p(px(2.))
        .rounded(px(6.))
        .border_1()
        .border_color(theme.border_strong)
        .bg(theme.background)
        .children(options.iter().enumerate().map(|(index, &(value, label))| {
            let is_selected = value == selected;
            let on_select = on_select.clone();
            let hover = theme.hover;
            div()
                .id((id, index))
                .px(px(10.))
                .py(px(3.))
                .rounded(px(4.))
                .text_sm()
                .cursor_pointer()
                .when(is_selected, |d| d.bg(theme.active).text_color(theme.text))
                .when(!is_selected, |d| {
                    d.text_color(theme.text_muted).hover(move |s| s.bg(hover))
                })
                .on_click(move |_, window, cx| on_select(value, window, cx))
                .child(label)
        }))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ButtonStyle {
    Primary,
    Subtle,
}

pub fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    style: ButtonStyle,
    enabled: bool,
    theme: &Theme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let (bg, fg, border): (Hsla, Hsla, Hsla) = match style {
        ButtonStyle::Primary => (
            rgb_to_hsla(theme.accent),
            rgb_to_hsla(theme.accent_text),
            rgb_to_hsla(theme.accent),
        ),
        ButtonStyle::Subtle => (
            gpui::transparent_black(),
            rgb_to_hsla(theme.text),
            rgb_to_hsla(theme.border_strong),
        ),
    };
    let element = div()
        .id(id.into())
        .flex_none()
        .px(px(12.))
        .py(px(5.))
        .rounded(px(6.))
        .border_1()
        .border_color(border)
        .bg(bg)
        .text_sm()
        .text_color(fg)
        .child(label.into());
    if !enabled {
        return element.opacity(0.45);
    }
    let hover = theme.hover;
    element
        .cursor_pointer()
        .when(style == ButtonStyle::Primary, |d| {
            d.hover(|s| s.opacity(0.9)).active(|s| s.opacity(0.8))
        })
        .when(style == ButtonStyle::Subtle, move |d| {
            d.hover(move |s| s.bg(hover))
        })
        .on_click(handler(on_click))
}

/// A titled group of setting rows.
pub fn section(title: &'static str, theme: &Theme, rows: Vec<AnyElement>) -> Div {
    let count = rows.len();
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .px(px(2.))
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(theme.text_faint)
                .child(title.to_uppercase()),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .rounded(px(8.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.surface)
                .children(rows.into_iter().enumerate().map(move |(index, row)| {
                    div()
                        .when(index + 1 < count, |d| {
                            d.border_b_1().border_color(theme.border)
                        })
                        .child(row)
                })),
        )
}

/// Label and description on the left, a control on the right.
pub fn row(
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    theme: &Theme,
    control: impl IntoElement,
) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(16.))
        .px(px(14.))
        .py(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w_0()
                .child(div().text_sm().text_color(theme.text).child(label.into()))
                .when_some(description, |d, text| {
                    d.child(div().text_xs().text_color(theme.text_muted).child(text))
                }),
        )
        .child(control)
        .into_any_element()
}

/// A selectable list entry with a radio-style marker.
pub fn choice(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    detail: Option<SharedString>,
    selected: bool,
    theme: &Theme,
    on_click: impl Fn(&mut Window, &mut App) + 'static,
) -> AnyElement {
    let hover = theme.hover;
    div()
        .id(id.into())
        .flex()
        .items_center()
        .gap(px(10.))
        .px(px(14.))
        .py(px(8.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .on_click(handler(on_click))
        .child(
            div()
                .flex_none()
                .size(px(14.))
                .rounded_full()
                .border_1()
                .flex()
                .items_center()
                .justify_center()
                .border_color(if selected {
                    theme.accent
                } else {
                    theme.border_strong
                })
                .when(selected, |d| {
                    d.child(div().size(px(6.)).rounded_full().bg(theme.accent))
                }),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .min_w_0()
                .child(div().text_sm().text_color(theme.text).child(label.into()))
                .when_some(detail, |d, text| {
                    d.child(
                        div()
                            .text_xs()
                            .text_color(theme.text_faint)
                            .truncate()
                            .child(text),
                    )
                }),
        )
        .into_any_element()
}
