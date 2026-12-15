use crate::fetcher::Article;
use crate::{parse_feed_groups, parse_feeds, FeedGroup};
use crossterm::{
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{
    backend::CrosstermBackend,
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
    Terminal,
};
use std::collections::HashSet;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs;
use tokio::sync::{Notify, RwLock};

const FEEDS_FILE: &str = "feeds.txt";

enum InputMode {
    Normal,
    Filter,
    ManageFeeds,
    AddFeed {
        return_to_manage: bool,
        target_topic: Option<String>,
    },
    EditFeed {
        index: usize,
    },
}

#[derive(PartialEq, Eq)]
enum FocusPane {
    Tree,
    Articles,
}

#[derive(Clone)]
enum TreeNode {
    All,
    Topic {
        name: String,
        count: usize,
        expanded: bool,
    },
    Feed {
        topic: String,
        url: String,
    },
}

fn short_feed_label(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
        .trim_end_matches('/')
}

fn open_in_browser(url: &str) {
    if url.is_empty() {
        return;
    }

    #[cfg(target_os = "linux")]
    let _ = Command::new("xdg-open")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    #[cfg(target_os = "macos")]
    let _ = Command::new("open")
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();

    #[cfg(target_os = "windows")]
    let _ = Command::new("cmd")
        .args(["/C", "start", "", url])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

async fn write_feeds_atomic(content: &str) -> io::Result<()> {
    let path = Path::new(FEEDS_FILE);
    let tmp_path = path.with_extension("tmp");
    fs::write(&tmp_path, content).await?;
    fs::rename(&tmp_path, path).await
}

async fn load_feed_groups() -> Vec<FeedGroup> {
    let content = fs::read_to_string(FEEDS_FILE).await.unwrap_or_default();
    parse_feed_groups(&content)
}

async fn update_feeds_file<F>(
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
    transform: F,
) -> io::Result<()>
where
    F: FnOnce(String) -> String,
{
    let existing = fs::read_to_string(FEEDS_FILE).await.unwrap_or_default();
    let updated = transform(existing);
    write_feeds_atomic(&updated).await?;
    *urls.write().await = parse_feeds(&updated);
    *groups = parse_feed_groups(&updated);
    Ok(())
}

async fn add_feed(
    raw_url: &str,
    target_topic: Option<&str>,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<bool> {
    let clean = raw_url.trim().to_string();
    if clean.is_empty() {
        return Ok(false);
    }
    if urls.read().await.iter().any(|u| u == &clean) {
        return Ok(false);
    }

    update_feeds_file(urls, groups, |mut content| {
        if let Some(topic) = target_topic {
            let mut lines: Vec<String> = content.lines().map(String::from).collect();
            let mut insert_idx = None;
            let mut in_target = false;
            for (i, line) in lines.iter().enumerate() {
                let trimmed = line.trim();
                if let Some(h) = trimmed.strip_prefix('#') {
                    if in_target {
                        insert_idx = Some(i);
                        break;
                    }
                    if h.trim() == topic {
                        in_target = true;
                    }
                } else if in_target && !trimmed.is_empty() {
                    insert_idx = Some(i + 1);
                }
            }
            if let Some(idx) = insert_idx {
                lines.insert(idx, clean.clone());
                return format!("{}\n", lines.join("\n"));
            } else if in_target {
                lines.push(clean.clone());
                return format!("{}\n", lines.join("\n"));
            }
        }

        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        content.push_str(&clean);
        content.push('\n');
        content
    })
    .await?;

    Ok(true)
}

async fn replace_feed(
    old_url: &str,
    new_url: &str,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<bool> {
    let clean_new = new_url.trim().to_string();
    if clean_new.is_empty() {
        return Ok(false);
    }

    update_feeds_file(urls, groups, |content| {
        let mut out: Vec<String> = content
            .lines()
            .map(|line| {
                if line.trim() == old_url {
                    clean_new.clone()
                } else {
                    line.to_string()
                }
            })
            .collect();
        if out.is_empty() {
            out.push(clean_new);
        }
        format!("{}\n", out.join("\n"))
    })
    .await?;

    Ok(true)
}

async fn remove_feed(
    target_url: &str,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<()> {
    update_feeds_file(urls, groups, |content| {
        let mut removed = false;
        let out: Vec<&str> = content
            .lines()
            .filter(|line| {
                if !removed && line.trim() == target_url {
                    removed = true;
                    false
                } else {
                    true
                }
            })
            .collect();
        if out.is_empty() {
            String::new()
        } else {
            format!("{}\n", out.join("\n"))
        }
    })
    .await
}

fn clamp_selection(state: &mut ListState, total: usize) {
    if total == 0 {
        state.select(None);
    } else if let Some(sel) = state.selected() {
        if sel >= total {
            state.select(Some(total - 1));
        }
    } else {
        state.select(Some(0));
    }
}

fn move_selection(state: &mut ListState, delta: isize, total: usize) {
    if total == 0 {
        return;
    }
    let current = state.selected().unwrap_or(0) as isize;
    let next = (current + delta).clamp(0, (total - 1) as isize) as usize;
    state.select(Some(next));
}

fn build_tree_nodes(groups: &[FeedGroup], collapsed: &HashSet<String>) -> Vec<TreeNode> {
    let mut nodes = vec![TreeNode::All];
    for group in groups {
        let expanded = !collapsed.contains(&group.topic);
        nodes.push(TreeNode::Topic {
            name: group.topic.clone(),
            count: group.feeds.len(),
            expanded,
        });
        if expanded {
            for url in &group.feeds {
                nodes.push(TreeNode::Feed {
                    topic: group.topic.clone(),
                    url: url.clone(),
                });
            }
        }
    }
    nodes
}

pub async fn run_tui(
    articles: Arc<RwLock<Vec<Article>>>,
    status_msg: Arc<RwLock<String>>,
    urls: Arc<RwLock<Vec<String>>>,
    refresh_notify: Arc<Notify>,
) -> io::Result<()> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut list_state = ListState::default();
    list_state.select(Some(0));
    let mut tree_state = ListState::default();
    tree_state.select(Some(0));
    let mut feed_list_state = ListState::default();
    feed_list_state.select(Some(0));

    let mut feed_groups = load_feed_groups().await;
    let mut collapsed_topics: HashSet<String> = HashSet::new();
    let mut focus = FocusPane::Articles;

    let mut search_query = String::new();
    let mut feed_input = String::new();
    let mut mode = InputMode::Normal;
    let mut preview_scroll: u16 = 0;

    loop {
        let tree_nodes = build_tree_nodes(&feed_groups, &collapsed_topics);
        clamp_selection(&mut tree_state, tree_nodes.len());
        let selected_node = tree_state
            .selected()
            .and_then(|idx| tree_nodes.get(idx))
            .cloned()
            .unwrap_or(TreeNode::All);

        let all_articles = articles.read().await;
        let topic_urls: Option<Vec<&str>> = match &selected_node {
            TreeNode::All => None,
            TreeNode::Topic { name, .. } => feed_groups
                .iter()
                .find(|g| &g.topic == name)
                .map(|g| g.feeds.iter().map(String::as_str).collect()),
            TreeNode::Feed { url, .. } => Some(vec![url.as_str()]),
        };

        let filtered: Vec<&Article> = all_articles
            .iter()
            .filter(|a| {
                if let Some(allowed) = &topic_urls {
                    if !allowed.iter().any(|u| *u == a.feed_url) {
                        return false;
                    }
                }
                if search_query.is_empty() {
                    true
                } else {
                    let q = search_query.to_lowercase();
                    a.title.to_lowercase().contains(&q) || a.feed_title.to_lowercase().contains(&q)
                }
            })
            .collect();

        let total_items = filtered.len();
        clamp_selection(&mut list_state, total_items);

        let current_feeds = urls.read().await.clone();
        let total_feeds = current_feeds.len();
        clamp_selection(&mut feed_list_state, total_feeds);

        let current_status = status_msg.read().await.clone();

        terminal.draw(|f| {
            let chunks = Layout::default()
                .direction(Direction::Vertical)
                .constraints([
                    Constraint::Length(3),
                    Constraint::Min(10),
                    Constraint::Length(1),
                ])
                .split(f.area());

            let (top_title, top_text, top_color) = match &mode {
                InputMode::Filter => (
                    " Filtro en vivo (Enter fijar, Esc limpiar) ".to_string(),
                    search_query.as_str(),
                    Color::Yellow,
                ),
                InputMode::AddFeed {
                    target_topic: Some(topic),
                    ..
                } => (
                    format!(" Agregar URL RSS en '{}' (Enter guardar, Esc cancelar) ", topic),
                    feed_input.as_str(),
                    Color::Yellow,
                ),
                InputMode::AddFeed {
                    target_topic: None, ..
                } => (
                    " Agregar URL RSS a feeds.txt (Enter guardar, Esc cancelar) ".to_string(),
                    feed_input.as_str(),
                    Color::Yellow,
                ),
                InputMode::EditFeed { .. } => (
                    " Editar URL RSS en feeds.txt (Enter guardar, Esc cancelar) ".to_string(),
                    feed_input.as_str(),
                    Color::Yellow,
                ),
                InputMode::ManageFeeds => (
                    " Gestor de feeds.txt | 'a' agregar | 'e' editar | 'd' eliminar | 'Esc'/'f' volver ".to_string(),
                    "",
                    Color::Green,
                ),
                InputMode::Normal => (
                    " j/k ↑/↓ sig/ant | g/G inicio/fin | PgUp/PgDn página | Tab panel | '/' filtrar | 'a' feed | 'o' abrir | 'q' salir ".to_string(),
                    search_query.as_str(),
                    Color::Cyan,
                ),
            };

            let top_box = Paragraph::new(top_text).block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(top_title)
                    .border_style(Style::default().fg(top_color)),
            );
            f.render_widget(top_box, chunks[0]);

            match mode {
                InputMode::ManageFeeds | InputMode::EditFeed { .. } => {
                    let feed_items: Vec<ListItem> = current_feeds
                        .iter()
                        .enumerate()
                        .map(|(i, url)| {
                            ListItem::new(Line::from(vec![
                                Span::styled(
                                    format!("{:>3}. ", i + 1),
                                    Style::default().fg(Color::DarkGray),
                                ),
                                Span::raw(url),
                            ]))
                        })
                        .collect();

                    let feeds_list = List::new(feed_items)
                        .block(
                            Block::default()
                                .borders(Borders::ALL)
                                .title(format!(" Feeds configurados en feeds.txt ({}) ", total_feeds)),
                        )
                        .highlight_style(
                            Style::default()
                                .bg(Color::Green)
                                .fg(Color::Black)
                                .add_modifier(Modifier::BOLD),
                        );

                    f.render_stateful_widget(feeds_list, chunks[1], &mut feed_list_state);
                }
                _ => {
                    let main_chunks = Layout::default()
                        .direction(Direction::Horizontal)
                        .constraints([
                            Constraint::Percentage(25),
                            Constraint::Percentage(42),
                            Constraint::Percentage(33),
                        ])
                        .split(chunks[1]);

                    // Left Tree Manager
                    let tree_items: Vec<ListItem> = tree_nodes
                        .iter()
                        .map(|node| match node {
                            TreeNode::All => ListItem::new(Line::from(vec![
                                Span::styled("★ ", Style::default().fg(Color::Yellow)),
                                Span::styled(
                                    format!("Todos ({})", total_feeds),
                                    Style::default().add_modifier(Modifier::BOLD),
                                ),
                            ])),
                            TreeNode::Topic {
                                name,
                                count,
                                expanded,
                            } => {
                                let icon = if *expanded { "▾ " } else { "▸ " };
                                ListItem::new(Line::from(vec![
                                    Span::styled(icon, Style::default().fg(Color::Cyan)),
                                    Span::styled(
                                        format!("{} ({})", name, count),
                                        Style::default()
                                            .fg(Color::Cyan)
                                            .add_modifier(Modifier::BOLD),
                                    ),
                                ]))
                            }
                            TreeNode::Feed { url, .. } => ListItem::new(Line::from(vec![
                                Span::styled("  ├─ ", Style::default().fg(Color::DarkGray)),
                                Span::raw(short_feed_label(url)),
                            ])),
                        })
                        .collect();

                    let tree_border_color = if focus == FocusPane::Tree {
                        Color::Cyan
                    } else {
                        Color::DarkGray
                    };
                    let tree_list = List::new(tree_items)
                        .block(
                            Block::default()
                                .borders(Borders::ALL)
                                .title(" Temas / Feeds ")
                                .border_style(Style::default().fg(tree_border_color)),
                        )
                        .highlight_style(
                            Style::default()
                                .bg(if focus == FocusPane::Tree {
                                    Color::Blue
                                } else {
                                    Color::DarkGray
                                })
                                .fg(Color::White)
                                .add_modifier(Modifier::BOLD),
                        );
                    f.render_stateful_widget(tree_list, main_chunks[0], &mut tree_state);

                    // Center Articles List
                    let articles_title = match &selected_node {
                        TreeNode::All => format!(" Artículos ({}) ", filtered.len()),
                        TreeNode::Topic { name, .. } => {
                            format!(" {} ({}) ", name, filtered.len())
                        }
                        TreeNode::Feed { url, .. } => {
                            format!(" {} ({}) ", short_feed_label(url), filtered.len())
                        }
                    };
                    let articles_border_color = if focus == FocusPane::Articles {
                        Color::Cyan
                    } else {
                        Color::DarkGray
                    };

                    let items: Vec<ListItem> = filtered
                        .iter()
                        .map(|art| {
                            let line = Line::from(vec![
                                Span::styled(
                                    format!("[{}] ", art.published.format("%H:%M")),
                                    Style::default().fg(Color::DarkGray),
                                ),
                                Span::styled(
                                    format!("{}: ", art.feed_title),
                                    Style::default().fg(Color::Green),
                                ),
                                Span::raw(&art.title),
                            ]);
                            ListItem::new(line)
                        })
                        .collect();

                    let list = List::new(items)
                        .block(
                            Block::default()
                                .borders(Borders::ALL)
                                .title(articles_title)
                                .border_style(Style::default().fg(articles_border_color)),
                        )
                        .highlight_style(
                            Style::default()
                                .bg(if focus == FocusPane::Articles {
                                    Color::Blue
                                } else {
                                    Color::DarkGray
                                })
                                .fg(Color::White)
                                .add_modifier(Modifier::BOLD),
                        );

                    f.render_stateful_widget(list, main_chunks[1], &mut list_state);

                    // Right Preview Pane
                    let detail_text = if let Some(idx) = list_state.selected() {
                        if let Some(art) = filtered.get(idx) {
                            format!(
                                "FUENTE: {}\nFECHA:  {}\nENLACE: {}\n\n{}",
                                art.feed_title,
                                art.published.format("%Y-%m-%d %H:%M UTC"),
                                art.link,
                                art.summary
                            )
                        } else {
                            "Sin resultados para el filtro actual.".to_string()
                        }
                    } else {
                        "Esperando artículos del demonio...".to_string()
                    };

                    let detail = Paragraph::new(detail_text)
                        .wrap(Wrap { trim: true })
                        .scroll((preview_scroll, 0))
                        .block(Block::default().borders(Borders::ALL).title(" Vista Previa (J/K scroll) "));
                    f.render_widget(detail, main_chunks[2]);
                }
            }

            let status_bar = Paragraph::new(current_status)
                .style(Style::default().bg(Color::DarkGray).fg(Color::White));
            f.render_widget(status_bar, chunks[2]);
        })?;

        let selected_url = list_state
            .selected()
            .and_then(|idx| filtered.get(idx))
            .map(|art| art.link.clone());

        drop(all_articles);

        if event::poll(Duration::from_millis(200))? {
            if let Event::Key(key) = event::read()? {
                if key.kind != KeyEventKind::Press {
                    continue;
                }

                match mode {
                    InputMode::Filter => match key.code {
                        KeyCode::Enter => mode = InputMode::Normal,
                        KeyCode::Esc => {
                            search_query.clear();
                            mode = InputMode::Normal;
                            list_state.select(Some(0));
                        }
                        KeyCode::Backspace => {
                            search_query.pop();
                            list_state.select(Some(0));
                        }
                        KeyCode::Char(c) => {
                            search_query.push(c);
                            list_state.select(Some(0));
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
                                match add_feed(
                                    &feed_input,
                                    topic_clone.as_deref(),
                                    &urls,
                                    &mut feed_groups,
                                )
                                .await
                                {
                                    Ok(true) => {
                                        *status_msg.write().await =
                                            format!("Feed agregado: {}", feed_input.trim());
                                        refresh_notify.notify_one();
                                    }
                                    Ok(false) => {
                                        *status_msg.write().await =
                                            "URL vacía o ya existente en feeds.txt.".to_string();
                                    }
                                    Err(e) => {
                                        *status_msg.write().await =
                                            format!("Error guardando feeds.txt: {}", e);
                                    }
                                }
                                feed_input.clear();
                                mode = if return_to_manage {
                                    InputMode::ManageFeeds
                                } else {
                                    InputMode::Normal
                                };
                            }
                            KeyCode::Esc => {
                                feed_input.clear();
                                mode = if return_to_manage {
                                    InputMode::ManageFeeds
                                } else {
                                    InputMode::Normal
                                };
                            }
                            KeyCode::Backspace => {
                                feed_input.pop();
                            }
                            KeyCode::Char(c) => {
                                feed_input.push(c);
                            }
                            _ => {}
                        }
                    }
                    InputMode::EditFeed { index } => match key.code {
                        KeyCode::Enter => {
                            if let Some(old_url) = current_feeds.get(index) {
                                match replace_feed(old_url, &feed_input, &urls, &mut feed_groups)
                                    .await
                                {
                                    Ok(true) => {
                                        *status_msg.write().await =
                                            format!("Feed actualizado: {}", feed_input.trim());
                                        refresh_notify.notify_one();
                                    }
                                    Ok(false) => {
                                        *status_msg.write().await =
                                            "URL vacía, edición cancelada.".to_string();
                                    }
                                    Err(e) => {
                                        *status_msg.write().await =
                                            format!("Error editando feeds.txt: {}", e);
                                    }
                                }
                            }
                            feed_input.clear();
                            mode = InputMode::ManageFeeds;
                        }
                        KeyCode::Esc => {
                            feed_input.clear();
                            mode = InputMode::ManageFeeds;
                        }
                        KeyCode::Backspace => {
                            feed_input.pop();
                        }
                        KeyCode::Char(c) => {
                            feed_input.push(c);
                        }
                        _ => {}
                    },
                    InputMode::ManageFeeds => match key.code {
                        KeyCode::Esc | KeyCode::Char('f') | KeyCode::Char('q') => {
                            mode = InputMode::Normal;
                        }
                        KeyCode::Char('a') => {
                            feed_input.clear();
                            mode = InputMode::AddFeed {
                                return_to_manage: true,
                                target_topic: None,
                            };
                        }
                        KeyCode::Char('e') => {
                            if let Some(idx) = feed_list_state.selected() {
                                if let Some(url) = current_feeds.get(idx) {
                                    feed_input = url.clone();
                                    mode = InputMode::EditFeed { index: idx };
                                }
                            }
                        }
                        KeyCode::Char('d') | KeyCode::Delete => {
                            if let Some(idx) = feed_list_state.selected() {
                                if let Some(url) = current_feeds.get(idx) {
                                    match remove_feed(url, &urls, &mut feed_groups).await {
                                        Ok(()) => {
                                            *status_msg.write().await =
                                                format!("Feed eliminado: {}", url);
                                        }
                                        Err(e) => {
                                            *status_msg.write().await =
                                                format!("Error eliminando feed: {}", e);
                                        }
                                    }
                                }
                            }
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            if total_feeds > 0 {
                                let i = feed_list_state.selected().unwrap_or(0);
                                feed_list_state.select(Some((i + 1).min(total_feeds - 1)));
                            }
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            if total_feeds > 0 {
                                let i = feed_list_state.selected().unwrap_or(0);
                                feed_list_state.select(Some(i.saturating_sub(1)));
                            }
                        }
                        _ => {}
                    },
                    InputMode::Normal => match key.code {
                        KeyCode::Char('q') => break,
                        KeyCode::Tab => {
                            focus = match focus {
                                FocusPane::Tree => FocusPane::Articles,
                                FocusPane::Articles => FocusPane::Tree,
                            };
                        }
                        KeyCode::Left | KeyCode::Char('h') => {
                            focus = FocusPane::Tree;
                        }
                        KeyCode::Right | KeyCode::Char('l') => {
                            focus = FocusPane::Articles;
                        }
                        KeyCode::Char('/') => mode = InputMode::Filter,
                        KeyCode::Char('a') => {
                            feed_input.clear();
                            let target_topic = match &selected_node {
                                TreeNode::Topic { name, .. } => Some(name.clone()),
                                TreeNode::Feed { topic, .. } => Some(topic.clone()),
                                TreeNode::All => None,
                            };
                            mode = InputMode::AddFeed {
                                return_to_manage: false,
                                target_topic,
                            };
                        }
                        KeyCode::Char('f') => {
                            mode = InputMode::ManageFeeds;
                        }
                        KeyCode::Char('r') => {
                            refresh_notify.notify_one();
                            *status_msg.write().await = "Sincronización manual solicitada...".into();
                        }
                        _ => match focus {
                            FocusPane::Tree => match key.code {
                                KeyCode::Down | KeyCode::Char('j') => {
                                    if !tree_nodes.is_empty() {
                                        let i = tree_state.selected().unwrap_or(0);
                                        tree_state.select(Some((i + 1).min(tree_nodes.len() - 1)));
                                        list_state.select(Some(0));
                                    }
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    if !tree_nodes.is_empty() {
                                        let i = tree_state.selected().unwrap_or(0);
                                        tree_state.select(Some(i.saturating_sub(1)));
                                        list_state.select(Some(0));
                                    }
                                }
                                KeyCode::Enter | KeyCode::Char(' ') => match &selected_node {
                                    TreeNode::Topic { name, .. } => {
                                        if !collapsed_topics.remove(name) {
                                            collapsed_topics.insert(name.clone());
                                        }
                                    }
                                    TreeNode::All | TreeNode::Feed { .. } => {
                                        focus = FocusPane::Articles;
                                    }
                                },
                                KeyCode::Char('d') | KeyCode::Delete => {
                                    if let TreeNode::Feed { url, .. } = &selected_node {
                                        match remove_feed(url, &urls, &mut feed_groups).await {
                                            Ok(()) => {
                                                *status_msg.write().await =
                                                    format!("Feed eliminado: {}", url);
                                            }
                                            Err(e) => {
                                                *status_msg.write().await =
                                                    format!("Error eliminando feed: {}", e);
                                            }
                                        }
                                    }
                                }
                                _ => {}
                            },
                            FocusPane::Articles => match key.code {
                                KeyCode::Enter | KeyCode::Char('o') => {
                                    if let Some(url) = &selected_url {
                                        open_in_browser(url);
                                        *status_msg.write().await = format!("Abriendo: {}", url);
                                    }
                                }
                                KeyCode::Down | KeyCode::Char('j') => {
                                    move_selection(&mut list_state, 1, total_items);
                                    preview_scroll = 0;
                                }
                                KeyCode::Up | KeyCode::Char('k') => {
                                    move_selection(&mut list_state, -1, total_items);
                                    preview_scroll = 0;
                                }
                                KeyCode::PageDown => {
                                    move_selection(&mut list_state, 10, total_items);
                                    preview_scroll = 0;
                                }
                                KeyCode::PageUp => {
                                    move_selection(&mut list_state, -10, total_items);
                                    preview_scroll = 0;
                                }
                                KeyCode::Char('d')
                                    if key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    move_selection(&mut list_state, 10, total_items);
                                    preview_scroll = 0;
                                }
                                KeyCode::Char('u')
                                    if key.modifiers.contains(KeyModifiers::CONTROL) =>
                                {
                                    move_selection(&mut list_state, -10, total_items);
                                    preview_scroll = 0;
                                }
                                KeyCode::Char('g') | KeyCode::Home => {
                                    if total_items > 0 {
                                        list_state.select(Some(0));
                                        preview_scroll = 0;
                                    }
                                }
                                KeyCode::Char('G') | KeyCode::End => {
                                    if total_items > 0 {
                                        list_state.select(Some(total_items - 1));
                                        preview_scroll = 0;
                                    }
                                }
                                KeyCode::Char('J') => {
                                    preview_scroll = preview_scroll.saturating_add(2);
                                }
                                KeyCode::Char('K') => {
                                    preview_scroll = preview_scroll.saturating_sub(2);
                                }
                                _ => {}
                            },
                        },
                    },
                }
            }
        }
    }

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    Ok(())
}
