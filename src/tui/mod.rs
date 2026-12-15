mod render;
mod state;

use crate::feeds_store::{
    add_feed, is_valid_feed_url, load_feed_groups, move_feed_to_topic, remove_feed, rename_topic,
    replace_feed, AddFeedOutcome,
};
use crate::fetcher::{save_articles_cache, Article};
use crate::marks::MarksStore;
use crossterm::{
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
        MouseButton, MouseEventKind,
    },
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{backend::CrosstermBackend, Terminal};
use render::{draw_ui, UiMetrics};
use state::{
    build_tree_nodes, clamp_selection, move_selection, open_in_browser, AppState, FocusPane,
    InputMode, TreeNode,
};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{Notify, RwLock};

struct TerminalGuard;

impl TerminalGuard {
    fn enter() -> io::Result<Terminal<CrosstermBackend<io::Stdout>>> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
        let backend = CrosstermBackend::new(stdout);
        Terminal::new(backend)
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableMouseCapture, LeaveAlternateScreen);
        let _ = crossterm::execute!(stdout, crossterm::cursor::Show);
    }
}

pub async fn run_tui(
    feeds_path: PathBuf,
    cache_path: PathBuf,
    marks_path: PathBuf,
    articles: Arc<RwLock<Vec<Article>>>,
    status_msg: Arc<RwLock<String>>,
    urls: Arc<RwLock<Vec<String>>>,
    refresh_notify: Arc<Notify>,
    ui_dirty: Arc<AtomicBool>,
) -> io::Result<()> {
    let mut terminal = TerminalGuard::enter()?;
    let _guard = TerminalGuard;

    let mut state = AppState::new(
        load_feed_groups(&feeds_path).await,
        MarksStore::load(marks_path).await,
    );
    let mut dirty = true;

    loop {
        if ui_dirty.swap(false, Ordering::AcqRel) {
            dirty = true;
        }

        let tree_nodes = build_tree_nodes(&state.feed_groups, &state.collapsed_topics);
        clamp_selection(&mut state.tree_state, tree_nodes.len());
        let selected_node = state
            .tree_state
            .selected()
            .and_then(|idx| tree_nodes.get(idx))
            .cloned()
            .unwrap_or(TreeNode::All);

        let all_articles = articles.read().await;
        let topic_urls: Option<Vec<&str>> = match &selected_node {
            TreeNode::All => None,
            TreeNode::Topic { name, .. } => state
                .feed_groups
                .iter()
                .find(|g| &g.topic == name)
                .map(|g| g.feeds.iter().map(String::as_str).collect()),
            TreeNode::Feed { url, .. } => Some(vec![url.as_str()]),
        };

        let q = if state.search_query.is_empty() {
            None
        } else {
            Some(state.search_query.to_lowercase())
        };

        let filtered: Vec<&Article> = all_articles
            .iter()
            .filter(|a| {
                if let Some(allowed) = &topic_urls {
                    if !allowed.iter().any(|u| *u == a.feed_url.as_ref()) {
                        return false;
                    }
                }
                if !state.mark_filter.matches(state.marks.get(&a.id)) {
                    return false;
                }
                if let Some(ref query) = q {
                    a.title.to_lowercase().contains(query)
                        || a.feed_title.to_lowercase().contains(query)
                } else {
                    true
                }
            })
            .collect();

        let total_items = filtered.len();
        clamp_selection(&mut state.list_state, total_items);

        let selected_article_id = state
            .list_state
            .selected()
            .and_then(|idx| filtered.get(idx))
            .map(|art| art.id.clone());

        let visible_ids: Vec<String> = filtered.iter().map(|a| a.id.clone()).collect();

        let selected_article_feed = state
            .list_state
            .selected()
            .and_then(|idx| filtered.get(idx))
            .map(|art| (art.feed_url.to_string(), art.feed_title.clone()));

        let selected_url = state
            .list_state
            .selected()
            .and_then(|idx| filtered.get(idx))
            .map(|art| art.link.clone());

        let current_feeds = urls.read().await.clone();
        let total_feeds = current_feeds.len();
        clamp_selection(&mut state.feed_list_state, total_feeds);

        if dirty {
            let mut unread_by_feed: HashMap<&str, usize> = HashMap::new();
            let mut total_unread = 0usize;
            let mut total_important = 0usize;
            let mut total_saved = 0usize;

            for art in all_articles.iter() {
                let mark = state.marks.get(&art.id);
                if !mark.read {
                    total_unread += 1;
                    *unread_by_feed.entry(art.feed_url.as_ref()).or_insert(0) += 1;
                }
                if mark.important {
                    total_important += 1;
                }
                if mark.saved {
                    total_saved += 1;
                }
            }

            let metrics = UiMetrics {
                unread_by_feed: &unread_by_feed,
                total_unread,
                total_important,
                total_saved,
            };

            let current_status = status_msg.read().await.clone();
            terminal.draw(|f| {
                draw_ui(
                    f,
                    &mut state,
                    &tree_nodes,
                    &selected_node,
                    &filtered,
                    &current_feeds,
                    &current_status,
                    &metrics,
                );
            })?;
            dirty = false;
        }

        let term_width = terminal.size().map(|s| s.width).unwrap_or(120);
        drop(all_articles);

        if event::poll(Duration::from_millis(80))? {
            match event::read()? {
                Event::Resize(_, _) => {
                    dirty = true;
                }
                Event::Mouse(mouse) if matches!(state.mode, InputMode::Normal) => {
                    let left_edge = term_width / 4;
                    let mid_edge = (term_width * 67) / 100;
                    match mouse.kind {
                        MouseEventKind::ScrollDown => {
                            dirty = true;
                            if mouse.column < left_edge {
                                move_selection(&mut state.tree_state, 1, tree_nodes.len());
                                state.list_state.select(Some(0));
                                state.preview_scroll = 0;
                            } else if mouse.column < mid_edge {
                                move_selection(&mut state.list_state, 1, total_items);
                                state.preview_scroll = 0;
                            } else {
                                state.preview_scroll = state.preview_scroll.saturating_add(2);
                            }
                        }
                        MouseEventKind::ScrollUp => {
                            dirty = true;
                            if mouse.column < left_edge {
                                move_selection(&mut state.tree_state, -1, tree_nodes.len());
                                state.list_state.select(Some(0));
                                state.preview_scroll = 0;
                            } else if mouse.column < mid_edge {
                                move_selection(&mut state.list_state, -1, total_items);
                                state.preview_scroll = 0;
                            } else {
                                state.preview_scroll = state.preview_scroll.saturating_sub(2);
                            }
                        }
                        MouseEventKind::Down(MouseButton::Left) => {
                            dirty = true;
                            if mouse.column < left_edge {
                                state.focus = FocusPane::Tree;
                            } else if mouse.column < mid_edge {
                                state.focus = FocusPane::Articles;
                            }
                        }
                        _ => {}
                    }
                }
                Event::Key(key) if key.kind == KeyEventKind::Press => {
                    dirty = true;
                    match state.mode {
                        InputMode::Filter => match key.code {
                            KeyCode::Enter => state.mode = InputMode::Normal,
                            KeyCode::Esc => {
                                state.search_query.clear();
                                state.mode = InputMode::Normal;
                                state.list_state.select(Some(0));
                            }
                            KeyCode::Backspace => {
                                state.search_query.pop();
                                state.list_state.select(Some(0));
                            }
                            KeyCode::Char(c) => {
                                state.search_query.push(c);
                                state.list_state.select(Some(0));
                            }
                            _ => {}
                        },
                        InputMode::AddFeed {
                            return_to_manage,
                            ref target_topic,
                        } => {
                            let topic_clone = target_topic.clone();
                            match key.code {
                                KeyCode::Enter => {
                                    let clean_url = state.feed_input.trim().to_string();
                                    if clean_url.is_empty() {
                                        *status_msg.write().await =
                                            "URL vacía, operación cancelada.".to_string();
                                        state.feed_input.clear();
                                        state.mode = if return_to_manage {
                                            InputMode::ManageFeeds
                                        } else {
                                            InputMode::Normal
                                        };
                                    } else if !is_valid_feed_url(&clean_url) {
                                        *status_msg.write().await =
                                            "URL inválida (debe iniciar con http:// o https://)."
                                                .to_string();
                                    } else if current_feeds.iter().any(|u| u == &clean_url) {
                                        *status_msg.write().await =
                                            "Ese feed ya existe en feeds.txt.".to_string();
                                        state.feed_input.clear();
                                        state.mode = if return_to_manage {
                                            InputMode::ManageFeeds
                                        } else {
                                            InputMode::Normal
                                        };
                                    } else {
                                        state.feed_input = topic_clone.unwrap_or_default();
                                        state.mode = InputMode::AddFeedTopic {
                                            url: clean_url,
                                            return_to_manage,
                                        };
                                    }
                                }
                                KeyCode::Esc => {
                                    state.feed_input.clear();
                                    state.mode = if return_to_manage {
                                        InputMode::ManageFeeds
                                    } else {
                                        InputMode::Normal
                                    };
                                }
                                KeyCode::Backspace => {
                                    state.feed_input.pop();
                                }
                                KeyCode::Char(c) => {
                                    state.feed_input.push(c);
                                }
                                _ => {}
                            }
                        }
                        InputMode::AddFeedTopic {
                            ref url,
                            return_to_manage,
                        } => {
                            let url_clone = url.clone();
                            match key.code {
                                KeyCode::Enter => {
                                    let topic_trimmed = state.feed_input.trim().to_string();
                                    let topic_arg = if topic_trimmed.is_empty() {
                                        Some("General")
                                    } else {
                                        Some(topic_trimmed.as_str())
                                    };
                                    match add_feed(
                                        &feeds_path,
                                        &url_clone,
                                        topic_arg,
                                        &urls,
                                        &mut state.feed_groups,
                                    )
                                    .await
                                    {
                                        Ok(AddFeedOutcome::Added) => {
                                            let topic_name = topic_arg.unwrap_or("General");
                                            state.collapsed_topics.remove(topic_name);
                                            *status_msg.write().await = format!(
                                                "Feed agregado en '{}': {}",
                                                topic_name,
                                                url_clone
                                            );
                                            refresh_notify.notify_one();
                                        }
                                        Ok(AddFeedOutcome::Duplicate) => {
                                            *status_msg.write().await =
                                                "Ese feed ya existe en feeds.txt.".to_string();
                                        }
                                        Ok(AddFeedOutcome::Empty | AddFeedOutcome::InvalidUrl) => {
                                            *status_msg.write().await =
                                                "URL inválida, operación cancelada.".to_string();
                                        }
                                        Err(e) => {
                                            *status_msg.write().await =
                                                format!("Error guardando feeds.txt: {}", e);
                                        }
                                    }
                                    state.feed_input.clear();
                                    state.mode = if return_to_manage {
                                        InputMode::ManageFeeds
                                    } else {
                                        InputMode::Normal
                                    };
                                }
                                KeyCode::Esc => {
                                    state.feed_input.clear();
                                    state.mode = if return_to_manage {
                                        InputMode::ManageFeeds
                                    } else {
                                        InputMode::Normal
                                    };
                                }
                                KeyCode::Backspace => {
                                    state.feed_input.pop();
                                }
                                KeyCode::Char(c) => {
                                    state.feed_input.push(c);
                                }
                                _ => {}
                            }
                        }
                        InputMode::EditFeed { index } => match key.code {
                            KeyCode::Enter => {
                                if let Some(old_url) = current_feeds.get(index) {
                                    match replace_feed(
                                        &feeds_path,
                                        old_url,
                                        &state.feed_input,
                                        &urls,
                                        &mut state.feed_groups,
                                    )
                                    .await
                                    {
                                        Ok(true) => {
                                            *status_msg.write().await = format!(
                                                "Feed actualizado: {}",
                                                state.feed_input.trim()
                                            );
                                            refresh_notify.notify_one();
                                        }
                                        Ok(false) => {
                                            *status_msg.write().await =
                                                "URL inválida o vacía, edición cancelada."
                                                    .to_string();
                                        }
                                        Err(e) => {
                                            *status_msg.write().await =
                                                format!("Error editando feeds.txt: {}", e);
                                        }
                                    }
                                }
                                state.feed_input.clear();
                                state.mode = InputMode::ManageFeeds;
                            }
                            KeyCode::Esc => {
                                state.feed_input.clear();
                                state.mode = InputMode::ManageFeeds;
                            }
                            KeyCode::Backspace => {
                                state.feed_input.pop();
                            }
                            KeyCode::Char(c) => {
                                state.feed_input.push(c);
                            }
                            _ => {}
                        },
                        InputMode::RenameTopic { ref old_topic } => {
                            let old_topic = old_topic.clone();
                            match key.code {
                                KeyCode::Enter => {
                                    let new_name = state.feed_input.trim().to_string();
                                    match rename_topic(
                                        &feeds_path,
                                        &old_topic,
                                        &new_name,
                                        &urls,
                                        &mut state.feed_groups,
                                    )
                                    .await
                                    {
                                        Ok(true) => {
                                            if state.collapsed_topics.remove(&old_topic) {
                                                state.collapsed_topics.insert(new_name.clone());
                                            }
                                            *status_msg.write().await = format!(
                                                "Categoría renombrada: '{}' → '{}'",
                                                old_topic, new_name
                                            );
                                        }
                                        Ok(false) => {
                                            *status_msg.write().await =
                                                "Nombre vacío o sin cambios.".to_string();
                                        }
                                        Err(e) => {
                                            *status_msg.write().await =
                                                format!("Error renombrando categoría: {}", e);
                                        }
                                    }
                                    state.feed_input.clear();
                                    state.mode = InputMode::Normal;
                                }
                                KeyCode::Esc => {
                                    state.feed_input.clear();
                                    state.mode = InputMode::Normal;
                                }
                                KeyCode::Backspace => {
                                    state.feed_input.pop();
                                }
                                KeyCode::Char(c) => {
                                    state.feed_input.push(c);
                                }
                                _ => {}
                            }
                        }
                        InputMode::MoveFeedTopic { ref url } => {
                            let url = url.clone();
                            match key.code {
                                KeyCode::Enter => {
                                    let target = state.feed_input.trim().to_string();
                                    let shown = if target.is_empty() {
                                        "General".to_string()
                                    } else {
                                        target.clone()
                                    };
                                    match move_feed_to_topic(
                                        &feeds_path,
                                        &url,
                                        &target,
                                        &urls,
                                        &mut state.feed_groups,
                                    )
                                    .await
                                    {
                                        Ok(_) => {
                                            state.collapsed_topics.remove(&shown);
                                            *status_msg.write().await = format!(
                                                "Feed movido a '{}': {}",
                                                shown, url
                                            );
                                        }
                                        Err(e) => {
                                            *status_msg.write().await =
                                                format!("Error moviendo feed: {}", e);
                                        }
                                    }
                                    state.feed_input.clear();
                                    state.mode = InputMode::Normal;
                                }
                                KeyCode::Esc => {
                                    state.feed_input.clear();
                                    state.mode = InputMode::Normal;
                                }
                                KeyCode::Backspace => {
                                    state.feed_input.pop();
                                }
                                KeyCode::Char(c) => {
                                    state.feed_input.push(c);
                                }
                                _ => {}
                            }
                        }
                        InputMode::ConfirmDeleteFeed {
                            urls: ref to_delete,
                            ref label,
                            return_to_manage,
                        } => {
                            let to_delete = to_delete.clone();
                            let label = label.clone();
                            match key.code {
                                KeyCode::Enter
                                | KeyCode::Char('s')
                                | KeyCode::Char('S')
                                | KeyCode::Char('y')
                                | KeyCode::Char('Y') => {
                                    let mut err_msg = None;
                                    for target in &to_delete {
                                        if let Err(e) = remove_feed(
                                            &feeds_path,
                                            target,
                                            &urls,
                                            &mut state.feed_groups,
                                        )
                                        .await
                                        {
                                            err_msg = Some(format!("Error eliminando feed: {}", e));
                                            break;
                                        }
                                    }
                                    if let Some(err) = err_msg {
                                        *status_msg.write().await = err;
                                    } else {
                                        let snapshot = {
                                            let mut store = articles.write().await;
                                            store.retain(|a| {
                                                !to_delete.iter().any(|u| u == a.feed_url.as_ref())
                                            });
                                            store.clone()
                                        };
                                        let _ = save_articles_cache(&cache_path, &snapshot).await;
                                        *status_msg.write().await =
                                            format!("Feed eliminado: {}", label);
                                    }
                                    state.mode = if return_to_manage {
                                        InputMode::ManageFeeds
                                    } else {
                                        InputMode::Normal
                                    };
                                }
                                KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
                                    *status_msg.write().await =
                                        "Eliminación cancelada.".to_string();
                                    state.mode = if return_to_manage {
                                        InputMode::ManageFeeds
                                    } else {
                                        InputMode::Normal
                                    };
                                }
                                _ => {}
                            }
                        }
                        InputMode::ManageFeeds => match key.code {
                            KeyCode::Esc | KeyCode::Char('f') | KeyCode::Char('q') => {
                                state.mode = InputMode::Normal;
                            }
                            KeyCode::Char('a') => {
                                state.feed_input.clear();
                                state.mode = InputMode::AddFeed {
                                    return_to_manage: true,
                                    target_topic: None,
                                };
                            }
                            KeyCode::Char('e') => {
                                if let Some(idx) = state.feed_list_state.selected() {
                                    if let Some(url) = current_feeds.get(idx) {
                                        state.feed_input = url.clone();
                                        state.mode = InputMode::EditFeed { index: idx };
                                    }
                                }
                            }
                            KeyCode::Char('d') | KeyCode::Delete => {
                                if let Some(idx) = state.feed_list_state.selected() {
                                    if let Some(url) = current_feeds.get(idx) {
                                        state.mode = InputMode::ConfirmDeleteFeed {
                                            urls: vec![url.clone()],
                                            label: url.clone(),
                                            return_to_manage: true,
                                        };
                                    }
                                }
                            }
                            KeyCode::Down | KeyCode::Char('j') => {
                                move_selection(&mut state.feed_list_state, 1, total_feeds);
                            }
                            KeyCode::Up | KeyCode::Char('k') => {
                                move_selection(&mut state.feed_list_state, -1, total_feeds);
                            }
                            _ => {}
                        },
                        InputMode::Help => match key.code {
                            KeyCode::Esc
                            | KeyCode::Enter
                            | KeyCode::Char('?')
                            | KeyCode::Char('q') => {
                                state.mode = InputMode::Normal;
                            }
                            _ => {}
                        },
                        InputMode::Normal => match key.code {
                            KeyCode::Char('q') => break,
                            KeyCode::Char('?') => state.mode = InputMode::Help,
                            KeyCode::Tab => {
                                state.focus = match state.focus {
                                    FocusPane::Tree => FocusPane::Articles,
                                    FocusPane::Articles => FocusPane::Tree,
                                };
                            }
                            KeyCode::Left | KeyCode::Char('h') => {
                                state.focus = FocusPane::Tree;
                            }
                            KeyCode::Right | KeyCode::Char('l') => {
                                state.focus = FocusPane::Articles;
                            }
                            KeyCode::Char('/') => state.mode = InputMode::Filter,
                            KeyCode::Char('a') => {
                                state.feed_input.clear();
                                let target_topic = match &selected_node {
                                    TreeNode::Topic { name, .. } => Some(name.clone()),
                                    TreeNode::Feed { topic, .. } => Some(topic.clone()),
                                    TreeNode::All => None,
                                };
                                state.mode = InputMode::AddFeed {
                                    return_to_manage: false,
                                    target_topic,
                                };
                            }
                            KeyCode::Char('f') => {
                                state.mode = InputMode::ManageFeeds;
                            }
                            KeyCode::Char('r') => {
                                refresh_notify.notify_one();
                                *status_msg.write().await =
                                    "Sincronización manual solicitada...".into();
                            }
                            KeyCode::Char('v') => {
                                state.mark_filter = state.mark_filter.next();
                                state.list_state.select(Some(0));
                                state.preview_scroll = 0;
                                *status_msg.write().await =
                                    format!("Vista: {}", state.mark_filter.label());
                            }
                            _ => match state.focus {
                                FocusPane::Tree => match key.code {
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        move_selection(
                                            &mut state.tree_state,
                                            1,
                                            tree_nodes.len(),
                                        );
                                        state.list_state.select(Some(0));
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        move_selection(
                                            &mut state.tree_state,
                                            -1,
                                            tree_nodes.len(),
                                        );
                                        state.list_state.select(Some(0));
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::Enter | KeyCode::Char(' ') => match &selected_node {
                                        TreeNode::Topic { name, .. } => {
                                            if !state.collapsed_topics.remove(name) {
                                                state.collapsed_topics.insert(name.clone());
                                            }
                                        }
                                        TreeNode::All | TreeNode::Feed { .. } => {
                                            state.focus = FocusPane::Articles;
                                        }
                                    },
                                    KeyCode::Char('e') => match &selected_node {
                                        TreeNode::Topic { name, .. } => {
                                            state.feed_input = name.clone();
                                            state.mode = InputMode::RenameTopic {
                                                old_topic: name.clone(),
                                            };
                                        }
                                        TreeNode::Feed { topic, url } => {
                                            state.feed_input = topic.clone();
                                            state.mode = InputMode::MoveFeedTopic {
                                                url: url.clone(),
                                            };
                                        }
                                        TreeNode::All => {}
                                    },
                                    KeyCode::Char('d') | KeyCode::Delete => match &selected_node {
                                        TreeNode::Feed { url, .. } => {
                                            state.mode = InputMode::ConfirmDeleteFeed {
                                                urls: vec![url.clone()],
                                                label: url.clone(),
                                                return_to_manage: false,
                                            };
                                        }
                                        TreeNode::Topic { name, .. } => {
                                            if let Some(group) = state
                                                .feed_groups
                                                .iter()
                                                .find(|g| &g.topic == name)
                                            {
                                                state.mode = InputMode::ConfirmDeleteFeed {
                                                    urls: group.feeds.clone(),
                                                    label: format!(
                                                        "tema '{}' ({} feeds)",
                                                        name,
                                                        group.feeds.len()
                                                    ),
                                                    return_to_manage: false,
                                                };
                                            }
                                        }
                                        TreeNode::All => {}
                                    },
                                    _ => {}
                                },
                                FocusPane::Articles => match key.code {
                                    KeyCode::Enter | KeyCode::Char('o') => {
                                        if let Some(id) = &selected_article_id {
                                            state.marks.set_read(id, true);
                                            let _ = state.marks.save().await;
                                        }
                                        if let Some(url) = &selected_url {
                                            open_in_browser(url);
                                            *status_msg.write().await =
                                                format!("Abriendo: {}", url);
                                        }
                                    }
                                    KeyCode::Char('m') => {
                                        if let Some(id) = &selected_article_id {
                                            let is_read = state.marks.toggle_read(id);
                                            let _ = state.marks.save().await;
                                            *status_msg.write().await = if is_read {
                                                "Marcado como leído.".to_string()
                                            } else {
                                                "Marcado como por leer.".to_string()
                                            };
                                        }
                                    }
                                    KeyCode::Char('M') => {
                                        if !visible_ids.is_empty() {
                                            state.marks.mark_all_read(&visible_ids);
                                            let _ = state.marks.save().await;
                                            *status_msg.write().await = format!(
                                                "{} artículos marcados como leídos.",
                                                visible_ids.len()
                                            );
                                        }
                                    }
                                    KeyCode::Char('i') | KeyCode::Char('*') => {
                                        if let Some(id) = &selected_article_id {
                                            let is_imp = state.marks.toggle_important(id);
                                            let _ = state.marks.save().await;
                                            *status_msg.write().await = if is_imp {
                                                "Marcado como importante (★).".to_string()
                                            } else {
                                                "Quitado de importantes.".to_string()
                                            };
                                        }
                                    }
                                    KeyCode::Char('s') => {
                                        if let Some(id) = &selected_article_id {
                                            let is_saved = state.marks.toggle_saved(id);
                                            let _ = state.marks.save().await;
                                            *status_msg.write().await = if is_saved {
                                                "Guardado en 'Por leer' (⚑).".to_string()
                                            } else {
                                                "Quitado de guardados.".to_string()
                                            };
                                        }
                                    }
                                    KeyCode::Char('d')
                                        if key.modifiers.contains(KeyModifiers::CONTROL) =>
                                    {
                                        move_selection(&mut state.list_state, 10, total_items);
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::Char('d') | KeyCode::Delete => {
                                        if let Some((feed_url, feed_title)) =
                                            &selected_article_feed
                                        {
                                            state.mode = InputMode::ConfirmDeleteFeed {
                                                urls: vec![feed_url.clone()],
                                                label: format!("{} ({})", feed_title, feed_url),
                                                return_to_manage: false,
                                            };
                                        }
                                    }
                                    KeyCode::Down | KeyCode::Char('j') => {
                                        move_selection(&mut state.list_state, 1, total_items);
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::Up | KeyCode::Char('k') => {
                                        move_selection(&mut state.list_state, -1, total_items);
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::PageDown => {
                                        move_selection(&mut state.list_state, 10, total_items);
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::PageUp => {
                                        move_selection(&mut state.list_state, -10, total_items);
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::Char('u')
                                        if key.modifiers.contains(KeyModifiers::CONTROL) =>
                                    {
                                        move_selection(&mut state.list_state, -10, total_items);
                                        state.preview_scroll = 0;
                                    }
                                    KeyCode::Char('g') | KeyCode::Home => {
                                        if total_items > 0 {
                                            state.list_state.select(Some(0));
                                            state.preview_scroll = 0;
                                        }
                                    }
                                    KeyCode::Char('G') | KeyCode::End => {
                                        if total_items > 0 {
                                            state.list_state.select(Some(total_items - 1));
                                            state.preview_scroll = 0;
                                        }
                                    }
                                    KeyCode::Char('J') => {
                                        state.preview_scroll =
                                            state.preview_scroll.saturating_add(2);
                                    }
                                    KeyCode::Char('K') => {
                                        state.preview_scroll =
                                            state.preview_scroll.saturating_sub(2);
                                    }
                                    _ => {}
                                },
                            },
                        },
                    }
                }
                _ => {}
            }
        }
    }

    Ok(())
}
