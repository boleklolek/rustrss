use chrono::{DateTime, TimeZone, Utc};
use feed_rs::parser;
use reqwest::{header, Client, StatusCode};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::fs;
use tokio::sync::{mpsc, RwLock, Semaphore};
use tokio::task::JoinSet;

const MAX_PERSISTED_IDS: usize = 10_000;

#[derive(Clone, Debug)]
pub struct Article {
    pub id: String,
    pub feed_url: Arc<str>,
    pub feed_title: String,
    pub title: String,
    pub link: String,
    pub published: DateTime<Utc>,
    pub summary: String,
}

#[derive(Default)]
struct FeedCache {
    etag: Option<String>,
    last_modified: Option<String>,
}

struct SeenStore {
    set: HashSet<String>,
    order: VecDeque<String>,
}

impl SeenStore {
    fn new() -> Self {
        Self {
            set: HashSet::with_capacity(MAX_PERSISTED_IDS),
            order: VecDeque::with_capacity(MAX_PERSISTED_IDS),
        }
    }

    fn contains(&self, id: &str) -> bool {
        self.set.contains(id)
    }

    fn insert(&mut self, id: String) {
        if self.set.contains(&id) {
            return;
        }
        if self.order.len() >= MAX_PERSISTED_IDS {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            }
        }
        self.set.insert(id.clone());
        self.order.push_back(id);
    }
}

pub struct FetcherEngine {
    client: Client,
    semaphore: Arc<Semaphore>,
    cache: RwLock<HashMap<String, FeedCache>>,
    seen_store: RwLock<SeenStore>,
    state_path: PathBuf,
    keywords: Vec<String>,
}

impl FetcherEngine {
    pub async fn new(
        max_concurrent: usize,
        keywords: Vec<String>,
        state_path: impl AsRef<Path>,
    ) -> Self {
        let client = Client::builder()
            .timeout(Duration::from_secs(6))
            .connect_timeout(Duration::from_secs(3))
            .user_agent("RustMinimalRSS/0.1")
            .pool_max_idle_per_host(2)
            .build()
            .expect("Error inicializando cliente HTTP");

        let path = state_path.as_ref().to_path_buf();
        let mut store = SeenStore::new();

        if let Ok(content) = fs::read_to_string(&path).await {
            for line in content.lines() {
                let clean = line.trim();
                if !clean.is_empty() {
                    store.insert(clean.to_string());
                }
            }
        }

        Self {
            client,
            semaphore: Arc::new(Semaphore::new(max_concurrent)),
            cache: RwLock::new(HashMap::new()),
            seen_store: RwLock::new(store),
            state_path: path,
            keywords: keywords.into_iter().map(|k| k.to_lowercase()).collect(),
        }
    }

    pub async fn fetch_all(
        &self,
        urls: &[String],
        tx: mpsc::Sender<Vec<Article>>,
    ) -> (usize, usize) {
        let mut set = JoinSet::new();

        for url in urls {
            let url = url.clone();
            let sem = self.semaphore.clone();
            let client = self.client.clone();

            let (etag, last_mod) = {
                let cache = self.cache.read().await;
                cache
                    .get(&url)
                    .map(|c| (c.etag.clone(), c.last_modified.clone()))
                    .unwrap_or((None, None))
            };

            set.spawn(async move {
                let Ok(_permit) = sem.acquire_owned().await else {
                    return FetchOutcome::Err;
                };
                Self::fetch_single(&client, &url, etag, last_mod).await
            });
        }

        let mut total_new = 0;
        let mut error_count = 0;

        while let Some(res) = set.join_next().await {
            match res {
                Ok(FetchOutcome::Ok(url, new_cache, parsed_articles)) => {
                    self.cache.write().await.insert(url, new_cache);

                    let mut batch = Vec::new();
                    {
                        let mut store = self.seen_store.write().await;
                        for art in parsed_articles {
                            if !store.contains(&art.id) && self.matches_filter(&art) {
                                store.insert(art.id.clone());
                                batch.push(art);
                            }
                        }
                    }

                    if !batch.is_empty() {
                        total_new += batch.len();
                        let _ = tx.send(batch).await;
                    }
                }
                Ok(FetchOutcome::NotModified) => {}
                Ok(FetchOutcome::Err) | Err(_) => {
                    error_count += 1;
                }
            }
        }

        if total_new > 0 {
            self.persist_seen_ids().await;
        }

        (total_new, error_count)
    }

