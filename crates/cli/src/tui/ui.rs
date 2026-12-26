//! Rendering functions and widgets for the interactive Sotto dashboard.

use std::time::Duration;

use ratatui::buffer::CellWidth;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap};
use ratatui::Frame;

use crate::tui::app::{SecretListView, StatusKind, StatusNotice, TuiApp};
use crate::tui::theme::{to_ratatui_color, TuiStyles};

/// Render the complete TUI dashboard frame.
pub fn draw(f: &mut Frame, app: &TuiApp) {
    let size = f.area();

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Header
            Constraint::Min(8),    // Split-pane body
            Constraint::Length(1), // Footer status / shortcuts
        ])
        .split(size);

    draw_header(f, app, chunks[0]);
    draw_body(f, app, chunks[1]);
    draw_footer(f, app, chunks[2]);

    if app.show_help {
        draw_help_modal(f, app, size);
    } else if app.show_theme_modal {
        draw_theme_modal(f, app, size);
    } else if app.show_secret_modal {
        draw_secret_modal(f, app, size);
    } else if app.show_delete_modal {
        draw_delete_modal(f, app, size);
    } else if app.show_history_modal {
        draw_history_modal(f, app, size);
    }
}

fn draw_header(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let header_line = Line::from(vec![
        Span::styled(" Sotto ", styles.bold_accent()),
        Span::styled(" [project: ", styles.muted()),
        Span::styled(&app.config.project, styles.text()),
        Span::styled("]  [env: ", styles.muted()),
        Span::styled(&app.config.environment, styles.bold_accent()),
        Span::styled("]  [status: ", styles.muted()),
        Span::styled("unlocked", styles.success()),
        Span::styled("] ", styles.muted()),
    ]);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.border());

    let paragraph = Paragraph::new(header_line)
        .block(block)
        .alignment(Alignment::Left);

    f.render_widget(paragraph, area);
}

fn draw_body(f: &mut Frame, app: &TuiApp, area: Rect) {
    let body_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage(42), // Left: search + secrets list
            Constraint::Percentage(58), // Right: secret inspector
        ])
        .split(area);

    draw_left_pane(f, app, body_chunks[0]);
    draw_right_pane(f, app, body_chunks[1]);
}

fn draw_left_pane(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let left_chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Search bar
            Constraint::Min(5),    // Secrets list
        ])
        .split(area);

    // Search bar
    let search_title = if app.search_mode {
        " Search (typing... Esc to clear) "
    } else {
        " Search (/ to filter) "
    };

    let search_content = if app.search_mode {
        let prefix = Span::styled("/ ", styles.accent());
        let cursor = Span::styled("▏", styles.accent());
        let available =
            usize::from(left_chunks[0].width).saturating_sub(2 + prefix.width() + cursor.width());
        let query_tail = secret_input_tail(&app.search_query, available);
        Line::from(vec![
            prefix,
            Span::styled(query_tail, styles.text()),
            cursor,
        ])
    } else if app.search_query.is_empty() {
        Line::from(vec![Span::styled(
            "Press / to filter secrets...",
            styles.muted(),
        )])
    } else {
        Line::from(vec![
            Span::styled("/ ", styles.accent()),
            Span::styled(&app.search_query, styles.text()),
        ])
    };

    let search_block = Block::default()
        .borders(Borders::ALL)
        .border_style(if app.search_mode {
            styles.bold_accent()
        } else {
            styles.border()
        })
        .title(Span::styled(
            search_title,
            if app.search_mode {
                styles.bold_accent()
            } else {
                styles.muted()
            },
        ));

    f.render_widget(
        Paragraph::new(search_content).block(search_block),
        left_chunks[0],
    );

    // Secrets list
    let list_title = format!(
        " Secrets ({}/{}) ",
        app.filtered_indices.len(),
        app.secrets.len()
    );

    let list_block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.border())
        .title(Span::styled(list_title, styles.muted()));

    let items: Vec<ListItem> = if app.filtered_indices.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            "  (no matching secrets)",
            styles.muted(),
        )))]
    } else {
        app.filtered_indices
            .iter()
            .enumerate()
            .map(|(filter_idx, &orig_idx)| {
                let is_selected = filter_idx == app.selected_filtered_index;
                let item = &app.secrets[orig_idx];

                if is_selected {
                    ListItem::new(Line::from(vec![
                        Span::styled("▸ ", styles.bold_accent()),
                        Span::styled(&item.name, styles.bold_accent()),
                        Span::styled(format!(" v{}", item.version), styles.muted()),
                    ]))
                } else {
                    ListItem::new(Line::from(vec![
                        Span::raw("  "),
                        Span::styled(&item.name, styles.text()),
                        Span::styled(format!(" v{}", item.version), styles.muted()),
                    ]))
                }
            })
            .collect()
    };

    let list_inner = list_block.inner(left_chunks[1]);
    let list = List::new(items).block(list_block);
    let mut list_state = ListState::default()
        .with_selected((!app.filtered_indices.is_empty()).then_some(app.selected_filtered_index));
    f.render_stateful_widget(list, left_chunks[1], &mut list_state);
    app.secret_list_view.set(SecretListView {
        area: list_inner,
        offset: list_state.offset(),
    });
}

