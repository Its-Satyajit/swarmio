use crate::app::{AppView, DestructiveAction};
use crate::core::commands::Command;
use crate::core::state::{TorrentFileEntry, TorrentStatus, TorrentView, format_bytes};
use crate::torrent::files::{FileTreeRow, file_risk, flatten_file_tree, folder_contains};
use crate::ui::kit::ScrollableElement as _;
use crate::ui::kit::{collapsible, icon, progress_bar, tooltip_text};
use crate::ui::theme;
use crate::ui::widgets::{
    button, button_with_icon, card, danger_button_with_icon, ghost_button, ghost_button_with_icon,
    primary_button_with_icon, section_header,
};
use gpui::{AnyElement, Context, FontWeight, Toggled, Window, div, prelude::*, px, rgb};
use gpui_icons::LucideIcon;

/// Indentation step for each file-tree depth level.
const TREE_INDENT: f32 = 16.0;

impl AppView {
    pub(crate) fn render_torrent_details(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Clone just the selected torrent: cloning the whole state (every
        // torrent, media item and search result) per frame is wasteful.
        let Some(view) = self.coordinator.state().selected_torrent_view().cloned() else {
            return div()
                .id("details.screen")
                .role(gpui::Role::Group)
                .aria_label("Torrent details")
                .accessibility_id("details.screen")
                .debug_selector(|| "details.screen".to_owned())
                .size_full()
                .px(px(24.0))
                .pt(px(24.0 + crate::ui::layout::HEADER_TOTAL_HEIGHT))
                .pb(px(24.0))
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .text_xl()
                        .text_color(rgb(theme::text()))
                        .child("Nothing selected"),
                )
                .child(button_with_icon(
                    "details.home",
                    "Go to Home",
                    LucideIcon::House,
                    cx.listener(|view, _, _, cx| {
                        view.navigate(crate::core::state::Screen::Home, cx);
                    }),
                ))
                .into_any_element();
        };

        // Reset per-torrent disclosure state when switching torrents.
        if self.details_torrent_id.as_deref() != Some(view.id.as_str()) {
            self.details_torrent_id = Some(view.id.clone());
            self.details_show_technical = false;
            self.details_show_other_files = false;
            self.details_collapsed_folders.clear();
        }

        let id = view.id.clone();
        let selected_indices = view.selected_file_indices();
        let video_files: Vec<TorrentFileEntry> =
            view.files.iter().filter(|f| f.is_video).cloned().collect();
        let other_files: Vec<TorrentFileEntry> =
            view.files.iter().filter(|f| !f.is_video).cloned().collect();
        let has_videos = !video_files.is_empty();
        let total_size = if view.stats.total_bytes > 0 {
            view.stats.total_bytes
        } else {
            view.files.iter().map(|f| f.size).sum()
        };
        let selected_total: u64 = view
            .files
            .iter()
            .filter(|f| selected_indices.contains(&f.file_index))
            .map(|f| f.size)
            .sum();

        let mut content = div()
            .px(px(24.0))
            .pt(px(24.0 + crate::ui::layout::HEADER_TOTAL_HEIGHT))
            .pb(px(24.0))
            .flex()
            .flex_col()
            .gap_5()
            .w_full()
            .flex_shrink_0();

        // --- Back to Downloads -----------------------------------------------------
        content = content.child(
            div().flex().items_center().gap_2().child(
                ghost_button_with_icon(
                    "details.back",
                    "Back to Downloads",
                    LucideIcon::ChevronLeft,
                    cx.listener(|view, _, _, cx| {
                        view.navigate(crate::core::state::Screen::Downloads, cx);
                    }),
                )
                .aria_label("Back to Downloads")
                .tooltip(tooltip_text("Return to Downloads")),
            ),
        );

        // --- Header -----------------------------------------------------------------
        let subtitle = if view.status == TorrentStatus::ResolvingMetadata {
            "Resolving metadata...".to_owned()
        } else if has_videos {
            selection_summary(
                video_files.len(),
                selected_indices.len(),
                selected_total,
                total_size,
            )
        } else {
            format!(
                "{} file{} · {} total",
                view.files.len(),
                if view.files.len() == 1 { "" } else { "s" },
                format_bytes(total_size)
            )
        };
        content = content.child(
            div()
                .flex()
                .items_start()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_2xl()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme::text()))
                                .truncate()
                                .child(view.name.clone()),
                        )
                        .child(
                            div()
                                .id("details.summary")
                                .role(gpui::Role::Label)
                                .aria_label(subtitle.clone())
                                .accessibility_id("details.summary")
                                .debug_selector(|| "details.summary".to_owned())
                                .text_sm()
                                .font_family(theme::FONT_MONO)
                                .text_color(rgb(theme::text_muted()))
                                .child(subtitle),
                        )
                        .when_some(view.source_engine.clone(), |el, engine| {
                            el.child(
                                div()
                                    .id("details.source")
                                    .role(gpui::Role::Group)
                                    .accessibility_id("details.source")
                                    .text_sm()
                                    .text_color(rgb(theme::text_muted()))
                                    .aria_label(format!("Added from {engine}"))
                                    .debug_selector(|| "details.source".to_owned())
                                    .child(format!("Added from {engine}")),
                            )
                        }),
                )
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .rounded(px(theme::RADIUS_SM))
                        .bg(rgb(theme::elevated()))
                        .text_sm()
                        .text_color(rgb(theme::text()))
                        .child(view.status.label()),
                ),
        );

        if view.status == TorrentStatus::ResolvingMetadata {
            let note = "Metadata resolution can take a little while. You can keep browsing and come back - a single-video torrent starts automatically when it is ready, while a multi-video torrent asks you to choose which videos to download.";
            let id_cancel = id.clone();
            content = content.child(
                card().child(
                    div()
                        .id("details.resolving")
                        .role(gpui::Role::Group)
                        .aria_label("Looking up the torrent")
                        .accessibility_id("details.resolving")
                        .debug_selector(|| "details.resolving".to_owned())
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_color(rgb(theme::text()))
                                .child("Looking up the torrent..."),
                        )
                        .child(
                            div()
                                .id("details.resolving_note")
                                .role(gpui::Role::Status)
                                .aria_label(note)
                                .accessibility_id("details.resolving_note")
                                .debug_selector(|| "details.resolving_note".to_owned())
                                .text_sm()
                                .text_color(rgb(theme::text_muted()))
                                .child(note),
                        )
                        .child(
                            div().flex().items_center().gap_2().child(
                                button_with_icon(
                                    "details.cancel_resolve",
                                    "Cancel",
                                    LucideIcon::X,
                                    cx.listener(move |view, _, _, cx| {
                                        view.handle_command(
                                            Command::RemoveTorrent {
                                                torrent_id: id_cancel.clone(),
                                                delete_files: false,
                                            },
                                            cx,
                                        );
                                        view.navigate(crate::core::state::Screen::Downloads, cx);
                                    }),
                                )
                                .tooltip(tooltip_text(
                                    "Stop looking up this torrent and remove it",
                                )),
                            ),
                        ),
                ),
            );
        }
        if let Some(error) = &view.error {
            content = content.child(
                card().border_color(rgb(theme::danger_bg())).child(
                    div()
                        .text_sm()
                        .text_color(rgb(theme::danger_text()))
                        .child(error.clone()),
                ),
            );
        }

        // --- Primary actions ----------------------------------------------------------
        let id_start = id.clone();
        let id_pause = id.clone();
        let id_resume = id.clone();
        let id_play = id.clone();
        let id_retry = id.clone();
        let can_start =
            view.has_selected_files() && matches!(view.status, TorrentStatus::AwaitingSelection);
        let can_pause = matches!(
            view.status,
            TorrentStatus::Downloading | TorrentStatus::Queued
        );
        let can_resume = matches!(
            view.status,
            TorrentStatus::Paused | TorrentStatus::Failed | TorrentStatus::AwaitingSelection
        ) && view.has_selected_files();
        let can_play = view.selected_file.is_some()
            && !matches!(
                view.status,
                TorrentStatus::ResolvingMetadata | TorrentStatus::Failed
            );
        let can_retry = view.status == TorrentStatus::Failed;
        // A fresh multi-video torrent arrives with nothing selected; offer a
        // one-click path to download everything instead of an empty action row.
        let can_download_all = has_videos
            && selected_indices.is_empty()
            && matches!(view.status, TorrentStatus::AwaitingSelection);
        let awaiting_selection = view.status == TorrentStatus::AwaitingSelection;
        if can_play || can_start || can_pause || can_resume || can_retry || can_download_all {
            let mut actions = div().flex().flex_wrap().items_center().gap_2();
            if can_download_all {
                let id_all_select = id.clone();
                let id_all_start = id.clone();
                actions = actions.child(
                    primary_button_with_icon(
                        "details.download_all".to_owned(),
                        "Download all videos",
                        LucideIcon::Download,
                        cx.listener(move |view, _, _, cx| {
                            view.handle_command(
                                Command::SelectAllVideos {
                                    torrent_id: id_all_select.clone(),
                                },
                                cx,
                            );
                            view.handle_command(
                                Command::StartDownload {
                                    torrent_id: id_all_start.clone(),
                                },
                                cx,
                            );
                        }),
                    )
                    .tooltip(tooltip_text(
                        "Select every video and start downloading them together",
                    )),
                );
            }
            if can_start {
                actions = actions.child(
                    primary_button_with_icon(
                        "details.start".to_owned(),
                        "Download selected",
                        LucideIcon::Download,
                        cx.listener(move |view, _, _, cx| {
                            view.handle_command(
                                Command::StartDownload {
                                    torrent_id: id_start.clone(),
                                },
                                cx,
                            );
                        }),
                    )
                    .aria_label("Download selected")
                    .tooltip(tooltip_text("Download only the ticked videos")),
                );
            }
            if can_play {
                let file_index = view.selected_file.unwrap_or(0);
                let play_button = if awaiting_selection {
                    // The click is attached to the outer wrapper below, since
                    // both branches return the same wrapper type.
                    button_with_icon(
                        "details.play".to_owned(),
                        "Play now",
                        LucideIcon::Play,
                        |_, _, _| {},
                    )
                } else {
                    primary_button_with_icon(
                        "details.play".to_owned(),
                        "Play now",
                        LucideIcon::Play,
                        |_, _, _| {},
                    )
                };
                actions = actions.child(
                    play_button
                        .aria_label("Play now")
                        .tooltip(tooltip_text(
                            "Stream the video marked 'Play button uses this' right away",
                        ))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.handle_command(
                                Command::PlayTorrent {
                                    torrent_id: id_play.clone(),
                                    file_index,
                                },
                                cx,
                            );
                        })),
                );
            }
            if can_pause {
                actions = actions.child(button_with_icon(
                    "details.pause".to_owned(),
                    "Pause",
                    LucideIcon::Pause,
                    cx.listener(move |view, _, _, cx| {
                        view.handle_command(
                            Command::PauseDownload {
                                torrent_id: id_pause.clone(),
                            },
                            cx,
                        );
                    }),
                ));
            }
            if can_resume {
                actions = actions.child(button_with_icon(
                    "details.resume".to_owned(),
                    "Resume download",
                    LucideIcon::Play,
                    cx.listener(move |view, _, _, cx| {
                        view.handle_command(
                            Command::ResumeDownload {
                                torrent_id: id_resume.clone(),
                            },
                            cx,
                        );
                    }),
                ));
            }
            if can_retry {
                actions = actions.child(button_with_icon(
                    "details.retry".to_owned(),
                    "Retry",
                    LucideIcon::RefreshCw,
                    cx.listener(move |view, _, _, cx| {
                        view.handle_command(
                            Command::RetryTorrent {
                                torrent_id: id_retry.clone(),
                            },
                            cx,
                        );
                    }),
                ));
            }
            content = content.child(actions);
        }

        // --- Progress (only while something is downloading) ---------------------------
        if matches!(
            view.status,
            TorrentStatus::Downloading | TorrentStatus::Queued | TorrentStatus::Paused
        ) {
            content = content.child(
                card()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_sm()
                            .font_family(theme::FONT_MONO)
                            .text_color(rgb(theme::text_muted()))
                            .child(format!(
                                "{} / {}",
                                format_bytes(view.stats.progress_bytes),
                                format_bytes(view.stats.total_bytes.max(view.stats.progress_bytes))
                            ))
                            .child(format!("↓ {}/s", format_bytes(view.stats.download_bps))),
                    )
                    .child(progress_bar(
                        "torrent-details.progress",
                        view.stats.progress_fraction(),
                    )),
            );
        }

        // --- Videos ------------------------------------------------------------------
        if has_videos {
            let id_select_all = id.clone();
            let id_deselect_all = id.clone();
            let mut videos_card = card().child(section_header(
                "details.section.videos",
                if video_files.len() == 1 {
                    "Video".to_owned()
                } else {
                    format!("Select videos ({})", video_files.len())
                },
                Some(
                    div()
                        .flex()
                        .gap_2()
                        .child(button(
                            "details.select_all_videos",
                            "Select all videos",
                            cx.listener(move |view, _, _, cx| {
                                view.handle_command(
                                    Command::SelectAllVideos {
                                        torrent_id: id_select_all.clone(),
                                    },
                                    cx,
                                );
                            }),
                        ))
                        .when(!selected_indices.is_empty(), |el| {
                            el.child(ghost_button(
                                "details.deselect_all_videos",
                                "Deselect all",
                                cx.listener(move |view, _, _, cx| {
                                    view.handle_command(
                                        Command::DeselectAllVideos {
                                            torrent_id: id_deselect_all.clone(),
                                        },
                                        cx,
                                    );
                                }),
                            ))
                        })
                        .into_any_element(),
                ),
            ));
            if view.status == TorrentStatus::AwaitingSelection {
                let hint = if selected_indices.is_empty() {
                    "Tick the videos you want to download, then choose Download selected - or choose Download all videos to get every video at once."
                } else {
                    "Download selected downloads the ticked videos. Play now streams the video marked 'Play button uses this' without waiting for the download."
                };
                videos_card = videos_card.child(
                    div()
                        .id("details.selection_hint")
                        .role(gpui::Role::Status)
                        .aria_label(hint)
                        .accessibility_id("details.selection_hint")
                        .debug_selector(|| "details.selection_hint".to_owned())
                        .px_3()
                        .pb_2()
                        .text_sm()
                        .text_color(rgb(theme::text_muted()))
                        .child(hint),
                );
            }
            for row in self.render_file_tree("video", &video_files, &view, &selected_indices, cx) {
                videos_card = videos_card.child(row);
            }
            content = content.child(videos_card);
        } else if view.status != TorrentStatus::ResolvingMetadata {
            let has_dangerous = view
                .files
                .iter()
                .any(|f| file_risk(std::path::Path::new(&f.relative_path)).is_blocked());
            let message = if has_dangerous {
                "No video files found in this torrent, and it contains executable or archive files.\nThis is likely malware — do not open any file it downloaded."
            } else {
                "No video files found in this torrent. Other files are listed below."
            };
            content = content.child(
                card().child(
                    div()
                        .id("details.no_video")
                        .role(gpui::Role::Status)
                        .accessibility_id("details.no_video")
                        .debug_selector(|| "details.no_video".to_owned())
                        .text_sm()
                        .text_color(rgb(if has_dangerous {
                            theme::danger_text()
                        } else {
                            theme::text_muted()
                        }))
                        .child(message),
                ),
            );
        }

        // --- Other files (collapsed) --------------------------------------------------
        if !other_files.is_empty() {
            let label = if self.details_show_other_files {
                format!("Hide other files ({})", other_files.len())
            } else {
                format!("Show other files ({})", other_files.len())
            };
            let mut list = div().flex().flex_col().gap_3();
            for row in self.render_file_tree("other", &other_files, &view, &selected_indices, cx) {
                list = list.child(row);
            }
            content = content.child(
                card().child(
                    collapsible(self.details_show_other_files)
                        .w_full()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(ghost_button(
                            "details.toggle_other_files",
                            label,
                            cx.listener(|view, _, _, cx| {
                                view.details_show_other_files = !view.details_show_other_files;
                                cx.notify();
                            }),
                        ))
                        .content(list),
                ),
            );
        }

        // --- Technical details (collapsed) --------------------------------------------
        let label = if self.details_show_technical {
            "Hide technical details".to_owned()
        } else {
            "Technical details".to_owned()
        };
        let id_rm_keep = id.clone();
        let id_rm_delete = id;
        let name_rm_keep = view.name.clone();
        let name_rm_delete = view.name.clone();
        let dir_rm_keep = view.download_dir.clone();
        let dir_rm_delete = view.download_dir.clone();
        let technical = card().child(
            collapsible(self.details_show_technical)
                .w_full()
                .flex()
                .flex_col()
                .gap_3()
                .child(ghost_button(
                    "details.toggle_technical",
                    label,
                    cx.listener(|view, _, _, cx| {
                        view.details_show_technical = !view.details_show_technical;
                        cx.notify();
                    }),
                ))
                .content(
                    div()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .text_sm()
                                .font_family(theme::FONT_MONO)
                                .text_color(rgb(theme::text_muted()))
                                .child(format!(
                                    "Info hash: {}",
                                    if view.info_hash.is_empty() {
                                        "pending metadata"
                                    } else {
                                        &view.info_hash
                                    }
                                )),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_family(theme::FONT_MONO)
                                .text_color(rgb(theme::text_muted()))
                                .child(format!("Directory: {}", view.download_dir.display())),
                        )
                        .child(
                            div()
                                .flex()
                                .gap_4()
                                .text_sm()
                                .font_family(theme::FONT_MONO)
                                .text_color(rgb(theme::text_muted()))
                                .child(format!("Engine: {}", view.stats.engine_state))
                                .child(format!("Down: {}/s", format_bytes(view.stats.download_bps)))
                                .child(format!("Up: {}/s", format_bytes(view.stats.upload_bps)))
                                .child(format!("Peers: {}", view.stats.peers)),
                        )
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(theme::text_muted()))
                                .child("Peer connections are direct: your IP address is visible to peers you connect to."),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .child(
                                    button_with_icon(
                                        "details.remove_keep".to_owned(),
                                        "Remove (keep files)",
                                        LucideIcon::Trash,
                                        cx.listener(move |view, _, _, cx| {
                                            view.request_confirmation(
                                                DestructiveAction::RemoveTorrent {
                                                    torrent_id: id_rm_keep.clone(),
                                                    name: name_rm_keep.clone(),
                                                    download_dir: dir_rm_keep.clone(),
                                                    delete_files: false,
                                                },
                                                cx,
                                            );
                                        }),
                                    ),
                                )
                                .child(
                                    danger_button_with_icon(
                                        "details.remove_delete".to_owned(),
                                        "Remove + Delete files",
                                        LucideIcon::Trash,
                                        cx.listener(move |view, _, _, cx| {
                                            view.request_confirmation(
                                                DestructiveAction::RemoveTorrent {
                                                    torrent_id: id_rm_delete.clone(),
                                                    name: name_rm_delete.clone(),
                                                    download_dir: dir_rm_delete.clone(),
                                                    delete_files: true,
                                                },
                                                cx,
                                            );
                                        }),
                                    ),
                                ),
                        ),
                ),
        );
        content = content.child(technical);

        dialogs_scroll_root(
            "details.screen",
            "Torrent details",
            "details.screen",
            content,
        )
    }

    /// Rows for one section (Video / Other), grouped by folder, honouring the
    /// per-folder collapse state.
    ///
    /// The flat list `flatten_file_tree` returns is cut into folder groups
    /// again, and each group's children sit inside the kit's `Collapsible` —
    /// the same reveal the plugin details strip uses, instead of dropping the
    /// children with a skip counter.
    fn render_file_tree(
        &self,
        section: &'static str,
        entries: &[TorrentFileEntry],
        view: &TorrentView,
        selected_indices: &[usize],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let rows = flatten_file_tree(entries);
        self.render_tree_rows(section, &rows, entries, view, selected_indices, cx)
    }

    /// One slice of the flattened tree: a folder plus the rows beneath it, or a
    /// single file.
    fn render_tree_rows(
        &self,
        section: &'static str,
        rows: &[FileTreeRow],
        entries: &[TorrentFileEntry],
        view: &TorrentView,
        selected_indices: &[usize],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut elements = Vec::new();
        let mut index = 0;
        while index < rows.len() {
            let row = &rows[index];
            // Everything deeper than this row belongs to it (a folder's
            // children, or a file's nothing).
            let mut end = index + 1;
            while end < rows.len() && rows[end].depth > row.depth {
                end += 1;
            }
            if row.is_folder {
                let collapsed = self
                    .details_collapsed_folders
                    .contains(&folder_key(section, &row.path));
                let children = if collapsed {
                    Vec::new()
                } else {
                    self.render_tree_rows(
                        section,
                        &rows[index + 1..end],
                        entries,
                        view,
                        selected_indices,
                        cx,
                    )
                };
                elements.push(
                    div()
                        .flex()
                        .flex_col()
                        .w_full()
                        .child(
                            collapsible(!collapsed)
                                .w_full()
                                .flex()
                                .flex_col()
                                .child(self.render_folder_row(section, row, entries, view, cx))
                                .content(div().flex().flex_col().w_full().children(children)),
                        )
                        .into_any_element(),
                );
            } else if let Some(file) = row
                .file_index
                .and_then(|index| entries.iter().find(|f| f.file_index == index))
            {
                elements.push(self.render_file_row(
                    file,
                    &row.label,
                    row.depth,
                    view,
                    selected_indices,
                    cx,
                ));
            }
            index = end;
        }
        elements
    }

    /// Folder row: collapse toggle, name, file count and size, and a
    /// select-all / deselect action for the files beneath it.
    fn render_folder_row(
        &self,
        section: &'static str,
        row: &FileTreeRow,
        entries: &[TorrentFileEntry],
        view: &TorrentView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let folder_indices: Vec<usize> = entries
            .iter()
            .filter(|f| folder_contains(&row.path, &f.relative_path))
            .map(|f| f.file_index)
            .collect();
        let selected = view.selected_file_indices();
        let all_selected = !folder_indices.is_empty()
            && folder_indices.iter().all(|index| selected.contains(index));
        let key = folder_key(section, &row.path);
        let collapsed = self.details_collapsed_folders.contains(&key);
        let row_id = format!("details.folder.{section}.{}.row", row.path);
        let toggle_id = format!("details.folder.{section}.{}.toggle", row.path);
        let toggle_debug_id = toggle_id.clone();
        let select_id = format!("details.folder.{section}.{}.select", row.path);
        let key_toggle = key;
        let torrent_id = view.id.clone();
        let select_indices = folder_indices.clone();
        let toggle_label = if collapsed {
            format!("Expand folder {}", row.path)
        } else {
            format!("Collapse folder {}", row.path)
        };
        let select_label = if all_selected {
            "Deselect"
        } else {
            "Select all"
        };
        let count = folder_indices.len();
        let checkbox = selection_checkbox(select_id, select_label, all_selected).on_click(
            cx.listener(move |view, _, _, cx| {
                view.handle_command(
                    Command::SetFileSelection {
                        torrent_id: torrent_id.clone(),
                        file_indices: select_indices.clone(),
                        selected: !all_selected,
                    },
                    cx,
                );
            }),
        );
        div()
            .id(row_id.clone())
            .role(gpui::Role::ListItem)
            .aria_label(format!("Folder {}", row.path))
            .aria_expanded(!collapsed)
            .accessibility_id(row_id.clone())
            .debug_selector(move || row_id)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .py_1()
            .px_3()
            .ml(px(row.depth as f32 * TREE_INDENT))
            .rounded(px(theme::RADIUS_MD))
            .bg(rgb(theme::elevated()))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(checkbox)
                    .child(
                        div()
                            .id(toggle_id)
                            .role(gpui::Role::Button)
                            .aria_label(toggle_label)
                            .accessibility_id(format!(
                                "details.folder.{section}.{}.toggle",
                                row.path
                            ))
                            .debug_selector(move || toggle_debug_id)
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(22.0))
                            .rounded(px(theme::RADIUS_SM))
                            .cursor_pointer()
                            .hover(|s| s.bg(rgb(theme::surface_hover())))
                            .child(
                                icon(if collapsed {
                                    LucideIcon::ChevronRight
                                } else {
                                    LucideIcon::ChevronDown
                                })
                                .size(px(15.0))
                                .text_color(rgb(theme::text_muted())),
                            )
                            .on_click(cx.listener(move |view, _, _, cx| {
                                if !view.details_collapsed_folders.remove(&key_toggle) {
                                    view.details_collapsed_folders.insert(key_toggle.clone());
                                }
                                cx.notify();
                            })),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(theme::text()))
                            .child(row.label.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_family(theme::FONT_MONO)
                            .text_color(rgb(theme::text_muted()))
                            .child(format!(
                                "{count} {} · {}",
                                if count == 1 { "file" } else { "files" },
                                format_bytes(row.size)
                            )),
                    ),
            )
            .into_any_element()
    }

    fn render_file_row(
        &self,
        file: &TorrentFileEntry,
        label: &str,
        depth: usize,
        view: &TorrentView,
        selected_indices: &[usize],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let label = label.to_owned();
        let file_index = file.file_index;
        let selected = selected_indices.contains(&file_index);
        let is_primary = view.selected_file == Some(file_index);
        let risk = file_risk(std::path::Path::new(&file.relative_path));
        let can_play_file = selected
            && file.is_video
            && !matches!(
                view.status,
                TorrentStatus::ResolvingMetadata | TorrentStatus::Failed
            );
        let torrent_id = view.id.clone();
        let torrent_id_play = view.id.clone();
        let row_id = format!("details.file.{file_index}.row");
        let primary_id = format!("details.file.{file_index}.primary");
        let primary_debug = primary_id.clone();
        let select_label = if selected { "Deselect" } else { "Select" };
        let checkbox = selection_checkbox(
            format!("details.file.{file_index}.select"),
            select_label,
            selected,
        )
        .on_click(cx.listener(move |view, _, _, cx| {
            view.handle_command(
                Command::ToggleFileSelection {
                    torrent_id: torrent_id.clone(),
                    file_index,
                },
                cx,
            );
        }));
        let mut item = div()
            .id(row_id.clone())
            .role(gpui::Role::ListItem)
            .aria_label(file.relative_path.clone())
            .aria_selected(selected)
            .accessibility_id(row_id)
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .py_2()
            .px_3()
            .ml(px(depth as f32 * TREE_INDENT))
            .rounded(px(theme::RADIUS_MD))
            .bg(if selected {
                rgb(theme::selected_bg())
            } else {
                rgb(theme::bg())
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .child(checkbox)
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_color(rgb(theme::text()))
                                            .truncate()
                                            .child(label),
                                    )
                                    .when(file.is_video, |el| {
                                        el.child(
                                            div()
                                                .px_2()
                                                .rounded(px(theme::RADIUS_SM))
                                                .bg(rgb(theme::elevated()))
                                                .text_color(rgb(theme::text_muted()))
                                                .text_xs()
                                                .child("VIDEO"),
                                        )
                                    })
                                    .when_some(risk.label(), |el, label| {
                                        el.child(
                                            div()
                                                .id(format!(
                                                    "details.file.{file_index}.risk"
                                                ))
                                                .role(gpui::Role::Status)
                                                .accessibility_id(format!(
                                                    "details.file.{file_index}.risk"
                                                ))
                                                .debug_selector(move || {
                                                    format!("details.file.{file_index}.risk")
                                                })
                                                .px_2()
                                                .rounded(px(theme::RADIUS_SM))
                                                .bg(rgb(theme::danger_bg()))
                                                .text_color(rgb(theme::danger_text()))
                                                .text_xs()
                                                .tooltip(tooltip_text(
                                                    "Executable and archive files are blocked from download to protect you from torrent malware",
                                                ))
                                                .child(label),
                                        )
                                    })
                                    .when(is_primary, |el| {
                                        el.child(
                                            div()
                                                .id(primary_id.clone())
                                                .role(gpui::Role::Status)
                                                .aria_label("The Play button uses this video")
                                                .accessibility_id(primary_id.clone())
                                                .debug_selector(move || primary_debug)
                                                .flex_none()
                                                .px_2()
                                                .rounded(px(theme::RADIUS_SM))
                                                .bg(rgb(theme::accent()))
                                                .text_color(rgb(theme::ink()))
                                                .text_xs()
                                                .tooltip(tooltip_text(
                                                    "The header Play now button opens this video",
                                                ))
                                                .child("Play button uses this"),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .text_sm()
                                    .font_family(theme::FONT_MONO)
                                    .text_color(rgb(theme::text_muted()))
                                    .child(format_bytes(file.size)),
                            ),
                    ),
            )
            .when(can_play_file, |el| {
                el.child(
                    button_with_icon(
                        format!("details.file.{file_index}.play"),
                        "Play this",
                        LucideIcon::Play,
cx.listener(move |view, _, _, cx| {
                        view.handle_command(
                            Command::PlayTorrent {
                                torrent_id: torrent_id_play.clone(),
                                file_index,
                            },
                            cx,
                        );
                    }))
                    .aria_label("Play this video now")
                    .tooltip(tooltip_text(
                        "Start this video immediately. Tick the checkbox to download it.",
                    ))
                    ,
                )
            });
        if selected {
            item = item.border_1().border_color(rgb(theme::accent()));
        }
        item.into_any_element()
    }
}