    pub async fn prune_cache(&self, active_urls: &[String]) {
        let active: HashSet<&str> = active_urls.iter().map(String::as_str).collect();
        let mut cache = self.cache.write().await;
        cache.retain(|url, _| active.contains(url.as_str()));
    }

    async fn persist_seen_ids(&self) {
        let snapshot: String = {
            let store = self.seen_store.read().await;
            store
                .order
                .iter()
                .map(|id| id.as_str())
                .collect::<Vec<_>>()
                .join("\n")
        };

        let tmp_path = self.state_path.with_extension("tmp");
        if fs::write(&tmp_path, snapshot).await.is_ok() {
            let _ = fs::rename(&tmp_path, &self.state_path).await;
        }
    }

    async fn fetch_single(
        client: &Client,
        url: &str,
        etag: Option<String>,
        last_mod: Option<String>,
    ) -> FetchOutcome {
        let mut req = client.get(url);
        if let Some(tag) = &etag {
            req = req.header(header::IF_NONE_MATCH, tag);
        }
        if let Some(lm) = &last_mod {
            req = req.header(header::IF_MODIFIED_SINCE, lm);
        }

        let resp = match req.send().await {
            Ok(r) => r,
            Err(_) => return FetchOutcome::Err,
        };

        if resp.status() == StatusCode::NOT_MODIFIED {
            return FetchOutcome::NotModified;
        }
        if !resp.status().is_success() {
            return FetchOutcome::Err;
        }

        let next_etag = resp
            .headers()
            .get(header::ETAG)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
            .or(etag);

        let next_lm = resp
            .headers()
            .get(header::LAST_MODIFIED)
            .and_then(|v| v.to_str().ok())
            .map(String::from)
            .or(last_mod);

        let bytes = match resp.bytes().await {
            Ok(b) => b,
            Err(_) => return FetchOutcome::Err,
        };
        let feed = match parser::parse(&bytes[..]) {
            Ok(f) => f,
            Err(_) => return FetchOutcome::Err,
        };
        let feed_title = feed
            .title
            .map(|t| t.content)
            .unwrap_or_else(|| url.to_string());

        let feed_url: Arc<str> = Arc::from(url);

        let articles = feed
            .entries
            .into_iter()
            .map(|entry| {
                let link = entry
                    .links
                    .first()
                    .map(|l| l.href.clone())
                    .unwrap_or_default();
                let title = entry
                    .title
                    .map(|t| t.content)
                    .unwrap_or_else(|| "(Sin título)".into());
                let summary = entry
                    .summary
                    .map(|s| strip_html(&s.content))
                    .unwrap_or_default();
                let published = entry.published.or(entry.updated).unwrap_or_else(Utc::now);

                let raw_id = if entry.id.is_empty() {
                    format!("{}-{}", link, title)
                } else {
                    entry.id
                };
                let id = raw_id.replace(['\n', '\r'], " ");

                Article {
                    id,
                    feed_url: feed_url.clone(),
                    feed_title: feed_title.clone(),
                    title,
                    link,
                    published,
                    summary,
                }
            })
            .collect();

        FetchOutcome::Ok(
            url.to_string(),
            FeedCache {
                etag: next_etag,
                last_modified: next_lm,
            },
            articles,
        )
    }

    fn matches_filter(&self, article: &Article) -> bool {
        if self.keywords.is_empty() {
            return true;
        }
        let haystack = format!("{} {}", article.title, article.summary).to_lowercase();
        self.keywords.iter().any(|kw| haystack.contains(kw))
    }
}

enum FetchOutcome {
    Ok(String, FeedCache, Vec<Article>),
    NotModified,
    Err,
}

fn escape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