fn draw_right_pane(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.border())
        .title(Span::styled(" Secret Inspector ", styles.muted()));

    if let Some(item) = app.selected_secret() {
        let mut lines = Vec::new();

        lines.push(Line::from(vec![
            Span::styled("Key:         ", styles.muted()),
            Span::styled(&item.name, styles.bold_accent()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Environment: ", styles.muted()),
            Span::styled(&app.config.environment, styles.text()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Version:     ", styles.muted()),
            Span::styled(format!("v{}", item.version), styles.text()),
        ]));
        lines.push(Line::from(""));

        // Secret value inspection: ratatui's grapheme cell buffer structurally sanitises
        // ANSI escapes and control characters before terminal output, making manual
        // display_secret escaping unnecessary.
        lines.push(Line::from(Span::styled("Value:", styles.muted())));

        if app.revealed {
            if let Some(cache) = &app.decrypted_cache {
                match std::str::from_utf8(cache) {
                    Ok(text) => {
                        let is_animating = app
                            .reveal_animation_start
                            .map(|start| start.elapsed() < Duration::from_millis(150))
                            .unwrap_or(false);

                        if is_animating {
                            let elapsed = app
                                .reveal_animation_start
                                .map(|s| s.elapsed())
                                .unwrap_or_default();
                            let progress = (elapsed.as_secs_f32() / 0.150).clamp(0.0, 1.0);

                            for line in text.lines() {
                                lines.push(render_cipher_unscramble_line(
                                    line, progress, elapsed, styles,
                                ));
                            }
                        } else {
                            for line in text.lines() {
                                lines.push(Line::from(Span::styled(
                                    format!("  {line}"),
                                    styles.text(),
                                )));
                            }
                        }
                    }
                    Err(_) => {
                        lines.push(Line::from(Span::styled("  [binary data]", styles.muted())));
                    }
                }
            }
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "⚠ plaintext unmasked (press `r` to conceal)",
                styles.warning(),
            )));
        } else {
            lines.push(Line::from(Span::styled(
                "  ••••••••••••••••••••",
                styles.muted(),
            )));
            lines.push(Line::from(""));
            lines.push(Line::from(Span::styled(
                "press `r` to reveal plaintext",
                styles.muted(),
            )));
        }

        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled("Actions:", styles.muted())));
        lines.push(Line::from(vec![
            Span::styled("  [c] ", styles.bold_accent()),
            Span::styled("Copy secret to clipboard (45s clear)", styles.text()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  [r] ", styles.bold_accent()),
            Span::styled(
                if app.revealed {
                    "Conceal secret value"
                } else {
                    "Reveal secret value"
                },
                styles.text(),
            ),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  [e] ", styles.bold_accent()),
            Span::styled("Edit secret value", styles.text()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  [d] ", styles.bold_accent()),
            Span::styled("Delete secret", styles.text()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  [h] ", styles.bold_accent()),
            Span::styled("View version history", styles.text()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  [Tab] ", styles.bold_accent()),
            Span::styled("Next environment", styles.text()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("  [Shift+Tab] ", styles.bold_accent()),
            Span::styled("Previous environment", styles.text()),
        ]));

        let paragraph = Paragraph::new(lines)
            .block(block)
            .wrap(Wrap { trim: false });
        f.render_widget(paragraph, area);
    } else {
        let empty_msg = Paragraph::new(Line::from(Span::styled(
            "No secret selected",
            styles.muted(),
        )))
        .block(block)
        .alignment(Alignment::Center);

        f.render_widget(empty_msg, area);
    }
}

fn draw_footer(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let content = if let Some(notice) = app.active_status() {
        footer_status_line(styles, notice)
    } else {
        Line::from(vec![
            Span::styled("[?] ", styles.bold_accent()),
            Span::styled("Help  ", styles.muted()),
            Span::styled("[/] ", styles.bold_accent()),
            Span::styled("Search  ", styles.muted()),
            Span::styled("[Tab] ", styles.bold_accent()),
            Span::styled("Env  ", styles.muted()),
            Span::styled("[n] ", styles.bold_accent()),
            Span::styled("New  ", styles.muted()),
            Span::styled("[e] ", styles.bold_accent()),
            Span::styled("Edit  ", styles.muted()),
            Span::styled("[d] ", styles.bold_accent()),
            Span::styled("Delete  ", styles.muted()),
            Span::styled("[c] ", styles.bold_accent()),
            Span::styled("Copy  ", styles.muted()),
            Span::styled("[r] ", styles.bold_accent()),
            Span::styled("Reveal  ", styles.muted()),
            Span::styled("[t] ", styles.bold_accent()),
            Span::styled("Theme  ", styles.muted()),
            Span::styled("[q] ", styles.bold_accent()),
            Span::styled("Quit", styles.muted()),
        ])
    };

    let paragraph = Paragraph::new(content).alignment(Alignment::Left);
    f.render_widget(paragraph, area);
}

fn footer_status_line<'a>(styles: &TuiStyles, notice: &'a StatusNotice) -> Line<'a> {
    let (mark, mark_style, message_style) = match notice.kind {
        StatusKind::Success => ("✓ ", styles.success(), styles.bold_accent()),
        StatusKind::Failure => ("✗ ", styles.error(), styles.error()),
        StatusKind::Information => ("• ", styles.warning(), styles.warning()),
    };
    Line::from(vec![
        Span::styled(mark, mark_style),
        Span::styled(notice.message.as_str(), message_style),
    ])
}

fn draw_help_modal(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let popup_width = 54.min(area.width.saturating_sub(4));
    let popup_height = 24.min(area.height.saturating_sub(2));

    let x = (area.width.saturating_sub(popup_width)) / 2;
    let y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);

    f.render_widget(Clear, popup_area);

    let shortcuts = vec![
        Line::from(vec![
            Span::styled("  ↑ / k       ", styles.bold_accent()),
            Span::styled("Move selection up", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  ↓ / j       ", styles.bold_accent()),
            Span::styled("Move selection down", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  Home / End  ", styles.bold_accent()),
            Span::styled("Jump to top / bottom", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  PgUp / PgDn ", styles.bold_accent()),
            Span::styled("Move one page up / down", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  /           ", styles.bold_accent()),
            Span::styled("Focus search filter", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  Ctrl+U      ", styles.bold_accent()),
            Span::styled("Clear search and stay in search mode", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  Esc         ", styles.bold_accent()),
            Span::styled("Clear search and exit / close modal", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  Tab         ", styles.bold_accent()),
            Span::styled("Next environment", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  Shift+Tab   ", styles.bold_accent()),
            Span::styled("Previous environment", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  n           ", styles.bold_accent()),
            Span::styled("Create new secret in environment", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  e           ", styles.bold_accent()),
            Span::styled("Edit selected secret value", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  d           ", styles.bold_accent()),
            Span::styled("Delete selected secret", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  h           ", styles.bold_accent()),
            Span::styled("View secret version history", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  c           ", styles.bold_accent()),
            Span::styled("Copy secret to clipboard (45s)", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  r           ", styles.bold_accent()),
            Span::styled("Toggle secret reveal / mask", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  R           ", styles.bold_accent()),
            Span::styled("Reload local secrets", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  t           ", styles.bold_accent()),
            Span::styled("Open live theme switcher modal", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  ?           ", styles.bold_accent()),
            Span::styled("Toggle this help screen", styles.text()),
        ]),
        Line::from(vec![
            Span::styled("  q / Ctrl+C  ", styles.bold_accent()),
            Span::styled("Quit Sotto", styles.text()),
        ]),
        Line::from(""),
        Line::from(Span::styled("  Press Esc or ? to close", styles.muted())),
    ];

    let visible_rows = popup_height.saturating_sub(2) as usize;
    let max_scroll = shortcuts.len().saturating_sub(visible_rows);
    app.help_max_scroll.set(max_scroll);
    let scroll = app.help_scroll_clamped();

    let hint = if scroll > 0 && scroll < max_scroll {
        Some("↑/↓ more")
    } else if scroll > 0 {
        Some("↑ more")
    } else if scroll < max_scroll {
        Some("↓ more")
    } else {
        None
    };
    let title_width = popup_width.saturating_sub(2) as usize;
    let title_text = match hint {
        None => " Keyboard Shortcuts ".to_string(),
        Some(hint) => [
            format!(" Keyboard Shortcuts ({hint}) "),
            format!(" Shortcuts ({hint}) "),
            format!(" ({hint}) "),
        ]
        .into_iter()
        .find(|title| title.chars().count() <= title_width)
        .unwrap_or_else(|| " Keyboard Shortcuts ".to_string()),
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.bold_accent())
        .title(Span::styled(title_text, styles.bold_accent()));

    let paragraph = Paragraph::new(shortcuts)
        .block(block)
        .alignment(Alignment::Left)
        .scroll((scroll as u16, 0));

    f.render_widget(paragraph, popup_area);
}

fn draw_theme_modal(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let theme_count = app.available_themes.len() as u16;
    let popup_width = 54.min(area.width.saturating_sub(4));
    let popup_height = (theme_count + 6).min(area.height.saturating_sub(2));

    let x = (area.width.saturating_sub(popup_width)) / 2;
    let y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);

    f.render_widget(Clear, popup_area);

    let total_themes = app.available_themes.len();
    let max_visible = (popup_height.saturating_sub(5) as usize)
        .max(1)
        .min(total_themes);
    app.theme_modal_page_size.set(max_visible);

    // Compute the scrolling window so selected_theme_index is always visible
    let start_idx = if app.selected_theme_index >= max_visible {
        (app.selected_theme_index + 1).saturating_sub(max_visible)
    } else {
        0
    };
    let end_idx = (start_idx + max_visible).min(total_themes);

    let title_text = if start_idx > 0 && end_idx < total_themes {
        " Theme Switcher (↑/↓ more) "
    } else if start_idx > 0 {
        " Theme Switcher (↑ more) "
    } else if end_idx < total_themes {
        " Theme Switcher (↓ more) "
    } else {
        " Theme Switcher "
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.bold_accent())
        .title(Span::styled(title_text, styles.bold_accent()));

    let mut lines = Vec::new();
    lines.push(Line::from(""));

    for idx in start_idx..end_idx {
        let theme = &app.available_themes[idx];
        let is_selected = idx == app.selected_theme_index;
        let is_original = theme.name.eq_ignore_ascii_case(&app.original_theme.name);

        let mut spans = Vec::new();
        if is_selected {
            spans.push(Span::styled(" ▸ ", styles.bold_accent()));
            spans.push(Span::styled(
                format!("{:<13}", theme.name),
                styles.bold_accent(),
            ));
        } else {
            spans.push(Span::raw("   "));
            spans.push(Span::styled(format!("{:<13}", theme.name), styles.text()));
        }

        // Swatch previews
        spans.push(Span::styled(
            " ■",
            Style::default().fg(to_ratatui_color(&theme.accent, styles.active)),
        ));
        spans.push(Span::styled(
            "■",
            Style::default().fg(to_ratatui_color(&theme.success, styles.active)),
        ));
        spans.push(Span::styled(
            "■",
            Style::default().fg(to_ratatui_color(&theme.warning, styles.active)),
        ));
        spans.push(Span::styled(
            "■ ",
            Style::default().fg(to_ratatui_color(&theme.error, styles.active)),
        ));

        if is_selected {
            if is_original {
                spans.push(Span::styled(" (current)", styles.success()));
            } else {
                spans.push(Span::styled(" (preview)", styles.accent()));
            }
        } else if is_original {
            spans.push(Span::styled(" (current)", styles.muted()));
        }

        lines.push(Line::from(spans));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  [Enter] ", styles.bold_accent()),
        Span::styled("Apply   ", styles.text()),
        Span::styled("[Esc] ", styles.bold_accent()),
        Span::styled("Cancel   ", styles.text()),
        Span::styled("[↑/↓] ", styles.bold_accent()),
        Span::styled("Preview", styles.text()),
    ]));

    let paragraph = Paragraph::new(lines)
        .block(block)
        .alignment(Alignment::Left);

    f.render_widget(paragraph, popup_area);
}

fn secret_input_tail(text: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }

    let span = Span::raw(text);
    if span.width() <= max_width {
        return text.to_string();
    }

    let ellipsis = "\u{2026}";
    let ellipsis_width = Span::raw(ellipsis).width();
    if max_width <= ellipsis_width {
        return ellipsis.to_string();
    }

    let graphemes: Vec<&str> = span
        .styled_graphemes(Style::default())
        .map(|grapheme| grapheme.symbol)
        .collect();
    let mut used = ellipsis_width;
    let mut tail = Vec::new();
    for grapheme in graphemes.into_iter().rev() {
        let width = Span::raw(grapheme).width();
        if used + width > max_width {
            break;
        }
        used += width;
        tail.push(grapheme);
    }
    tail.reverse();
    format!("{ellipsis}{}", tail.concat())
}

fn draw_secret_modal(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let popup_width = 62.min(area.width.saturating_sub(4));
    let popup_height = 14.min(area.height.saturating_sub(2));

    let x = (area.width.saturating_sub(popup_width)) / 2;
    let y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);
    let inner_width = popup_width.saturating_sub(2) as usize;

    f.render_widget(Clear, popup_area);

    let title = match app.secret_modal_mode {
        crate::tui::app::SecretModalMode::New => " New Secret ",
        crate::tui::app::SecretModalMode::Edit => " Edit Secret ",
    };

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.bold_accent())
        .title(Span::styled(title, styles.bold_accent()));

    let mut lines = Vec::new();
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  Environment: ", styles.muted()),
        Span::styled(&app.config.environment, styles.bold_accent()),
    ]));
    lines.push(Line::from(""));

    let name_label = "  Name:  ";
    match app.secret_modal_mode {
        crate::tui::app::SecretModalMode::New => {
            let is_name_focused = app.secret_modal_field == crate::tui::app::SecretModalField::Name;
            let cursor = if is_name_focused { "\u{258f}" } else { "" };
            let available = inner_width
                .saturating_sub(Span::raw(name_label).width())
                .saturating_sub(2)
                .saturating_sub(Span::raw(cursor).width());
            let displayed_name = secret_input_tail(&app.secret_modal_name, available);
            lines.push(Line::from(vec![
                Span::styled(
                    name_label,
                    if is_name_focused {
                        styles.bold_accent()
                    } else {
                        styles.muted()
                    },
                ),
                Span::styled(
                    format!("[{displayed_name}{cursor}]"),
                    if is_name_focused {
                        styles.text()
                    } else {
                        styles.muted()
                    },
                ),
            ]));
        }
        crate::tui::app::SecretModalMode::Edit => {
            let read_only = " (read-only)";
            let available = inner_width
                .saturating_sub(Span::raw(name_label).width())
                .saturating_sub(Span::raw(read_only).width());
            let displayed_name = secret_input_tail(&app.secret_modal_name, available);
            lines.push(Line::from(vec![
                Span::styled(name_label, styles.muted()),
                Span::styled(displayed_name, styles.text()),
                Span::styled(read_only, styles.text()),
            ]));
        }
    }

    lines.push(Line::from(""));

    let is_value_focused = app.secret_modal_field == crate::tui::app::SecretModalField::Value;
    let cursor = if is_value_focused { "\u{258f}" } else { "" };
    let mask_hint = if app.secret_modal_masked {
        " (masked)"
    } else {
        " (revealed)"
    };
    let raw_value = if app.secret_modal_masked {
        "\u{2022}".repeat(app.secret_modal_value.len())
    } else {
        app.secret_modal_value.to_string()
    };
    let value_label = "  Value: ";
    let available = inner_width
        .saturating_sub(Span::raw(value_label).width())
        .saturating_sub(2)
        .saturating_sub(Span::raw(cursor).width())
        .saturating_sub(Span::raw(mask_hint).width());
    let displayed_value = secret_input_tail(&raw_value, available);

    lines.push(Line::from(vec![
        Span::styled(
            value_label,
            if is_value_focused {
                styles.bold_accent()
            } else {
                styles.muted()
            },
        ),
        Span::styled(
            format!("[{displayed_value}{cursor}]"),
            if is_value_focused {
                styles.text()
            } else {
                styles.muted()
            },
        ),
        Span::styled(mask_hint, styles.muted()),
    ]));

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  [Tab] ", styles.bold_accent()),
        Span::styled("Switch Field   ", styles.muted()),
        Span::styled("[Ctrl+U] ", styles.bold_accent()),
        Span::styled("Clear", styles.muted()),
    ]));
    lines.push(Line::from(vec![
        Span::styled("  [Ctrl+G] ", styles.bold_accent()),
        Span::styled("Generate   ", styles.muted()),
        Span::styled("[Ctrl+R] ", styles.bold_accent()),
        Span::styled("Mask/Reveal", styles.muted()),
    ]));
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  [Enter] ", styles.bold_accent()),
        Span::styled("Save   ", styles.success()),
        Span::styled("[Esc] ", styles.bold_accent()),
        Span::styled("Cancel", styles.muted()),
    ]));

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });
    f.render_widget(paragraph, popup_area);
}

