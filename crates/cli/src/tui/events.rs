//! Keyboard and mouse event handlers for the interactive Sotto dashboard.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};

use crate::error::Result;
use crate::tui::app::TuiApp;

/// Handle incoming keyboard events.
pub fn handle_key_event(app: &mut TuiApp, key: KeyEvent) -> Result<()> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        app.running = false;
        return Ok(());
    }

    if app.show_help {
        match key.code {
            KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
                app.close_help();
            }
            KeyCode::Up => {
                app.help_scroll_up();
            }
            KeyCode::Down => {
                app.help_scroll_down();
            }
            _ => {}
        }
        return Ok(());
    }

    if app.show_theme_modal {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.revert_theme();
            }
            KeyCode::Enter => {
                app.commit_theme()?;
            }
            KeyCode::Up | KeyCode::Char('k') => {
                app.previous_theme();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.next_theme();
            }
            KeyCode::Home => {
                app.theme_home();
            }
            KeyCode::End => {
                app.theme_end();
            }
            KeyCode::PageUp => {
                app.theme_page_up();
            }
            KeyCode::PageDown => {
                app.theme_page_down();
            }
            _ => {}
        }
        return Ok(());
    }

    if app.show_delete_modal {
        match key.code {
            KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Char('q') => {
                app.close_delete_modal();
            }
            KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
                app.commit_delete_modal()?;
            }
            _ => {}
        }
        return Ok(());
    }

    if app.show_history_modal {
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                app.close_history_modal();
            }
            KeyCode::Up | KeyCode::Char('k') => {
                app.history_modal_up();
            }
            KeyCode::Down | KeyCode::Char('j') => {
                app.history_modal_down();
            }
            KeyCode::Home | KeyCode::Char('g') => {
                app.history_modal_home();
            }
            KeyCode::End | KeyCode::Char('G') => {
                app.history_modal_end();
            }
            KeyCode::PageUp => {
                app.history_modal_page_up(10);
            }
            KeyCode::PageDown => {
                app.history_modal_page_down(10);
            }
            KeyCode::Char('r') | KeyCode::Char(' ') => {
                app.toggle_history_reveal();
            }
            KeyCode::Char('c') => {
                app.copy_history_selected()?;
            }
            KeyCode::Enter | KeyCode::Char('b') => {
                app.rollback_history_selected()?;
            }
            _ => {}
        }
        return Ok(());
    }

    if app.show_secret_modal {
        match (key.modifiers, key.code) {
            (KeyModifiers::CONTROL, KeyCode::Char('g')) => {
                app.generate_secret_modal_value();
            }
            (KeyModifiers::CONTROL, KeyCode::Char('r')) => {
                app.toggle_secret_modal_mask();
            }
            (KeyModifiers::CONTROL, KeyCode::Char('u')) => {
                app.secret_modal_clear_field();
            }
            (_, KeyCode::Esc) => {
                app.close_secret_modal();
            }
            (_, KeyCode::Enter) => {
                app.commit_secret_modal()?;
            }
            (_, KeyCode::Tab) | (_, KeyCode::Down) => {
                app.secret_modal_next_field();
            }
            (_, KeyCode::BackTab) | (_, KeyCode::Up) => {
                app.secret_modal_prev_field();
            }
            (_, KeyCode::Backspace) => {
                app.secret_modal_backspace();
            }
            (_, KeyCode::Char(c)) => {
                app.secret_modal_insert_char(c);
            }
            _ => {}
        }
        return Ok(());
    }

    if app.search_mode {
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('u') {
            app.search_query.clear();
            app.apply_filter();
            return Ok(());
        }

        match key.code {
            KeyCode::Esc => {
                app.search_query.clear();
                app.search_mode = false;
                app.apply_filter();
            }
            KeyCode::Enter => {
                app.search_mode = false;
            }
            KeyCode::Backspace => {
                app.search_query.pop();
                app.apply_filter();
            }
            KeyCode::Char(c) => {
                app.search_query.push(c);
                app.apply_filter();
            }
            KeyCode::Down | KeyCode::Up => {
                app.search_mode = false;
                if key.code == KeyCode::Down {
                    app.move_selection_down();
                } else {
                    app.move_selection_up();
                }
            }
            KeyCode::PageDown | KeyCode::PageUp => {
                app.search_mode = false;
                if key.code == KeyCode::PageDown {
                    app.page_down(app.secret_list_page_size());
                } else {
                    app.page_up(app.secret_list_page_size());
                }
            }
            KeyCode::Home | KeyCode::End => {
                app.search_mode = false;
                if key.code == KeyCode::Home {
                    app.move_selection_home();
                } else {
                    app.move_selection_end();
                }
            }
            _ => {}
        }
        return Ok(());
    }

    match key.code {
        KeyCode::Char('q') => {
            app.running = false;
        }
        KeyCode::Char('?') => {
            app.toggle_help();
        }
        KeyCode::Char('/') => {
            app.search_mode = true;
        }
        KeyCode::Tab => {
            app.cycle_environment()?;
        }
        KeyCode::BackTab => {
            app.cycle_environment_back()?;
        }
        KeyCode::Up | KeyCode::Char('k') => {
            app.move_selection_up();
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.move_selection_down();
        }
        KeyCode::Home => {
            app.move_selection_home();
        }
        KeyCode::End => {
            app.move_selection_end();
        }
        KeyCode::PageUp => {
            app.page_up(app.secret_list_page_size());
        }
        KeyCode::PageDown => {
            app.page_down(app.secret_list_page_size());
        }
        KeyCode::Char('n') => {
            app.open_new_secret_modal();
        }
        KeyCode::Char('e') => {
            app.open_edit_secret_modal()?;
        }
        KeyCode::Char('d') => {
            app.open_delete_modal();
        }
        KeyCode::Char('h') => {
            app.open_history_modal()?;
        }
        KeyCode::Char('c') => {
            app.copy_selected()?;
        }
        KeyCode::Char('r') => {
            app.toggle_reveal()?;
        }
        KeyCode::Char('R') => {
            app.reload_local_secrets();
        }
        KeyCode::Char('t') => {
            app.open_theme_modal();
        }
        KeyCode::Esc => {
            if !app.search_query.is_empty() {
                app.search_query.clear();
                app.apply_filter();
            } else {
                app.running = false;
            }
        }
        _ => {}
    }

    Ok(())
}

