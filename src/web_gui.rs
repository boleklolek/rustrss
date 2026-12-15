use crate::feeds_store::{
    add_feed, load_feed_groups, move_feed_to_topic, remove_feed, rename_topic, AddFeedOutcome,
};
use crate::fetcher::{save_articles_cache, Article};
use crate::marks::MarksStore;
use crate::updater::current_version_string;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify, RwLock};

const INDEX_HTML: &str = include_str!("../web/index.html");
const STYLES_CSS: &str = include_str!("../web/styles.css");
const APP_JS: &str = include_str!("../web/app.js");

pub struct WebContext {
    pub feeds_path: PathBuf,
    pub cache_path: PathBuf,
    pub articles: Arc<RwLock<Vec<Article>>>,
    pub status_msg: Arc<RwLock<String>>,
    pub urls: Arc<RwLock<Vec<String>>>,
    pub refresh_notify: Arc<Notify>,
    pub marks: Mutex<MarksStore>,
}

pub fn open_in_browser(url: &str) {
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

pub async fn run_web_gui(
    port: u16,
    feeds_path: PathBuf,
    cache_path: PathBuf,
    marks_path: PathBuf,
    articles: Arc<RwLock<Vec<Article>>>,
    status_msg: Arc<RwLock<String>>,
    urls: Arc<RwLock<Vec<String>>>,
    refresh_notify: Arc<Notify>,
) -> Result<(), Box<dyn std::error::Error>> {
    let addr = format!("127.0.0.1:{}", port);
    let listener = TcpListener::bind(&addr).await?;
    let url = format!("http://{}", addr);

    println!("Web GUI disponible en {} (Ctrl+C para detener).", url);
    open_in_browser(&url);

    let ctx = Arc::new(WebContext {
        feeds_path,
        cache_path,
        articles,
        status_msg,
        urls,
        refresh_notify,
        marks: Mutex::new(MarksStore::load(marks_path).await),
    });

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {
                break;
            }
            accept_res = listener.accept() => {
                if let Ok((stream, _)) = accept_res {
                    let ctx_clone = ctx.clone();
                    tokio::spawn(async move {
                        let _ = handle_connection(stream, ctx_clone).await;
                    });
                }
            }
        }
    }

    Ok(())
}

async fn read_http_request(stream: &mut TcpStream) -> Option<(String, String, Vec<u8>)> {
    let mut buf = Vec::with_capacity(4096);
    let mut tmp = [0u8; 2048];
    let header_end;

    loop {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            return None;
        }
        buf.extend_from_slice(&tmp[..n]);
        if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            header_end = pos + 4;
            break;
        }
        if buf.len() > 64 * 1024 {
            return None;
        }
    }

    let header_str = std::str::from_utf8(&buf[..header_end]).ok()?;
    let mut lines = header_str.lines();
    let request_line = lines.next()?;
    let mut parts = request_line.split_whitespace();
    let method = parts.next()?.to_string();
    let path = parts.next()?.split('?').next()?.to_string();

    let mut content_length = 0usize;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("content-length") {
                content_length = v.trim().parse().unwrap_or(0);
            }
        }
    }

    let mut body = buf[header_end..].to_vec();
    while body.len() < content_length {
        let n = stream.read(&mut tmp).await.ok()?;
        if n == 0 {
            break;
        }
        body.extend_from_slice(&tmp[..n]);
    }
    body.truncate(content_length);

    Some((method, path, body))
}

async fn write_response(
    stream: &mut TcpStream,
    status: &str,
    content_type: &str,
    body: &[u8],
) -> std::io::Result<()> {
    let headers = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        status,
        content_type,
        body.len()
    );
    stream.write_all(headers.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.flush().await
}

