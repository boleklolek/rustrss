use crate::fetcher::Article;
use crate::tui::state::{short_feed_label, AppState, FocusPane, InputMode, MarkFilter, TreeNode};
use ratatui::{
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{
        Block, BorderType, Borders, Clear, List, ListItem, Paragraph, Scrollbar,
        ScrollbarOrientation, ScrollbarState, Wrap,
    },
    Frame,
};
use std::collections::HashMap;

pub struct UiMetrics<'a> {
    pub unread_by_feed: &'a HashMap<&'a str, usize>,
    pub total_unread: usize,
    pub total_important: usize,
    pub total_saved: usize,
}

fn centered_rect(percent_x: u16, percent_y: u16, r: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

fn centered_fixed_height(percent_x: u16, height: u16, r: Rect) -> Rect {
    let v_pad = r.height.saturating_sub(height) / 2;
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(v_pad),
            Constraint::Length(height.min(r.height)),
            Constraint::Min(0),
        ])
        .split(r);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vertical[1])[1]
}

pub fn draw_ui(
    f: &mut Frame,
    state: &mut AppState,
    tree_nodes: &[TreeNode],
    selected_node: &TreeNode,
    filtered: &[&Article],
    current_feeds: &[String],
    current_status: &str,
    metrics: &UiMetrics<'_>,
) {
    let area = f.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(10),
            Constraint::Length(1),
        ])
        .split(area);

    let (top_title, top_text, top_color) = match &state.mode {
        InputMode::Filter => (
            " Filtro en vivo (Enter fijar, Esc limpiar) ".to_string(),
            format!("{}█", state.search_query),
            Color::Yellow,
        ),
        InputMode::ManageFeeds => (
            " [Gestor feeds.txt] j/k mover | a agregar | e editar URL | d eliminar | Esc/f/q volver "
                .to_string(),
            String::new(),
            Color::Green,
        ),
        _ => match state.focus {
            FocusPane::Tree => (
                " [Árbol] j/k mover | Enter/Esp expandir | a agregar | e editar tag | d borrar | Tab artículos | '?' ayuda "
                    .to_string(),
                state.search_query.clone(),
                Color::Cyan,
            ),
            FocusPane::Articles => (
                " [Artículos] j/k sig | g/G PgUp/PgDn | J/K scroll | o abrir | m leído | i ★ | s ⚑ | v vista | '/' buscar | '?' ayuda "
                    .to_string(),
                state.search_query.clone(),
                Color::Cyan,
            ),
        },
    };

    let top_box = Paragraph::new(top_text).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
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
                        .border_type(BorderType::Rounded)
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
            let constraints = if area.width < 100 {
                [
                    Constraint::Percentage(26),
                    Constraint::Percentage(42),
                    Constraint::Percentage(32),
                ]
            } else {
                [
                    Constraint::Percentage(24),
                    Constraint::Percentage(42),
                    Constraint::Percentage(34),
                ]
            };

            let main_chunks = Layout::default()
                .direction(Direction::Horizontal)
                .constraints(constraints)
                .split(chunks[1]);

            // Left Tree Manager with unread counters
            let tree_items: Vec<ListItem> = tree_nodes
                .iter()
                .map(|node| match node {
                    TreeNode::All => ListItem::new(Line::from(vec![
                        Span::styled("★ ", Style::default().fg(Color::Yellow)),
                        Span::styled("Todos ", Style::default().add_modifier(Modifier::BOLD)),
                        Span::styled(
                            format!("({})", metrics.total_unread),
                            Style::default().fg(if metrics.total_unread > 0 {
                                Color::Yellow
                            } else {
                                Color::DarkGray
                            }),
                        ),
                    ])),
                    TreeNode::Topic {
                        name,
                        count,
                        expanded,
                    } => {
                        let icon = if *expanded { "▾ " } else { "▸ " };
                        let topic_unread: usize = state
                            .feed_groups
                            .iter()
                            .find(|g| &g.topic == name)
                            .map(|g| {
                                g.feeds
                                    .iter()
                                    .filter_map(|u| metrics.unread_by_feed.get(u.as_str()))
                                    .sum()
                            })
                            .unwrap_or(0);
                        let badge = if topic_unread > 0 {
                            format!(" ({})", topic_unread)
                        } else {
                            format!(" [{}]", count)
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled(icon, Style::default().fg(Color::Cyan)),
                            Span::styled(
                                name.as_str(),
                                Style::default()
                                    .fg(Color::Cyan)
                                    .add_modifier(Modifier::BOLD),
                            ),
                            Span::styled(
                                badge,
                                Style::default().fg(if topic_unread > 0 {
                                    Color::Yellow
                                } else {
                                    Color::DarkGray
                                }),
                            ),
                        ]))
                    }
                    TreeNode::Feed { url, .. } => {
                        let unread = metrics
                            .unread_by_feed
                            .get(url.as_str())
                            .copied()
                            .unwrap_or(0);
                        let mut spans = vec![
                            Span::styled("  ├─ ", Style::default().fg(Color::DarkGray)),
                            Span::styled(
                                short_feed_label(url),
                                Style::default().fg(if unread > 0 {
                                    Color::White
                                } else {
                                    Color::DarkGray
                                }),
                            ),
                        ];
                        if unread > 0 {
                            spans.push(Span::styled(
                                format!(" ({})", unread),
                                Style::default().fg(Color::Green),
                            ));
                        }
                        ListItem::new(Line::from(spans))
                    }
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
                        .border_type(BorderType::Rounded)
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

            // Center Articles List + Scrollbar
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
                        .border_type(BorderType::Rounded)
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

            if !filtered.is_empty() {
                let mut sb_state = ScrollbarState::new(filtered.len())
                    .position(state.list_state.selected().unwrap_or(0));
                f.render_stateful_widget(
                    Scrollbar::new(ScrollbarOrientation::VerticalRight)
                        .begin_symbol(None)
                        .end_symbol(None),
                    main_chunks[1],
                    &mut sb_state,
                );
            }

            // Right Styled Preview Pane + Scrollbar
            let detail_lines: Vec<Line> = if let Some(idx) = state.list_state.selected() {
                if let Some(art) = filtered.get(idx) {
                    let mark = state.marks.get(&art.id);
                    let mut estado_spans = vec![Span::styled(
                        if mark.read { "✓ Leído" } else { "● Por leer" },
                        Style::default().fg(if mark.read {
                            Color::DarkGray
                        } else {
                            Color::Green
                        }),
                    )];
                    if mark.important {
                        estado_spans.push(Span::raw("  "));
                        estado_spans.push(Span::styled(
                            "★ Importante",
                            Style::default().fg(Color::Yellow),
                        ));
                    }
                    if mark.saved {
                        estado_spans.push(Span::raw("  "));
                        estado_spans.push(Span::styled(
                            "⚑ Guardado",
                            Style::default().fg(Color::Magenta),
                        ));
                    }

                    let mut lines = vec![
                        Line::from(Span::styled(
                            art.title.as_str(),
                            Style::default()
                                .fg(Color::White)
                                .add_modifier(Modifier::BOLD),
                        )),
                        Line::from(""),
                        Line::from(vec![
                            Span::styled("Fuente: ", Style::default().fg(Color::DarkGray)),
                            Span::styled(
                                art.feed_title.as_str(),
                                Style::default().fg(Color::Green),
                            ),
                        ]),
                        Line::from(vec![
                            Span::styled("Fecha:  ", Style::default().fg(Color::DarkGray)),
                            Span::raw(art.published.format("%Y-%m-%d %H:%M UTC").to_string()),
                        ]),
                        Line::from({
                            let mut row = vec![Span::styled(
                                "Estado: ",
                                Style::default().fg(Color::DarkGray),
                            )];
                            row.extend(estado_spans);
                            row
                        }),
                        Line::from(vec![
                            Span::styled("Enlace: ", Style::default().fg(Color::DarkGray)),
                            Span::styled(
                                art.link.as_str(),
                                Style::default()
                                    .fg(Color::Cyan)
                                    .add_modifier(Modifier::UNDERLINED),
                            ),
                        ]),
                        Line::from(Span::styled(
                            "────────────────────────────────────────",
                            Style::default().fg(Color::DarkGray),
                        )),
                    ];
                    if art.summary.is_empty() {
                        lines.push(Line::from(Span::styled(
                            "(Sin resumen disponible — presiona 'o' o Enter para abrir en el navegador)",
                            Style::default().fg(Color::DarkGray),
                        )));
                    } else {
                        lines.push(Line::from(art.summary.as_str()));
                    }
                    lines
                } else {
                    vec![Line::from("Sin resultados para el filtro actual.")]
                }
            } else {
                vec![Line::from("Esperando artículos del demonio...")]
            };

            let detail_line_count = detail_lines.len().max(1);
            let detail = Paragraph::new(detail_lines)
                .wrap(Wrap { trim: true })
                .scroll((state.preview_scroll, 0))
                .block(
                    Block::default()
                        .borders(Borders::ALL)
                        .border_type(BorderType::Rounded)
                        .title(" Vista Previa (J/K scroll) ")
                        .border_style(Style::default().fg(Color::DarkGray)),
                );
            f.render_widget(detail, main_chunks[2]);

            let mut preview_sb = ScrollbarState::new(detail_line_count)
                .position(state.preview_scroll as usize);
            f.render_stateful_widget(
                Scrollbar::new(ScrollbarOrientation::VerticalRight)
                    .begin_symbol(None)
                    .end_symbol(None),
                main_chunks[2],
                &mut preview_sb,
            );
        }
    }

    // Floating Modals
    match &state.mode {
        InputMode::Help => {
            let popup = centered_rect(76, 78, area);
            f.render_widget(Clear, popup);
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
  J / K (Shift)      Scroll abajo / arriba en Vista Previa (o rueda del ratón)
  Enter / o          Abrir en navegador y marcar como leído
  m / M              Alternar leído-por leer / Marcar todo visible leído
  i / *              Marcar o desmarcar como Importante (★)
  s                  Guardar o quitar de Por leer después (⚑)
  d / Supr           Eliminar el feed del artículo (con confirmación)

GLOBALES Y GESTOR DE FEEDS ('f')
  Tab / h / l / ←/→  Cambiar foco entre Árbol y Artículos (o clic con ratón)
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
                        .border_type(BorderType::Rounded)
                        .title(" Ayuda — Atajos por zona (Esc / '?' / Enter para cerrar) ")
                        .border_style(Style::default().fg(Color::Magenta)),
                );
            f.render_widget(help, popup);
        }
        InputMode::ConfirmDeleteFeed { label, .. } => {
            let popup = centered_fixed_height(64, 5, area);
            f.render_widget(Clear, popup);
            let msg = Paragraph::new(vec![
                Line::from(Span::styled(
                    format!("¿Eliminar '{}'?", label),
                    Style::default().add_modifier(Modifier::BOLD),
                )),
                Line::from(Span::styled(
                    "Presiona 's' / 'y' / Enter para confirmar, o Esc / 'n' para cancelar.",
                    Style::default().fg(Color::Yellow),
                )),
            ])
            .wrap(Wrap { trim: true })
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(" Confirmar eliminación ")
                    .border_style(Style::default().fg(Color::Red)),
            );
            f.render_widget(msg, popup);
        }
        InputMode::AddFeed { target_topic, .. } => {
            let popup = centered_fixed_height(68, 4, area);
            f.render_widget(Clear, popup);
            let title = match target_topic {
                Some(t) => format!(" Paso 1/2 — URL RSS (tema '{}') ", t),
                None => " Paso 1/2 — URL RSS ".to_string(),
            };
            let input = Paragraph::new(format!("{}█", state.feed_input)).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(title)
                    .border_style(Style::default().fg(Color::Yellow)),
            );
            f.render_widget(input, popup);
        }
        InputMode::AddFeedTopic { .. } => {
            let popup = centered_fixed_height(68, 4, area);
            f.render_widget(Clear, popup);
            let input = Paragraph::new(format!("{}█", state.feed_input)).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(" Paso 2/2 — Tema / Categoría (vacío = 'General', Enter guardar) ")
                    .border_style(Style::default().fg(Color::Yellow)),
            );
            f.render_widget(input, popup);
        }
        InputMode::EditFeed { .. } => {
            let popup = centered_fixed_height(68, 4, area);
            f.render_widget(Clear, popup);
            let input = Paragraph::new(format!("{}█", state.feed_input)).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(" Editar URL RSS (Enter guardar, Esc cancelar) ")
                    .border_style(Style::default().fg(Color::Yellow)),
            );
            f.render_widget(input, popup);
        }
        InputMode::RenameTopic { old_topic } => {
            let popup = centered_fixed_height(64, 4, area);
            f.render_widget(Clear, popup);
            let input = Paragraph::new(format!("{}█", state.feed_input)).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(format!(" Renombrar categoría '{}' ", old_topic))
                    .border_style(Style::default().fg(Color::Yellow)),
            );
            f.render_widget(input, popup);
        }
        InputMode::MoveFeedTopic { url } => {
            let popup = centered_fixed_height(64, 4, area);
            f.render_widget(Clear, popup);
            let input = Paragraph::new(format!("{}█", state.feed_input)).block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_type(BorderType::Rounded)
                    .title(format!(" Categoría para '{}' ", short_feed_label(url)))
                    .border_style(Style::default().fg(Color::Yellow)),
            );
            f.render_widget(input, popup);
        }
        _ => {}
    }

    // Bottom status bar (left: sync/feedback, right: counters)
    let right_pill = format!(
        " Por leer: {} | ★ {} | ⚑ {} ",
        metrics.total_unread, metrics.total_important, metrics.total_saved
    );
    let bottom_chunks = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Min(10),
            Constraint::Length(right_pill.chars().count() as u16 + 1),
        ])
        .split(chunks[2]);

    let status_bar = Paragraph::new(current_status)
        .style(Style::default().bg(Color::DarkGray).fg(Color::White));
    f.render_widget(status_bar, bottom_chunks[0]);

    let counters_bar = Paragraph::new(right_pill).style(
        Style::default()
            .bg(Color::Blue)
            .fg(Color::White)
            .add_modifier(Modifier::BOLD),
    );
    f.render_widget(counters_bar, bottom_chunks[1]);
}
