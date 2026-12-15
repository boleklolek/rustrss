use std::io;
use std::path::Path;
use std::sync::Arc;
use tokio::fs;
use tokio::sync::RwLock;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedGroup {
    pub topic: String,
    pub feeds: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum AddFeedOutcome {
    Added,
    Empty,
    InvalidUrl,
    Duplicate,
}

pub fn is_valid_feed_url(url: &str) -> bool {
    let trimmed = url.trim();
    let rest = if let Some(r) = trimmed.strip_prefix("https://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        r
    } else {
        return false;
    };
    !rest.is_empty() && !rest.starts_with('/') && !trimmed.contains(char::is_whitespace)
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

pub async fn load_feed_groups(path: &Path) -> Vec<FeedGroup> {
    let content = fs::read_to_string(path).await.unwrap_or_default();
    parse_feed_groups(&content)
}

async fn write_feeds_atomic(path: &Path, content: &str) -> io::Result<()> {
    let tmp_path = path.with_extension("tmp");
    fs::write(&tmp_path, content).await?;
    fs::rename(&tmp_path, path).await
}

async fn update_feeds_file<F>(
    path: &Path,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
    transform: F,
) -> io::Result<()>
where
    F: FnOnce(String) -> String,
{
    let existing = fs::read_to_string(path).await.unwrap_or_default();
    let updated = transform(existing);
    write_feeds_atomic(path, &updated).await?;
    *urls.write().await = parse_feeds(&updated);
    *groups = parse_feed_groups(&updated);
    Ok(())
}

fn insert_url_under_topic(mut content: String, clean_url: &str, target_topic: Option<&str>) -> String {
    if let Some(topic) = target_topic.map(str::trim).filter(|t| !t.is_empty()) {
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
            lines.insert(idx, clean_url.to_string());
            return format!("{}\n", lines.join("\n"));
        } else if in_target {
            lines.push(clean_url.to_string());
            return format!("{}\n", lines.join("\n"));
        }

        if !content.is_empty() && !content.ends_with('\n') {
            content.push('\n');
        }
        if !content.is_empty() {
            content.push('\n');
        }
        content.push_str(&format!("# {}\n{}\n", topic, clean_url));
        return content;
    }

    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(clean_url);
    content.push('\n');
    content
}

pub async fn add_feed(
    path: &Path,
    raw_url: &str,
    target_topic: Option<&str>,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<AddFeedOutcome> {
    let clean = raw_url.trim().to_string();
    if clean.is_empty() {
        return Ok(AddFeedOutcome::Empty);
    }
    if !is_valid_feed_url(&clean) {
        return Ok(AddFeedOutcome::InvalidUrl);
    }
    if urls.read().await.iter().any(|u| u == &clean) {
        return Ok(AddFeedOutcome::Duplicate);
    }

    update_feeds_file(path, urls, groups, |content| {
        insert_url_under_topic(content, &clean, target_topic)
    })
    .await?;

    Ok(AddFeedOutcome::Added)
}

pub async fn replace_feed(
    path: &Path,
    old_url: &str,
    new_url: &str,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<bool> {
    let clean_new = new_url.trim().to_string();
    if clean_new.is_empty() || !is_valid_feed_url(&clean_new) {
        return Ok(false);
    }

    update_feeds_file(path, urls, groups, |content| {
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

pub async fn remove_feed(
    path: &Path,
    target_url: &str,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<()> {
    update_feeds_file(path, urls, groups, |content| {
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

pub async fn rename_topic(
    path: &Path,
    old_topic: &str,
    new_topic: &str,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<bool> {
    let clean_new = new_topic.trim().to_string();
    if clean_new.is_empty() || clean_new == old_topic {
        return Ok(false);
    }

    update_feeds_file(path, urls, groups, |content| {
        let mut renamed_header = false;
        let mut lines: Vec<String> = content
            .lines()
            .map(|line| {
                let trimmed = line.trim();
                if let Some(h) = trimmed.strip_prefix('#') {
                    if h.trim() == old_topic {
                        renamed_header = true;
                        return format!("# {}", clean_new);
                    }
                }
                line.to_string()
            })
            .collect();

        if !renamed_header && old_topic == "General" {
            lines.insert(0, format!("# {}", clean_new));
        }

        if lines.is_empty() {
            String::new()
        } else {
            format!("{}\n", lines.join("\n"))
        }
    })
    .await?;

    Ok(true)
}

pub async fn move_feed_to_topic(
    path: &Path,
    feed_url: &str,
    new_topic: &str,
    urls: &Arc<RwLock<Vec<String>>>,
    groups: &mut Vec<FeedGroup>,
) -> io::Result<bool> {
    let clean_topic = new_topic.trim();
    let target = if clean_topic.is_empty() {
        "General"
    } else {
        clean_topic
    };

    update_feeds_file(path, urls, groups, |content| {
        let mut removed = false;
        let remaining: Vec<&str> = content
            .lines()
            .filter(|line| {
                if !removed && line.trim() == feed_url {
                    removed = true;
                    false
                } else {
                    true
                }
            })
            .collect();
        let stripped = if remaining.is_empty() {
            String::new()
        } else {
            format!("{}\n", remaining.join("\n"))
        };
        insert_url_under_topic(stripped, feed_url, Some(target))
    })
    .await?;

    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_feed_urls() {
        assert!(is_valid_feed_url("https://blog.rust-lang.org/feed.xml"));
        assert!(is_valid_feed_url("http://example.com/rss"));
        assert!(!is_valid_feed_url(""));
        assert!(!is_valid_feed_url("ftp://example.com/rss"));
        assert!(!is_valid_feed_url("https://"));
        assert!(!is_valid_feed_url("https://example.com/bad url"));
    }

    #[test]
    fn parses_groups_and_deduplicates_urls() {
        let raw = "\
https://untagged.example/rss.xml

# Rust
https://blog.rust-lang.org/feed.xml
https://this-week-in-rust.org/rss.xml
https://blog.rust-lang.org/feed.xml

# Empty Header
# Tech
https://hnrss.org/frontpage
";
        let groups = parse_feed_groups(raw);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].topic, "General");
        assert_eq!(groups[0].feeds, vec!["https://untagged.example/rss.xml"]);
        assert_eq!(groups[1].topic, "Rust");
        assert_eq!(
            groups[1].feeds,
            vec![
                "https://blog.rust-lang.org/feed.xml",
                "https://this-week-in-rust.org/rss.xml"
            ]
        );
        assert_eq!(groups[2].topic, "Tech");
        assert_eq!(groups[2].feeds, vec!["https://hnrss.org/frontpage"]);
    }

    #[tokio::test]
    async fn add_replace_and_remove_feed_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "rustrss_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).await.unwrap();
        let file = dir.join("feeds.txt");
        fs::write(&file, "# Rust\nhttps://blog.rust-lang.org/feed.xml\n")
            .await
            .unwrap();

        let mut groups = load_feed_groups(&file).await;
        let urls = Arc::new(RwLock::new(parse_feeds(
            &fs::read_to_string(&file).await.unwrap(),
        )));

        assert_eq!(
            add_feed(&file, "not-a-url", None, &urls, &mut groups)
                .await
                .unwrap(),
            AddFeedOutcome::InvalidUrl
        );
        assert_eq!(
            add_feed(
                &file,
                "https://this-week-in-rust.org/rss.xml",
                Some("Rust"),
                &urls,
                &mut groups
            )
            .await
            .unwrap(),
            AddFeedOutcome::Added
        );
        assert_eq!(urls.read().await.len(), 2);

        assert!(replace_feed(
            &file,
            "https://this-week-in-rust.org/rss.xml",
            "https://hnrss.org/frontpage",
            &urls,
            &mut groups
        )
        .await
        .unwrap());
        assert!(urls
            .read()
            .await
            .contains(&"https://hnrss.org/frontpage".to_string()));

        remove_feed(&file, "https://hnrss.org/frontpage", &urls, &mut groups)
            .await
            .unwrap();
        assert_eq!(urls.read().await.len(), 1);

        assert_eq!(
            add_feed(
                &file,
                "https://lwn.net/headlines/rss",
                Some("Linux"),
                &urls,
                &mut groups
            )
            .await
            .unwrap(),
            AddFeedOutcome::Added
        );
        assert!(groups
            .iter()
            .any(|g| g.topic == "Linux" && g.feeds == vec!["https://lwn.net/headlines/rss"]));

        assert!(rename_topic(&file, "Linux", "Kernel", &urls, &mut groups)
            .await
            .unwrap());
        assert!(groups
            .iter()
            .any(|g| g.topic == "Kernel" && g.feeds == vec!["https://lwn.net/headlines/rss"]));

        assert!(move_feed_to_topic(
            &file,
            "https://lwn.net/headlines/rss",
            "Rust",
            &urls,
            &mut groups
        )
        .await
        .unwrap());
        assert!(groups
            .iter()
            .any(|g| g.topic == "Rust" && g.feeds.contains(&"https://lwn.net/headlines/rss".to_string())));

        let _ = fs::remove_dir_all(&dir).await;
    }
}