fn unescape_field(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub async fn load_articles_cache(path: &Path) -> Vec<Article> {
    let Ok(content) = fs::read_to_string(path).await else {
        return Vec::new();
    };
    let mut articles = Vec::new();
    for line in content.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if parts.len() != 7 {
            continue;
        }
        let Ok(ts) = parts[0].parse::<i64>() else {
            continue;
        };
        let Some(published) = Utc.timestamp_opt(ts, 0).single() else {
            continue;
        };
        articles.push(Article {
            published,
            feed_url: Arc::from(unescape_field(parts[1])),
            feed_title: unescape_field(parts[2]),
            title: unescape_field(parts[3]),
            link: unescape_field(parts[4]),
            id: unescape_field(parts[5]),
            summary: unescape_field(parts[6]),
        });
    }
    articles.sort_unstable_by(|a, b| b.published.cmp(&a.published));
    articles
}

pub async fn save_articles_cache(path: &Path, articles: &[Article]) -> io::Result<()> {
    let mut out = String::new();
    for art in articles.iter().take(2000) {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            art.published.timestamp(),
            escape_field(art.feed_url.as_ref()),
            escape_field(&art.feed_title),
            escape_field(&art.title),
            escape_field(&art.link),
            escape_field(&art.id),
            escape_field(&art.summary),
        ));
    }
    let tmp_path = path.with_extension("tmp");
    fs::write(&tmp_path, out).await?;
    fs::rename(&tmp_path, path).await
}

fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.char_indices().peekable();
    let mut inside_tag = false;
    let mut skip_block: Option<&'static str> = None;

    while let Some((idx, c)) = chars.next() {
        if let Some(end_tag) = skip_block {
            if c == '<' && input[idx..].to_ascii_lowercase().starts_with(end_tag) {
                skip_block = None;
                inside_tag = true;
            }
            continue;
        }

        match c {
            '<' => {
                let rest = &input[idx..];
                let lower_prefix: String = rest.chars().take(8).collect::<String>().to_ascii_lowercase();
                if lower_prefix.starts_with("<script") {
                    skip_block = Some("</script");
                } else if lower_prefix.starts_with("<style") {
                    skip_block = Some("</style");
                } else {
                    inside_tag = true;
                }
            }
            '>' => inside_tag = false,
            _ if !inside_tag => out.push(c),
            _ => {}
        }
    }

    let decoded = out
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");

    decoded.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_html_removes_tags_scripts_and_decodes_entities() {
        let html = "<p>Hello &amp; <b>Rust</b>!</p><script>alert(1)</script><style>body{}</style> <span>&quot;Test&quot;</span>";
        assert_eq!(strip_html(html), "Hello & Rust! \"Test\"");
    }

    #[test]
    fn seen_store_rotates_fifo_at_capacity() {
        let mut store = SeenStore::new();
        for i in 0..(MAX_PERSISTED_IDS + 5) {
            store.insert(format!("id-{}", i));
        }
        assert_eq!(store.order.len(), MAX_PERSISTED_IDS);
        assert!(!store.contains("id-0"));
        assert!(!store.contains("id-4"));
        assert!(store.contains("id-5"));
        assert!(store.contains(&format!("id-{}", MAX_PERSISTED_IDS + 4)));
    }

    #[tokio::test]
    async fn articles_cache_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "rustrss_cache_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).await.unwrap();
        let path = dir.join("articles_cache.tsv");

        let sample = vec![Article {
            id: "id-1".into(),
            feed_url: Arc::from("https://blog.rust-lang.org/feed.xml"),
            feed_title: "Rust\tBlog".into(),
            title: "Hello\nWorld".into(),
            link: "https://blog.rust-lang.org/1".into(),
            published: Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
            summary: "Summary \\ with tabs\tand newlines\n".into(),
        }];

        save_articles_cache(&path, &sample).await.unwrap();
        let loaded = load_articles_cache(&path).await;
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].id, sample[0].id);
        assert_eq!(loaded[0].feed_url, sample[0].feed_url);
        assert_eq!(loaded[0].feed_title, sample[0].feed_title);
        assert_eq!(loaded[0].title, sample[0].title);
        assert_eq!(loaded[0].link, sample[0].link);
        assert_eq!(loaded[0].summary, sample[0].summary);

        let _ = fs::remove_dir_all(&dir).await;
    }
}
