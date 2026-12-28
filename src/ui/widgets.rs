use crate::ui::theme;
use gpui::{
    AnyElement, App, Context, Div, Entity, Focusable as _, FontWeight, IntoElement, ObjectFit,
    Render, Role, SharedString, Stateful, Styled, Subscription, Window, div, img, prelude::*, px,
    relative, rgb, rgba, svg,
};
use gpui_icons::LucideIcon;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use std::path::PathBuf;

/// Single-line editable text field backed by the GPUI-CE component library's
/// real `InputState` editing engine (selection, clipboard, IME, undo).
pub struct TextInput {
    id: &'static str,
    placeholder: &'static str,
    /// Mirrored value for synchronous callers (`text()`); updated on every
    /// component change event and by `set_text`.
    text: String,
    pending_value: Option<String>,
    leading_icon: Option<LucideIcon>,
    large: bool,
    trailing_hint: Option<&'static str>,
    masked: bool,
    newline_separator: Option<char>,
    focus_requested: bool,
    state: Option<Entity<InputState>>,
    subscription: Option<Subscription>,
}

/// Render one Lucide icon through the embedded gpui-icons asset source.
#[must_use]
pub fn icon(icon: LucideIcon) -> gpui::Svg {
    svg().path(icon.asset_path())
}

struct TooltipBubble {
    label: SharedString,
}

impl Render for TooltipBubble {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .px(px(8.0))
            .py(px(4.0))
            .rounded_full()
            .bg(rgb(theme::surface_elevated()))
            .border_1()
            .border_color(rgb(theme::border()))
            .text_xs()
            .text_color(rgb(theme::text()))
            .child(self.label.clone())
    }
}

/// Hover tooltip builder for icon-only controls and compact buttons.
pub fn tooltip_text(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> gpui::AnyView + 'static {
    let label = label.into();
    move |_window, cx| {
        cx.new(|_| TooltipBubble {
            label: label.clone(),
        })
        .into()
    }
}

fn sanitize_single_line(text: &str, newline_separator: Option<char>) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\r' || ch == '\n' {
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            if let Some(separator) = newline_separator
                && !out.is_empty()
                && !out.ends_with(separator)
            {
                out.push(separator);
            }
            continue;
        }
        if ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    if let Some(separator) = newline_separator {
        while out.ends_with(separator) {
            out.pop();
        }
    }
    out
}

/// Displayed text before and after the caret at a UTF-8 byte offset.
#[cfg(test)]
fn split_display_at_caret(text: &str, cursor: usize, masked: bool) -> (String, String) {
    let cursor = cursor.min(text.len());
    let cursor_chars = text[..cursor].chars().count();
    let total_chars = text.chars().count();
    if masked {
        (
            "\u{2022}".repeat(cursor_chars),
            "\u{2022}".repeat(total_chars.saturating_sub(cursor_chars)),
        )
    } else {
        (text[..cursor].to_string(), text[cursor..].to_string())
    }
}

impl TextInput {
    pub fn new(_cx: &mut Context<Self>, id: &'static str, placeholder: &'static str) -> Self {
        Self {
            id,
            placeholder,
            text: String::new(),
            pending_value: None,
            leading_icon: None,
            large: false,
            trailing_hint: None,
            masked: false,
            newline_separator: None,
            focus_requested: false,
            state: None,
            subscription: None,
        }
    }

    /// Mask the value: the component renders bullets and does not expose the
    /// value through accessibility or IME APIs.
    #[must_use]
    pub fn with_masked(mut self) -> Self {
        self.masked = true;
        self
    }

    /// Turn pasted line breaks into `separator` instead of dropping them, so
    /// a comma-or-newline separated list can be pasted into one line.
    #[must_use]
    pub fn with_newline_separator(mut self, separator: char) -> Self {
        self.newline_separator = Some(separator);
        self
    }

    /// Render a leading icon inside the field and use the large Discover style.
    #[must_use]
    pub fn with_leading_icon(mut self, icon: LucideIcon) -> Self {
        self.leading_icon = Some(icon);
        self
    }

    /// Use the taller, roomier field style used by Discover search.
    #[must_use]
    pub fn with_large_style(mut self) -> Self {
        self.large = true;
        self
    }