fn draw_delete_modal(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let popup_width = 54.min(area.width.saturating_sub(4));
    let popup_height = 9.min(area.height.saturating_sub(2));

    let x = (area.width.saturating_sub(popup_width)) / 2;
    let y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);

    f.render_widget(Clear, popup_area);

    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.error())
        .title(Span::styled(" Delete Secret ", styles.error()));

    let lines = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled("  Delete `", styles.text()),
            Span::styled(&app.delete_modal_secret_name, styles.bold_accent()),
            Span::styled(
                format!("` from `{}`?", app.config.environment),
                styles.text(),
            ),
        ]),
        Line::from(Span::styled(
            "  This action cannot be undone.",
            styles.warning(),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("  [y/Enter] ", styles.error()),
            Span::styled("Delete Secret    ", styles.error()),
            Span::styled("[n/Esc] ", styles.bold_accent()),
            Span::styled("Cancel", styles.muted()),
        ]),
    ];

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });
    f.render_widget(paragraph, popup_area);
}

fn format_relative_time(created_at_ms: i64) -> String {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64;
    let diff_ms = (now_ms - created_at_ms).max(0);
    let diff_secs = diff_ms / 1000;
    if diff_secs < 60 {
        "just now".to_string()
    } else if diff_secs < 3600 {
        let mins = diff_secs / 60;
        format!("{mins}m ago")
    } else if diff_secs < 86400 {
        let hours = diff_secs / 3600;
        format!("{hours}h ago")
    } else {
        let days = diff_secs / 86400;
        format!("{days}d ago")
    }
}

