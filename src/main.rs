mod feeds_store;
mod fetcher;
mod marks;
mod tui;
mod updater;
mod web_gui;

use chrono::Utc;
use feeds_store::parse_feeds;
use fetcher::{load_articles_cache, save_articles_cache, Article, FetcherEngine};
use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs;
use tokio::sync::{mpsc, Notify, RwLock};
use tokio::time::interval;

#[derive(Debug, PartialEq, Eq)]
struct CliConfig {
    headless: bool,
    gui: bool,
    port: u16,
    show_version: bool,
    check_update: bool,
    run_update: bool,
    keywords: Vec<String>,
    feeds_path: PathBuf,
    state_path: PathBuf,
}

fn parse_cli_args(args: &[String]) -> CliConfig {
    let mut headless = false;
    let mut gui = false;
    let mut port: u16 = 7878;
    let mut show_version = false;
    let mut check_update = false;
    let mut run_update = false;
    let mut keywords = Vec::new();
    let mut feeds_path = PathBuf::from("feeds.txt");
    let mut state_path = PathBuf::from("seen_ids.txt");

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--headless" | "-c" => {
                headless = true;
                i += 1;
            }
            "--gui" | "-g" | "--web" => {
                gui = true;
                i += 1;
            }
            "--tui" => {
                gui = false;
                headless = false;
                i += 1;
            }
            "--port" => {
                if i + 1 < args.len() {
                    port = args[i + 1].parse().unwrap_or(7878);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "--version" | "-V" => {
                show_version = true;
                i += 1;
            }
            "--check-update" => {
                check_update = true;
                i += 1;
            }
            "--update" | "-u" => {
                run_update = true;
                i += 1;
            }
            "--filter" | "-f" => {
                i += 1;
                while i < args.len() && !args[i].starts_with('-') {
                    keywords.push(args[i].clone());
                    i += 1;
                }
            }
            "--feeds" => {
                if i + 1 < args.len() {
                    feeds_path = PathBuf::from(&args[i + 1]);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "--state" => {
                if i + 1 < args.len() {
                    state_path = PathBuf::from(&args[i + 1]);
                    i += 2;
                } else {
                    i += 1;
                }
            }
            _ => {
                i += 1;
            }
        }
    }

    CliConfig {
        headless,
        gui,
        port,
        show_version,
        check_update,
        run_update,
        keywords,
        feeds_path,
        state_path,
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = env::args().collect();
    let cli = parse_cli_args(&args);

    if cli.show_version {
        println!("{}", updater::current_version_string());
        return Ok(());
    }

    if cli.check_update {
        match updater::check_for_updates() {
            Ok(updater::UpdateStatus::UpToDate {
                local_short,
                latest_tag,
            }) => {
                println!(
                    "{} — ya estás actualizado ({}{}).",
                    updater::current_version_string(),
                    local_short,
                    latest_tag
                        .map(|t| format!(", tag {}", t))
                        .unwrap_or_default()
                );
            }
            Ok(updater::UpdateStatus::Available {
                behind,
                local_short,
                remote_short,
                latest_tag,
                changelog,
            }) => {
                println!(
                    "Actualización disponible: {} commit(s) nuevos ({} -> {}{}).",
                    behind,
                    local_short,
                    remote_short,
                    latest_tag
                        .map(|t| format!(", tag {}", t))
                        .unwrap_or_default()
                );
                if !changelog.is_empty() {
                    println!("\n{}\n", changelog);
                }
                println!("Ejecuta con '--update' para actualizar.");
            }
            Err(e) => {
                eprintln!("Error comprobando actualizaciones: {}", e);
                std::process::exit(1);
            }
        }
        return Ok(());
    }

    if cli.run_update {
        if let Err(e) = updater::run_self_update() {
            eprintln!("Error actualizando: {}", e);
            std::process::exit(1);
        }
        return Ok(());
    }

    let raw_feeds = fs::read_to_string(&cli.feeds_path).await.unwrap_or_default();
    let initial_urls = parse_feeds(&raw_feeds);

    let cache_path = cli.state_path.with_file_name("articles_cache.tsv");
    let marks_path = cli.state_path.with_file_name("article_marks.tsv");
    let initial_articles = if cli.headless {
        Vec::new()
    } else {
        let cached = load_articles_cache(&cache_path).await;
        if cached.is_empty() && cli.state_path.exists() {
            // Re-bootstrap cache if seen_ids.txt exists from before cache persistence
            let _ = fs::remove_file(&cli.state_path).await;
        }
        cached
    };

    let urls: Arc<RwLock<Vec<String>>> = Arc::new(RwLock::new(initial_urls));
    let articles: Arc<RwLock<Vec<Article>>> = Arc::new(RwLock::new(initial_articles));
    let initial_count = urls.read().await.len();
    let status_msg = Arc::new(RwLock::new(format!(
        "Iniciando demonio para {} feeds...",
        initial_count
    )));

    let engine = Arc::new(FetcherEngine::new(20, cli.keywords, &cli.state_path).await);
    let refresh_notify = Arc::new(Notify::new());
    let ui_dirty = Arc::new(AtomicBool::new(true));

    let bg_articles = articles.clone();
    let bg_status = status_msg.clone();
    let bg_urls = urls.clone();
    let bg_notify = refresh_notify.clone();
    let bg_dirty = ui_dirty.clone();
    let bg_cache_path = cache_path.clone();
    let headless = cli.headless;

    tokio::spawn(async move {
        let mut ticker = interval(Duration::from_secs(300));
        loop {
            tokio::select! {
                _ = ticker.tick() => {}
                _ = bg_notify.notified() => {}
            }

            let current_urls = bg_urls.read().await.clone();
            engine.prune_cache(&current_urls).await;

            if current_urls.is_empty() {
                *bg_status.write().await =
                    "Sin feeds configurados. Presiona 'a' para agregar uno.".to_string();
                bg_dirty.store(true, Ordering::Release);
                continue;
            }

            *bg_status.write().await = format!(
                "[{}] Sincronizando {} feeds...",
                Utc::now().format("%H:%M:%S"),
                current_urls.len()
            );
            bg_dirty.store(true, Ordering::Release);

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
                store.sort_unstable_by(|a, b| b.published.cmp(&a.published));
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
                bg_dirty.store(true, Ordering::Release);
            }

            let (_, error_count) = fetch_handle.await.unwrap_or((0, 0));

            if !headless && count > 0 {
                let snapshot = bg_articles.read().await.clone();
                let _ = save_articles_cache(&bg_cache_path, &snapshot).await;
            }

            *bg_status.write().await = format!(
                "[{}] Última revisión: +{} nuevos | {} errores | Total en RAM: {}",
                Utc::now().format("%H:%M:%S"),
                count,
                error_count,
                bg_articles.read().await.len()
            );
            bg_dirty.store(true, Ordering::Release);
        }
    });

    if headless {
        println!(
            "Demonio RSS activo en modo consola ({} feeds). Ctrl+C para detener.",
            initial_count
        );
        tokio::signal::ctrl_c().await?;
    } else if cli.gui {
        web_gui::run_web_gui(
            cli.port,
            cli.feeds_path,
            cache_path,
            marks_path,
            articles,
            status_msg,
            urls,
            refresh_notify,
        )
        .await?;
    } else {
        tui::run_tui(
            cli.feeds_path,
            cache_path,
            marks_path,
            articles,
            status_msg,
            urls,
            refresh_notify,
            ui_dirty,
        )
        .await?;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_cli_flags_without_swallowing_subsequent_flags() {
        let args: Vec<String> = vec![
            "rss_daemon",
            "--filter",
            "rust",
            "linux",
            "--headless",
            "--feeds",
            "/tmp/my_feeds.txt",
            "--state",
            "/tmp/seen.txt",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let cfg = parse_cli_args(&args);
        assert!(cfg.headless);
        assert!(!cfg.show_version);
        assert!(!cfg.check_update);
        assert!(!cfg.run_update);
        assert_eq!(cfg.keywords, vec!["rust", "linux"]);
        assert_eq!(cfg.feeds_path, PathBuf::from("/tmp/my_feeds.txt"));
        assert_eq!(cfg.state_path, PathBuf::from("/tmp/seen.txt"));

        let update_args: Vec<String> = vec!["rss_daemon", "--check-update", "--update", "-V"]
            .into_iter()
            .map(String::from)
            .collect();
        let ucfg = parse_cli_args(&update_args);
        assert!(ucfg.check_update);
        assert!(ucfg.run_update);
        assert!(ucfg.show_version);

        let gui_args: Vec<String> = vec!["rss_daemon", "--gui", "--port", "9090"]
            .into_iter()
            .map(String::from)
            .collect();
        let gcfg = parse_cli_args(&gui_args);
        assert!(gcfg.gui);
        assert_eq!(gcfg.port, 9090);
    }
}
