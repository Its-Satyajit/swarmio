//! The single door onto the GPUI-CE kit's component layer (ADR 0009).
//!
//! Two jobs live here and nowhere else:
//!
//! 1. [`init`] runs `gpui_kit::init` once and pushes the app's own palette
//!    (`crate::ui::theme`) into the kit's global theme, so a kit component
//!    paints the app's colors instead of the kit defaults.
//! 2. Every kit component the app adopts is wrapped here and the wrapper keeps
//!    the app's stable `id`, accessibility `role`, `aria_label`,
//!    `accessibility_id` and `debug_selector`. Those ids are a contract:
//!    `tests/debug_ui.rs` clicks on them and `crate::ui::component_registry`
//!    lists every one. A kit component is wrapped, never substituted raw.

use crate::ui::theme;
use gpui::{
    AnyView, App, ClickEvent, Div, ElementId, Entity, FontWeight, Hsla, Keystroke, Rgba, Role,
    SharedString, Stateful, Toggled, Window, div, prelude::*, px, rgb, rgb_to_hsla, rgba,
};
use gpui_icons::LucideIcon;
use gpui_kit::base::Toggle;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::collapsible::Collapsible;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::progress::Progress;
/// The kit's scrollbars, for any element that scrolls.
///
/// Adopted in place of `overflow_y_scroll` (`overflow_y_scrollbar`), which
/// leaves the scroll area without a visible thumb. Re-exported here so the
/// trait comes through the same door as every other kit component.
pub use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, Sizable as _, Size, Theme, ThemeMode};

/// The kit's window root, re-exported so the app names one type.
pub use gpui_kit::base::Root;

/// The kit's text input and its state, re-exported through the one door.
pub use gpui_kit::component::input::{Input, InputState};

/// A search field the way this app draws them: the glass pill, the leading
/// magnifier and the app's 34px control height.
///
/// The kit's `Input` writes no accessibility author id (`gpui_ce_components`
/// keeps `accessibility_id` source-compatible and drops it), so the app's id,
/// role, label and current value live on a wrapper `div` that tracks the
/// input's own focus handle: the bridge focuses that node and the keystrokes
/// still land in the kit input.
pub fn input(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    cx: &App,
) -> Stateful<Div> {
    text_field_with(
        state,
        id,
        placeholder,
        cx,
        Some(LucideIcon::Search),
        34.0,
        None,
    )
}

/// A masked field (API keys): the kit input in password mode, and the app's
/// accessibility value mirrors bullets so the secret never enters the tree.
pub fn masked_field(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    cx: &App,
) -> Stateful<Div> {
    use gpui::Focusable as _;
    let focus = state.read(cx).focus_handle(cx);
    let value = state.read(cx).value();
    let masked = "\u{2022}".repeat(value.chars().count());
    let click_focus = focus.clone();
    div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(placeholder)
        .aria_placeholder(placeholder)
        .aria_value(masked)
        .accessibility_id(id)
        .debug_selector(move || id.to_owned())
        .track_focus(&focus)
        .w_full()
        .on_click(move |_, window, cx| window.focus(&click_focus, cx))
        .child(
            Input::new(state)
                .content_type(gpui_kit::component::input::InputContentType::Password)
                .appearance(false)
                .bordered(false)
                .h(px(34.0))
                .w_full()
                .px(px(12.0))
                .rounded_full()
                .border_1()
                .border_color(rgba(theme::text_alpha(0x1F)))
                .bg(rgba(theme::control_glass()))
                .backdrop_blur(px(12.0)),
        )
}

/// A plain field in the app's glass pill: no leading icon.
pub fn text_field(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    cx: &App,
) -> Stateful<Div> {
    text_field_with(state, id, placeholder, cx, None, 34.0, None)
}