fn draw_history_modal(f: &mut Frame, app: &TuiApp, area: Rect) {
    let styles = &app.styles;

    let popup_width = 72.min(area.width.saturating_sub(4));
    let popup_height = 18.min(area.height.saturating_sub(2));

    let x = (area.width.saturating_sub(popup_width)) / 2;
    let y = (area.height.saturating_sub(popup_height)) / 2;
    let popup_area = Rect::new(x, y, popup_width, popup_height);

    f.render_widget(Clear, popup_area);

    let title = format!(" Version History: {} ", app.history_modal_secret_name);
    let block = Block::default()
        .borders(Borders::ALL)
        .border_style(styles.bold_accent())
        .title(Span::styled(title, styles.bold_accent()));

    let mut lines = Vec::new();
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  Environment: ", styles.muted()),
        Span::styled(&app.config.environment, styles.bold_accent()),
        Span::styled("  |  Total: ", styles.muted()),
        Span::styled(
            format!("{} version(s)", app.history_modal_items.len()),
            styles.text(),
        ),
    ]));
    lines.push(Line::from(""));

    if app.history_modal_items.is_empty() {
        lines.push(Line::from(Span::styled(
            "  No versions recorded for this secret.",
            styles.muted(),
        )));
    } else {
        let total_items = app.history_modal_items.len();
        // Inside the border: three header lines, then the version rows, then a
        // blank line and the action hints. Keep room for the action hints, and
        // for both overflow indicators whenever the list does not fit, so the
        // indicators never push the hints out of the popup.
        let inner_height = popup_height.saturating_sub(2) as usize;
        let fixed_lines = 3 + 2;
        let mut max_visible = inner_height.saturating_sub(fixed_lines);
        if total_items > max_visible {
            max_visible = max_visible.saturating_sub(2);
        }
        let max_visible = max_visible.max(1);
        let selected = app.history_modal_selected_index;

        let start = if total_items <= max_visible || selected < max_visible / 2 {
            0
        } else if selected + max_visible / 2 >= total_items {
            total_items.saturating_sub(max_visible)
        } else {
            selected.saturating_sub(max_visible / 2)
        };
        let end = (start + max_visible).min(total_items);

        if start > 0 {
            lines.push(Line::from(Span::styled(
                "  (↑ more versions above)",
                styles.muted(),
            )));
        }

        for (idx, item) in app
            .history_modal_items
            .iter()
            .enumerate()
            .take(end)
            .skip(start)
        {
            let is_selected = idx == selected;
            let cursor = if is_selected { "▸ " } else { "  " };
            let latest_tag = if idx == 0 { " (latest)" } else { "" };
            let time_str = format_relative_time(item.created_at);

            let value_repr = if app.history_modal_revealed {
                if let Some(val) = &item.value {
                    match std::str::from_utf8(val) {
                        Ok(text) => text.lines().next().unwrap_or("").to_string(),
                        Err(_) => "[binary data]".to_string(),
                    }
                } else {
                    "[unreadable]".to_string()
                }
            } else if let Some(val) = &item.value {
                format!("•••••••••••••••••••• ({}B)", val.len())
            } else {
                "[unreadable]".to_string()
            };

            let version = format!("v{}{latest_tag:<9}", item.version);
            let time = format!("{time_str:<10}");
            // Each version uses one row in the viewport calculation above.
            let value_width = usize::from(popup_width.saturating_sub(2)).saturating_sub(
                Span::raw(cursor).width()
                    + Span::raw(version.as_str()).width()
                    + Span::raw(time.as_str()).width()
                    + 1,
            );
            let ellipsis = "…";
            let ellipsis_width = usize::from(ellipsis.cell_width());
            let span = Span::raw(value_repr.as_str());
            let mut used = 0;
            let mut preview = String::new();
            let mut ellipsis_at = 0;
            for grapheme in span.styled_graphemes(Style::default()) {
                used += usize::from(grapheme.symbol.cell_width());
                if used > value_width {
                    preview.truncate(ellipsis_at);
                    if ellipsis_width <= value_width {
                        preview.push_str(ellipsis);
                    }
                    break;
                }
                preview.push_str(grapheme.symbol);
                if used + ellipsis_width <= value_width {
                    ellipsis_at = preview.len();
                }
            }

            let row_spans = vec![
                Span::styled(
                    cursor,
                    if is_selected {
                        styles.bold_accent()
                    } else {
                        styles.muted()
                    },
                ),
                Span::styled(
                    version,
                    if is_selected {
                        styles.bold_accent()
                    } else {
                        styles.text()
                    },
                ),
                Span::styled(time, styles.muted()),
                Span::styled(
                    format!(" {preview}"),
                    if is_selected {
                        styles.selected()
                    } else {
                        styles.text()
                    },
                ),
            ];
            lines.push(Line::from(row_spans));
        }

        if end < total_items {
            lines.push(Line::from(Span::styled(
                "  (↓ more versions below)",
                styles.muted(),
            )));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("  [r] ", styles.bold_accent()),
        Span::styled(
            if app.history_modal_revealed {
                "Conceal   "
            } else {
                "Reveal   "
            },
            styles.muted(),
        ),
        Span::styled("[c] ", styles.bold_accent()),
        Span::styled("Copy   ", styles.muted()),
        Span::styled("[Enter] ", styles.bold_accent()),
        Span::styled("Restore   ", styles.success()),
        Span::styled("[Esc] ", styles.bold_accent()),
        Span::styled("Close  ", styles.muted()),
        Span::styled("[PgUp/PgDn]", styles.bold_accent()),
    ]));

    let paragraph = Paragraph::new(lines)
        .block(block)
        .wrap(Wrap { trim: false });
    f.render_widget(paragraph, popup_area);
}

const CIPHER_GLYPHS: &[char] = &['%', '#', '*', '@', '&', '?', '0', '1', '$', '!'];

