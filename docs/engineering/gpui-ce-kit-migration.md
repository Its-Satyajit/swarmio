# Adopting the GPUI-CE kit's components

Status: audit, 2026-12-29; migration under way. Only the pieces marked **done**
are implemented; everything else is a proposal with a file reference to the
code it would replace.

Done so far: ADR 0009, the theme bridge, and the wrappers in `src/ui/kit.rs`
(`icon`, `chip`, `status_pill`, `progress_bar`, `switch`, `avatar`, `kbd`,
`artwork_skeleton`, `skeleton_line`, `spinner`, `tooltip_text`, `checkbox`,
`underline_tab`, `segmented_option`, `collapsible`, `ScrollableElement`) for
Icon, Tag, Badge (the Downloads state pills and the plugin trust pill),
Progress, Switch, Avatar, Kbd, Skeleton, Spinner, Tooltip, Checkbox, Toggle,
Collapsible (the plugin details strip only) and Scrollable.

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
| 7 | Button | `widgets.rs` button family (default/primary/danger/ghost/icon/loading) | wrap | M |
| 8 | Checkbox | plugin bulk select (`plugins_selected`, select-all bar) — **done** (`kit::checkbox` on the kit `Checkbox`, which takes the app's id and role itself) | extend | S |
| 9 | Collapsible | plugin detail strip `search_plugins.rs:2010` — **done** through `kit::collapsible`; the downloads options panel and the torrent folder groups still gate their panel by hand | replace | M |
| 10 | DropdownButton | profile menu trigger `shell.rs:539`, sort/filter dropdowns | replace | M |
| 11 | Icon | `widgets.rs` `icon()` over `gpui-icons` Lucide — **done** (`kit::icon`) | wrap (keep Lucide) | S |
| 12 | Image | `img(path)` posters/thumbnails + `artwork_state` fallbacks | **skip** — `gpui_ce_components` 0.3.0 ships no `Image` component | — |
| 13 | Kbd | shortcut hints in the player's shortcut menu (`player/menus.rs` `shortcut_row`) — **done** (`kit::kbd`); the profile menu carries no shortcut hints | replace | S |
| 14 | Label | plain text labels | skip | — |
| 15 | Marker | — | skip | — |
| 16 | Message | — | skip | — |
| 17 | MessageScroller | — | skip | — |
| 18 | Pagination | Discover "Show more" / reveal-on-scroll | optional | M |
| 19 | Progress | `widgets.rs:1015` `progress_bar`, `accessible_progress_bar` — **done** (`kit::progress_bar` on the kit `Progress`); the two dead helpers were deleted | replace | S |
| 20 | Questionnaire | — | skip | — |
| 21 | Radio | Settings → theme (System / Dark / Light) is a chip group | optional | S |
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
| 32 | Input | `widgets.rs:33` `TextInput` (1.5k lines, IME/selection/paste) | replace | L |
| 33 | Textarea | — (no multiline field exists) | skip | — |
| 34 | Editor | — (no code editing) | skip | — |
| 35 | Select | library sort, downloads filter, Discover sort (chips today) | optional | M |
| 36 | Combobox | plugin install URL field, searchable pickers | optional | M |
| 37 | NumberInput | Settings numbers: max concurrent downloads, folder cap, speed limits | replace | S |
| 38 | DatePicker | — | skip | — |
| 39 | TimeField | — | skip | — |
| 40 | OtpInput | — | skip | — |
| 41 | Speech | — | skip | — |
| 42 | ColorPicker | — | skip | — |
| 43 | Form | Settings field rows + validation messages `settings.rs` | extend | M |

### Layout — 13

| # | Component | App counterpart today | Verdict | Effort |
|---|---|---|---|---|
| 44 | DescriptionList | media details metadata `media_details.rs`, torrent info `torrent_details.rs` | replace | M |
| 45 | GroupBox | `settings.rs:262` `section_panel`, library section shells | replace | M |
| 46 | Root | app root + overlay layer in `app.rs` | structural | L |
| 47 | Theme | `src/ui/theme.rs` (785 lines of tokens) | structural | L |
| 48 | Dialog | add video `app.rs:2050`, plugin trust `app.rs:2325`, Discover filters `search.rs:1372`, media/series dialogs | replace | M |
| 49 | Notification | notices and errors: `report_notice` / `report_error` | replace | M |
| 50 | Popover | Discover filters panel, sort/filter popovers | replace | M |
| 51 | Resizable | — (rail is fixed 232/64 px) | skip | — |
| 52 | Scrollable | every `overflow_y_scroll` container (14 sites) — **done**: 13 use `overflow_y_scrollbar`, Discover uses `vertical_scrollbar(handle)` because it owns its scroll handle | replace | M |
| 53 | Sheet | media details + torrent details on a narrow window | optional | M |
| 54 | Sidebar | `shell.rs:110` `render_sidebar` (floating rail) | structural | L |
| 55 | StatusBar | the notice/status strip under the workspace | replace | M |
| 56 | Toolbar | page toolbars: library, Discover, downloads | replace | M |

### Advanced — 14

| # | Component | App counterpart today | Verdict | Effort |
|---|---|---|---|---|
| 57 | Diff | — | skip | — |
| 58 | Calendar | — | skip | — |
| 59 | Carousel | — (Home uses fixed shelves) | skip | — |
| 60 | Command | — (no palette yet) | new feature | L |
| 61 | Chart | — | skip | — |
| 62 | List | our `v_virtual_list` rows (Discover, Library, Downloads, History) | **done** (extend later: sections + scrollbar) | — |
| 63 | Menu | `shell.rs:539` profile menu, `ui/player/menus.rs`, context menus | replace | M |
| 64 | Settings | `settings.rs:174` `setting_row` / `setting_row_with_error` | replace | M |
| 65 | DataTable | History `history.rs` and Downloads `downloads.rs` fixed-column lists | replace | L |
| 66 | Dock | — | skip | — |
| 67 | GridLayout | — | skip | — |
| 68 | Tabs | `components.rs:75` `underline_tab`, `components.rs:135` `segmented_option` | replace | M |
| 69 | Tree | torrent details file tree (`flatten_file_tree`, collapsed folders) | replace | L |
| 70 | VirtualList | **done** on the `ui` branch — Discover, Library, Downloads, History | **done** | — |

### Scoreboard

| Verdict | Count | Components |
|---|---|---|
| done | 2 | VirtualList, List |
| replace / wrap | 33 | Alert, Avatar, Badge, Button, Collapsible, DropdownButton, Icon, Image, Kbd, Progress, Skeleton, Spinner, Stepper, Switch, Tag, Toggle, Tooltip, Input, NumberInput, DescriptionList, GroupBox, Dialog, Notification, Popover, Scrollable, StatusBar, Toolbar, Menu, Settings, Tabs, Tree, DataTable, Slider |
| extend / optional | 7 | Checkbox, Form, Pagination, Radio, Select, Combobox, Sheet |
| structural / new | 4 | Root, Theme, Sidebar, Command |
| skip | 24 | Accordion, Attachment, Bubble, Label, Marker, Message, MessageScroller, Questionnaire, Rating, TextView, Textarea, Editor, DatePicker, TimeField, OtpInput, Speech, ColorPicker, Resizable, Diff, Calendar, Carousel, Chart, Dock, GridLayout |

## Decisions to take first

1. **Supersede ADR 0008.** Write ADR 0009: the kit is allowed as the component
   layer; project-owned primitives stay only where the kit has no equivalent
   (the floating rail, the media poster card, the player chrome).
2. **Theme once, or wrap always.** Push `theme::*` into `gpui_kit`'s theme in
   one change, or keep our containers and swap only controls. Without this,
   every `replace` migration silently changes colours.
3. **Two depositories, one owner.** `src/ui/components.rs` + `widgets.rs` are
   the current primitives. A migrated component must move to a single wrapper
   (`src/ui/kit.rs`) so the app keeps its ids and there is no second copy.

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
  through the same overlay machinery. Both are therefore blocked behind the
  `Root` row (structural, L) — the app's inline dialogs and hand-built popups
  stay until then.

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

Each step keeps `cargo test --no-fail-fast` and the screenshot gate green, and
drops a component from our own primitives when its last caller is gone — the
same way `uniform_list` and `ListState` left in the VirtualList migration.