/// The plugin URL field: a plain field that turns pasted or typed line breaks
/// into commas, so a list pasted one URL per line stays a list.
pub fn url_list_field(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    cx: &App,
) -> Stateful<Div> {
    let paste_state = state.clone();
    text_field_decorated(state, id, placeholder, cx, None, 34.0, None, move |field| {
        let state = paste_state.clone();
        field.on_paste(move |item, window, cx| {
            let Some(text) = item.text() else {
                return false;
            };
            let list = text
                .split(['\n', '\r', ','])
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(",");
            state.update(cx, |input, cx| input.set_value(list, window, cx));
            true
        })
    })
    .on_key_down({
        let state = state.clone();
        move |event, window, cx| {
            let is_newline = event.keystroke.key == "enter"
                || event
                    .keystroke
                    .key_char
                    .as_deref()
                    .is_some_and(|c| c == "\n" || c == "\r");
            if !is_newline {
                return;
            }
            state.update(cx, |input, cx| {
                let value = input.value().to_string();
                input.set_value(format!("{value},"), window, cx);
            });
        }
    })
}

/// The large Discover search field: 52px, a magnifier and a hint chip on the
/// right.
pub fn search_field_large(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    hint: &'static str,
    cx: &App,
) -> Stateful<Div> {
    text_field_with(
        state,
        id,
        placeholder,
        cx,
        Some(LucideIcon::Search),
        52.0,
        Some(
            div()
                .flex_none()
                .px_2()
                .py_0p5()
                .rounded_full()
                .border_1()
                .border_color(rgba(theme::subtle_border()))
                .text_xs()
                .text_color(rgb(theme::text_muted()))
                .child(hint)
                .into_any_element(),
        ),
    )
}

fn text_field_with(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    cx: &App,
    leading: Option<LucideIcon>,
    height: f32,
    suffix: Option<gpui::AnyElement>,
) -> Stateful<Div> {
    text_field_decorated(
        state,
        id,
        placeholder,
        cx,
        leading,
        height,
        suffix,
        |field| field,
    )
}

/// The same field with one more builder call on the kit input, for a field
/// that needs its own paste or content-type behaviour.
#[allow(clippy::too_many_arguments)]
fn text_field_decorated(
    state: &Entity<InputState>,
    id: &'static str,
    placeholder: &'static str,
    cx: &App,
    leading: Option<LucideIcon>,
    height: f32,
    suffix: Option<gpui::AnyElement>,
    decorate: impl Fn(Input) -> Input,
) -> Stateful<Div> {
    use gpui::Focusable as _;
    let focus = state.read(cx).focus_handle(cx);
    let value = state.read(cx).value();
    let click_focus = focus.clone();
    let mut field = Input::new(state)
        .appearance(false)
        .bordered(false)
        .h(px(height))
        .w_full()
        .px(px(12.0))
        .rounded_full()
        .border_1()
        .border_color(rgba(theme::text_alpha(0x1F)))
        .bg(rgba(theme::control_glass()))
        .backdrop_blur(px(12.0));
    if let Some(leading) = leading {
        field = field.prefix(
            icon(leading)
                .size(px(15.0))
                .text_color(rgb(theme::text_muted())),
        );
    }
    if let Some(suffix) = suffix {
        field = field.suffix(suffix);
    }
    let field = decorate(field);
    div()
        .id(id)
        .role(Role::TextInput)
        .aria_label(placeholder)
        .aria_placeholder(placeholder)
        .aria_value(value)
        .accessibility_id(id)
        .debug_selector(move || id.to_owned())
        .track_focus(&focus)
        .w_full()
        .on_click(move |_, window, cx| window.focus(&click_focus, cx))
        .child(field)
}

/// The kit's group box, re-exported so a section shell comes through the one
/// door. Its normal variant draws no surface of its own, so the app keeps the
/// glass card in `content_style` and only the title/content split comes from
/// the kit.
pub use gpui_kit::component::group_box::GroupBox;

