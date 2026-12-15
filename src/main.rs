mod fetcher;
mod tui;

use chrono::Utc;
use fetcher::{Article, FetcherEngine};
use std::env;
use std::sync::Arc;
use std::time::Duration;
use tokio::fs;
use tokio::sync::{mpsc, Notify, RwLock};
use tokio::time::interval;

#[derive(Clone, Debug)]
pub struct FeedGroup {
    pub topic: String,
    pub feeds: Vec<String>,
}

pub fn parse_feed_groups(content: &str) -> Vec<FeedGroup> {
    let mut groups: Vec<FeedGroup> = Vec::new();
    let mut current_topic = "General".to_string();

    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(header) = line.strip_prefix('#') {
            let topic = header.trim();
            if !topic.is_empty() {
                current_topic = topic.to_string();
            }
            continue;
        }
        if let Some(group) = groups.iter_mut().find(|g| g.topic == current_topic) {
            if !group.feeds.iter().any(|u| u == line) {
                group.feeds.push(line.to_string());
            }
        } else {
            groups.push(FeedGroup {
                topic: current_topic.clone(),
                feeds: vec![line.to_string()],
            });
        }
    }

    groups
}

pub fn parse_feeds(content: &str) -> Vec<String> {
    parse_feed_groups(content)
        .into_iter()
        .flat_map(|g| g.feeds)
        .collect()
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    let headless = args.iter().any(|a| a == "--headless" || a == "-c");

    let mut keywords = Vec::new();
    if let Some(pos) = args.iter().position(|a| a == "--filter" || a == "-f") {
        keywords.extend_from_slice(&args[pos + 1..]);
    }

    let raw_feeds = fs::read_to_string("feeds.txt").await.unwrap_or_default();
    let initial_urls = parse_feeds(&raw_feeds);

    let urls: Arc<RwLock<Vec<String>>> = Arc::new(RwLock::new(initial_urls));
    let articles: Arc<RwLock<Vec<Article>>> = Arc::new(RwLock::new(Vec::new()));
    let initial_count = urls.read().await.len();
    let status_msg = Arc::new(RwLock::new(format!(
        "Iniciando demonio para {} feeds...",
        initial_count
    )));

    let engine = Arc::new(FetcherEngine::new(20, keywords, "seen_ids.txt").await);
    let refresh_notify = Arc::new(Notify::new());

    let bg_articles = articles.clone();
    let bg_status = status_msg.clone();
    let bg_urls = urls.clone();
    let bg_notify = refresh_notify.clone();

    tokio::spawn(async move {
        let mut ticker = interval(Duration::from_secs(300));
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = bg_notify.notified() => {}
            }

            let current_urls = bg_urls.read().await.clone();
            if current_urls.is_empty() {
                *bg_status.write().await =
                    "Sin feeds configurados. Presiona 'a' para agregar uno.".to_string();
                continue;
            }

            *bg_status.write().await = format!(
                "[{}] Sincronizando {} feeds...",
                Utc::now().format("%H:%M:%S"),
                current_urls.len()
            );

            let (tx, mut rx) = mpsc::channel::<Vec<Article>>(64);
            let eng = engine.clone();
            let urls_for_task = current_urls.clone();
            let fetch_handle = tokio::spawn(async move { eng.fetch_all(&urls_for_task, tx).await });

            let mut count = 0usize;
            while let Some(fresh) = rx.recv().await {
                count += fresh.len();

                if headless {
                    for art in &fresh {
                        println!(
                            "[{}] [{}] {} -> {}",
                            art.published.format("%Y-%m-%d %H:%M"),
                            art.feed_title,
                            art.title,
                            art.link
                        );
                    }
                }

                let mut store = bg_articles.write().await;
                store.extend(fresh);
                store.sort_by(|a, b| b.published.cmp(&a.published));
                if store.len() > 2000 {
                    store.truncate(2000);
                }
                let total_ram = store.len();
                drop(store);

                *bg_status.write().await = format!(
                    "[{}] Sincronizando... +{} nuevos | Total en RAM: {}",
                    Utc::now().format("%H:%M:%S"),
                    count,
                    total_ram
                );
            }

            let _ = fetch_handle.await;

            *bg_status.write().await = format!(
                "[{}] Última revisión: +{} nuevos | Total en RAM: {}",
                Utc::now().format("%H:%M:%S"),
                count,
                bg_articles.read().await.len()
            );
        }
    });

    if headless {
        println!(
            "Demonio RSS activo en modo consola ({} feeds). Ctrl+C para detener.",
            initial_count
        );
        tokio::signal::ctrl_c().await?;
    } else {
        tui::run_tui(articles, status_msg, urls, refresh_notify).await?;
    }

    Ok(())
}