/// Checkbox used by torrent details file and folder rows.
fn selection_checkbox(id: String, label: &'static str, checked: bool) -> gpui::Stateful<gpui::Div> {
    let debug_id = id.clone();
    let box_el = div()
        .id(id.clone())
        .role(gpui::Role::CheckBox)
        .aria_label(label)
        .aria_toggled(Toggled::from(checked))
        .accessibility_id(id)
        .debug_selector(move || debug_id)
        .flex()
        .items_center()
        .justify_center()
        .flex_none()
        .size(px(18.0))
        .rounded(px(theme::RADIUS_SM))
        .border_1()
        .border_color(rgb(if checked {
            theme::accent()
        } else {
            theme::border()
        }))
        .bg(rgb(if checked {
            theme::accent()
        } else {
            theme::surface()
        }))
        .cursor_pointer()
        .when(checked, |el| {
            el.child(
                icon(LucideIcon::Check)
                    .size(px(12.0))
                    .text_color(rgb(theme::ink())),
            )
        });
    crate::ui::components::focusable(box_el)
}

/// Plain-language count of selected videos for the Torrent details header.
fn selection_summary(
    video_count: usize,
    selected_count: usize,
    selected_total: u64,
    total_size: u64,
) -> String {
    let videos = if video_count == 1 { "video" } else { "videos" };
    if selected_count == 0 {
        format!(
            "{video_count} {videos} in this torrent · nothing selected yet · {} total",
            format_bytes(total_size)
        )
    } else {
        format!(
            "{selected_count} of {video_count} {videos} selected ({}) · {} total",
            format_bytes(selected_total),
            format_bytes(total_size)
        )
    }
}