/// Wrap the app's view in the kit's `Root`, the way a window is opened.
///
/// The kit hangs its dialog, sheet and notification layers off this root
/// (`WindowState`), so `window.open_dialog` panics with `ROOT_MISSING` until
/// the view sits inside it. `gpui_kit::init` — called by [`init`] — registers
/// the plugin that `Root` mounts.
#[must_use]
pub fn root(view: impl Into<AnyView>, window: &mut Window, cx: &mut App) -> Entity<Root> {
    cx.new(|cx| Root::new(view, window, cx))
}

/// One Lucide icon rendered through the kit's `Icon`.
///
/// The app keeps `gpui-icons` (Lucide) as its icon set (ADR 0008 §3); the kit
/// paints the same SVG asset, so callers keep their `.size()` and
/// `.text_color()` styling unchanged.
#[must_use]
pub fn icon(icon: LucideIcon) -> Icon {
    Icon::default().path(icon.asset_path())
}

/// A selectable filter pill, on the kit's `Tag`.
///
/// Replaces `widgets::chip`. The outer `div` keeps the app's id, role and
/// labels — the kit `Tag` carries none of them — and the colours stay the
/// app's own through `Tag::custom`.
pub fn chip(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    let label = label.into();
    let (background, foreground, border) = if active {
        (theme::selected_bg(), theme::text(), theme::accent())
    } else {
        (
            theme::surface_elevated(),
            theme::text_muted(),
            theme::border(),
        )
    };
    let el = div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_selected(active)
        .aria_toggled(Toggled::from(active))
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .cursor_pointer()
        .child(
            Tag::custom(opaque(background), opaque(foreground), opaque(border))
                .rounded_full()
                .h(px(30.0))
                .px(px(11.0))
                .text_sm()
                .child(label),
        );
    crate::ui::animation::interactions::press_feedback(crate::ui::components::focusable(el))
}

/// A horizontal progress bar, on the kit's `Progress`.
///
/// Replaces `widgets::progress_bar`. The fill stays the app's `accent_soft`
/// and the 6px pill height, the kit supplies the track and the value
/// transition, so a bar that moves animates instead of jumping.
pub fn progress_bar(id: impl Into<ElementId>, fraction: f32) -> Progress {
    let fraction = fraction.clamp(0.0, 1.0);
    // A bar that has only just started would otherwise render a sub-pixel
    // sliver indistinguishable from no progress at all; 2% of a typical 200px
    // track is the 4px the hand-rolled bar pinned it to.
    let fraction = if fraction > 0.0 {
        fraction.max(0.02)
    } else {
        0.0
    };
    Progress::new(id)
        .with_size(Size::Small)
        .color(opaque(theme::accent_soft()))
        .value(fraction * 100.0)
}

/// A collapsible region, on the kit's `Collapsible`.
///
/// Replaces the `if open { row = row.child(panel) }` pattern: the trigger stays
/// a child of the region and the kit mounts the content only while it is open,
/// so the panel's state and animation have one owner.
#[must_use]
pub fn collapsible(open: bool) -> Collapsible {
    Collapsible::new().open(open)
}

/// An underline-style category/filter tab, on the kit's `Toggle`.
///
/// Replaces `components::underline_tab`. The kit owns the button role, the
/// toggled state, focus and keyboard activation; the app keeps its id, labels
/// and the pill look. Callers hand the click through, since the kit's toggle
/// takes its handler rather than exposing `.on_click` for chaining.
pub fn underline_tab(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    icon_kind: Option<LucideIcon>,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Toggle {
    let label = label.into();
    let fg = if selected {
        theme::text()
    } else {
        theme::text_muted()
    };
    let tab = toggle(id.into(), label.clone(), selected, on_toggle)
        .flex()
        .items_center()
        .gap(px(6.0))
        .h(px(crate::ui::layout::CONTROL_HEIGHT))
        .px(px(12.0))
        .rounded_full()
        .border_1()
        .when(selected, |el| {
            el.bg(rgb(theme::selected_bg()))
                .border_color(rgba(theme::accent_alpha(0x66)))
        })
        .when(!selected, |el| {
            el.border_color(rgba(0x0000_0000)).hover(|style| {
                style
                    .bg(rgb(theme::surface_elevated()))
                    .text_color(rgb(theme::text()))
            })
        })
        .text_sm()
        .font_weight(if selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        })
        .text_color(rgb(fg));
    let mut el = tab;
    if let Some(icon_kind) = icon_kind {
        el = el.child(icon(icon_kind).size(px(14.0)).text_color(rgb(if selected {
            theme::accent_soft()
        } else {
            theme::text_muted()
        })));
    }
    el.child(label)
}

