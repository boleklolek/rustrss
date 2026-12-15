use crate::fetcher::Article;
use crate::tui::state::{short_feed_label, AppState, FocusPane, InputMode, MarkFilter, TreeNode};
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
        InputMode::Help => (
            " Ayuda — Atajos por zona (Esc / '?' / Enter para volver) ".to_string(),
            "",
            Color::Magenta,
        ),
        InputMode::Normal => match state.focus {
            FocusPane::Tree => (
                " [Árbol] j/k mover | Enter/Esp expandir | a agregar | e editar tag | d borrar | Tab artículos | '?' ayuda | q salir "
                    .to_string(),
                state.search_query.as_str(),
                Color::Cyan,
            ),
            FocusPane::Articles => (
                " [Artículos] j/k sig | g/G PgUp/PgDn | J/K scroll | o abrir | m leído | i ★ | s ⚑ | v vista | '/' buscar | '?' ayuda "
                    .to_string(),
                state.search_query.as_str(),
                Color::Cyan,
            ),
        },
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
        InputMode::Help => {
            let help_text = "\
ZONA: TEMAS / FEEDS (árbol izquierdo)
  j / ↓ , k / ↑      Moverse por temas y feeds
  Enter / Espacio    Expandir/colapsar tema o ir a artículos
  a                  Agregar feed (Paso 1: URL, Paso 2: categoría/tag)
  e                  Renombrar categoría o cambiar tag del feed
  d / Supr           Eliminar feed o categoría completa (con confirmación)

ZONA: ARTÍCULOS (centro) Y VISTA PREVIA (derecha)
  j / ↓ , k / ↑      Siguiente / anterior noticia
  PgDn / Ctrl+d      Avanzar 10 noticias
  PgUp / Ctrl+u      Retroceder 10 noticias
  g / Inicio , G/Fin Ir a la primera / última noticia
  J / K (Shift)      Scroll abajo / arriba en Vista Previa
  Enter / o          Abrir en navegador y marcar como leído
  m / M              Alternar leído-por leer / Marcar todo visible leído
  i / *              Marcar o desmarcar como Importante (★)
  s                  Guardar o quitar de Por leer después (⚑)
  d / Supr           Eliminar el feed del artículo (con confirmación)

GLOBALES Y GESTOR DE FEEDS ('f')
  Tab / h / l / ←/→  Cambiar foco entre Árbol y Artículos
  /                  Filtro en vivo por título o fuente (Enter fija, Esc limpia)
  v                  Ciclar vista (Todos → Por leer → Importantes → Guardados → Leídos)
  r                  Sincronización manual inmediata
  f                  Abrir gestor completo de feeds.txt (a agregar, e editar, d borrar)
  ?                  Mostrar u ocultar esta ayuda
  q                  Salir";
            let help = Paragraph::new(help_text)
                .wrap(Wrap { trim: false })
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .title(" Atajos por zona ")
                        .border_style(Style::default().fg(Color::Magenta)),
                );
            f.render_widget(help, chunks[1]);
        }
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

            let filter_tag = if state.mark_filter == MarkFilter::All {
                String::new()
            } else {
                format!(" [{}]", state.mark_filter.label())
            };
            let articles_title = match selected_node {
                TreeNode::All => format!(" Artículos{} ({}) ", filter_tag, filtered.len()),
                TreeNode::Topic { name, .. } => {
                    format!(" {}{} ({}) ", name, filter_tag, filtered.len())
                }
                TreeNode::Feed { url, .. } => {
                    format!(
                        " {}{} ({}) ",
                        short_feed_label(url),
                        filter_tag,
                        filtered.len()
                    )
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
                    let mark = state.marks.get(&art.id);
                    let imp_span = if mark.important {
                        Span::styled("★ ", Style::default().fg(Color::Yellow))
                    } else {
                        Span::raw("  ")
                    };
                    let saved_span = if mark.saved {
                        Span::styled("⚑ ", Style::default().fg(Color::Magenta))
                    } else {
                        Span::raw("")
                    };
                    let read_span = if mark.read {
                        Span::styled("✓ ", Style::default().fg(Color::DarkGray))
                    } else {
                        Span::styled("● ", Style::default().fg(Color::Green))
                    };
                    let title_style = if mark.read {
                        Style::default().fg(Color::DarkGray)
                    } else {
                        Style::default().add_modifier(Modifier::BOLD)
                    };
                    let line = Line::from(vec![
                        imp_span,
                        saved_span,
                        read_span,
                        Span::styled(
                            format!("[{}] ", art.published.format("%H:%M")),
                            Style::default().fg(Color::DarkGray),
                        ),
                        Span::styled(
                            format!("{}: ", art.feed_title),
                            Style::default().fg(if mark.read {
                                Color::DarkGray
                            } else {
                                Color::Green
                            }),
                        ),
                        Span::styled(&art.title, title_style),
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
                    let mark = state.marks.get(&art.id);
                    let mut flags = Vec::new();
                    flags.push(if mark.read { "Leído" } else { "Por leer" });
                    if mark.important {
                        flags.push("★ Importante");
                    }
                    if mark.saved {
                        flags.push("⚑ Guardado");
                    }
                    format!(
                        "FUENTE: {}\nFECHA:  {}\nESTADO: {}\nENLACE: {}\n\n{}",
                        art.feed_title,
                        art.published.format("%Y-%m-%d %H:%M UTC"),
                        flags.join(" | "),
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