    /// Show a subtle keyboard hint at the trailing edge of the field.
    #[must_use]
    pub fn with_trailing_hint(mut self, hint: &'static str) -> Self {
        self.trailing_hint = Some(hint);
        self
    }

    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        let text = sanitize_single_line(&text.into(), self.newline_separator);
        self.text.clone_from(&text);
        self.pending_value = Some(text);
        cx.notify();
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = &self.state {
            state.update(cx, |state, cx| state.focus(window, cx));
        } else {
            self.focus_requested = true;
            cx.notify();
        }
    }

    fn ensure_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.state.is_some() {
            return;
        }
        let placeholder = self.placeholder;
        let masked = self.masked;
        let state = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(masked)
        });
        let subscription = cx.subscribe_in(
            &state,
            window,
            |this: &mut Self, state, event: &InputEvent, window, cx| {
                if let InputEvent::Change = event {
                    let raw = state.read(cx).value();
                    let text = sanitize_single_line(&raw, this.newline_separator);
                    if text != *raw {
                        state.update(cx, |state, cx| state.set_value(text.clone(), window, cx));
                    }
                    this.text = text;
                    cx.notify();
                }
            },
        );
        if let Some(set) = self.pending_value.take() {
            state.update(cx, |state, cx| state.set_value(set, window, cx));
        }
        if self.focus_requested {
            state.update(cx, |state, cx| state.focus(window, cx));
            self.focus_requested = false;
        }
        self.state = Some(state);
        self.subscription = Some(subscription);
    }
}

impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_state(window, cx);
        if let Some(set) = self.pending_value.take()
            && let Some(state) = &self.state
        {
            state.update(cx, |state, cx| state.set_value(set, window, cx));
        }
        let focus_handle = self
            .state
            .as_ref()
            .map(|state| state.read(cx).focus_handle(cx));
        let aria_value = if self.masked && !self.text.is_empty() {
            "\u{2022}".repeat(self.text.chars().count())
        } else {
            self.text.clone()
        };
        let mut field = div()
            .id(self.id)
            .role(Role::TextInput)
            .aria_label(self.placeholder)
            .aria_placeholder(self.placeholder)
            .aria_value(aria_value)
            .accessibility_id(self.id)
            .debug_selector(|| self.id.to_owned())
            .relative()
            .flex()
            .items_center()
            .gap_2()
            .w_full()
            .h(px(if self.large { 48.0 } else { 34.0 }))
            .px_3()
            .rounded_full()
            .border_1()
            .border_color(rgba(theme::text_alpha(0x1F)))
            .bg(rgba(if self.large {
                theme::control_glass_strong()
            } else {
                theme::control_glass()
            }))
            .backdrop_blur(px(12.0))
            .cursor_text();
        if let Some(handle) = focus_handle {
            field = field
                .key_context("Input")
                .track_focus(&handle)
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(state) = &this.state {
                        state.update(cx, |state, cx| state.focus(window, cx));
                    }
                }));
        }
        if let Some(leading_icon) = self.leading_icon {
            field = field.child(
                svg()
                    .path(leading_icon.asset_path())
                    .size(px(20.0))
                    .flex_none()
                    .text_color(rgb(theme::text_muted())),
            );
        }
        if let Some(state) = &self.state {
            let mut input = Input::new(state)
                .id(self.id)
                .bordered(false)
                .appearance(false)
                .aria_label(self.placeholder)
                .accessibility_id(self.id)
                .text_color(rgb(theme::text()))
                .text_size(px(if self.large { 16.0 } else { 14.0 }))
                .w_full();
            if let Some(separator) = self.newline_separator {
                let paste_state = state.clone();
                input = input.on_paste(move |item, window, cx| {
                    let Some(text) = item.text() else {
                        return false;
                    };
                    let sanitized = sanitize_single_line(&text, Some(separator));
                    paste_state.update(cx, |state, cx| {
                        state.replace_all(sanitized, window, cx);
                    });
                    true
                });
            }
            field = field.child(div().flex_1().min_w_0().child(input));
        }
        if let Some(hint) = self.trailing_hint {
            field = field.child(
                div()
                    .flex_none()
                    .px_2()
                    .py_0p5()
                    .rounded_full()
                    .border_1()
                    .border_color(rgba(theme::subtle_border()))
                    .text_xs()
                    .text_color(rgb(theme::text_muted()))
                    .child(hint),
            );
        }
        field
    }
}

#[derive(Clone, Copy)]
enum ButtonVariant {
    Default,
    Primary,
    Danger,
    Ghost,
}