fn render_cipher_unscramble_line<'a>(
    line: &str,
    progress: f32,
    elapsed: Duration,
    styles: &'a TuiStyles,
) -> Line<'a> {
    let char_count = line.chars().count();
    if char_count == 0 {
        return Line::from(Span::raw("  "));
    }

    let mut spans = vec![Span::raw("  ")];
    let revealed_count = ((char_count as f32) * progress).floor() as usize;
    let tick = (elapsed.as_millis() / 25) as usize;

    for (idx, ch) in line.chars().enumerate() {
        if idx < revealed_count {
            spans.push(Span::styled(ch.to_string(), styles.text()));
        } else {
            let glyph_idx = (idx + tick + (ch as usize)) % CIPHER_GLYPHS.len();
            let cipher_char = CIPHER_GLYPHS[glyph_idx];
            spans.push(Span::styled(cipher_char.to_string(), styles.bold_accent()));
        }
    }

    Line::from(spans)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::App;
    use crate::config::Config;
    use crate::keychain::MemoryKeychain;
    use crate::session;
    use crate::store::Store;
    use crate::theme::Theme;
    use crate::tui::events::handle_key_event;
    use crate::vault::Vault;
    use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers};
    use ratatui::backend::TestBackend;
    use ratatui::style::Color;
    use ratatui::Terminal;
    use std::time::{Duration, Instant};

    fn unlocked() -> (Store, MemoryKeychain, Config) {
        let store = Store::open_in_memory().unwrap();
        let keychain = MemoryKeychain::default();
        session::init(&store, &keychain, b"pw", Duration::from_secs(3600)).unwrap();
        let master = session::current_master_key(&keychain).unwrap().unwrap();
        let keypair = session::account_keypair(&store, &master).unwrap();
        let project = Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        (store, keychain, config)
    }

    struct FooterView {
        text: String,
        mark: String,
        mark_fg: Color,
        message_fg: Color,
    }

    fn footer_view(app: &TuiApp) -> FooterView {
        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let y = buffer.area.height.saturating_sub(1);
        let mut text = String::new();
        let mut mark = String::new();
        let mut mark_fg = Color::Reset;
        let mut message_fg = Color::Reset;
        let mut seen_mark = false;
        for x in 0..buffer.area.width {
            let cell = &buffer[(x, y)];
            let symbol = cell.symbol();
            text.push_str(symbol);
            if symbol.trim().is_empty() {
                continue;
            }
            if !seen_mark {
                mark = symbol.to_string();
                mark_fg = cell.fg;
                seen_mark = true;
            } else if message_fg == Color::Reset {
                message_fg = cell.fg;
            }
        }
        FooterView {
            text,
            mark,
            mark_fg,
            message_fg,
        }
    }

    #[test]
    fn render_ui_with_version_and_unlocked_status() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "DATABASE_URL", b"postgres://localhost")
            .unwrap();

        let tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");

        // Verify "unlocked" appears in status
        assert!(content.contains("unlocked"));
        // Verify version badge appears in list
        assert!(content.contains("DATABASE_URL"));
        assert!(content.contains("v1"));
    }

    #[test]
    fn non_utf8_copy_does_not_render_a_success_mark() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "BINARY", &[0xff]).unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.copy_selected().unwrap();

        let notice = tui_app.active_status().expect("rejection is visible");
        assert_eq!(notice.kind, StatusKind::Failure);
        assert_eq!(
            notice.message,
            "Cannot copy: secret contains non-UTF-8 bytes"
        );

        let footer = footer_view(&tui_app);
        assert!(footer
            .text
            .contains("Cannot copy: secret contains non-UTF-8 bytes"));
        assert_eq!(footer.mark, "✗");
        assert_eq!(footer.mark_fg, tui_app.styles.error);
        assert_eq!(footer.message_fg, tui_app.styles.error);
        assert!(!footer.text.contains('✓'));
    }

    #[test]
    fn non_utf8_history_copy_does_not_render_a_success_mark() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "BINARY", &[0xff]).unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_history_modal().unwrap();
        tui_app.copy_history_selected().unwrap();

        let notice = tui_app.active_status().expect("rejection is visible");
        assert_eq!(notice.kind, StatusKind::Failure);
        assert_eq!(
            notice.message,
            "Cannot copy: version contains non-UTF-8 bytes"
        );

        let footer = footer_view(&tui_app);
        assert_eq!(footer.mark, "✗");
        assert_eq!(footer.mark_fg, tui_app.styles.error);
        assert_eq!(footer.message_fg, tui_app.styles.error);
        assert!(!footer.text.contains('✓'));
    }

    #[test]
    fn successful_copy_status_renders_a_success_mark() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.set_status(
            StatusKind::Success,
            "Copied `TOKEN` to clipboard (clears in 45s)".into(),
        );

        let footer = footer_view(&tui_app);
        assert_eq!(footer.mark, "✓");
        assert!(footer
            .text
            .contains("Copied `TOKEN` to clipboard (clears in 45s)"));
        assert_eq!(footer.mark_fg, tui_app.styles.success);
        assert_eq!(footer.message_fg, tui_app.styles.accent);
    }

    #[test]
    fn informational_status_is_distinct_from_success_and_failure() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.environments = vec!["dev".into()];
        tui_app.cycle_environment().unwrap();

        let notice = tui_app.active_status().expect("notice is visible");
        assert_eq!(notice.kind, StatusKind::Information);
        assert_eq!(notice.message, "Only one environment configured");

        let footer = footer_view(&tui_app);
        assert!(footer.text.contains("Only one environment configured"));
        assert_eq!(footer.mark, "•");
        assert_eq!(footer.mark_fg, tui_app.styles.warning);
        assert_eq!(footer.message_fg, tui_app.styles.warning);
        assert_ne!(footer.mark_fg, tui_app.styles.success);
        assert_ne!(footer.mark_fg, tui_app.styles.error);
        assert!(!footer.text.contains('✓'));
        assert!(!footer.text.contains('✗'));
    }

    #[test]
    fn expired_status_restores_the_shortcut_footer() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.set_status(StatusKind::Failure, "Clipboard copy failed: denied".into());

        let shown = footer_view(&tui_app);
        assert_eq!(shown.mark, "✗");
        assert!(shown.text.contains("Clipboard copy failed: denied"));
        assert!(!shown.text.contains('✓'));

        tui_app.status_message.as_mut().unwrap().recorded_at = Instant::now()
            .checked_sub(Duration::from_secs(4))
            .expect("clock can represent four seconds");
        let still_shown = footer_view(&tui_app);
        assert!(still_shown.text.contains("Clipboard copy failed: denied"));

        tui_app.status_message.as_mut().unwrap().recorded_at = Instant::now()
            .checked_sub(Duration::from_secs(5))
            .expect("clock can represent five seconds");
        let restored = footer_view(&tui_app);
        assert!(restored.text.contains("[?]"));
        assert!(restored.text.contains("Help"));
        assert!(!restored.text.contains("Clipboard copy failed"));
        assert!(!restored.text.contains('✓'));
        assert!(!restored.text.contains('✗'));
    }

    #[test]
    fn terminal_size_boundary_render_sweep() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "DATABASE_URL", b"postgres://localhost")
            .unwrap();
        app.set(&config, "API_KEY", b"super-secret-token").unwrap();

        let sizes: [(u16, u16); 10] = [
            (80, 24),
            (40, 12),
            (20, 10),
            (10, 6),
            (5, 4),
            (3, 3),
            (2, 2),
            (1, 1),
            (80, 1),
            (1, 24),
        ];

        for (width, height) in sizes {
            for modal_state in 0..7 {
                let mut tui_app = TuiApp::new(&app, &store, config.clone(), &theme).unwrap();
                match modal_state {
                    0 => {} // Normal view
                    1 => tui_app.show_help = true,
                    2 => tui_app.open_theme_modal(),
                    3 => tui_app.open_new_secret_modal(),
                    4 => tui_app.open_edit_secret_modal().unwrap(),
                    5 => tui_app.open_delete_modal(),
                    6 => tui_app.open_history_modal().unwrap(),
                    _ => {}
                }
                let backend = TestBackend::new(width, height);
                let mut terminal = Terminal::new(backend).unwrap();
                terminal.draw(|f| draw(f, &tui_app)).unwrap_or_else(|e| {
                    panic!(
                        "failed rendering at size {width}x{height} (modal_state={modal_state}): {e}"
                    );
                });
            }
        }
    }

    #[test]
    fn render_selected_secret_stays_visible_in_list_pane() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        for i in 0..30 {
            app.set(&config, &format!("KEY_{i:02}"), b"value").unwrap();
        }

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.move_selection_end();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();

        // At 80 columns the left pane is 42% wide. Inspect only that pane so the
        // selected name in the right-hand inspector cannot satisfy this check.
        let buffer = terminal.backend().buffer();
        let left_pane_width = 80 * 42 / 100;
        let mut left_pane = String::new();
        for y in 0..24 {
            for x in 0..left_pane_width {
                left_pane.push_str(buffer[(x, y)].symbol());
            }
            left_pane.push('\n');
        }

        assert!(
            left_pane.contains("KEY_29"),
            "selected secret must remain visible in the list pane"
        );
    }

    #[test]
    fn render_masked_and_revealed_inspector() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "SECRET_TOKEN", b"super-secret-cleartext")
            .unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        // Masked state
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");
        assert!(content.contains("••••••••••••••••••••"));
        assert!(content.contains("press `r` to reveal plaintext"));
        assert!(!content.contains("super-secret-cleartext"));

        // Revealed state (completed animation)
        tui_app.toggle_reveal().unwrap();
        tui_app.reveal_animation_start =
            Some(std::time::Instant::now() - Duration::from_millis(250));
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");
        assert!(content.contains("super-secret-cleartext"));
        assert!(content.contains("plaintext unmasked"));
    }

    #[test]
    fn render_cipher_unscramble_animation() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "SECRET_TOKEN", b"super-secret-cleartext")
            .unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        // Trigger reveal with animation starting now (0ms elapsed)
        tui_app.toggle_reveal().unwrap();
        tui_app.reveal_animation_start = Some(std::time::Instant::now());

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");

        // In mid-animation at 0ms, cipher glyphs appear and full cleartext has not fully resolved
        let has_cipher_glyph = CIPHER_GLYPHS.iter().any(|&g| content.contains(g));
        assert!(
            has_cipher_glyph,
            "mid-animation render must contain cipher glyphs"
        );
        assert!(!content.contains("super-secret-cleartext"));

        // Fast-forward animation past 150ms
        tui_app.reveal_animation_start =
            Some(std::time::Instant::now() - Duration::from_millis(200));
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");
        assert!(content.contains("super-secret-cleartext"));
    }

    #[test]
    fn render_theme_modal_and_swatches() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_theme_modal();

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");

        assert!(content.contains("Theme Switcher"));
        assert!(content.contains("nord"));
        assert!(content.contains("sordino"));
        assert!(content.contains("terminal"));
        assert!(content.contains("monochrome"));
        assert!(content.contains("tokyo-night"));
        assert!(content.contains("(current)"));
        assert!(content.contains("Apply"));
        assert!(content.contains("Cancel"));
    }

    fn screen_text(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                text.push_str(buffer[(x, y)].symbol());
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn page_keys_use_the_drawn_secret_list_height() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        for index in 0..21 {
            app.set(&config, &format!("MATCH_{index:02}"), b"val")
                .unwrap();
        }
        app.set(&config, "OTHER", b"val").unwrap();
        let mut tui = TuiApp::new(&app, &store, config, &theme).unwrap();

        let mut short = Terminal::new(TestBackend::new(80, 14)).unwrap();
        short.draw(|f| draw(f, &tui)).unwrap();
        let short_rows = usize::from(tui.secret_list_view.get().area.height);
        handle_key_event(&mut tui, key(KeyCode::PageDown)).unwrap();
        assert_eq!(tui.selected_filtered_index, short_rows);
        handle_key_event(&mut tui, key(KeyCode::PageUp)).unwrap();
        assert_eq!(tui.selected_filtered_index, 0);

        handle_key_event(&mut tui, key(KeyCode::Char('/'))).unwrap();
        tui.search_query = "MATCH".into();
        tui.apply_filter();
        let mut tall = Terminal::new(TestBackend::new(80, 22)).unwrap();
        tall.draw(|f| draw(f, &tui)).unwrap();
        let tall_rows = usize::from(tui.secret_list_view.get().area.height);
        assert!(tall_rows > short_rows);
        handle_key_event(&mut tui, key(KeyCode::PageDown)).unwrap();
        assert_eq!(tui.selected_filtered_index, tall_rows);
        assert_eq!(tui.search_query, "MATCH");
        for _ in 0..3 {
            handle_key_event(&mut tui, key(KeyCode::PageDown)).unwrap();
        }
        assert_eq!(tui.selected_secret().unwrap().name, "MATCH_20");
    }

    #[test]
    fn help_modal_scrolls_with_keyboard_in_short_terminal() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "KEY_00", b"a").unwrap();
        app.set(&config, "KEY_01", b"b").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.move_selection_down();
        assert_eq!(tui_app.selected_filtered_index, 1);

        let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let mut press = |tui_app: &mut TuiApp, code: KeyCode| {
            handle_key_event(tui_app, key(code)).unwrap();
            terminal.draw(|f| draw(f, tui_app)).unwrap();
            screen_text(&terminal)
        };

        let screen = press(&mut tui_app, KeyCode::Char('?'));
        assert!(tui_app.show_help);
        assert!(screen.contains("Move selection up"));
        assert!(!screen.contains("Reload local secrets"));
        assert!(!screen.contains("Press Esc or ? to close"));
        assert!(screen.contains("Keyboard Shortcuts (↓ more)"));

        let mut seen_reload = false;
        for _ in 0..40 {
            let screen = press(&mut tui_app, KeyCode::Down);
            seen_reload |= screen.contains("Reload local secrets");
        }
        assert!(seen_reload);
        let max_scroll = tui_app.help_max_scroll.get();
        assert!(max_scroll > 0);
        assert_eq!(tui_app.help_scroll, max_scroll);
        let screen = press(&mut tui_app, KeyCode::Down);
        assert_eq!(tui_app.help_scroll, max_scroll);
        assert!(screen.contains("Press Esc or ? to close"));
        assert!(!screen.contains("Move selection up"));
        assert!(screen.contains("Keyboard Shortcuts (↑ more)"));

        for _ in 0..40 {
            press(&mut tui_app, KeyCode::Up);
        }
        let screen = press(&mut tui_app, KeyCode::Up);
        assert_eq!(tui_app.help_scroll, 0);
        assert!(screen.contains("Move selection up"));
        assert!(screen.contains("Keyboard Shortcuts (↓ more)"));

        let screen = press(&mut tui_app, KeyCode::Down);
        assert_eq!(tui_app.help_scroll, 1);
        assert!(!screen.contains("Move selection up"));
        assert!(screen.contains("Move selection down"));
        let screen = press(&mut tui_app, KeyCode::Down);
        assert_eq!(tui_app.help_scroll, 2);
        assert!(!screen.contains("Move selection down"));
        assert!(screen.contains("Jump to top / bottom"));
        assert_eq!(tui_app.selected_filtered_index, 1);

        let screen = press(&mut tui_app, KeyCode::Esc);
        assert!(!tui_app.show_help);
        assert!(!screen.contains("Keyboard Shortcuts"));
        assert_eq!(tui_app.selected_filtered_index, 1);

        let screen = press(&mut tui_app, KeyCode::Char('?'));
        assert_eq!(tui_app.help_scroll, 0);
        assert!(screen.contains("Move selection up"));
    }

    #[test]
    fn help_modal_scrolls_with_mouse_wheel_in_short_terminal() {
        use crate::tui::events::handle_mouse_event;
        use crossterm::event::{MouseButton, MouseEvent, MouseEventKind};

        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "KEY_00", b"a").unwrap();
        app.set(&config, "KEY_01", b"b").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.move_selection_down();

        let mut terminal = Terminal::new(TestBackend::new(80, 16)).unwrap();
        let wheel_at = |kind: MouseEventKind| MouseEvent {
            kind,
            column: 40,
            row: 8,
            modifiers: KeyModifiers::NONE,
        };
        fn wheel(
            terminal: &mut Terminal<TestBackend>,
            tui_app: &mut TuiApp,
            event: MouseEvent,
        ) -> String {
            handle_mouse_event(tui_app, event).unwrap();
            terminal.draw(|f| draw(f, tui_app)).unwrap();
            screen_text(terminal)
        }

        handle_key_event(&mut tui_app, key(KeyCode::Char('?'))).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        assert!(screen_text(&terminal).contains("Move selection up"));

        let max_scroll = tui_app.help_max_scroll.get();
        assert!(max_scroll > 0);
        for _ in 0..40 {
            wheel(
                &mut terminal,
                &mut tui_app,
                wheel_at(MouseEventKind::ScrollDown),
            );
        }
        assert_eq!(
            tui_app.help_scroll, max_scroll,
            "help did not scroll down on wheel"
        );
        let screen = wheel(
            &mut terminal,
            &mut tui_app,
            wheel_at(MouseEventKind::ScrollDown),
        );
        assert!(screen.contains("Press Esc or ? to close"));
        assert!(!screen.contains("Move selection up"));
        assert!(screen.contains("Keyboard Shortcuts (↑ more)"));

        for _ in 0..40 {
            wheel(
                &mut terminal,
                &mut tui_app,
                wheel_at(MouseEventKind::ScrollUp),
            );
        }
        let screen = wheel(
            &mut terminal,
            &mut tui_app,
            wheel_at(MouseEventKind::ScrollUp),
        );
        assert_eq!(
            tui_app.help_scroll, 0,
            "help did not scroll back up on wheel"
        );
        assert!(screen.contains("Move selection up"));
        assert_eq!(tui_app.selected_filtered_index, 1);

        wheel(
            &mut terminal,
            &mut tui_app,
            wheel_at(MouseEventKind::ScrollDown),
        );
        assert_eq!(tui_app.selected_filtered_index, 1);
        assert!(tui_app.show_help);

        let click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 40,
            row: 8,
            modifiers: KeyModifiers::NONE,
        };
        handle_mouse_event(&mut tui_app, click).unwrap();
        assert!(!tui_app.show_help);
        assert_eq!(tui_app.selected_filtered_index, 1);

        handle_mouse_event(&mut tui_app, wheel_at(MouseEventKind::ScrollUp)).unwrap();
        assert_eq!(tui_app.selected_filtered_index, 0);
    }

    #[test]
    fn help_modal_does_not_scroll_when_list_fits() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "KEY_00", b"a").unwrap();
        app.set(&config, "KEY_01", b"b").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.show_help = true;

        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        assert_eq!(tui_app.help_max_scroll.get(), 0);

        handle_key_event(&mut tui_app, key(KeyCode::Down)).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let screen = screen_text(&terminal);
        assert_eq!(tui_app.help_scroll, 0);
        assert_eq!(tui_app.selected_filtered_index, 0);
        assert!(screen.contains("Move selection up"));
        assert!(screen.contains("Press Esc or ? to close"));
        assert!(!screen.contains("more)"));
    }

    #[test]
    fn help_modal_scroll_hint_fits_narrow_popup() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.show_help = true;

        let mut terminal = Terminal::new(TestBackend::new(28, 16)).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let screen = screen_text(&terminal);
        assert!(!screen.contains("Keyboard Shortcuts (↓ more)"));
        assert!(screen.contains("(↓ more)"));
    }

    #[test]
    fn render_help_modal_shortcuts() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.show_help = true;

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");

        assert!(content.contains("Keyboard Shortcuts"));
        assert!(content.contains("Toggle this help screen"));
        assert!(content.contains("Copy secret to clipboard"));
        assert!(content.contains("Open live theme switcher modal"));
        assert!(content.contains("Next environment"));
        assert!(content.contains("Previous environment"));
        assert!(content.contains("Shift+Tab"));
        assert!(content.contains("Reload local secrets"));
    }

    #[test]
    fn render_search_mode_and_filtering() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        app.set(&config, "DATABASE_URL", b"postgres://localhost")
            .unwrap();
        app.set(&config, "API_TOKEN", b"token").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.search_mode = true;
        tui_app.search_query = "DATA".into();
        tui_app.apply_filter();

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let buffer = terminal.backend().buffer();
        let content = format!("{buffer:?}");

        assert!(content.contains("Search (typing... Esc to clear)"));
        assert!(content.contains("DATABASE_URL"));
        assert!(!content.contains("API_TOKEN"));
    }

    #[test]
    fn render_theme_modal_scrolls_viewport_when_overflowing() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        // Construct 15 dummy themes to trigger overflow
        tui_app.available_themes = (0..15)
            .map(|i| {
                let mut t = Theme::nord();
                t.name = format!("custom-{i:02}");
                t
            })
            .collect();
        tui_app.show_theme_modal = true;

        // Terminal with limited height (height 12 -> max visible ~ 5)
        let backend = TestBackend::new(80, 12);
        let mut terminal = Terminal::new(backend).unwrap();

        // When selection is at 0, custom-00 is visible, scroll down indicator shown
        tui_app.selected_theme_index = 0;
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());
        assert!(content.contains("custom-00"));
        assert!(content.contains("↓ more"));
        assert!(content.contains("Apply"));

        // When selection jumps to end, custom-14 is visible, scroll up indicator shown
        tui_app.selected_theme_index = 14;
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());
        assert!(content.contains("custom-14"));
        assert!(content.contains("↑ more"));
        assert!(content.contains("Apply"));
    }

    #[test]
    fn render_secret_modal_new() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_new_secret_modal();
        tui_app.secret_modal_name = "STRIPE_KEY".into();
        tui_app.secret_modal_value = zeroize::Zeroizing::new("sk_test_123".into());

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());

        assert!(content.contains("New Secret"));
        assert!(content.contains("STRIPE_KEY"));
        assert!(content.contains("(masked)"));
        assert!(content.contains("Save"));
        assert!(content.contains("Cancel"));
        assert!(content.contains("Generate"));
    }

    #[test]
    fn render_secret_modal_edit() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        app.set(&config, "EXISTING_VAR", b"secret-pass").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_edit_secret_modal().unwrap();
        tui_app.secret_modal_masked = false;

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());

        assert!(content.contains("Edit Secret"));
        assert!(content.contains("EXISTING_VAR"));
        assert!(content.contains("(read-only)"));
        assert!(content.contains("secret-pass"));
        assert!(content.contains("(revealed)"));
    }

    #[test]
    fn render_secret_modal_long_revealed_value_keeps_cursor_and_actions_visible() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_new_secret_modal();
        tui_app.secret_modal_name = "LONG_VALUE".into();
        tui_app.secret_modal_field = crate::tui::app::SecretModalField::Value;
        tui_app.secret_modal_masked = false;
        tui_app.secret_modal_value = zeroize::Zeroizing::new("x".repeat(500));

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());

        assert!(
            content.contains("\u{258f}"),
            "active value cursor must remain visible"
        );
        assert!(content.contains("Save"), "Save hint must remain visible");
        assert!(
            content.contains("Cancel"),
            "Cancel hint must remain visible"
        );
    }

    #[test]
    fn search_field_keeps_the_edited_suffix_and_cursor_visible() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        let mut tui = TuiApp::new(&app, &store, config, &theme).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        // Read the drawn frame before the test backend reuses cells under wide glyphs.
        let render = |terminal: &mut Terminal<TestBackend>, tui: &TuiApp<'_>| {
            terminal
                .draw(|f| draw(f, tui))
                .unwrap()
                .buffer
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>()
        };

        handle_key_event(&mut tui, key(KeyCode::Char('/'))).unwrap();
        let query = "PRODUCTION_DATABASE_PRIMARY_REGION_東京";
        for ch in query.chars() {
            handle_key_event(&mut tui, key(KeyCode::Char(ch))).unwrap();
        }
        assert!(render(&mut terminal, &tui).contains("京 ▏"));

        handle_key_event(&mut tui, key(KeyCode::Char('2'))).unwrap();
        let screen = render(&mut terminal, &tui);
        assert!(screen.contains("京 2▏"), "{screen}");
        assert_eq!(tui.search_query, format!("{query}2"));

        handle_key_event(&mut tui, key(KeyCode::Backspace)).unwrap();
        assert!(render(&mut terminal, &tui).contains("京 ▏"));
        assert_eq!(tui.search_query, query);
    }

    #[test]
    fn secret_input_tail_is_unicode_width_bounded_and_keeps_the_end() {
        let text = "prefix-\u{79d8}\u{5bc6}\u{1f510}-suffix";
        let viewport = secret_input_tail(text, 10);
        assert!(Span::raw(viewport.as_str()).width() <= 10);
        assert!(viewport.starts_with("\u{2026}"));
        assert!(viewport.ends_with("suffix"));
    }

    #[test]
    fn render_secret_modal_long_masked_value_keeps_cursor_and_actions_visible() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_new_secret_modal();
        tui_app.secret_modal_name = "MASKED_VALUE".into();
        tui_app.secret_modal_field = crate::tui::app::SecretModalField::Value;
        tui_app.secret_modal_value = zeroize::Zeroizing::new("x".repeat(500));

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());

        assert!(content.contains("\u{258f}"));
        assert!(content.contains("(masked)"));
        assert!(content.contains("Save"));
        assert!(content.contains("Cancel"));
        // Each hint must sit on one row at 80 columns rather than wrap mid-hint.
        assert!(content.contains("[Ctrl+U] Clear"));
        assert!(content.contains("[Ctrl+R] Mask/Reveal"));
        assert!(!content.contains("xxxxxxxx"));
        assert_eq!(tui_app.secret_modal_value.len(), 500);
    }

    #[test]
    fn render_secret_modal_long_edit_value_keeps_cursor_and_actions_visible() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        let value = "e".repeat(500);
        app.set(&config, "LONG_EDIT_VALUE", value.as_bytes())
            .unwrap();
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_edit_secret_modal().unwrap();
        tui_app.secret_modal_masked = false;

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());

        assert!(content.contains("Edit Secret"));
        assert!(content.contains("\u{258f}"));
        assert!(content.contains("Save"));
        assert!(content.contains("Cancel"));
        assert!(content.contains("[Ctrl+U] Clear"));
        assert_eq!(tui_app.secret_modal_value.as_str(), value);
    }

    #[test]
    fn render_secret_modal_unicode_and_backspace_preserve_underlying_text() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_new_secret_modal();
        tui_app.secret_modal_name = "\u{79d8}\u{5bc6}\u{1f510}".repeat(40);
        tui_app.secret_modal_field = crate::tui::app::SecretModalField::Value;
        tui_app.secret_modal_masked = false;
        tui_app.secret_modal_value = zeroize::Zeroizing::new("\u{754c}\u{1f512}".repeat(80));
        let original_name = tui_app.secret_modal_name.clone();
        let original_value = tui_app.secret_modal_value.to_string();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());
        assert!(content.contains("\u{258f}"));
        assert!(content.contains("Save"));
        assert!(content.contains("Cancel"));
        assert_eq!(tui_app.secret_modal_name, original_name);
        assert_eq!(tui_app.secret_modal_value.as_str(), original_value);

        tui_app.secret_modal_backspace();
        assert_eq!(
            tui_app.secret_modal_value.chars().count(),
            original_value.chars().count() - 1
        );
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let after = format!("{:?}", terminal.backend().buffer());
        assert!(after.contains("\u{258f}"));
        assert!(after.contains("Save"));
    }

    #[test]
    fn render_secret_modal_long_inputs_resize_without_panicking() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_new_secret_modal();
        tui_app.secret_modal_name = "N".repeat(300);
        tui_app.secret_modal_value = zeroize::Zeroizing::new("v".repeat(500));
        tui_app.secret_modal_field = crate::tui::app::SecretModalField::Value;

        for (width, height) in [(80, 24), (50, 18), (40, 12), (20, 10), (10, 6), (5, 4)] {
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| draw(f, &tui_app)).unwrap_or_else(|e| {
                panic!("long-input secret modal failed at {width}x{height}: {e}");
            });
        }
    }

    fn buffer_lines(terminal: &Terminal<TestBackend>) -> Vec<String> {
        let buffer = terminal.backend().buffer();
        let area = buffer.area;
        (0..area.height)
            .map(|y| {
                (0..area.width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    #[test]
    fn render_history_modal_keeps_selection_and_actions_visible_while_scrolling() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        for i in 0..22 {
            app.set(&config, "HISTORY_KEY", format!("value-{i}").as_bytes())
                .unwrap();
        }

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_history_modal().unwrap();
        assert_eq!(tui_app.history_modal_items.len(), 22);

        for selected in [0, 5, 10, 15, 21] {
            tui_app.history_modal_selected_index = selected;
            let backend = TestBackend::new(80, 24);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| draw(f, &tui_app)).unwrap();
            let lines = buffer_lines(&terminal);

            let version = tui_app.history_modal_items[selected].version;
            let marker = format!("\u{25b8} v{version}");
            assert!(
                lines.iter().any(|line| line.contains(&marker)),
                "selected row `{marker}` must stay visible at index {selected}:\n{}",
                lines.join("\n")
            );
            assert!(
                lines
                    .iter()
                    .any(|l| l.contains("Restore") && l.contains("Close")),
                "action hints must stay visible at index {selected}:\n{}",
                lines.join("\n")
            );
        }
    }

    #[test]
    fn render_history_modal_short_history_and_small_terminals_do_not_panic() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        for i in 0..3 {
            app.set(&config, "SHORT_KEY", format!("value-{i}").as_bytes())
                .unwrap();
        }

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_history_modal().unwrap();

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let lines = buffer_lines(&terminal);
        assert!(lines.iter().any(|l| l.contains("Restore")));
        assert!(!lines.iter().any(|l| l.contains("more versions")));

        for (width, height) in [(50, 18), (40, 12), (20, 10), (10, 6), (5, 4)] {
            let backend = TestBackend::new(width, height);
            let mut terminal = Terminal::new(backend).unwrap();
            terminal.draw(|f| draw(f, &tui_app)).unwrap_or_else(|e| {
                panic!("history modal failed at {width}x{height}: {e}");
            });
        }
    }

    #[test]
    fn render_delete_modal() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        app.set(&config, "TO_REMOVE", b"val").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_delete_modal();

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());

        assert!(content.contains("Delete Secret"));
        assert!(content.contains("TO_REMOVE"));
        assert!(content.contains("This action cannot be undone."));
        assert!(content.contains("Delete Secret"));
        assert!(content.contains("Cancel"));
    }

    #[test]
    fn render_history_modal_masked_and_revealed() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        app.set(&config, "PAYMENT_KEY", b"v1-secret").unwrap();
        app.set(&config, "PAYMENT_KEY", b"v2-secret").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_history_modal().unwrap();

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        // Masked render
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());
        assert!(content.contains("Version History: PAYMENT_KEY"));
        assert!(content.contains("v2"));
        assert!(content.contains("(latest)"));
        assert!(content.contains("v1"));
        assert!(content.contains("••••••••••••••••••••"));
        assert!(!content.contains("v1-secret"));
        assert!(content.contains("Reveal"));
        assert!(content.contains("Restore"));

        // Revealed render
        tui_app.toggle_history_reveal();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let revealed_content = format!("{:?}", terminal.backend().buffer());
        assert!(revealed_content.contains("v2-secret"));
        assert!(revealed_content.contains("v1-secret"));
        assert!(revealed_content.contains("Conceal"));
    }

    #[test]
    fn revealed_long_history_value_leaves_selection_and_actions_visible() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::default();
        let app = App::new(&store, &keychain);
        let long_value = format!(
            "\ta{}{}",
            "\u{0301}".repeat(20_000),
            "wide 東京 ".repeat(150)
        );
        app.set(&config, "DEMO", b"first").unwrap();
        app.set(&config, "DEMO", long_value.as_bytes()).unwrap();
        let mut tui = TuiApp::new(&app, &store, config, &theme).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();

        for code in [KeyCode::Char('h'), KeyCode::Down, KeyCode::Char('r')] {
            handle_key_event(&mut tui, key(code)).unwrap();
        }
        terminal.draw(|f| draw(f, &tui)).unwrap();
        let screen = screen_text(&terminal);
        assert!(screen.contains("▸ v1"));
        assert!(screen.contains("[Enter] Restore"));
        assert!(screen.contains("[Esc] Close"));
        assert!(screen.contains('…'));
        assert_eq!(
            tui.history_modal_items[0].value.as_deref(),
            Some(long_value.as_bytes())
        );
    }

    #[test]
    fn revealed_history_uses_the_renderers_cell_widths() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        let mut tui = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui.show_history_modal = true;
        tui.history_modal_revealed = true;
        tui.history_modal_secret_name = "HISTORY".into();

        for value in ["لا".repeat(44), "ｶﾞ".repeat(100)] {
            tui.history_modal_items = (1..=11)
                .rev()
                .map(|version| crate::commands::SecretHistoryItem {
                    version,
                    created_at: 0,
                    value: Some(value.as_bytes().to_vec()),
                })
                .collect();
            tui.history_modal_selected_index = 10;
            let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
            terminal.draw(|frame| draw(frame, &tui)).unwrap();
            let lines = buffer_lines(&terminal);
            assert!(lines
                .iter()
                .any(|line| line.contains("▸ v1 ") && line.contains('…')));
            assert!(lines
                .iter()
                .any(|line| line.contains("[Enter] Restore") && line.contains("[Esc] Close")));
        }
    }

    #[test]
    fn render_history_modal_handles_unreadable_binary_and_readable_values() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.show_history_modal = true;
        tui_app.history_modal_secret_name = "DUMMY_KEY".into();
        tui_app.history_modal_items = vec![
            crate::commands::SecretHistoryItem {
                version: 3,
                created_at: 0,
                value: None,
            },
            crate::commands::SecretHistoryItem {
                version: 2,
                created_at: 0,
                value: Some(vec![0xff]),
            },
            crate::commands::SecretHistoryItem {
                version: 1,
                created_at: 0,
                value: Some(b"readable-dummy".to_vec()),
            },
        ];

        let backend = TestBackend::new(100, 30);
        let mut terminal = Terminal::new(backend).unwrap();

        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let masked = buffer_lines(&terminal).join("\n");
        assert!(masked.contains("[unreadable]"));
        assert!(masked.contains("(1B)"));
        assert!(masked.contains("(14B)"));
        assert!(!masked.contains("[binary data]"));
        assert!(!masked.contains("readable-dummy"));

        tui_app.toggle_history_reveal();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let revealed = buffer_lines(&terminal).join("\n");
        assert!(revealed.contains("[unreadable]"));
        assert!(revealed.contains("[binary data]"));
        assert!(revealed.contains("readable-dummy"));
    }

    #[test]
    fn render_history_modal_scrolling() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        for i in 1..=15 {
            app.set(&config, "MANY_VERSIONS", format!("val-{i}").as_bytes())
                .unwrap();
        }

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_history_modal().unwrap();
        assert_eq!(tui_app.history_modal_items.len(), 15);

        // Terminal with constrained height (height 14)
        let backend = TestBackend::new(90, 14);
        let mut terminal = Terminal::new(backend).unwrap();

        // Selected at top: v15 visible, scroll down indicator shown
        tui_app.history_modal_selected_index = 0;
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let content = format!("{:?}", terminal.backend().buffer());
        assert!(content.contains("v15"));
        assert!(content.contains("more versions below"));

        // Jump to end: v1 visible, scroll up indicator shown
        tui_app.history_modal_end();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let end_content = format!("{:?}", terminal.backend().buffer());
        assert!(end_content.contains("v1"));
        assert!(end_content.contains("more versions above"));
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    #[test]
    fn render_history_modal_page_down_keeps_selected_version_visible() {
        let (store, keychain, config) = unlocked();
        let theme = Theme::nord();
        let app = App::new(&store, &keychain);
        for i in 0..22 {
            app.set(&config, "HISTORY_KEY", format!("value-{i}").as_bytes())
                .unwrap();
        }

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_history_modal().unwrap();
        assert_eq!(tui_app.history_modal_items.len(), 22);
        assert_eq!(tui_app.history_modal_selected_index, 0);

        handle_key_event(&mut tui_app, key(KeyCode::PageDown)).unwrap();
        assert_eq!(tui_app.history_modal_selected_index, 10);

        let backend = TestBackend::new(80, 24);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|f| draw(f, &tui_app)).unwrap();
        let lines = buffer_lines(&terminal);

        let version = tui_app.history_modal_items[10].version;
        let marker = format!("\u{25b8} v{version}");
        assert!(
            lines.iter().any(|line| line.contains(&marker)),
            "paged selection `{marker}` must stay visible:\n{}",
            lines.join("\n")
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("PgUp") && line.contains("PgDn")),
            "page shortcuts must be listed in the history dialogue hint:\n{}",
            lines.join("\n")
        );
        assert!(
            lines
                .iter()
                .any(|line| line.contains("Restore") && line.contains("Close")),
            "action hints must stay visible after paging:\n{}",
            lines.join("\n")
        );
    }
}
