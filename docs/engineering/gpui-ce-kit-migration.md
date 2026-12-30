# Adopting the GPUI-CE kit's components

Status: implemented, 2026-12-30. 21 of the 70 components are on the kit, 38 are
ruled out with a written reason, 1 is in progress (Dialog: the plugin trust
dialog moved), 5 are open work in the kit's overlay layer, 2 are blocked by the
kit's own API (`Alert`, `Notification`), and 3 are outside a migration
(`Command` is a new feature; `Theme` and `Sidebar` are structural). Only the
pieces marked **done** are implemented; everything else is a ruling with a file
reference to the code it would replace.

The overlay layer is no longer a blocker: the plugin trust dialog runs on the
kit's `Dialog`, and the "harness cannot click a deferred layer" theory was laid
to rest — the culprit was a `Scrollable` inside the dialog body (see the note
below). The same recipe applies to the other dialogs, menus and sheets.

Done: ADR 0009, the theme bridge, and the wrappers in `src/ui/kit.rs` for
Icon, Tag/Badge, Progress, Switch, Avatar, Kbd, Skeleton, Spinner, Tooltip,
Checkbox, Toggle, Collapsible, Scrollable, Button, GroupBox, Input and the
window's `Root` — plus the deletion of the primitives whose last caller is
gone (`TextInput` and its actions, the hand-rolled button family, the old
skeletons and spinner).

## What the kit offers

`gpui_kit = { package = "gpui_ce_kit", version = "0.3.0" }` is a meta-crate over
three crates that all build on the same `gpui-ce 0.3.0` the app already uses, so
its types are the app's types and no second UI framework enters the build:

- `gpui_kit::component` (`gpui_ce_components`) — the styled UI system. The
  catalogue on gpui-kit.com lists **70 components** in four groups (Basic 31,
  Form 12, Layout 13, Advanced 14); the crate has 67 public modules because a
  few entries share one module, and 6 of those are infrastructure (`theme`,
  `text`, `marker`, `highlighter`, `history`, `global_state`).
- `gpui_kit::base` (`gpui_ce_components_base`) — ~50 headless element
  primitives the components above are built from: `VirtualList`, `Dialog`,
  `AlertDialog`, `Table`, `Tree`, `Popover`, `Select`, `Tabs`, `ToggleGroup`,
  `Toast`, `Scrollbar`, `Resizable`, `Button`, `Calendar`, `DatePicker`…
- `gpui_kit::assets` — the icon/font assets the component crate expects.

The audit below is against the 61 `component` modules; the base primitives are
mentioned where they are the actual replacement.

**Prerequisite.** `Cargo.toml` currently pulls the kit with
`default-features = false`, which enables only `gpui_kit::base` (that is what
the VirtualList migration needed). `gpui_kit::component` and
`gpui_kit::assets` are behind the `component` / `assets` features, and the
component crate expects `gpui_kit::init(cx)` once at startup. Turning the
`component` feature on is the first step of the migration; the cost is the
extra compile time of `gpui_ce_components`.

## Constraints every migration must respect

1. **ADR 0008** (`docs/decisions/0008-app-wide-design-system.md`) says "add no
   new UI framework" and "mirror gpuicn patterns in project-owned primitives".
   The kit is not a new framework (same `gpui-ce`), but the ADR was written
   before it existed and still describes the hand-rolled `src/ui/components.rs`
   as the design system. **It needs a superseding decision before the first
   component migration lands** — see "Decisions to take" below.
2. **The debug bridge contract.** Every component in this app carries a stable
   id, an accessibility role and a registry entry
   (`src/ui/component_registry.rs`, 3192 lines). 87 `tests/debug_ui.rs` tests
   click and assert on those ids. A migrated component must keep the same id and
   role, so it usually means wrapping the kit component and forwarding
   `.id/role/aria_label/accessibility_id/debug_selector`.
3. **The visual language.** The app's own look — glass surfaces, `theme::*`
   tokens, the floating rail — is specified in `docs/design/`. The kit ships its
   own theme (`gpui_kit::component::Theme`). Either the app's palette is pushed
   into the kit's theme once, or every migration keeps the app's container and
   swaps only the control inside it.
