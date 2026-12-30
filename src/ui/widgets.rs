use crate::ui::kit::{icon, progress_bar, tooltip_text};
use crate::ui::theme;
use gpui::{
    AnyElement, App, Div, FontWeight, IntoElement, ObjectFit, Role, SharedString, Stateful, Styled,
    Window, div, img, prelude::*, px, rgb, rgba,
};
use gpui_icons::LucideIcon;
use std::path::PathBuf;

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

/// What the leading slot of a kit button shows.
#[derive(Clone, Copy)]
enum ButtonLead {
    Icon(LucideIcon),
    Spinner,
}

/// One button of the app's family, on the kit's `Button`.
///
/// The kit button draws the control, owns the click handler and brings focus,
/// hover and keyboard activation with it, but its `accessibility_id` builder is
/// a no-op, so the id, role, label and debug selector the bridge finds stay on
/// an outer `div` — the same shape as `kit::switch`.
fn kit_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    lead: Option<ButtonLead>,
    variant: ButtonVariant,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    use gpui_kit::component::button::Button;
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    let label: SharedString = label.into();
    let fg = rgb(button_fg(variant));
    let mut button = Button::new(format!("{id_string}.button"))
        .label(label.clone())
        .accessibility_label(label.clone())
        .on_click(on_click)
        .h(px(crate::ui::layout::CONTROL_HEIGHT))
        .rounded_full()
        .border_1()
        .text_sm();
    button = match lead {
        Some(ButtonLead::Icon(icon_kind)) => {
            button.icon(icon(icon_kind).size(px(15.0)).text_color(fg))
        }
        Some(ButtonLead::Spinner) => button.icon(crate::ui::kit::spinner(15.0, fg)),
        None => button,
    };
    // Colours stay the app's own; the kit's hover and active states come from
    // the bridged theme instead of the per-call `.hover()` these builders used
    // to chain (a second hover on a kit button trips a gpui assertion).
    button = match variant {
        ButtonVariant::Default => button
            .px(px(13.0))
            .bg(rgba(theme::control_glass()))
            .backdrop_blur(px(12.0))
            .text_color(rgb(theme::text()))
            .border_color(rgba(theme::text_alpha(0x1F)))
            .font_weight(FontWeight::MEDIUM),
        ButtonVariant::Primary => button
            .px(px(14.0))
            .bg(rgba(theme::with_alpha(theme::accent(), 0xE0)))
            .backdrop_blur(px(12.0))
            .text_color(rgb(theme::ink()))
            .border_color(rgb(theme::accent()))
            .font_weight(FontWeight::SEMIBOLD),
        ButtonVariant::Danger => button
            .px(px(13.0))
            .bg(rgb(theme::danger_bg()))
            .text_color(rgb(theme::text()))
            .border_color(rgba(theme::danger_alpha(0x33)))
            .font_weight(FontWeight::MEDIUM),
        ButtonVariant::Ghost => button
            .px(px(10.0))
            .text_color(rgb(theme::text_muted()))
            .border_color(rgba(0x0000_0000)),
    };
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label)
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .child(button)
}

fn button_with_loading_variant(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    loading: bool,
    icon_kind: LucideIcon,
    variant: ButtonVariant,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let lead = Some(if loading {
        ButtonLead::Spinner
    } else {
        ButtonLead::Icon(icon_kind)
    });
    kit_button(id, label, lead, variant, on_click)
}

/// Button whose leading icon switches to an animated spinner while loading.
pub fn button_with_loading_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    loading: bool,
    icon_kind: LucideIcon,
    primary: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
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
        on_click,
    )
}

/// Destructive button whose leading icon becomes a spinner while running.
pub fn danger_button_with_loading_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    loading: bool,
    icon_kind: LucideIcon,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    button_with_loading_variant(
        id,
        label,
        loading,
        icon_kind,
        ButtonVariant::Danger,
        on_click,
    )
}

/// Small styled button element.
pub fn button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    kit_button(id, label, None, ButtonVariant::Default, on_click)
}

/// Default button with a leading icon.
pub fn button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    kit_button(
        id,
        label,
        Some(ButtonLead::Icon(icon_kind)),
        ButtonVariant::Default,
        on_click,
    )
}

/// Primary button with a leading icon.
pub fn primary_button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    kit_button(
        id,
        label,
        Some(ButtonLead::Icon(icon_kind)),
        ButtonVariant::Primary,
        on_click,
    )
}

/// Destructive button with a leading icon.
pub fn danger_button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    kit_button(
        id,
        label,
        Some(ButtonLead::Icon(icon_kind)),
        ButtonVariant::Danger,
        on_click,
    )
}

/// Ghost button with a leading icon.
pub fn ghost_button_with_icon(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    kit_button(
        id,
        label,
        Some(ButtonLead::Icon(icon_kind)),
        ButtonVariant::Ghost,
        on_click,
    )
}

/// Square icon-only button for familiar actions. Always carries an accessible
/// name and hover tooltip; use a text button when the action could be unclear.
///
/// The kit's `Button` draws the control and handles the click, but its
/// `accessibility_id` builder is a no-op, so the id, role and debug selector
/// the bridge finds live on an outer `div` — the same shape as `kit::switch`.
pub fn icon_only_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    icon_kind: LucideIcon,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    use gpui_kit::component::button::Button;
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    let label: SharedString = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .accessibility_id(id_string.clone())
        .debug_selector(move || debug_id)
        .tooltip(tooltip_text(label.clone()))
        .child(
            Button::new(format!("{id_string}.button"))
                .icon(
                    icon(icon_kind)
                        .size(px(16.0))
                        .text_color(rgb(theme::text())),
                )
                .accessibility_label(label.clone())
                .tooltip(label)
                .on_click(on_click)
                .size(px(crate::ui::layout::CONTROL_HEIGHT))
                .rounded_full()
                .bg(rgb(theme::surface_elevated()))
                .border_1()
                .border_color(rgb(theme::border())),
        )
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
    let progress_id = format!("{id_string}.progress");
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
                .when_some(progress, |el, fraction| {
                    el.child(progress_bar(progress_id, fraction))
                })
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
    let progress_id = format!("{id_string}.progress");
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
                .when_some(progress, |el, fraction| {
                    el.child(progress_bar(progress_id, fraction))
                })
                .child(div().flex().flex_wrap().gap_2().mt_1().child(actions)),
        )
}

/// Quiet secondary action with no fill until hovered.
pub fn ghost_button(
    id: impl Into<gpui::ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    kit_button(id, label, None, ButtonVariant::Ghost, on_click)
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