fn button_fg(variant: ButtonVariant) -> u32 {
    match variant {
        ButtonVariant::Primary => theme::ink(),
        ButtonVariant::Ghost => theme::text_muted(),
        ButtonVariant::Default | ButtonVariant::Danger => theme::text(),
    }
}

fn build_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: Option<LucideIcon>,
    variant: ButtonVariant,
) -> Stateful<Div> {
    let leading = icon_kind.map(|icon_kind| {
        icon(icon_kind)
            .size(px(15.0))
            .text_color(rgb(button_fg(variant)))
            .into_any_element()
    });
    build_button_with_leading(id, label, leading, variant)
}

fn build_button_with_leading(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    leading: Option<AnyElement>,
    variant: ButtonVariant,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let label = label.into();
    let debug_id = id_string.clone();
    let mut el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.0))
        .h(px(crate::ui::layout::CONTROL_HEIGHT));
    el = match variant {
        ButtonVariant::Default => el
            .px(px(13.0))
            .rounded_full()
            .bg(rgba(theme::control_glass()))
            .backdrop_blur(px(12.0))
            .text_color(rgb(theme::text()))
            .border_1()
            .border_color(rgba(theme::text_alpha(0x1F)))
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(|s| {
                s.bg(rgba(theme::control_glass_strong()))
                    .border_color(rgba(theme::text_alpha(0x33)))
            })
            .active(|s| s.bg(rgb(theme::surface_hover()))),
        ButtonVariant::Primary => el
            .px(px(14.0))
            .rounded_full()
            .bg(rgba(theme::with_alpha(theme::accent(), 0xE0)))
            .backdrop_blur(px(12.0))
            .text_color(rgb(theme::ink()))
            .border_1()
            .border_color(rgb(theme::accent()))
            .text_sm()
            .font_weight(FontWeight::SEMIBOLD)
            .cursor_pointer()
            .hover(|s| {
                s.bg(rgb(theme::accent_hover()))
                    .border_color(rgb(theme::accent_hover()))
            })
            .active(|s| s.bg(rgb(theme::accent_active()))),
        ButtonVariant::Danger => el
            .px(px(13.0))
            .rounded_full()
            .bg(rgb(theme::danger_bg()))
            .text_color(rgb(theme::text()))
            .border_1()
            .border_color(rgba(theme::danger_alpha(0x33)))
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .cursor_pointer()
            .hover(|s| s.bg(rgb(theme::danger_hover()))),
        ButtonVariant::Ghost => el
            .px(px(10.0))
            .rounded_full()
            .border_1()
            .border_color(rgba(0x0000_0000))
            .text_sm()
            .text_color(rgb(theme::text_muted()))
            .cursor_pointer()
            .hover(|s| {
                s.bg(rgb(theme::surface_elevated()))
                    .text_color(rgb(theme::text()))
            }),
    };
    if let Some(leading) = leading {
        el = el.child(leading).child(label);
    } else {
        el = el.child(label);
    }
    crate::ui::animation::interactions::press_feedback(crate::ui::components::focusable(el))
}

fn button_with_loading_variant(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    loading: bool,
    icon_kind: LucideIcon,
    variant: ButtonVariant,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let leading = if loading {
        crate::ui::animation::spinner::spinner(
            format!("{id_string}.spinner"),
            15.0,
            rgb(button_fg(variant)),
        )
    } else {
        icon(icon_kind)
            .size(px(15.0))
            .text_color(rgb(button_fg(variant)))
            .into_any_element()
    };
    build_button_with_leading(id, label, Some(leading), variant)
}

/// Button whose leading icon switches to an animated spinner while loading.
pub fn button_with_loading_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    loading: bool,
    icon_kind: LucideIcon,
    primary: bool,
) -> Stateful<Div> {
    button_with_loading_variant(
        id,
        label,
        loading,
        icon_kind,
        if primary {
            ButtonVariant::Primary
        } else {
            ButtonVariant::Default
        },
    )
}

/// Destructive button whose leading icon becomes a spinner while running.
pub fn danger_button_with_loading_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    loading: bool,
    icon_kind: LucideIcon,
) -> Stateful<Div> {
    button_with_loading_variant(id, label, loading, icon_kind, ButtonVariant::Danger)
}

/// Small styled button element.
pub fn button(id: impl Into<gpui::ElementId>, label: impl Into<SharedString>) -> Stateful<Div> {
    build_button(id, label, None, ButtonVariant::Default)
}