/// A compact segmented option for sort and density switches, on the kit's
/// `Toggle`.
///
/// Replaces `components::segmented_option` with the same id, labels and glass
/// treatment as before.
pub fn segmented_option(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    selected: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Toggle {
    let id = id.into();
    let label = label.into();
    let option = toggle(id, label.clone(), selected, on_toggle)
        .flex()
        .items_center()
        .h(px(28.0))
        .px(px(10.0))
        .rounded_full()
        .border_1()
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(label);
    if selected {
        option
            .bg(rgba(theme::control_glass_strong()))
            .backdrop_blur(px(12.0))
            .border_color(rgb(theme::accent()))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(rgb(theme::text()))
    } else {
        option
            .border_color(rgba(0x0000_0000))
            .text_color(rgb(theme::text_muted()))
            .hover(|style| {
                style
                    .bg(rgba(theme::control_glass()))
                    .text_color(rgb(theme::text()))
            })
    }
}

/// The shared half of the two tab builders: the app's id, announced name and
/// debug selector on the kit's `Toggle`, with the caller's action adapted to
/// the kit's `on_change` signature.
fn toggle(
    id: ElementId,
    label: SharedString,
    pressed: bool,
    on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Toggle {
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    Toggle::new(id)
        .pressed(pressed)
        .accessibility_label(label)
        .on_change(move |_, event, window, cx| on_toggle(event, window, cx))
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
}

/// A checkbox, on the kit's `Checkbox`.
///
/// Replaces the hand-built selection box in the plugin list. The kit accepts
/// the app's id and carries the `CheckBox` role, the announced name and the
/// toggled state itself, so the wrapper only forwards the debug selector and
/// turns the caller's action into the kit's `on_change`.
#[must_use]
pub fn checkbox(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Checkbox {
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    Checkbox::new(id)
        .checked(checked)
        .accessibility_label(label)
        .on_change(move |_, window, cx| on_toggle(window, cx))
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
}

/// A hover tooltip, on the kit's `Tooltip`.
///
/// Replaces `widgets::tooltip_text` and keeps the same shape: a builder handed
/// to gpui's `.tooltip(...)`, so the ~50 call sites only change where they
/// import it from. The kit paints the bubble, its shadow and its type.
pub fn tooltip_text(
    label: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let label: SharedString = label.into();
    move |window, cx| Tooltip::new(label.clone()).build(window, cx)
}

/// A rotating loading indicator, on the kit's `Spinner`.
///
/// Replaces `animation::spinner::spinner`. The kit owns the rotation and its
/// reduced-motion handling; the glyph stays Lucide's `LoaderCircle` and the
/// caller keeps its own size and colour.
#[must_use]
pub fn spinner(size: f32, color: Rgba) -> Spinner {
    Spinner::new()
        .icon(icon(LucideIcon::LoaderCircle))
        .with_size(Size::Size(px(size)))
        .color(rgb_to_hsla(color))
}

/// A poster-sized loading placeholder, on the kit's `Skeleton`.
///
/// Replaces `components::artwork_skeleton`. The kit pulses the block; the app
/// keeps the glass fill and hairline border it uses over artwork.
#[must_use]
pub fn artwork_skeleton(width: f32, height: f32, radius: f32) -> Skeleton {
    Skeleton::new()
        .w(px(width))
        .h(px(height))
        .rounded(px(radius))
        .bg(rgba(theme::control_glass_strong()))
        .border_1()
        .border_color(rgba(theme::text_alpha(0x24)))
}

/// A text-line loading placeholder, on the kit's `Skeleton`.
///
/// Replaces Discover's `skeleton_block`: the same flat `elevated` fill, sized
/// by the caller and pulsed by the kit.
#[must_use]
pub fn skeleton_line(width: Option<f32>, height: f32, radius: f32) -> Skeleton {
    let block = Skeleton::new()
        .h(px(height))
        .rounded(px(radius))
        .bg(rgb(theme::elevated()));
    match width {
        Some(width) => block.w(px(width)),
        None => block.w_full(),
    }
}

/// One keycap, on the kit's `Kbd`.
///
/// Replaces the hand-built keycap in the player's shortcut list. The kit names
/// the key the way the platform does (`⌘`/`⇧` on macOS, `Ctrl`/`Shift`
/// elsewhere), so the same list reads correctly on every build.
#[must_use]
pub fn kbd(stroke: Keystroke) -> Kbd {
    Kbd::new(stroke)
}

/// The platform's own wording for a keystroke, for aria labels and tests.
#[must_use]
pub fn kbd_label(stroke: &Keystroke) -> String {
    Kbd::format(stroke)
}

/// A circular avatar, on the kit's `Avatar`.
///
/// Replaces the hand-built circle in Settings → About: the contributor's
/// picture when there is one, otherwise their initials on a tint the kit picks
/// from the name, so the same person always gets the same colour.
#[must_use]
pub fn avatar(image: Option<std::path::PathBuf>, name: &str, size: f32) -> Avatar {
    let avatar = Avatar::new()
        .name(name.to_owned())
        .with_size(Size::Size(px(size)));
    match image {
        Some(path) => avatar.src(path),
        None => avatar,
    }
}

/// An on/off switch, on the kit's `Switch`.
///
/// Replaces `components::switch`. The kit owns the track, the thumb travel, the
/// focus ring and the keyboard handling; the outer `div` keeps the app's id,
/// role, `"<label>: On|Off"` announced name and debug selector, because the
/// kit's `Switch` takes no id or accessibility attributes of its own. The
/// caller's action is handed to the kit as `on_change`, which is why a site
/// that used `cx.listener` now closes over `cx.entity()` instead.
#[must_use]
pub fn switch(
    id: impl Into<ElementId>,
    label: &str,
    value: bool,
    on_toggle: impl Fn(&mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    let id = id.into();
    let id_string = id.to_string();
    let debug_id = id_string.clone();
    let kit_id = format!("{id_string}.switch");
    let aria = format!("{label}: {}", if value { "On" } else { "Off" });
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(aria.clone())
        .aria_toggled(Toggled::from(value))
        .accessibility_id(id_string)
        .debug_selector(move || debug_id)
        .flex()
        .items_center()
        .child(
            Switch::new(kit_id)
                .checked(value)
                .accessibility_label(aria)
                .on_change(move |_, window, cx| on_toggle(window, cx)),
        )
}

/// A status pill, on the kit's `Tag`.
///
/// Replaces the hand-built pills in the Downloads rows and the media details
/// overlay. The colours are the app's packed `0xRRGGBBAA` tokens, so a
/// translucent fill stays translucent; children (icon, text) are the caller's.
#[must_use]
pub fn status_pill(background: u32, border: u32, foreground: u32) -> Tag {
    Tag::custom(
        translucent(background),
        translucent(foreground),
        translucent(border),
    )
    .flex_shrink_0()
    .px(px(7.0))
    .py(px(2.0))
    .rounded(px(theme::RADIUS_SM))
    .text_xs()
    .font_weight(FontWeight::MEDIUM)
}

/// An opaque app token (`0xRRGGBB`) as a kit color.
fn opaque(token: u32) -> Hsla {
    rgb_to_hsla(rgb(token))
}

/// A translucent app token (`0xRRGGBBAA`) as a kit color.
fn translucent(token: u32) -> Hsla {
    rgb_to_hsla(rgba(token))
}

/// Initialize the kit and bridge the app palette into its theme.
///
/// Called once at startup (`src/main.rs`) and by every test harness that opens
/// a window.
pub fn init(cx: &mut App) {
    gpui_kit::init(cx);
    sync_theme(cx);
}

/// Push `theme::*` into the kit's global theme.
///
/// Two updates on purpose: setting `mode` loads that mode's registered theme
/// and overwrites anything edited in the same closure, so the palette goes in
/// a second pass. The app follows the platform appearance itself
/// (`theme::follow_appearance`), so this mirrors whatever palette is active and
/// is called again wherever the palette moves.
///
/// Requires [`init`] to have run: the kit's theme is a global it installs.
pub fn sync_theme(cx: &mut App) {
    let mode = if theme::is_dark() {
        ThemeMode::Dark
    } else {
        ThemeMode::Light
    };
    Theme::update(cx, |theme| theme.mode = mode);
    Theme::update(cx, |theme| {
        theme.font_family = theme::FONT_UI.into();
        theme.mono_font_family = theme::FONT_MONO.into();
        // The app's own type scale is `em` multiples of gpui's default 16px
        // rem, and the kit's `Root` pushes this value into the window with
        // `set_rem_size`. Keeping it at 16 leaves every `text_sm()`/`text_xs()`
        // exactly where it was before the root was adopted.
        theme.font_size = px(16.0);
        theme.mono_font_size = px(theme::TYPE_BODY_SMALL);
        theme.radius = px(theme::RADIUS_SM);
        theme.radius_lg = px(theme::RADIUS_LG);

        let colors = &mut theme.colors;
        // Surfaces and text.
        colors.background = opaque(theme::bg());
        colors.foreground = opaque(theme::text());
        colors.muted = opaque(theme::surface());
        colors.muted_foreground = opaque(theme::text_muted());
        colors.border = opaque(theme::border());
        colors.ring = opaque(theme::focus());
        colors.overlay = translucent(theme::scrim());
        colors.link = opaque(theme::link());
        // Action roles.
        colors.primary = opaque(theme::accent());
        colors.primary_hover = opaque(theme::accent_hover());
        colors.primary_active = opaque(theme::accent_active());
        colors.primary_foreground = opaque(theme::ink());
        colors.secondary = opaque(theme::surface_elevated());
        colors.secondary_hover = opaque(theme::surface_hover());
        colors.secondary_foreground = opaque(theme::text());
        colors.accent = opaque(theme::surface_hover());
        colors.accent_foreground = opaque(theme::text());
        // Lists, fields, popovers.
        colors.input = opaque(theme::subtle_border());
        colors.popover = opaque(theme::elevated());
        colors.popover_foreground = opaque(theme::text());
        colors.list = opaque(theme::surface());
        colors.list_hover = opaque(theme::surface_hover());
        colors.list_active = opaque(theme::selected_bg());
        colors.selection = translucent(theme::accent_tint());
        colors.skeleton = opaque(theme::surface_hover());
        colors.switch = opaque(theme::surface_hover());
        colors.switch_thumb = opaque(theme::text_muted());
        colors.progress_bar = opaque(theme::surface_elevated());
        colors.scrollbar_thumb = opaque(theme::subtle_border());
        colors.scrollbar_thumb_hover = opaque(theme::border());
        // Status roles: the app names the tinted fill `*_bg` and the text on it
        // by the plain name, the kit names the fill plainly and the text `*_foreground`.
        colors.danger = opaque(theme::danger_bg());
        colors.danger_foreground = opaque(theme::danger_text());
        colors.success = opaque(theme::success_bg());
        colors.success_foreground = opaque(theme::success());
        colors.warning = opaque(theme::warning_bg());
        colors.warning_foreground = opaque(theme::warning());
        colors.info = translucent(theme::with_alpha(theme::info(), 0x26));
        colors.info_foreground = opaque(theme::info());
    });
}