/// Handle incoming mouse events (scroll and click selection).
pub fn handle_mouse_event(app: &mut TuiApp, mouse: MouseEvent) -> Result<()> {
    if app.show_theme_modal {
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                app.next_theme();
            }
            MouseEventKind::ScrollUp => {
                app.previous_theme();
            }
            MouseEventKind::Down(MouseButton::Left) => {
                app.select_theme_at(mouse.column, mouse.row);
            }
            _ => {}
        }
        return Ok(());
    }

    if app.show_history_modal {
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                app.history_modal_down();
            }
            MouseEventKind::ScrollUp => {
                app.history_modal_up();
            }
            _ => {}
        }
        return Ok(());
    }

    if app.show_help || app.show_secret_modal || app.show_delete_modal || app.show_history_modal {
        if let MouseEventKind::Down(MouseButton::Left) = mouse.kind {
            if app.show_help {
                app.close_help();
            }
        }
        return Ok(());
    }

    match mouse.kind {
        MouseEventKind::ScrollDown => {
            app.move_selection_down();
        }
        MouseEventKind::ScrollUp => {
            app.move_selection_up();
        }
        MouseEventKind::Down(MouseButton::Left) => {
            app.select_secret_at(mouse.column, mouse.row);
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::app::{SecretModalField, SecretModalMode};
    use crossterm::event::KeyEventState;

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: crossterm::event::KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn with_search_app(check: impl FnOnce(&mut TuiApp<'_>)) {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "search-test").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "search-test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        for name in ["API_KEY", "DATABASE_URL", "DATA_DIR"] {
            // Non-UTF-8 dummy values reject an accidental copy before reaching the host clipboard.
            app.set(&config, name, &[0xff]).unwrap();
        }
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        check(&mut tui_app);
    }

    fn search_for(app: &mut TuiApp, query: &str) {
        handle_key_event(app, key(KeyCode::Char('/'))).unwrap();
        assert!(app.search_mode);
        type_chars(app, query);
    }

    fn type_chars(app: &mut TuiApp, text: &str) {
        for character in text.chars() {
            handle_key_event(app, key(KeyCode::Char(character))).unwrap();
        }
    }

    fn with_unlocked_dashboard(
        seed: &[(&str, &[u8])],
        check: impl FnOnce(&crate::commands::App<'_>, &mut TuiApp<'_>),
    ) {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        for (name, value) in seed {
            app.set(&config, name, value).unwrap();
        }
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        check(&app, &mut tui_app);
    }

    fn filtered_names<'a>(app: &'a TuiApp) -> Vec<&'a str> {
        app.filtered_indices
            .iter()
            .map(|&index| app.secrets[index].name.as_str())
            .collect()
    }

    #[test]
    fn search_keys_filter_and_backspace_through_no_match() {
        with_search_app(|app| {
            search_for(app, "aPi");
            assert_eq!(app.search_query, "aPi");
            assert_eq!(filtered_names(app), ["API_KEY"]);
            assert_eq!(app.selected_secret().unwrap().name, "API_KEY");

            handle_key_event(app, key(KeyCode::Char('x'))).unwrap();
            assert_eq!(app.search_query, "aPix");
            assert!(filtered_names(app).is_empty());
            assert!(app.selected_secret().is_none());

            handle_key_event(app, key(KeyCode::Backspace)).unwrap();
            assert_eq!(app.search_query, "aPi");
            assert_eq!(filtered_names(app), ["API_KEY"]);
            assert_eq!(app.selected_secret().unwrap().name, "API_KEY");
            assert!(app.search_mode);
        });
    }

    #[test]
    fn search_enter_keeps_filter_then_escape_clears_without_quitting() {
        with_search_app(|app| {
            search_for(app, "api");
            handle_key_event(app, key(KeyCode::Enter)).unwrap();
            assert!(!app.search_mode);
            assert_eq!(app.search_query, "api");
            assert_eq!(filtered_names(app), ["API_KEY"]);

            handle_key_event(app, key(KeyCode::Esc)).unwrap();
            assert!(app.running);
            assert!(!app.search_mode);
            assert_eq!(app.search_query, "");
            assert_eq!(filtered_names(app), ["API_KEY", "DATABASE_URL", "DATA_DIR"]);
        });
    }

    #[test]
    fn search_escape_clears_query_and_restores_list() {
        with_search_app(|app| {
            search_for(app, "api");
            handle_key_event(app, key(KeyCode::Esc)).unwrap();
            assert!(app.running);
            assert!(!app.search_mode);
            assert_eq!(app.search_query, "");
            assert_eq!(filtered_names(app), ["API_KEY", "DATABASE_URL", "DATA_DIR"]);
            assert!(app.selected_secret().is_some());
        });
    }
    #[test]
    fn ctrl_u_clears_search_and_keeps_search_mode() {
        with_search_app(|app| {
            search_for(app, "api");

            assert_eq!(app.search_query, "api");
            assert_eq!(filtered_names(app), vec!["API_KEY"]);

            handle_key_event(
                app,
                KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
            )
            .unwrap();

            assert_eq!(app.search_query, "");
            assert!(app.search_mode);
            assert_eq!(
                filtered_names(app),
                vec!["API_KEY", "DATABASE_URL", "DATA_DIR"]
            );

            handle_key_event(app, key(KeyCode::Char('d'))).unwrap();

            assert_eq!(app.search_query, "d");
            assert!(app.search_mode);
            assert_eq!(filtered_names(app), vec!["DATABASE_URL", "DATA_DIR"]);
        });
    }
    #[test]
    fn ctrl_u_restores_list_after_no_match_search() {
        with_search_app(|app| {
            search_for(app, "does-not-exist");

            assert!(filtered_names(app).is_empty());

            handle_key_event(
                app,
                KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
            )
            .unwrap();

            assert_eq!(app.search_query, "");
            assert!(app.search_mode);
            assert_eq!(
                filtered_names(app),
                vec!["API_KEY", "DATABASE_URL", "DATA_DIR"]
            );
        });
    }
    #[test]
    fn ctrl_u_with_empty_query_keeps_search_mode() {
        with_search_app(|app| {
            search_for(app, "");

            assert_eq!(app.search_query, "");
            assert!(app.search_mode);

            handle_key_event(
                app,
                KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
            )
            .unwrap();

            assert_eq!(app.search_query, "");
            assert!(app.search_mode);
            assert_eq!(
                filtered_names(app),
                vec!["API_KEY", "DATABASE_URL", "DATA_DIR"]
            );
        });
    }
    #[test]
    fn search_shortcuts_are_query_text() {
        for character in ['q', 'c', 'r', 't', 'u', '?'] {
            with_search_app(|app| {
                search_for(app, &character.to_string());
                assert_eq!(app.search_query, character.to_string());
                assert!(app.search_mode);
                assert!(app.running);
                assert!(!app.revealed);
                assert!(app.decrypted_cache.is_none());
                assert!(!app.show_help);
                assert!(!app.show_theme_modal);
                assert!(app.status_message.is_none());
            });
        }
    }

    #[test]
    fn search_navigation_keeps_filter_and_selects_a_result() {
        with_search_app(|app| {
            search_for(app, "data");
            assert_eq!(filtered_names(app), ["DATABASE_URL", "DATA_DIR"]);
            assert_eq!(app.selected_secret().unwrap().name, "DATABASE_URL");

            handle_key_event(app, key(KeyCode::Down)).unwrap();
            assert!(!app.search_mode);
            assert_eq!(app.search_query, "data");
            assert_eq!(filtered_names(app), ["DATABASE_URL", "DATA_DIR"]);
            assert_eq!(app.selected_secret().unwrap().name, "DATA_DIR");
            assert!(app.running);
        });
    }

    #[test]
    fn ctrl_c_quits_in_all_modes() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);

        let ctrl_c = KeyEvent {
            code: KeyCode::Char('c'),
            modifiers: KeyModifiers::CONTROL,
            kind: crossterm::event::KeyEventKind::Press,
            state: KeyEventState::NONE,
        };

        // Normal mode
        let mut tui_app = TuiApp::new(&app, &store, config.clone(), &theme).unwrap();
        assert!(tui_app.running);
        handle_key_event(&mut tui_app, ctrl_c).unwrap();
        assert!(!tui_app.running);

        // Help modal mode
        let mut tui_app = TuiApp::new(&app, &store, config.clone(), &theme).unwrap();
        tui_app.show_help = true;
        handle_key_event(&mut tui_app, ctrl_c).unwrap();
        assert!(!tui_app.running);

        // Theme modal mode
        let mut tui_app = TuiApp::new(&app, &store, config.clone(), &theme).unwrap();
        tui_app.show_theme_modal = true;
        handle_key_event(&mut tui_app, ctrl_c).unwrap();
        assert!(!tui_app.running);

        // Search mode
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.search_mode = true;
        handle_key_event(&mut tui_app, ctrl_c).unwrap();
        assert!(!tui_app.running);
    }

    #[test]
    fn navigation_key_events() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        for i in 0..15 {
            app.set(&config, &format!("KEY_{i:02}"), b"val").unwrap();
        }

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        assert_eq!(tui_app.selected_filtered_index, 0);

        // End key
        handle_key_event(&mut tui_app, key(KeyCode::End)).unwrap();
        assert_eq!(tui_app.selected_filtered_index, 14);

        // Home key
        handle_key_event(&mut tui_app, key(KeyCode::Home)).unwrap();
        assert_eq!(tui_app.selected_filtered_index, 0);
    }

    #[test]
    fn theme_modal_key_events() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        assert!(!tui_app.show_theme_modal);

        // Open modal via 't'
        handle_key_event(&mut tui_app, key(KeyCode::Char('t'))).unwrap();
        assert!(tui_app.show_theme_modal);
        assert_eq!(tui_app.selected_theme_index, 0);

        // Navigate down
        handle_key_event(&mut tui_app, key(KeyCode::Char('j'))).unwrap();
        assert_eq!(tui_app.selected_theme_index, 1);

        // Navigate up
        handle_key_event(&mut tui_app, key(KeyCode::Char('k'))).unwrap();
        assert_eq!(tui_app.selected_theme_index, 0);

        // End key
        handle_key_event(&mut tui_app, key(KeyCode::End)).unwrap();
        assert_eq!(
            tui_app.selected_theme_index,
            tui_app.available_themes.len() - 1
        );

        // Home key
        handle_key_event(&mut tui_app, key(KeyCode::Home)).unwrap();
        assert_eq!(tui_app.selected_theme_index, 0);

        // Esc reverts and closes
        handle_key_event(&mut tui_app, key(KeyCode::Esc)).unwrap();
        assert!(!tui_app.show_theme_modal);

        // Re-open and commit via Enter with isolated config path
        let temp_dir = tempfile::tempdir().unwrap();
        tui_app.config_path = Some(temp_dir.path().join("config.toml"));
        handle_key_event(&mut tui_app, key(KeyCode::Char('t'))).unwrap();
        assert!(tui_app.show_theme_modal);
        handle_key_event(&mut tui_app, key(KeyCode::Enter)).unwrap();
        assert!(!tui_app.show_theme_modal);
    }

    #[test]
    fn help_modal_mouse_events_do_not_move_underlying_selection() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        app.set(&config, "KEY_00", b"a").unwrap();
        app.set(&config, "KEY_01", b"b").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        let scroll_down = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 40,
            row: 12,
            modifiers: KeyModifiers::NONE,
        };
        let scroll_up = MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 40,
            row: 12,
            modifiers: KeyModifiers::NONE,
        };
        let left_click = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: 40,
            row: 12,
            modifiers: KeyModifiers::NONE,
        };

        tui_app.show_help = true;
        handle_mouse_event(&mut tui_app, scroll_down).unwrap();
        handle_mouse_event(&mut tui_app, scroll_up).unwrap();
        assert_eq!(tui_app.selected_filtered_index, 0);
        assert!(tui_app.show_help);

        handle_mouse_event(&mut tui_app, left_click).unwrap();
        assert!(!tui_app.show_help);
        assert_eq!(tui_app.selected_filtered_index, 0);

        handle_mouse_event(&mut tui_app, scroll_down).unwrap();
        assert_eq!(tui_app.selected_filtered_index, 1);
    }

    fn left_click_at(column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    /// Run `check` against a dashboard holding `KEY_00..KEY_{count}` after one 80x24 draw, which is
    /// what tells the mouse handler where the secret list is.
    fn with_drawn_app(count: usize, check: impl FnOnce(&mut TuiApp<'_>, &mut dyn FnMut(&TuiApp))) {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "click-test").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "click-test".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        for i in 0..count {
            app.set(&config, &format!("KEY_{i:02}"), b"value").unwrap();
        }
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        let mut redraw = move |app: &TuiApp| {
            terminal.draw(|f| crate::tui::ui::draw(f, app)).unwrap();
        };
        redraw(&tui_app);
        check(&mut tui_app, &mut redraw);
    }

    #[test]
    fn left_click_selects_the_clicked_secret_row() {
        with_drawn_app(5, |app, _| {
            let view = app.secret_list_view.get();
            handle_mouse_event(app, left_click_at(view.area.x + 2, view.area.y + 2)).unwrap();

            assert_eq!(app.selected_filtered_index, 2);
            assert_eq!(app.selected_secret().unwrap().name, "KEY_02");
        });
    }

    #[test]
    fn left_click_accounts_for_list_scrolling() {
        with_drawn_app(30, |app, redraw| {
            app.move_selection_end();
            redraw(app);
            let view = app.secret_list_view.get();
            assert!(view.offset > 0, "the list should have scrolled");

            handle_mouse_event(app, left_click_at(view.area.x, view.area.y)).unwrap();
            assert_eq!(app.selected_filtered_index, view.offset);
            assert_eq!(
                app.selected_secret().unwrap().name,
                format!("KEY_{:02}", view.offset)
            );

            let last_visible = view.area.y + view.area.height - 1;
            handle_mouse_event(app, left_click_at(view.area.x, last_visible)).unwrap();
            assert_eq!(
                app.selected_filtered_index,
                view.offset + usize::from(view.area.height) - 1
            );
        });
    }

    #[test]
    fn left_click_outside_the_secret_rows_changes_nothing() {
        with_drawn_app(3, |app, _| {
            let view = app.secret_list_view.get();
            app.selected_filtered_index = 1;
            let (x, y, w, h) = (view.area.x, view.area.y, view.area.width, view.area.height);

            for (column, row) in [
                (x, y + 3),     // empty space below the last secret
                (x, y + h - 1), // bottom of the pane, still empty
                (x, y - 1),     // the list's top border
                (x - 1, y),     // the list's left border
                (x + w, y),     // the list's right border
                (x, y - 4),     // the search bar
                (x + w + 5, y), // the inspector pane
                (0, 0),         // the header
                (0, 23),        // the footer
            ] {
                handle_mouse_event(app, left_click_at(column, row)).unwrap();
                assert_eq!(app.selected_filtered_index, 1, "click at ({column}, {row})");
            }
        });
    }

    #[test]
    fn left_click_selects_without_revealing_the_secret() {
        with_drawn_app(3, |app, _| {
            let view = app.secret_list_view.get();
            app.revealed = true;

            handle_mouse_event(app, left_click_at(view.area.x, view.area.y + 1)).unwrap();

            assert_eq!(app.selected_filtered_index, 1);
            assert!(
                !app.revealed,
                "moving to another secret hides the revealed value"
            );
            assert!(app.decrypted_cache.is_none());
        });
    }

    #[test]
    fn left_click_is_ignored_while_a_modal_is_open() {
        with_drawn_app(3, |app, _| {
            let view = app.secret_list_view.get();
            app.show_delete_modal = true;

            handle_mouse_event(app, left_click_at(view.area.x, view.area.y + 2)).unwrap();

            assert_eq!(app.selected_filtered_index, 0);
        });
    }

    #[test]
    fn theme_modal_mouse_scroll_events() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        tui_app.open_theme_modal();
        assert_eq!(tui_app.selected_theme_index, 0);

        let scroll_down = MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        };
        let scroll_up = MouseEvent {
            kind: MouseEventKind::ScrollUp,
            column: 10,
            row: 10,
            modifiers: KeyModifiers::NONE,
        };

        handle_mouse_event(&mut tui_app, scroll_down).unwrap();
        assert_eq!(tui_app.selected_theme_index, 1);

        handle_mouse_event(&mut tui_app, scroll_up).unwrap();
        assert_eq!(tui_app.selected_theme_index, 0);
    }

    #[test]
    fn secret_modal_key_events() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();

        // 'n' opens new secret modal
        handle_key_event(&mut tui_app, key(KeyCode::Char('n'))).unwrap();
        assert!(tui_app.show_secret_modal);

        // Type secret name "TOKEN"
        for c in "TOKEN".chars() {
            handle_key_event(&mut tui_app, key(KeyCode::Char(c))).unwrap();
        }
        assert_eq!(tui_app.secret_modal_name, "TOKEN");

        // Tab to value field
        handle_key_event(&mut tui_app, key(KeyCode::Tab)).unwrap();
        assert_eq!(
            tui_app.secret_modal_field,
            crate::tui::app::SecretModalField::Value
        );

        // Generate value via Ctrl+G
        handle_key_event(
            &mut tui_app,
            KeyEvent::new(KeyCode::Char('g'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert_eq!(tui_app.secret_modal_value.len(), 32);

        // Toggle mask via Ctrl+R
        assert!(tui_app.secret_modal_masked);
        handle_key_event(
            &mut tui_app,
            KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
        )
        .unwrap();
        assert!(!tui_app.secret_modal_masked);

        // Enter commits
        let created_value = tui_app.secret_modal_value.as_bytes().to_vec();
        handle_key_event(&mut tui_app, key(KeyCode::Enter)).unwrap();
        assert!(!tui_app.show_secret_modal);
        assert_eq!(tui_app.secrets.len(), 1);
        assert_eq!(tui_app.secrets[0].name, "TOKEN");
        assert_eq!(tui_app.secrets[0].version, 1);
        assert_eq!(app.get(&tui_app.config, "TOKEN").unwrap(), created_value);
        assert_eq!(
            app.secret_history(&tui_app.config, "TOKEN").unwrap().len(),
            1
        );

        // 'e' opens edit modal on selected secret
        handle_key_event(&mut tui_app, key(KeyCode::Char('e'))).unwrap();
        assert!(tui_app.show_secret_modal);
        assert_eq!(
            tui_app.secret_modal_mode,
            crate::tui::app::SecretModalMode::Edit
        );
        assert_eq!(tui_app.secret_modal_name, "TOKEN");

        // Esc cancels an unchanged edit dialogue
        handle_key_event(&mut tui_app, key(KeyCode::Esc)).unwrap();
        assert!(!tui_app.show_secret_modal);

        // Editing the value and pressing Enter still saves and adds a version.
        handle_key_event(&mut tui_app, key(KeyCode::Char('e'))).unwrap();
        handle_key_event(&mut tui_app, key(KeyCode::Char('x'))).unwrap();
        let updated_value = tui_app.secret_modal_value.as_bytes().to_vec();
        handle_key_event(&mut tui_app, key(KeyCode::Enter)).unwrap();
        assert!(!tui_app.show_secret_modal);
        assert_eq!(app.get(&tui_app.config, "TOKEN").unwrap(), updated_value);
        assert_eq!(tui_app.secrets[0].version, 2);
        assert_eq!(
            app.secret_history(&tui_app.config, "TOKEN").unwrap().len(),
            2
        );
    }

    #[test]
    fn cancelling_new_secret_draft_leaves_vault_unchanged() {
        with_unlocked_dashboard(&[("KEEP_ME", b"keep-value")], |app, tui_app| {
            handle_key_event(tui_app, key(KeyCode::Char('n'))).unwrap();
            assert!(tui_app.show_secret_modal);
            assert_eq!(
                tui_app.secret_modal_mode,
                crate::tui::app::SecretModalMode::New
            );

            type_chars(tui_app, "DRAFT_TOKEN");
            handle_key_event(tui_app, key(KeyCode::Tab)).unwrap();
            type_chars(tui_app, "discarded-draft");
            assert_eq!(tui_app.secret_modal_name, "DRAFT_TOKEN");
            assert_eq!(tui_app.secret_modal_value.as_str(), "discarded-draft");

            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
            assert!(!tui_app.show_secret_modal);
            assert!(tui_app.running);

            assert_eq!(app.list(&tui_app.config).unwrap(), ["KEEP_ME"]);
            assert_eq!(app.get(&tui_app.config, "KEEP_ME").unwrap(), b"keep-value");
            assert!(matches!(
                app.get(&tui_app.config, "DRAFT_TOKEN"),
                Err(crate::error::Error::NotFound(_))
            ));
            assert_eq!(
                app.secret_history(&tui_app.config, "KEEP_ME")
                    .unwrap()
                    .len(),
                1
            );
            assert_eq!(tui_app.secrets.len(), 1);
            assert_eq!(tui_app.secrets[0].name, "KEEP_ME");
            assert_eq!(tui_app.secrets[0].version, 1);
        });
    }

    #[test]
    fn cancelling_edit_secret_draft_leaves_value_and_history_unchanged() {
        with_unlocked_dashboard(
            &[("EXISTING", b"v1-value"), ("EXISTING", b"v2-value")],
            |app, tui_app| {
                assert_eq!(tui_app.secrets[0].version, 2);

                handle_key_event(tui_app, key(KeyCode::Char('e'))).unwrap();
                assert!(tui_app.show_secret_modal);
                assert_eq!(
                    tui_app.secret_modal_mode,
                    crate::tui::app::SecretModalMode::Edit
                );
                assert_eq!(tui_app.secret_modal_value.as_str(), "v2-value");

                type_chars(tui_app, "-discarded");
                assert_eq!(tui_app.secret_modal_value.as_str(), "v2-value-discarded");

                handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
                assert!(!tui_app.show_secret_modal);
                assert!(tui_app.running);

                // Persistence is checked through the store, not only the cached list.
                assert_eq!(app.get(&tui_app.config, "EXISTING").unwrap(), b"v2-value");
                let history = app.secret_history(&tui_app.config, "EXISTING").unwrap();
                assert_eq!(history.len(), 2);
                assert_eq!(history[0].version, 2);
                assert_eq!(history[0].value.as_deref(), Some(b"v2-value".as_slice()));
                assert_eq!(history[1].version, 1);
                assert_eq!(history[1].value.as_deref(), Some(b"v1-value".as_slice()));
                assert_eq!(app.list_items(&tui_app.config).unwrap()[0].version, 2);
                assert_eq!(tui_app.secrets[0].version, 2);
            },
        );
    }

    #[test]
    fn reopening_secret_modal_after_cancel_loads_original_masked_fields() {
        with_unlocked_dashboard(&[("EXISTING", b"stored-value")], |app, tui_app| {
            handle_key_event(tui_app, key(KeyCode::Char('n'))).unwrap();
            type_chars(tui_app, "DRAFT_TOKEN");
            handle_key_event(tui_app, key(KeyCode::Tab)).unwrap();
            type_chars(tui_app, "discarded-draft");
            handle_key_event(
                tui_app,
                KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
            )
            .unwrap();
            assert!(!tui_app.secret_modal_masked);
            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();

            handle_key_event(tui_app, key(KeyCode::Char('n'))).unwrap();
            assert!(tui_app.show_secret_modal);
            assert_eq!(
                tui_app.secret_modal_mode,
                crate::tui::app::SecretModalMode::New
            );
            assert_eq!(tui_app.secret_modal_name, "");
            assert_eq!(tui_app.secret_modal_value.as_str(), "");
            assert!(tui_app.secret_modal_masked);
            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();

            handle_key_event(tui_app, key(KeyCode::Char('e'))).unwrap();
            type_chars(tui_app, "-discarded");
            handle_key_event(
                tui_app,
                KeyEvent::new(KeyCode::Char('r'), KeyModifiers::CONTROL),
            )
            .unwrap();
            assert!(!tui_app.secret_modal_masked);
            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();

            handle_key_event(tui_app, key(KeyCode::Char('e'))).unwrap();
            assert!(tui_app.show_secret_modal);
            assert_eq!(
                tui_app.secret_modal_mode,
                crate::tui::app::SecretModalMode::Edit
            );
            assert_eq!(tui_app.secret_modal_name, "EXISTING");
            assert_eq!(tui_app.secret_modal_value.as_str(), "stored-value");
            assert!(tui_app.secret_modal_masked);
            assert_eq!(
                app.get(&tui_app.config, "EXISTING").unwrap(),
                b"stored-value"
            );
            assert_eq!(
                app.secret_history(&tui_app.config, "EXISTING")
                    .unwrap()
                    .len(),
                1
            );
        });
    }

    fn ctrl(character: char) -> KeyEvent {
        KeyEvent::new(KeyCode::Char(character), KeyModifiers::CONTROL)
    }

    /// Assert that the vault still holds only the seeded `KEEP_ME` secret at its first version.
    fn assert_only_seed_is_stored(app: &crate::commands::App<'_>, tui_app: &TuiApp) {
        assert_eq!(app.list(&tui_app.config).unwrap(), ["KEEP_ME"]);
        assert_eq!(app.get(&tui_app.config, "KEEP_ME").unwrap(), b"keep-value");
        let history = app.secret_history(&tui_app.config, "KEEP_ME").unwrap();
        assert_eq!(history.len(), 1);
    }

    #[test]
    fn ctrl_u_clears_only_the_focused_new_secret_name() {
        with_unlocked_dashboard(&[("KEEP_ME", b"keep-value")], |app, tui_app| {
            handle_key_event(tui_app, key(KeyCode::Char('n'))).unwrap();
            // Clearing an already-empty field is harmless.
            handle_key_event(tui_app, ctrl('u')).unwrap();
            assert!(tui_app.show_secret_modal);
            assert_eq!(tui_app.secret_modal_name, "");

            type_chars(tui_app, "DRAFT_NAME");
            handle_key_event(tui_app, key(KeyCode::Tab)).unwrap();
            type_chars(tui_app, "draft-value");
            handle_key_event(tui_app, shift_tab()).unwrap();
            handle_key_event(tui_app, ctrl('u')).unwrap();

            assert!(tui_app.show_secret_modal);
            assert_eq!(tui_app.secret_modal_mode, SecretModalMode::New);
            assert_eq!(tui_app.secret_modal_field, SecretModalField::Name);
            assert_eq!(tui_app.secret_modal_name, "");
            assert_eq!(tui_app.secret_modal_value.as_str(), "draft-value");
            assert!(tui_app.secret_modal_masked);
            assert_only_seed_is_stored(app, tui_app);

            // Plain `u` is still typed into the focused field.
            handle_key_event(tui_app, key(KeyCode::Char('u'))).unwrap();
            assert_eq!(tui_app.secret_modal_name, "u");

            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
            assert!(!tui_app.show_secret_modal);
            assert_only_seed_is_stored(app, tui_app);
        });
    }

    #[test]
    fn ctrl_u_clears_only_the_focused_new_secret_value() {
        with_unlocked_dashboard(&[("KEEP_ME", b"keep-value")], |app, tui_app| {
            handle_key_event(tui_app, key(KeyCode::Char('n'))).unwrap();
            type_chars(tui_app, "DRAFT_NAME");
            handle_key_event(tui_app, key(KeyCode::Tab)).unwrap();
            type_chars(tui_app, "draft-value");
            handle_key_event(tui_app, ctrl('r')).unwrap();
            handle_key_event(tui_app, ctrl('u')).unwrap();

            assert!(tui_app.show_secret_modal);
            assert_eq!(tui_app.secret_modal_field, SecretModalField::Value);
            assert_eq!(tui_app.secret_modal_name, "DRAFT_NAME");
            assert_eq!(tui_app.secret_modal_value.as_str(), "");
            // The value stays revealed because Ctrl+U does not touch masking.
            assert!(!tui_app.secret_modal_masked);
            assert_only_seed_is_stored(app, tui_app);

            // A second clear on the now-empty value is harmless.
            handle_key_event(tui_app, ctrl('u')).unwrap();
            assert!(tui_app.show_secret_modal);
            assert_eq!(tui_app.secret_modal_value.as_str(), "");

            handle_key_event(tui_app, key(KeyCode::Char('u'))).unwrap();
            assert_eq!(tui_app.secret_modal_value.as_str(), "u");

            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
            assert!(!tui_app.show_secret_modal);
            assert_only_seed_is_stored(app, tui_app);
        });
    }

    #[test]
    fn ctrl_u_clears_edit_value_but_keeps_identity_and_vault_until_save() {
        with_unlocked_dashboard(
            &[("EXISTING", b"v1-value"), ("EXISTING", b"v2-value")],
            |app, tui_app| {
                handle_key_event(tui_app, key(KeyCode::Char('e'))).unwrap();
                handle_key_event(tui_app, ctrl('u')).unwrap();

                assert!(tui_app.show_secret_modal);
                assert_eq!(tui_app.secret_modal_mode, SecretModalMode::Edit);
                assert_eq!(tui_app.secret_modal_field, SecretModalField::Value);
                assert_eq!(tui_app.secret_modal_name, "EXISTING");
                assert_eq!(tui_app.secret_modal_value.as_str(), "");
                assert!(tui_app.secret_modal_masked);

                // Edit never clears the identity, even if focus were moved onto the name.
                tui_app.secret_modal_field = SecretModalField::Name;
                handle_key_event(tui_app, ctrl('u')).unwrap();
                assert_eq!(tui_app.secret_modal_name, "EXISTING");
                tui_app.secret_modal_field = SecretModalField::Value;

                // Nothing reaches the vault before Save.
                assert_eq!(app.get(&tui_app.config, "EXISTING").unwrap(), b"v2-value");
                let history = app.secret_history(&tui_app.config, "EXISTING").unwrap();
                assert_eq!(history.len(), 2);

                handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
                assert!(!tui_app.show_secret_modal);
                assert_eq!(app.get(&tui_app.config, "EXISTING").unwrap(), b"v2-value");
                let history = app.secret_history(&tui_app.config, "EXISTING").unwrap();
                assert_eq!(history.len(), 2);
                assert_eq!(tui_app.secrets[0].version, 2);

                // Clearing, retyping and saving writes exactly one new version.
                handle_key_event(tui_app, key(KeyCode::Char('e'))).unwrap();
                handle_key_event(tui_app, ctrl('u')).unwrap();
                type_chars(tui_app, "v3-value");
                handle_key_event(tui_app, key(KeyCode::Enter)).unwrap();
                assert!(!tui_app.show_secret_modal);
                assert_eq!(app.get(&tui_app.config, "EXISTING").unwrap(), b"v3-value");
                let history = app.secret_history(&tui_app.config, "EXISTING").unwrap();
                assert_eq!(history.len(), 3);
                assert_eq!(tui_app.secrets[0].version, 3);
            },
        );
    }

    #[test]
    fn delete_modal_key_events() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        app.set(&config, "TO_DELETE", b"val").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        assert_eq!(tui_app.secrets.len(), 1);

        // 'd' opens delete confirmation modal
        handle_key_event(&mut tui_app, key(KeyCode::Char('d'))).unwrap();
        assert!(tui_app.show_delete_modal);
        assert_eq!(tui_app.delete_modal_secret_name, "TO_DELETE");

        // 'n' cancels
        handle_key_event(&mut tui_app, key(KeyCode::Char('n'))).unwrap();
        assert!(!tui_app.show_delete_modal);
        assert_eq!(tui_app.secrets.len(), 1);

        // Re-open and confirm with 'y'
        handle_key_event(&mut tui_app, key(KeyCode::Char('d'))).unwrap();
        assert!(tui_app.show_delete_modal);
        handle_key_event(&mut tui_app, key(KeyCode::Char('y'))).unwrap();
        assert!(!tui_app.show_delete_modal);
        assert_eq!(tui_app.secrets.len(), 0);
    }

    #[test]
    fn history_modal_key_events() {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        app.set(&config, "HIST_SECRET", b"val-v1").unwrap();
        app.set(&config, "HIST_SECRET", b"val-v2").unwrap();

        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        assert_eq!(tui_app.secrets.len(), 1);

        // 'h' opens history modal
        handle_key_event(&mut tui_app, key(KeyCode::Char('h'))).unwrap();
        assert!(tui_app.show_history_modal);
        assert_eq!(tui_app.history_modal_items.len(), 2);
        assert_eq!(tui_app.history_modal_selected_index, 0);

        // 'j' moves down to v1
        handle_key_event(&mut tui_app, key(KeyCode::Char('j'))).unwrap();
        assert_eq!(tui_app.history_modal_selected_index, 1);

        // 'r' toggles reveal
        assert!(!tui_app.history_modal_revealed);
        handle_key_event(&mut tui_app, key(KeyCode::Char('r'))).unwrap();
        assert!(tui_app.history_modal_revealed);

        // Enter rolls back to v1 (creates v3)
        handle_key_event(&mut tui_app, key(KeyCode::Enter)).unwrap();
        assert!(!tui_app.show_history_modal);
        assert_eq!(tui_app.secrets[0].version, 3);
        assert_eq!(app.get(&tui_app.config, "HIST_SECRET").unwrap(), b"val-v1");

        // Re-open and Esc closes
        handle_key_event(&mut tui_app, key(KeyCode::Char('h'))).unwrap();
        assert!(tui_app.show_history_modal);
        handle_key_event(&mut tui_app, key(KeyCode::Esc)).unwrap();
        assert!(!tui_app.show_history_modal);
    }

    fn with_dashboard(
        names: &[&str],
        check: impl FnOnce(&crate::commands::App<'_>, &crate::keychain::MemoryKeychain, &mut TuiApp<'_>),
    ) {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        for name in names {
            app.set(&config, name, b"value").unwrap();
        }
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        check(&app, &keychain, &mut tui_app);
    }

    fn listed_names<'a>(app: &'a TuiApp) -> Vec<&'a str> {
        app.secrets.iter().map(|item| item.name.as_str()).collect()
    }

    fn listed_version(app: &TuiApp, name: &str) -> i64 {
        app.secrets
            .iter()
            .find(|item| item.name == name)
            .map(|item| item.version)
            .unwrap()
    }

    #[test]
    fn uppercase_r_reloads_local_secret_additions_removals_and_metadata() {
        with_dashboard(&["ALPHA", "BETA"], |app, _, tui| {
            app.set(&tui.config, "GAMMA", b"gamma").unwrap();
            app.remove(&tui.config, "ALPHA").unwrap();
            app.set(&tui.config, "BETA", b"beta-v2").unwrap();

            assert_eq!(listed_names(tui), ["ALPHA", "BETA"]);
            assert_eq!(listed_version(tui, "BETA"), 1);

            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert_eq!(listed_names(tui), ["BETA", "GAMMA"]);
            assert_eq!(listed_version(tui, "BETA"), 2);
            assert_eq!(tui.config.environment, "dev");
            assert!(tui.running);
            let notice = tui
                .status_message
                .as_ref()
                .expect("a successful reload must report completion");
            assert_eq!(notice.kind, crate::tui::app::StatusKind::Success);
            assert!(
                notice.message.to_lowercase().contains("reload"),
                "unexpected status: {}",
                notice.message
            );
        });
    }

    #[test]
    fn uppercase_r_keeps_selected_secret_when_an_earlier_entry_is_added() {
        with_dashboard(&["BETA", "GAMMA"], |app, _, tui| {
            handle_key_event(tui, key(KeyCode::End)).unwrap();
            app.set(&tui.config, "ALPHA", b"val").unwrap();

            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert_eq!(tui.selected_secret().unwrap().name, "GAMMA");
        });
    }

    #[test]
    fn uppercase_r_keeps_selected_match_when_an_earlier_match_is_removed() {
        with_dashboard(&["API_A", "API_C", "API_D", "OTHER"], |app, _, tui| {
            search_for(tui, "api");
            handle_key_event(tui, key(KeyCode::Down)).unwrap();
            assert_eq!(tui.selected_secret().unwrap().name, "API_C");
            app.remove(&tui.config, "API_A").unwrap();

            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert_eq!(filtered_names(tui), ["API_C", "API_D"]);
            assert_eq!(tui.selected_secret().unwrap().name, "API_C");
        });
    }

    #[test]
    fn uppercase_r_keeps_filter_and_clamps_when_matching_entries_disappear() {
        with_dashboard(&["API_KEY", "DATABASE_URL", "DATA_DIR"], |app, _, tui| {
            search_for(tui, "api");
            handle_key_event(tui, key(KeyCode::Enter)).unwrap();
            assert_eq!(tui.search_query, "api");
            assert_eq!(filtered_names(tui), ["API_KEY"]);
            assert_eq!(tui.selected_secret().unwrap().name, "API_KEY");

            app.remove(&tui.config, "API_KEY").unwrap();
            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert_eq!(tui.config.environment, "dev");
            assert_eq!(tui.search_query, "api");
            assert!(!tui.search_mode);
            assert!(filtered_names(tui).is_empty());
            assert!(tui.selected_secret().is_none());
            assert_eq!(tui.selected_filtered_index, 0);
            assert!(tui.running);
        });
    }

    #[test]
    fn uppercase_r_clamps_selection_when_the_selected_entry_is_removed() {
        with_dashboard(&["ALPHA", "BETA", "GAMMA"], |app, _, tui| {
            handle_key_event(tui, key(KeyCode::End)).unwrap();
            assert_eq!(tui.selected_secret().unwrap().name, "GAMMA");
            assert_eq!(tui.selected_filtered_index, 2);

            app.remove(&tui.config, "GAMMA").unwrap();
            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert_eq!(listed_names(tui), ["ALPHA", "BETA"]);
            assert_eq!(tui.selected_secret().unwrap().name, "BETA");
            assert_eq!(tui.selected_filtered_index, 1);
            assert!(tui.running);
        });
    }

    #[test]
    fn uppercase_r_conceals_revealed_value_and_rereads_the_current_secret() {
        with_dashboard(&["TOKEN"], |app, _, tui| {
            handle_key_event(tui, key(KeyCode::Char('r'))).unwrap();
            assert!(tui.revealed);
            assert_eq!(
                tui.decrypted_cache.as_deref().map(|value| value.as_slice()),
                Some(b"value".as_slice())
            );

            app.set(&tui.config, "TOKEN", b"rotated").unwrap();
            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert!(!tui.revealed);
            assert!(tui.decrypted_cache.is_none());
            assert_eq!(listed_version(tui, "TOKEN"), 2);
            assert!(tui.running);

            handle_key_event(tui, key(KeyCode::Char('r'))).unwrap();
            assert!(tui.revealed);
            assert_eq!(
                tui.decrypted_cache.as_deref().map(|value| value.as_slice()),
                Some(b"rotated".as_slice())
            );
        });
    }

    #[test]
    fn uppercase_r_in_search_is_query_text_not_a_reload() {
        with_dashboard(&["ALPHA"], |app, _, tui| {
            app.set(&tui.config, "GAMMA", b"gamma").unwrap();
            search_for(tui, "R");

            assert_eq!(tui.search_query, "R");
            assert!(tui.search_mode);
            assert_eq!(listed_names(tui), ["ALPHA"]);
            assert!(tui.status_message.is_none());
            assert!(tui.running);
        });
    }

    #[test]
    fn uppercase_r_in_secret_modal_does_not_reload_or_discard_the_draft() {
        with_dashboard(&["ALPHA"], |app, _, tui| {
            app.set(&tui.config, "GAMMA", b"gamma").unwrap();
            handle_key_event(tui, key(KeyCode::Char('n'))).unwrap();
            handle_key_event(tui, key(KeyCode::Char('N'))).unwrap();
            handle_key_event(tui, key(KeyCode::Char('E'))).unwrap();
            handle_key_event(tui, key(KeyCode::Char('W'))).unwrap();
            assert_eq!(tui.secret_modal_name, "NEW");

            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert!(tui.show_secret_modal);
            assert_eq!(tui.secret_modal_name, "NEWR");
            assert_eq!(listed_names(tui), ["ALPHA"]);
            assert!(tui.status_message.is_none());
            assert!(tui.running);
        });
    }

    #[test]
    fn uppercase_r_reload_failure_shows_a_notice_without_quitting() {
        with_dashboard(&["ALPHA"], |_, keychain, tui| {
            crate::session::lock(keychain).unwrap();

            handle_key_event(tui, key(KeyCode::Char('R'))).unwrap();

            assert!(tui.running);
            assert_eq!(listed_names(tui), ["ALPHA"]);
            let notice = tui
                .status_message
                .as_ref()
                .expect("a failed reload must set a status notice");
            assert_eq!(notice.kind, crate::tui::app::StatusKind::Failure);
            assert!(
                notice.message.to_lowercase().contains("fail")
                    || notice.message.to_lowercase().contains("reload"),
                "unexpected status: {}",
                notice.message
            );
            assert_ne!(notice.kind, crate::tui::app::StatusKind::Success);
        });
    }

    fn with_paged_history_app(
        versions: usize,
        extra_secret: bool,
        check: impl FnOnce(&mut TuiApp<'_>),
    ) {
        let store = crate::store::Store::open_in_memory().unwrap();
        let keychain = crate::keychain::MemoryKeychain::default();
        crate::session::init(
            &store,
            &keychain,
            b"pw",
            std::time::Duration::from_secs(3600),
        )
        .unwrap();
        let master = crate::session::current_master_key(&keychain)
            .unwrap()
            .unwrap();
        let keypair = crate::session::account_keypair(&store, &master).unwrap();
        let project = crate::vault::Vault::create_project(&store, &keypair, "acme").unwrap();
        let config = crate::config::Config {
            project_id: project.id,
            project: "acme".into(),
            environment: "dev".into(),
            org_id: None,
        };
        let theme = crate::theme::Theme::default();
        let app = crate::commands::App::new(&store, &keychain);
        for i in 0..versions {
            app.set(&config, "PAGED_SECRET", format!("val-{i}").as_bytes())
                .unwrap();
        }
        if extra_secret {
            app.set(&config, "ZZZ_OTHER", b"other").unwrap();
        }
        let mut tui_app = TuiApp::new(&app, &store, config, &theme).unwrap();
        check(&mut tui_app);
    }

    #[test]
    fn history_modal_page_up_down_move_by_ten_and_clamp() {
        with_paged_history_app(15, false, |tui_app| {
            handle_key_event(tui_app, key(KeyCode::Char('h'))).unwrap();
            assert!(tui_app.show_history_modal);
            assert_eq!(tui_app.history_modal_items.len(), 15);
            assert_eq!(tui_app.history_modal_selected_index, 0);

            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 10);

            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 14);

            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 14);

            handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 4);

            handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);

            handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);
        });
    }

    #[test]
    fn history_modal_page_keys_clamp_empty_and_single_entry() {
        with_paged_history_app(1, false, |tui_app| {
            handle_key_event(tui_app, key(KeyCode::Char('h'))).unwrap();
            assert_eq!(tui_app.history_modal_items.len(), 1);
            assert_eq!(tui_app.history_modal_selected_index, 0);

            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);
            handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);

            tui_app.history_modal_items.clear();
            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);
            handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);
            assert!(tui_app.show_history_modal);
        });
    }

    #[test]
    fn history_modal_page_keys_do_not_affect_secret_list_or_actions() {
        with_paged_history_app(15, true, |tui_app| {
            assert_eq!(tui_app.secrets.len(), 2);
            assert_eq!(tui_app.selected_filtered_index, 0);
            assert_eq!(tui_app.selected_secret().unwrap().name, "PAGED_SECRET");

            handle_key_event(tui_app, key(KeyCode::Char('h'))).unwrap();
            assert!(tui_app.show_history_modal);
            assert!(!tui_app.history_modal_revealed);
            assert!(tui_app.status_message.is_none());

            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 10);
            assert_eq!(tui_app.selected_filtered_index, 0);
            assert_eq!(tui_app.selected_secret().unwrap().name, "PAGED_SECRET");
            assert!(tui_app.show_history_modal);
            assert!(!tui_app.history_modal_revealed);
            assert!(tui_app.status_message.is_none());
            assert_eq!(tui_app.secrets[0].version, 15);

            handle_key_event(tui_app, key(KeyCode::Char('j'))).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 11);
            handle_key_event(tui_app, key(KeyCode::Char('k'))).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 10);
            handle_key_event(tui_app, key(KeyCode::Home)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 0);
            handle_key_event(tui_app, key(KeyCode::End)).unwrap();
            assert_eq!(tui_app.history_modal_selected_index, 14);
            assert!(tui_app.show_history_modal);
            assert_eq!(tui_app.selected_filtered_index, 0);
        });
    }

    fn shift_tab() -> KeyEvent {
        KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)
    }

    #[test]
    fn tab_and_shift_tab_step_environments_in_both_directions() {
        with_search_app(|app| {
            assert_eq!(app.config.environment, "dev");

            handle_key_event(app, key(KeyCode::Tab)).unwrap();
            assert_eq!(app.config.environment, "prod");
            handle_key_event(app, shift_tab()).unwrap();
            assert_eq!(app.config.environment, "dev");

            // Backwards wraps from the first environment to the last.
            handle_key_event(app, shift_tab()).unwrap();
            assert_eq!(app.config.environment, "staging");
            handle_key_event(app, shift_tab()).unwrap();
            assert_eq!(app.config.environment, "prod");
            handle_key_event(app, shift_tab()).unwrap();
            assert_eq!(app.config.environment, "dev");
        });
    }

    #[test]
    fn shift_tab_with_one_environment_keeps_it_selected() {
        with_search_app(|app| {
            app.environments = vec!["dev".into()];
            app.active_env_index = 0;

            handle_key_event(app, shift_tab()).unwrap();

            assert_eq!(app.config.environment, "dev");
            let notice = app.status_message.as_ref().unwrap();
            assert_eq!(notice.kind, crate::tui::app::StatusKind::Information);
        });
    }

    #[test]
    fn shift_tab_in_secret_modal_moves_field_not_environment() {
        with_search_app(|app| {
            handle_key_event(app, key(KeyCode::Char('n'))).unwrap();
            assert!(app.show_secret_modal);
            assert_eq!(
                app.secret_modal_field,
                crate::tui::app::SecretModalField::Name
            );

            handle_key_event(app, shift_tab()).unwrap();
            assert_eq!(
                app.secret_modal_field,
                crate::tui::app::SecretModalField::Value
            );
            assert_eq!(app.config.environment, "dev");
            assert_eq!(app.active_env_index, 0);

            handle_key_event(app, shift_tab()).unwrap();
            assert_eq!(
                app.secret_modal_field,
                crate::tui::app::SecretModalField::Name
            );
            assert_eq!(app.config.environment, "dev");
        });
    }

    #[test]
    fn shift_tab_in_search_mode_is_ignored() {
        with_search_app(|app| {
            search_for(app, "api");

            handle_key_event(app, shift_tab()).unwrap();

            assert!(app.search_mode);
            assert_eq!(app.search_query, "api");
            assert_eq!(app.config.environment, "dev");
        });
    }

    /// Redraw the theme picker on a 80x12 terminal, which shows five theme rows, and return the
    /// rendered buffer so a test can check the highlighted theme is on screen.
    fn draw_theme_picker(
        terminal: &mut ratatui::Terminal<ratatui::backend::TestBackend>,
        app: &TuiApp,
    ) -> String {
        terminal.draw(|f| crate::tui::ui::draw(f, app)).unwrap();
        format!("{:?}", terminal.backend().buffer())
    }

    fn open_paged_theme_picker(app: &mut TuiApp) {
        app.available_themes = (0..15)
            .map(|i| {
                let mut theme = crate::theme::Theme::nord();
                theme.name = format!("custom-{i:02}");
                theme
            })
            .collect();
        app.selected_theme_index = 0;
        app.preview_selected_theme();
        app.show_theme_modal = true;
    }

    #[test]
    fn theme_picker_page_keys_move_by_visible_page_and_clamp() {
        with_unlocked_dashboard(&[], |_, tui_app| {
            assert_eq!(tui_app.original_theme.name, "nord");
            open_paged_theme_picker(tui_app);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
            let content = draw_theme_picker(&mut terminal, tui_app);
            assert!(content.contains("↓ more"));
            assert_eq!(tui_app.theme_modal_page_size.get(), 5);

            // 15 themes with five per page: two full pages, then a partial final page.
            for expected in [5, 10, 14, 14] {
                handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
                assert_eq!(tui_app.selected_theme_index, expected);
                let name = format!("custom-{expected:02}");
                assert_eq!(tui_app.current_theme.name, name);
                assert!(draw_theme_picker(&mut terminal, tui_app).contains(&name));
            }

            for expected in [9, 4, 0, 0] {
                handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
                assert_eq!(tui_app.selected_theme_index, expected);
                let name = format!("custom-{expected:02}");
                assert_eq!(tui_app.current_theme.name, name);
                assert!(draw_theme_picker(&mut terminal, tui_app).contains(&name));
            }
            assert!(tui_app.show_theme_modal);

            // Escape after paging restores the theme that was active when the picker opened.
            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            assert_eq!(tui_app.current_theme.name, "custom-05");
            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
            assert!(!tui_app.show_theme_modal);
            assert_eq!(tui_app.current_theme.name, "nord");
        });
    }

    #[test]
    fn theme_picker_enter_after_paging_applies_highlighted_theme() {
        with_unlocked_dashboard(&[], |_, tui_app| {
            let temp_dir = tempfile::tempdir().unwrap();
            let isolated_config = temp_dir.path().join("config.toml");
            tui_app.config_path = Some(isolated_config.clone());

            open_paged_theme_picker(tui_app);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
            draw_theme_picker(&mut terminal, tui_app);

            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            handle_key_event(tui_app, key(KeyCode::PageUp)).unwrap();
            assert_eq!(tui_app.selected_theme_index, 5);
            handle_key_event(tui_app, key(KeyCode::Enter)).unwrap();

            assert!(!tui_app.show_theme_modal);
            assert_eq!(tui_app.current_theme.name, "custom-05");
            let loaded = crate::remote::config::GlobalConfig::load_from(&isolated_config)
                .unwrap()
                .unwrap();
            assert_eq!(loaded.theme.as_deref(), Some("custom-05"));
        });
    }

    fn click(column: u16, row: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn theme_picker_click_previews_the_row_under_the_pointer() {
        with_unlocked_dashboard(&[], |_, tui_app| {
            let temp_dir = tempfile::tempdir().unwrap();
            let isolated_config = temp_dir.path().join("config.toml");
            tui_app.config_path = Some(isolated_config.clone());

            open_paged_theme_picker(tui_app);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
            draw_theme_picker(&mut terminal, tui_app);
            // An 80x12 terminal centres a 54x10 picker at x=13, y=1: border, a blank line, then
            // five theme rows on rows 3 to 7, a blank line and the footer.
            let view = tui_app.theme_list_view.get();
            assert_eq!((view.area.y, view.area.height, view.offset), (3, 5, 0));

            // The third row on the first screen, on its name and on its colours.
            handle_mouse_event(tui_app, click(20, 5)).unwrap();
            assert_eq!(tui_app.selected_theme_index, 2);
            assert_eq!(tui_app.current_theme.name, "custom-02");
            assert!(tui_app.show_theme_modal);
            handle_mouse_event(tui_app, click(32, 4)).unwrap();
            assert_eq!(tui_app.current_theme.name, "custom-01");
            assert!(!isolated_config.exists(), "a click only previews");

            // Border, blank lines, footer and outside the picker change nothing.
            for (column, row) in [(20, 1), (20, 2), (13, 5), (66, 5), (20, 8), (20, 9), (5, 5)] {
                handle_mouse_event(tui_app, click(column, row)).unwrap();
                assert_eq!(tui_app.selected_theme_index, 1, "click at {column},{row}");
            }

            // After paging, a click picks the theme shown under the pointer.
            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            handle_key_event(tui_app, key(KeyCode::PageDown)).unwrap();
            draw_theme_picker(&mut terminal, tui_app);
            let offset = tui_app.theme_list_view.get().offset;
            assert!(offset > 0);
            handle_mouse_event(tui_app, click(20, 3)).unwrap();
            let name = format!("custom-{offset:02}");
            assert_eq!(tui_app.current_theme.name, name);
            assert!(draw_theme_picker(&mut terminal, tui_app).contains(&name));

            // The wheel and the keys still work from there; Enter applies the highlighted theme.
            handle_mouse_event(
                tui_app,
                MouseEvent {
                    kind: MouseEventKind::ScrollDown,
                    column: 20,
                    row: 3,
                    modifiers: KeyModifiers::NONE,
                },
            )
            .unwrap();
            handle_key_event(tui_app, key(KeyCode::Down)).unwrap();
            let expected = format!("custom-{:02}", offset + 2);
            assert_eq!(tui_app.current_theme.name, expected);
            handle_key_event(tui_app, key(KeyCode::Enter)).unwrap();
            assert!(!tui_app.show_theme_modal);
            let loaded = crate::remote::config::GlobalConfig::load_from(&isolated_config)
                .unwrap()
                .unwrap();
            assert_eq!(loaded.theme.as_deref(), Some(expected.as_str()));
        });
    }

    #[test]
    fn theme_picker_escape_after_a_click_restores_the_original_theme() {
        with_unlocked_dashboard(&[], |_, tui_app| {
            open_paged_theme_picker(tui_app);
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 12)).unwrap();
            draw_theme_picker(&mut terminal, tui_app);
            handle_mouse_event(tui_app, click(20, 6)).unwrap();
            assert_eq!(tui_app.current_theme.name, "custom-03");
            handle_key_event(tui_app, key(KeyCode::Esc)).unwrap();
            assert!(!tui_app.show_theme_modal);
            assert_eq!(tui_app.current_theme.name, "nord");
        });
    }
}