/// Default button with a leading icon.
pub fn button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
) -> Stateful<Div> {
    build_button(id, label, Some(icon_kind), ButtonVariant::Default)
}

pub fn primary_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    build_button(id, label, None, ButtonVariant::Primary)
}

/// Primary button with a leading icon.
pub fn primary_button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
) -> Stateful<Div> {
    build_button(id, label, Some(icon_kind), ButtonVariant::Primary)
}

pub fn danger_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    build_button(id, label, None, ButtonVariant::Danger)
}

/// Destructive button with a leading icon.
pub fn danger_button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
) -> Stateful<Div> {
    build_button(id, label, Some(icon_kind), ButtonVariant::Danger)
}

/// Ghost button with a leading icon.
pub fn ghost_button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
) -> Stateful<Div> {
    build_button(id, label, Some(icon_kind), ButtonVariant::Ghost)
}

/// Square icon-only button for familiar actions. Always carries an accessible
/// name and hover tooltip; use a text button when the action could be unclear.
pub fn icon_only_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let label: SharedString = label.into();
    let debug_id = id_string.clone();
    let el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(crate::ui::layout::CONTROL_HEIGHT))
        .rounded_full()
        .bg(rgb(theme::surface_elevated()))
        .border_1()
        .border_color(rgb(theme::border()))
        .cursor_pointer()
        .hover(|s| {
            s.bg(rgb(theme::surface_hover()))
                .border_color(rgba(theme::text_alpha(0x24)))
        })
        .active(|s| s.bg(rgb(theme::surface_hover())))
        .tooltip(tooltip_text(label))
        .child(
            icon(icon_kind)
                .size(px(16.0))
                .text_color(rgb(theme::text())),
        );
    crate::ui::animation::interactions::press_feedback(crate::ui::components::focusable(el))
}

/// Progress bar exposed as an accessibility node with a stable ID.
#[must_use]
pub fn accessible_progress_bar(
    id: &'static str,
    label: &'static str,
    fraction: f32,
    value: f64,
    max: f64,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .aria_numeric_value(value)
        .aria_min_numeric_value(0.0)
        .aria_max_numeric_value(max.max(0.0))
        .accessibility_id(id)
        .debug_selector(|| id.to_owned())
        .w_full()
        .child(progress_bar(fraction))
}

#[must_use]
pub fn progress_bar(fraction: f32) -> impl IntoElement {
    progress_bar_with_colors(
        fraction,
        rgb(theme::accent_soft()),
        rgb(theme::surface_elevated()),
    )
}

/// Progress bar drawn on top of artwork or video, where it keeps the fixed
/// light media colors in both app appearances.
#[must_use]
pub fn progress_bar_on_media(fraction: f32) -> impl IntoElement {
    progress_bar_with_colors(
        fraction,
        rgb(theme::MEDIA_ACCENT),
        rgba(theme::media_alpha(0x40)),
    )
}

fn progress_bar_with_colors(
    fraction: f32,
    fill_color: gpui::Rgba,
    track_color: gpui::Rgba,
) -> impl IntoElement {
    let fraction = fraction.clamp(0.0, 1.0);
    let fill = div()
        .h_full()
        .rounded_full()
        .bg(fill_color)
        .w(relative(fraction));
    // A video that has only just started would otherwise render a sub-pixel
    // sliver that looks identical to no progress at all.
    let fill = if fraction > 0.0 {
        fill.min_w(px(4.0))
    } else {
        fill
    };
    div()
        .w_full()
        .h(px(6.0))
        .rounded_full()
        .border_1()
        .border_color(rgb(theme::border()))
        .bg(track_color)
        .child(fill)
}

/// Glass surface for floating chrome (menus, popovers, dialogs, top bar): the
/// translucent fill from the theme plus a hairline border. Kept as a helper so
/// the treatment stays identical everywhere and stays reversible.
#[must_use]
pub fn glass_surface() -> Div {
    div()
        .bg(rgba(theme::glass_strong()))
        .backdrop_blur(px(20.0))
        .border_1()
        .border_color(rgba(theme::subtle_border()))
}

#[must_use]
pub fn card() -> Div {
    div()
        .flex()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(theme::RADIUS_LG))
        .bg(rgb(theme::surface()))
        .border_1()
        .border_color(rgba(theme::subtle_border()))
}