/// Collapse-state key, scoped per section so the same folder path in the Video
/// and Other sections expands independently.
fn folder_key(section: &str, path: &str) -> String {
    format!("{section}:{path}")
}

fn dialogs_scroll_root(
    id: &'static str,
    label: &'static str,
    accessibility_id: &'static str,
    content: impl IntoElement,
) -> AnyElement {
    div()
        .id(id)
        .role(gpui::Role::Group)
        .aria_label(label)
        .accessibility_id(accessibility_id)
        .debug_selector(move || accessibility_id.to_owned())
        .size_full()
        .restrict_scroll_to_axis()
        .overflow_y_scrollbar()
        .child(
            div().w_full().flex().justify_center().child(
                div()
                    .w_full()
                    .max_w(px(crate::ui::layout::READABLE_PAGE_MAX_WIDTH))
                    .child(content),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selection_summary_is_plain_and_includes_totals() {
        assert_eq!(
            selection_summary(3, 0, 0, 4 * 1024 * 1024),
            "3 videos in this torrent · nothing selected yet · 4.0 MB total"
        );
        assert_eq!(
            selection_summary(3, 2, 2 * 1024 * 1024, 4 * 1024 * 1024),
            "2 of 3 videos selected (2.0 MB) · 4.0 MB total"
        );
        assert_eq!(
            selection_summary(1, 1, 1024 * 1024, 1024 * 1024),
            "1 of 1 video selected (1.0 MB) · 1.0 MB total"
        );
    }
}