async fn handle_connection(mut stream: TcpStream, ctx: Arc<WebContext>) -> std::io::Result<()> {
    let Some((method, path, body)) = read_http_request(&mut stream).await else {
        return Ok(());
    };

    match (method.as_str(), path.as_str()) {
        ("GET", "/") | ("GET", "/index.html") => {
            write_response(&mut stream, "200 OK", "text/html; charset=utf-8", INDEX_HTML.as_bytes()).await
        }
        ("GET", "/styles.css") => {
            write_response(&mut stream, "200 OK", "text/css; charset=utf-8", STYLES_CSS.as_bytes()).await
        }
        ("GET", "/app.js") => {
            write_response(
                &mut stream,
                "200 OK",
                "application/javascript; charset=utf-8",
                APP_JS.as_bytes(),
            )
            .await
        }
        ("GET", "/api/state") => {
            let groups = load_feed_groups(&ctx.feeds_path).await;
            let status = ctx.status_msg.read().await.clone();
            let articles_guard = ctx.articles.read().await;
            let marks_guard = ctx.marks.lock().await;

            let groups_json: Vec<Value> = groups
                .iter()
                .map(|g| json!({ "topic": g.topic, "feeds": g.feeds }))
                .collect();

            let mut marks_map: HashMap<&str, Value> = HashMap::new();
            let articles_json: Vec<Value> = articles_guard
                .iter()
                .map(|a| {
                    let m = marks_guard.get(&a.id);
                    if !m.is_empty() {
                        marks_map.insert(
                            a.id.as_str(),
                            json!({
                                "read": m.read,
                                "saved": m.saved,
                                "important": m.important,
                            }),
                        );
                    }
                    json!({
                        "id": a.id,
                        "feed_url": a.feed_url.as_ref(),
                        "feed_title": a.feed_title,
                        "title": a.title,
                        "link": a.link,
                        "published": a.published.format("%Y-%m-%d %H:%M UTC").to_string(),
                        "summary": a.summary,
                    })
                })
                .collect();

            let payload = json!({
                "version": current_version_string(),
                "status": status,
                "groups": groups_json,
                "articles": articles_json,
                "marks": marks_map,
            });
            let bytes = serde_json::to_vec(&payload).unwrap_or_default();
            write_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes).await
        }
        ("POST", "/api/refresh") => {
            ctx.refresh_notify.notify_one();
            *ctx.status_msg.write().await = "Sincronización manual solicitada...".into();
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            )
            .await
        }
        ("POST", "/api/marks/toggle") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let id = parsed.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let field = parsed.get("field").and_then(|v| v.as_str()).unwrap_or("");
            let force_true = parsed
                .get("force_true")
                .and_then(|v| v.as_bool())
                .unwrap_or(false);

            if !id.is_empty() {
                let mut marks = ctx.marks.lock().await;
                match field {
                    "read" => {
                        if force_true {
                            marks.set_read(id, true);
                        } else {
                            marks.toggle_read(id);
                        }
                    }
                    "important" => {
                        marks.toggle_important(id);
                    }
                    "saved" => {
                        marks.toggle_saved(id);
                    }
                    _ => {}
                }
                let _ = marks.save().await;
            }
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            )
            .await
        }
        ("POST", "/api/marks/all-read") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let ids: Vec<String> = parsed
                .get("ids")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();

            if !ids.is_empty() {
                let mut marks = ctx.marks.lock().await;
                marks.mark_all_read(&ids);
                let _ = marks.save().await;
            }
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            )
            .await
        }
        ("POST", "/api/feeds/add") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let url = parsed.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let topic = parsed.get("topic").and_then(|v| v.as_str()).unwrap_or("General");
            let mut groups = load_feed_groups(&ctx.feeds_path).await;
            let resp = match add_feed(&ctx.feeds_path, url, Some(topic), &ctx.urls, &mut groups).await {
                Ok(AddFeedOutcome::Added) => {
                    ctx.refresh_notify.notify_one();
                    json!({ "ok": true })
                }
                Ok(AddFeedOutcome::InvalidUrl) => {
                    json!({ "ok": false, "error": "URL inválida (debe iniciar con http:// o https://)" })
                }
                Ok(AddFeedOutcome::Duplicate) => {
                    json!({ "ok": false, "error": "Ese feed ya existe en feeds.txt" })
                }
                Ok(AddFeedOutcome::Empty) => {
                    json!({ "ok": false, "error": "URL vacía" })
                }
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            let bytes = serde_json::to_vec(&resp).unwrap_or_default();
            write_response(&mut stream, "200 OK", "application/json; charset=utf-8", &bytes).await
        }
        ("POST", "/api/feeds/delete") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let to_delete: Vec<String> = parsed
                .get("urls")
                .and_then(|v| v.as_array())
                .map(|arr| {
                    arr.iter()
                        .filter_map(|x| x.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();

            let mut groups = load_feed_groups(&ctx.feeds_path).await;
            for target in &to_delete {
                let _ = remove_feed(&ctx.feeds_path, target, &ctx.urls, &mut groups).await;
            }
            let snapshot = {
                let mut store = ctx.articles.write().await;
                store.retain(|a| !to_delete.iter().any(|u| u == a.feed_url.as_ref()));
                store.clone()
            };
            let _ = save_articles_cache(&ctx.cache_path, &snapshot).await;

            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            )
            .await
        }
        ("POST", "/api/feeds/rename-topic") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let old_topic = parsed.get("old_topic").and_then(|v| v.as_str()).unwrap_or("");
            let new_topic = parsed.get("new_topic").and_then(|v| v.as_str()).unwrap_or("");
            let mut groups = load_feed_groups(&ctx.feeds_path).await;
            let _ = rename_topic(&ctx.feeds_path, old_topic, new_topic, &ctx.urls, &mut groups).await;
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            )
            .await
        }
        ("POST", "/api/feeds/move-topic") => {
            let parsed: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let url = parsed.get("url").and_then(|v| v.as_str()).unwrap_or("");
            let new_topic = parsed.get("new_topic").and_then(|v| v.as_str()).unwrap_or("General");
            let mut groups = load_feed_groups(&ctx.feeds_path).await;
            let _ = move_feed_to_topic(&ctx.feeds_path, url, new_topic, &ctx.urls, &mut groups).await;
            write_response(
                &mut stream,
                "200 OK",
                "application/json; charset=utf-8",
                br#"{"ok":true}"#,
            )
            .await
        }
        _ => write_response(&mut stream, "404 Not Found", "text/plain", b"Not Found").await,
    }
}