/// Poster-style media card used by the Library grid.
pub fn media_card(
    id: impl Into<gpui::ElementId>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    badge: impl Into<SharedString>,
    thumbnail: Option<PathBuf>,
    progress: Option<f32>,
    actions: AnyElement,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    let title = title.into();
    let card_label = title.to_string();
    let preview: AnyElement = match thumbnail {
        Some(path) => img(path)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .child(
                icon(LucideIcon::Image)
                    .size(px(22.0))
                    .text_color(rgb(theme::text_muted())),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::text_muted()))
                    .child("No preview"),
            )
            .into_any_element(),
    };

    div()
        .id(id)
        .role(Role::Group)
        .aria_label(card_label)
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .w(px(236.0))
        .flex()
        .flex_col()
        .rounded_lg()
        .overflow_hidden()
        .bg(rgb(theme::surface()))
        .border_1()
        .border_color(rgb(theme::elevated()))
        .hover(|style| style.border_color(rgb(theme::accent())))
        .child(
            div()
                .relative()
                .w_full()
                .h(px(132.0))
                .bg(rgb(theme::bg()))
                .child(preview)
                .child(
                    div()
                        .absolute()
                        .top_2()
                        .left_2()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(rgb(theme::bg()))
                        .text_xs()
                        .text_color(rgb(theme::text()))
                        .child(badge.into()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .flex_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::text()))
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .font_family(theme::FONT_MONO)
                        .text_color(rgb(theme::text_muted()))
                        .truncate()
                        .child(subtitle.into()),
                )
                .when_some(progress, |el, fraction| el.child(progress_bar(fraction)))
                .child(div().flex().flex_wrap().gap_2().mt_1().child(actions)),
        )
}

/// Portrait poster card used by the media-library sections.
#[allow(clippy::too_many_arguments)]
pub fn poster_card(
    id: impl Into<gpui::ElementId>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    extra: Option<String>,
    badge: impl Into<SharedString>,
    poster: Option<PathBuf>,
    progress: Option<f32>,
    actions: AnyElement,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    let title = title.into();
    let card_label = title.to_string();
    let preview: AnyElement = match poster {
        Some(path) => img(path)
            .size_full()
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap_1()
            .child(
                icon(LucideIcon::Image)
                    .size(px(22.0))
                    .text_color(rgb(theme::text_muted())),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(rgb(theme::text_muted()))
                    .child("No poster"),
            )
            .into_any_element(),
    };
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(card_label)
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .w(px(176.0))
        .flex()
        .flex_col()
        .rounded_lg()
        .overflow_hidden()
        .bg(rgb(theme::surface()))
        .border_1()
        .border_color(rgb(theme::elevated()))
        .hover(|style| style.border_color(rgb(theme::accent())))
        .child(
            div()
                .relative()
                .w_full()
                .h(px(252.0))
                .bg(rgb(theme::bg()))
                .child(preview)
                .child(
                    div()
                        .absolute()
                        .top_2()
                        .left_2()
                        .px_2()
                        .py_0p5()
                        .rounded_sm()
                        .bg(rgb(theme::bg()))
                        .text_xs()
                        .text_color(rgb(theme::text()))
                        .child(badge.into()),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .p_3()
                .flex_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(rgb(theme::text()))
                        .truncate()
                        .child(title),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(rgb(theme::text_muted()))
                        .truncate()
                        .child(subtitle.into()),
                )
                .when_some(extra, |el, extra| {
                    el.child(
                        div()
                            .text_xs()
                            .text_color(rgb(theme::text_muted()))
                            .truncate()
                            .child(extra),
                    )
                })
                .when_some(progress, |el, fraction| el.child(progress_bar(fraction)))
                .child(div().flex().flex_wrap().gap_2().mt_1().child(actions)),
        )
}

/// Quiet secondary action with no fill until hovered.
pub fn ghost_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    build_button(id, label, None, ButtonVariant::Ghost)
}