4. **The screenshot gate.** `tests/ui_screenshots.rs` compares against baselines
   in `target/ui-screens/baseline/`. Any visual change must be accepted
   deliberately (`SWARMIO_UPDATE_SCREENSHOTS=1`), not drift.
5. **VirtualList has no measuring.** Rows are sized before they render, so a
   migrated list row must pin its height — see the **Lists** section of
   `docs/engineering/performance.md`.

## Findings — all 70 components

The catalogue (docs site, 4 groups: Basic 31, Form 12, Layout 13, Advanced 14)
counts 70 entries; `gpui_kit::component` has 67 public modules because a few
catalogue entries share one module (`Textarea`/`Editor`/`Input Group` live in
`input`, `AlertDialog` in `dialog`, `DataTable` in `table`, `TitleBar` and
`Root View` are re-exported from `gpui-base`).

Verdicts: **done** (already on the kit), **replace** (kit component does what our
code does), **wrap** (kit component plus our ids/labels/theme), **extend** (kit
adds behaviour we lack), **skip** (no use in this app), **structural** (needs
its own ticket). Effort is S/M/L.

### Basic — 31

| # | Component | App counterpart today | Verdict | Effort |
|---|---|---|---|---|
| 1 | Accordion | — (the app only ever expands one panel at a time) | skip | — |
| 2 | Alert | error/notice line: `state.notification`, `coordinator.rs:1009` | replace | S |
| 3 | Attachment | — (no file attachments in the UI) | skip | — |
| 4 | Avatar | Settings → About contributor avatars (`settings.rs`, hand-built circle) — **done** (`kit::avatar`) | replace | S |
| 5 | Badge | status pills: `downloads.rs:180` `status_badge`, plugin trust pill — **done** through `kit::status_pill` (kit `Tag`); the media-card overlays in `components.rs` still hand-rolled | replace | S |
| 6 | Bubble | — (no chat) | skip | — |
| 7 | Button | every builder in `widgets.rs` — `button`, `button_with_icon`, `primary_button_with_icon`, `danger_button_with_icon`, `ghost_button`, `ghost_button_with_icon`, `icon_only_button`, `button_with_loading_icon`, `danger_button_with_loading_icon` — is on the kit `Button` through one wrapper (`kit_button`): the outer `div` carries the id/role/label, the kit button inside takes the handler. `primary_button`/`danger_button` had no callers and are gone | **done** | M |
| 8 | Checkbox | plugin bulk select (`plugins_selected`, select-all bar) — **done** (`kit::checkbox` on the kit `Checkbox`, which takes the app's id and role itself) | extend | S |
| 9 | Collapsible | plugin detail strip `search_plugins.rs:2246`, and the torrent details "other files" and "technical details" panels — **done** through `kit::collapsible`. The downloads options panel is a pinned-height virtual-list row, so it keeps its `if advanced` gate; the per-folder rows stay for the Tree ticket | **done** | M |
| 10 | DropdownButton | profile menu trigger `shell.rs:539`, sort/filter dropdowns — overlay layer, now unblocked (see Dialog) | open | M |
| 11 | Icon | `widgets.rs` `icon()` over `gpui-icons` Lucide — **done** (`kit::icon`) | wrap (keep Lucide) | S |
| 12 | Image | `img(path)` posters/thumbnails + `artwork_state` fallbacks | **skip** — `gpui_ce_components` 0.3.0 ships no `Image` component | — |
| 13 | Kbd | shortcut hints in the player's shortcut menu (`player/menus.rs` `shortcut_row`) — **done** (`kit::kbd`); the profile menu carries no shortcut hints | replace | S |
| 14 | Label | plain text labels | skip | — |
| 15 | Marker | — | skip | — |
| 16 | Message | — | skip | — |
| 17 | MessageScroller | — | skip | — |
| 18 | Pagination | Discover "Show more" is a load-more link (`search.rs:1880`) plus reveal-on-scroll, not a page stepper — the kit's `Pagination` picks a page number | **skip** | — |
| 19 | Progress | `widgets.rs:1015` `progress_bar`, `accessible_progress_bar` — **done** (`kit::progress_bar` on the kit `Progress`); the two dead helpers were deleted | replace | S |
| 20 | Questionnaire | — | skip | — |
| 21 | Radio | the Settings theme choice is a token-driven chip group (`kit::chip` on the kit `Tag`) whose ids and `toggled` state the bridge asserts; the kit's `Radio` paints radio circles and reports `checked`, so it would change the look, the role and the snapshot contract for no behaviour gain | **skip** | — |
| 22 | Rating | plugin reliability is a score with samples, not stars | skip | — |
| 23 | Skeleton | `components.rs:429` `artwork_skeleton`, Discover skeleton rows — **done** (`kit::artwork_skeleton`, `kit::skeleton_line`; both old helpers deleted) | replace | S |
| 24 | Slider | player seek + volume `player_controls.rs` | **skip** — the seek bar carries a buffered span, its own drag and keyboard actions; the kit's `Slider` is a state entity without a buffered track | — |
| 25 | Spinner | "Checking…", "Testing…", `widgets.rs:867` `button_with_loading_icon` — **done** (`kit::spinner`; `ui::animation::spinner` deleted) | replace | S |
| 26 | Stepper | `downloads.rs:891` `priority_stepper` (queue priority 1–9) | **skip** — the kit's `Stepper` is a wizard step-progress bar, not a number control | — |
| 27 | Switch | `components.rs:183` `switch` (5+ settings rows) — **done** (`kit::switch` on the kit `Switch`; the app's id, role, announced name and debug selector sit on a wrapper `div`, since the kit `Switch` takes none of them) | replace | S |
| 28 | Tag | `widgets.rs:1428` `chip` — plugin categories, Discover filters — **done** (`kit::chip`) | replace | S |
| 29 | TextView | — (no markdown/HTML in the UI; About text is plain) | skip | — |
| 30 | Toggle | active state of `segmented_option` / `underline_tab` — **done** (both are on the kit's base `Toggle` through `kit::segmented_option` and `kit::underline_tab`; the old builders in `components.rs` are gone) | replace | S |
| 31 | Tooltip | `widgets.rs:85` `tooltip_text` (~50 call sites) — **done** (`kit::tooltip_text` on the kit `Tooltip`; `widgets::TooltipBubble` deleted) | wrap | S |

### Form — 12

| # | Component | App counterpart today | Verdict | Effort |
|---|---|---|---|---|
| 32 | Input | all 16 fields are on the kit `Input` through `kit::input` / `kit::text_field` / `kit::masked_field` / `kit::url_list_field`, and the 1.5k-line `TextInput`, its actions and its key bindings are deleted | **done** | L |
| 33 | Textarea | — (no multiline field exists) | skip | — |
| 34 | Editor | — (no code editing) | skip | — |
| 35 | Select | library sort, downloads filter, Discover sort (chips today); the kit's `Select` is a popup in the overlay layer, now unblocked (see Dialog) | open | M |
| 36 | Combobox | plugin install URL field, searchable pickers — overlay layer, now unblocked (see Dialog) | open | M |
| 37 | NumberInput | ruled out: the Settings numbers are on the kit `Input` with inline validation and a blank meaning "Unlimited"; the kit's `NumberInput` puts a second focusable node on the same focus handle, so the app's id-carrying wrapper trips gpui's "set_focus called more than once in a single frame" | **skip** | — |
| 38 | DatePicker | — | skip | — |
| 39 | TimeField | — | skip | — |
| 40 | OtpInput | — | skip | — |
| 41 | Speech | — | skip | — |
| 42 | ColorPicker | — | skip | — |
| 43 | Form | Settings field rows + validation messages `settings.rs` — the kit's `Field` has no error slot, and the inline error is an id the bridge reads | skip | — |

### Layout — 13

| # | Component | App counterpart today | Verdict | Effort |
|---|---|---|---|---|
| 44 | DescriptionList | — the metadata is a summary line and a progress card, not label/value rows | skip | — |
| 45 | GroupBox | `settings.rs:262` `section_panel` — **done** through `kit::GroupBox`: the kit owns the title/content split and the app's glass card stays in `content_style`; the library section shells keep their own header | **done** | M |
| 46 | Root | app root + overlay layer in `app.rs` — **done**: the window's root view is the kit's `Root` (`kit::root`), which mounts the dialog, sheet and notification layers | structural | L |
| 47 | Theme | `src/ui/theme.rs` (785 lines of tokens) | structural | L |
| 48 | Dialog | **in progress**: plugin trust, add video, the confirm dialog and the Discover filters are on the kit's `Dialog` (state in `AppView`, a `sync_*` mounts the layer, a panel view renders the body). Left: the media/series details dialogs (`media_details.rs:145`) — their action buttons sit inside a scrolling body, and a control inside a scroll area in the kit's dialog layer loses its hitbox (see the note below) | **in progress** | M |
| 49 | Notification | notices and errors: `report_notice` / `report_error` | replace | M |
| 50 | Popover | Discover's "filters panel" is a centred modal, not a popover; nothing else pops over a trigger | skip | — |
| 51 | Resizable | — (rail is fixed 232/64 px) | skip | — |
| 52 | Scrollable | every `overflow_y_scroll` container (14 sites) — **done**: 13 use `overflow_y_scrollbar`, Discover uses `vertical_scrollbar(handle)` because it owns its scroll handle | replace | M |
| 53 | Sheet | media details + torrent details on a narrow window — overlay layer, now unblocked (see Dialog) | open | M |
| 54 | Sidebar | `shell.rs:110` `render_sidebar` (floating rail) | structural | L |
| 55 | StatusBar | — the app has no status strip (notices are the toast in `app.rs`) | skip | — |
| 56 | Toolbar | — page toolbars are per-page rows with their own ids, not one component | skip | — |

### Advanced — 14

| # | Component | App counterpart today | Verdict | Effort |
|---|---|---|---|---|
| 57 | Diff | — | skip | — |
| 58 | Calendar | — | skip | — |
| 59 | Carousel | — (Home uses fixed shelves) | skip | — |
| 60 | Command | — (no palette yet) | new feature | L |
| 61 | Chart | — | skip | — |
| 62 | List | our `v_virtual_list` rows (Discover, Library, Downloads, History) | **done** (extend later: sections + scrollbar) | — |
| 63 | Menu | `shell.rs:539` profile menu, `ui/player/menus.rs`, context menus — overlay layer, now unblocked (see Dialog) | open | M |
| 64 | Settings | ruled out: the kit's `Settings` is a paged framework with its own `SettingField` trait (bool / number / string / dropdown / one custom element), and `setting_row` carries no id of its own — adopting it would rebuild the searchable flat list without gaining a component | **skip** | — |
| 65 | DataTable | History `history.rs` and Downloads `downloads.rs` — ruled out: the kit's table is a `uniform_list` with one `row_height` for every row, and a Downloads row grows when its options panel opens | **skip** | — |
| 66 | Dock | — | skip | — |
| 67 | GridLayout | — | skip | — |
| 68 | Tabs | `underline_tab` / `segmented_option` — done through the base `Toggle` (#30); the kit `Tabs` is a tab bar with its own panels, which these strips do not have | skip | — |
| 69 | Tree | the folder groups are on `kit::collapsible` now (`render_tree_rows`), and that is where it stops: the kit's `Tree` needs a `TreeState` entity that owns the expansion, while the app's collapse set lives in `AppView` and each row carries a checkbox and per-file actions — mirroring the state would buy a component the app already has | **done** (groups) | L |
| 70 | VirtualList | **done** on the `ui` branch — Discover, Library, Downloads, History | **done** | — |

### Scoreboard

| Verdict | Count | Components |
|---|---|---|
| done | 21 | VirtualList, List, Tree, Icon, Tag, Badge, Progress, Switch, Avatar, Kbd, Skeleton, Spinner, Tooltip, Checkbox, Toggle, Collapsible, Scrollable, Button, GroupBox, Input, Root |
| in progress | 1 | Dialog (plugin trust done; add video, confirm, Discover filters, media/series left) |
| open | 5 | Menu, Sheet, DropdownButton, Select, Combobox — the overlay layer, now unblocked |
| blocked | 2 | Alert and Notification: the kit's `Alert` owns a close id with no debug selector and takes no children |
| out of scope | 3 | Command (a new feature), Theme and Sidebar (structural) |
| skip | 38 | no counterpart in the crate's 0.3.0 (Image, Stepper, Slider), none in the app (Tabs, Popover, StatusBar, Toolbar, DescriptionList, Form, Pagination) or ruled out on fit (Settings, DataTable, NumberInput, Radio) or unused |

## Decisions taken

All three were taken before the first component moved:

1. **ADR 0009 supersedes ADR 0008** — the kit is the component layer;
   project-owned primitives stay only where the kit has no equivalent (the
   floating rail, the media poster card, the player chrome).
2. **Theme once, and wrap always.** `theme::*` is pushed into `gpui_kit`'s
   theme once by `kit::sync_theme`, and every component keeps the app's
   containers while only the control inside changes.
3. **One wrapper module.** New kit usage goes through `src/ui/kit.rs`, which is
   where the app's ids live, so there is never a second copy of a primitive.

## What is left

The overlay layer is open for business again — the plugin trust dialog proves
the recipe. What remains, by effort:

1. **Dialog (#48, in progress, M).** Plugin trust, add video, the confirm
   dialog and the Discover filters are done. Left: the media/series details
   dialogs (`media_details.rs:145`). They need their action buttons lifted out
   of the scrolled body into a fixed footer first — a control inside a scroll
   area in the kit's dialog layer gets no hitbox, so the bridge cannot press
   it.
2. **Menu (#63, M), DropdownButton (#10, M).** Profile menu, player menus,
   context menus and the sort/filter dropdowns.
3. **Select (#35, M), Combobox (#36, M), Sheet (#53, M).** Optional by the
   audit's own verdicts: the app uses chips today and has no sheet.
4. **Blocked by the kit, not by us:** `Alert` and `Notification` (the kit's
   `Alert` owns its close id, exposes no debug selector and takes no children).
5. **Out of scope:** `Theme` and `Sidebar` are structural (the token set and
   the floating rail), `Command` is a new feature rather than a migration.

## Notes from the migration

- **Switch needed a wrapper, not a substitution.** The kit's `Switch` owns its
  click handler (`on_change(|checked, window, cx|)`) and exposes no id,
  `accessibility_id` or `debug_selector`, so `kit::switch` puts those on an
  outer `div` and passes the action in as `on_change`. Every call site that
  attached `cx.listener` (`settings.rs` ×7, `search_plugins.rs`, `app.rs`)
  now closes over `cx.entity()` and calls `update`, because a gpui listener
  carries a `&ClickEvent` the kit's handler does not take.
- **Kbd renamed two hints.** The shortcut rows now hold `Keystroke`s, so the
  kit names each key the way the platform does: macOS keeps `←`/`→` and `⇧`,
  Linux and Windows read `Left`/`Right`. The debug-bridge test asserts the
  labels through `kit::kbd_label`, so it stays true on every platform.
- **The screenshot gate cannot confirm these changes here.** Screens such as
  `03-downloads.png` and `18-download-states.png` render only the shell in this
  environment (the content area comes out blank), so the gate compares blank
  content and stays green whatever the components do. Check the visual result
  by running the app before trusting a green gate for a UI change.

- **NumberInput waits for Input.** The kit's `NumberInput` is built on its
  `Input`, so moving the Settings numbers (max concurrent downloads, folder
  cap, speed limits) onto it means moving those rows off `TextInput` and
  rewriting their inline validation — the same work as the `Input` row, which
  is scheduled last.

- **Spinner lost its per-call animation id.** The app's spinner keyed its
  rotation on a caller-supplied `ElementId`; the kit's `Spinner` uses one fixed
  key and takes no id, so the seven call sites dropped the argument. The glyph
  stays Lucide's `LoaderCircle` and the colour stays the caller's.

- **Alert and Notification cannot be wrapped as they stand.** The kit's
  `Alert` owns its close button — a fixed `.id("close")` with no debug selector
  and no way to pass one in — and, not being a `ParentElement`, it takes no
  children either. The app's toast has to keep `notification.dismiss`
  (clicked in `tests/debug_ui.rs`) and its tinted icon medallion, so
  `notification_card` in `app.rs` stays hand-built until the kit exposes a
  close id or accepts children. Inline field errors (`setting_row_with_error`)
  are one right-aligned red line, not an alert box, so they stay too.

- **Dialog and Menu need the kit's `Root` first.** `window.open_dialog` goes
  through `WindowState::update`, which panics with `ROOT_MISSING` unless the
  kit's `Root` is in the window tree, and the popup menu is an `Entity` opened
  through the same overlay machinery. `Root` is in now, and the plugin trust
  dialog shows the recipe working: keep the state in `AppView`, mount the layer
  from `render` (`sync_*`), render a `PluginTrustPanel`-style view for the
  body, and hand the kit button handlers the same way as everywhere else.

- **Toggle takes its handler, so tab call sites changed shape.** The kit's
  `Toggle` is a base primitive with no `.on_click` to chain, so the 13
  `underline_tab` / `segmented_option` call sites hand the listener in as an
  argument (`cx.listener(...)`), and the two places that overrode the announced
  name call `.accessibility_label(...)` on the returned toggle instead of
  `.aria_label(...)`. The kit's toggle brings focus, keyboard activation and
  the button role with it.

- **Two catalogue entries have no counterpart in the crate.** `Image` and
  `Stepper` are in the gpui-kit.com catalogue, but 0.3.0 has no `Image` module
  and its `Stepper` is a step-progress wizard bar, not the numeric 1–9 queue
  priority the Downloads row uses. Both are marked skip rather than migrated.

- **Scrollbars bring their own method set.** `overflow_y_scrollbar` returns the
  kit's `Scrollable<E>`, which has no `track_scroll` or
  `restrict_scroll_to_axis`: the axis restriction has to be set on the element
  before the call, and a container that tracks a `ScrollHandle` itself adds the
  thumb with `.vertical_scrollbar(handle)` instead (Discover).

- **Adopting `Root` moves the rem base.** The kit's `Root` calls
  `window.set_rem_size(cx.theme().font_size)`, so every `text_sm()` /
  `text_xs()` in the app — all `em` multiples of gpui's default 16px rem —
  shrank to a 14px base and six screenshots drifted 0.25%. The theme bridge now
  sets `theme.font_size = px(16.0)`, which keeps the app's type scale exactly
  where it was; the gate is pixel-identical again.

- **The button family is one wrapper, and the handler moved into the call.**
  `kit_button` in `widgets.rs` builds the outer `div` (id, role, `aria_label`,
  `accessibility_id`, debug selector) around the kit `Button`, and every builder
  takes an `on_click` so the ~105 call sites hand their `cx.listener(...)` in
  instead of chaining `.on_click`. The two sites whose handler was conditional
  (`settings.save`) or attached to the outer wrapper (the `details.play` pick
  between two builders) keep a guard inside the listener. `primary_button` and
  `danger_button` had no callers and were deleted.

- **The loading buttons keep the app's spinner.** The kit `Button` has
  `.loading(true)`, but that dims and disables the button, while the app's
  loading buttons stayed clickable mid-flight and swapped only their icon. The
  wrapper passes `kit::spinner` into the button's icon slot instead.

- **A focus handle on a wrapper around a kit Button cannot be focused during
  render.** The confirm dialog's cancel wrapper tracks
  `confirm_cancel_focus`; calling `window.focus` on it inside `render` redrew
  within the same frame and tripped gpui's `set_focus called more than once in a
  single frame`. Deferring the focus to after the frame (`window.defer`) fixes
  it, and both the Escape key context and the "initial focus on Cancel"
  assertion still hold.

- **The plugin URL field needed a paste hook and a newline key hook.** The
  app turned line breaks into commas in its own `TextInput`
  (`with_newline_separator(',')`); the kit input drops `\n` in single-line mode,
  so `kit::url_list_field` installs `Input::on_paste` (split on newlines and
  commas, drop empties, join with `,`) and an `on_key_down` that appends a comma
  when a line-break keystroke arrives.
- **Masked fields mirror bullets.** The kit hides the value in password mode
  but the app's wrapper sets `aria_value` itself, so `kit::masked_field` writes
  `•` × character count and sets `InputContentType::Password`.
- **The kit's dialog takes focus when it mounts.** Add Video wants its link
  field focused and the confirm dialog its typed-word field or Cancel, so
  those focus calls go through `window.defer` after `open_dialog`; focusing
  during the same frame loses the race with the dialog's focus trap.
- **An Escape in the layer closes the dialog without telling the app.** The
  `sync_*` that mounts a dialog also watches for it disappearing on its own
  (`should_open && shown && !window.has_active_dialog(cx)`) and clears the
  app's state, so the next open starts clean.

- **A scroll container inside the kit's dialog layer costs its children their
  hits.** The plugin trust URL list first showed it with the kit `Scrollable`;
  a probe then showed plain gpui `overflow_y_scroll` does the same for anything
  *inside* the scrolled area: gpui only registers an element's accessibility
  click listener when it also gets a hitbox, and content inside a clipped
  scroll region of the deferred layer does not. Controls outside the scroll
  area are fine — which is why the trust dialog's Cancel works once the list no
  longer scrolls with the kit's wrapper, and why the media/series details
  dialogs (buttons inside a scrolling body) are still hand-built.

- **A kit `Scrollable` inside the kit's dialog layer swallows every click.**
  The URL list in the plugin trust dialog wrapped its rows in
  `overflow_y_scrollbar`; the scroll wrapper's `size_full()` pushed the panel's
  content past the dialog's reported bounds and the bridge then found the
  button's accessibility node but never reached its handler. Plain gpui
  `overflow_y_scroll` inside the dialog is fine. That was the whole "dialog
  blocker" — the layer, the listener wrapper and the node ids were all
  innocent.

- **A kit `Input` needs a wrapper that shares its focus handle, not just an
  id.** The kit drops the accessibility author id entirely (its own test
  asserts `author_id` is `None`), so `kit::input` puts the app's id, role,
  label and *current value* on a `div` that tracks
  `InputState::focus_handle(cx)`. The bridge's `focus_element` then focuses
  that node and the keystrokes reach the kit input — the pilot is
  `library.search_input`.

- **A kit `Button` needs an outer wrapper.** Its `accessibility_id(...)`
  builder is a no-op in gpui-ce 0.3.0 ("no longer exposes an
  accessibility-id setter on elements"), so the id, role, label, tooltip and
  debug selector the bridge looks up live on a `div` around the kit button, the
  same shape `kit::switch` uses. Never call `.hover(...)` on a kit button
  either: it already sets one and gpui panics on the second.

## Suggested order

1. ADR 0009, the `component` feature, the theme bridge and the `src/ui/kit.rs`
   wrappers — no visual change.
2. The cheap `replace`s first: Badge, Tag, Progress, Switch, Kbd, Icon, Avatar,
   NumberInput, then Skeleton + Spinner, then Tooltip, Alert, Notification.
   (Badge, Tag, Icon, Progress, Switch, Avatar, Kbd, Skeleton, Spinner,
   Tooltip, Checkbox and Toggle are done; `Tabs` (the tab strip) and
   NumberInput (with `Input`) remain. Alert, Notification, Dialog and Menu are
   blocked, see the notes below.)
3. By screen: Settings (Settings, GroupBox, Form) → dialogs (Dialog, Popover)
   → menus (Menu, DropdownButton) → tabs (Tabs, Toggle) → Collapsible, Slider,
   Stepper, DescriptionList, Tree, DataTable.
4. `Input` last, since `TextInput` is the biggest and most tested.
5. `structural` entries (Root, Theme, Sidebar) and `Command` only with a written
   product reason.

The steps were followed in this order; the audit above records where each one
ended. Step 3 stopped at the dialogs and menus until the `Scrollable` finding
below reopened the overlay layer.

Each step keeps `cargo test --no-fail-fast` and the screenshot gate green, and
drops a component from our own primitives when its last caller is gone — the
same way `uniform_list` and `ListState` left in the VirtualList migration.
