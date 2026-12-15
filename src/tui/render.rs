use crate::fetcher::Article;
use crate::tui::state::{short_feed_label, AppState, FocusPane, InputMode, TreeNode};
use ratatui::{
    layout::{Constraint, Direction, Layout},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, Paragraph, Wrap},
    Frame,
};

pub fn draw_ui(
    f: &mut Frame,
    state: &mut AppState,
    tree_nodes: &[TreeNode],
    selected_node: &TreeNode,
    filtered: &[&Article],
    current_feeds: &[String],
    current_status: &str,
) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .split(f.area());

    let (top_title, top_text, top_color) = match &state.mode {
        InputMode::Filter => (
            " Filtro en vivo (Enter fijar, Esc limpiar) ".to_string(),
            state.search_query.as_str(),
            Color::Yellow,
        ),
        InputMode::AddFeed {
            target_topic: Some(topic),
            ..
        } => (
            format!(
                " Paso 1/2 - URL RSS (tema '{}', Enter siguiente, Esc cancelar) ",
                topic
            ),
            state.feed_input.as_str(),
            Color::Yellow,
        ),
        InputMode::AddFeed {
            target_topic: None, ..
        } => (
            " Paso 1/2 - URL RSS (Enter siguiente, Esc cancelar) ".to_string(),
            state.feed_input.as_str(),
            Color::Yellow,
        ),
        InputMode::AddFeedTopic { .. } => (
            " Paso 2/2 - Tema / Categoría para el árbol (vacío = 'General', Enter guardar, Esc cancelar) "
                .to_string(),
            state.feed_input.as_str(),
            Color::Yellow,
        ),
        InputMode::EditFeed { .. } => (
            " Editar URL RSS en feeds (Enter guardar, Esc cancelar) ".to_string(),
            state.feed_input.as_str(),
            Color::Yellow,
        ),
        InputMode::RenameTopic { old_topic } => (
            format!(
                " Renombrar categoría '{}' (Enter guardar, Esc cancelar) ",
                old_topic
            ),
            state.feed_input.as_str(),
            Color::Yellow,
        ),
        InputMode::MoveFeedTopic { url } => (
            format!(
                " Cambiar categoría/tag para '{}' (vacío = 'General', Enter guardar) ",
                short_feed_label(url)
            ),
            state.feed_input.as_str(),
            Color::Yellow,
        ),
        InputMode::ConfirmDeleteFeed { label, .. } => (
            format!(
                " ¿Eliminar feed '{}'? ('s'/'y'/Enter confirmar, Esc/'n' cancelar) ",
                label
            ),
            "",
            Color::Red,
        ),
        InputMode::ManageFeeds => (
            " Gestor de feeds | 'a' agregar | 'e' editar | 'd' eliminar | 'Esc'/'f' volver "
                .to_string(),
            "",
            Color::Green,
        ),
        InputMode::Normal => (
            " j/k sig/ant | Tab panel | '/' filtrar | 'a' agregar | 'd' eliminar | 'f' feeds | 'o' abrir | 'q' salir "
                .to_string(),
            state.search_query.as_str(),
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

    let total_feeds = current_feeds.len();

    match state.mode {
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
                        Span::raw(url.as_str()),
                    ]))
                })
                .collect();

            let feeds_list = List::new(feed_items)
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(format!(" Feeds configurados ({}) ", total_feeds)),
                )
                .highlight_style(
                    Style::default()
                        .bg(Color::Green)
                        .fg(Color::Black)
                        .add_modifier(Modifier::BOLD),
                );

            f.render_stateful_widget(feeds_list, chunks[1], &mut state.feed_list_state);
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

            let tree_border_color = if state.focus == FocusPane::Tree {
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
                        .bg(if state.focus == FocusPane::Tree {
                            Color::Blue
                        } else {
                            Color::DarkGray
                        })
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                );
            f.render_stateful_widget(tree_list, main_chunks[0], &mut state.tree_state);

            let articles_title = match selected_node {
                TreeNode::All => format!(" Artículos ({}) ", filtered.len()),
                TreeNode::Topic { name, .. } => format!(" {} ({}) ", name, filtered.len()),
                TreeNode::Feed { url, .. } => {
                    format!(" {} ({}) ", short_feed_label(url), filtered.len())
                }
            };
            let articles_border_color = if state.focus == FocusPane::Articles {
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
                        .bg(if state.focus == FocusPane::Articles {
                            Color::Blue
                        } else {
                            Color::DarkGray
                        })
                        .fg(Color::White)
                        .add_modifier(Modifier::BOLD),
                );

            f.render_stateful_widget(list, main_chunks[1], &mut state.list_state);

            let detail_text = if let Some(idx) = state.list_state.selected() {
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
                .scroll((state.preview_scroll, 0))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" Vista Previa (J/K scroll) "),
                );
            f.render_widget(detail, main_chunks[2]);
        }
    }

    let status_bar = Paragraph::new(current_status)
        .style(Style::default().bg(Color::DarkGray).fg(Color::White));
    f.render_widget(status_bar, chunks[2]);
}