/// Section heading row used on Home, Library and Downloads.
pub fn section_header(
    id: &'static str,
    title: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Stateful<Div> {
    let title = title.into();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(title.clone())
        .accessibility_id(id)
        .debug_selector(|| id.to_owned())
        .flex()
        .items_center()
        .justify_between()
        .gap_3()
        .w_full()
        .child(
            div()
                .text_lg()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(title),
        )
        .when_some(action, ParentElement::child)
}

/// Guided empty state with an optional primary action.
pub fn empty_state(
    id: &'static str,
    title: impl Into<SharedString>,
    body: impl Into<SharedString>,
    action: Option<AnyElement>,
) -> Stateful<Div> {
    let title = title.into();
    let body = body.into();
    div()
        .id(id)
        .role(Role::Group)
        .aria_label(title.clone())
        .accessibility_id(id)
        .debug_selector(|| id.to_owned())
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap_3()
        .p_8()
        .rounded(px(theme::RADIUS_XL))
        .bg(rgba(theme::control_glass()))
        .backdrop_blur(px(12.0))
        .border_1()
        .border_color(rgba(theme::subtle_border()))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(48.0))
                .rounded_full()
                .bg(rgba(theme::accent_alpha(0x1A)))
                .border_1()
                .border_color(rgba(theme::accent_alpha(0x4D)))
                .child(
                    icon(LucideIcon::Clapperboard)
                        .size(px(21.0))
                        .text_color(rgb(theme::accent())),
                ),
        )
        .child(
            div()
                .text_xl()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme::text()))
                .child(title),
        )
        .child(
            div()
                .max_w(px(460.0))
                .text_center()
                .text_sm()
                .text_color(rgb(theme::text_muted()))
                .child(body),
        )
        .when_some(action, ParentElement::child)
}

/// Selectable filter/sort chip with toggled accessibility state.
/// Muted, non-interactive label for a library item whose source is gone: it
/// says why there is no Play button instead of leaving an inert card.
pub fn source_unavailable_label(id: impl Into<gpui::ElementId>) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    div()
        .id(id)
        .role(Role::Label)
        .aria_label("Source unavailable: this item has no saved magnet link or torrent address")
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .flex()
        .items_center()
        .h(px(30.0))
        .px(px(2.0))
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(theme::text_muted()))
        .tooltip(tooltip_text(
            "Source unavailable: the torrent and its saved magnet or torrent link are both gone. Details and Remove still work.",
        ))
        .child("Source unavailable")
}

pub fn chip(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let label = label.into();
    let debug_id = id_string.clone();
    let mut el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(active)
        .aria_toggled(gpui::Toggled::from(active))
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .flex()
        .items_center()
        .h(px(30.0))
        .px(px(11.0))
        .rounded_full()
        .text_sm()
        .cursor_pointer()
        .child(label);
    if active {
        el = el
            .bg(rgb(theme::selected_bg()))
            .text_color(rgb(theme::text()))
            .border_1()
            .border_color(rgb(theme::accent()));
    } else {
        el = el
            .bg(rgb(theme::surface_elevated()))
            .text_color(rgb(theme::text_muted()))
            .border_1()
            .border_color(rgb(theme::border()))
            .hover(|s| {
                s.bg(rgb(theme::surface_hover()))
                    .text_color(rgb(theme::text()))
            });
    }
    crate::ui::animation::interactions::press_feedback(crate::ui::components::focusable(el))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_segments_split_at_utf8_offsets() {
        // Cursor before, inside and after a multi-byte string.
        assert_eq!(
            split_display_at_caret("aé😀z", 0, false),
            (String::new(), "aé😀z".to_owned())
        );
        assert_eq!(
            split_display_at_caret("aé😀z", 1, false),
            ("a".to_owned(), "é😀z".to_owned())
        );
        // "é" is 2 bytes and "😀" is 4 bytes.
        assert_eq!(
            split_display_at_caret("aé😀z", 3, false),
            ("aé".to_owned(), "😀z".to_owned())
        );
        assert_eq!(
            split_display_at_caret("aé😀z", "aé😀z".len(), false),
            ("aé😀z".to_owned(), String::new())
        );
    }

    #[test]
    fn pasted_line_breaks_become_the_configured_separator() {
        assert_eq!(
            sanitize_single_line("http://a/x.py\r\nhttp://b/y.py\n\nhttp://c/z.py", Some(',')),
            "http://a/x.py,http://b/y.py,http://c/z.py"
        );
        assert_eq!(sanitize_single_line("a\nb\n", Some(',')), "a,b");
        assert_eq!(sanitize_single_line("a\nb", None), "ab");
    }

    #[test]
    fn masked_caret_segments_keep_one_bullet_per_character() {
        let text = "aé😀";
        let (before, after) = split_display_at_caret(text, 3, true);
        assert_eq!(before, "\u{2022}\u{2022}");
        assert_eq!(after, "\u{2022}");
        assert!(!before.contains('a') && !after.contains('é'));
        assert_eq!(
            split_display_at_caret("", 0, true),
            (String::new(), String::new())
        );
    }
}
