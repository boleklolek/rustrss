use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use tokio::fs;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ArticleMark {
    pub read: bool,
    pub saved: bool,
    pub important: bool,
}

impl ArticleMark {
    pub fn is_empty(self) -> bool {
        !self.read && !self.saved && !self.important
    }
}

pub struct MarksStore {
    marks: HashMap<String, ArticleMark>,
    path: PathBuf,
}

impl MarksStore {
    pub async fn load(path: PathBuf) -> Self {
        let mut marks = HashMap::new();
        if let Ok(content) = fs::read_to_string(&path).await {
            for line in content.lines() {
                let parts: Vec<&str> = line.split('\t').collect();
                if parts.len() != 4 {
                    continue;
                }
                let id = parts[0].trim();
                if id.is_empty() {
                    continue;
                }
                let mark = ArticleMark {
                    read: parts[1] == "1",
                    saved: parts[2] == "1",
                    important: parts[3] == "1",
                };
                if !mark.is_empty() {
                    marks.insert(id.to_string(), mark);
                }
            }
        }
        Self { marks, path }
    }

    pub fn get(&self, id: &str) -> ArticleMark {
        self.marks.get(id).copied().unwrap_or_default()
    }

    pub fn toggle_read(&mut self, id: &str) -> bool {
        let entry = self.marks.entry(id.to_string()).or_default();
        entry.read = !entry.read;
        let state = entry.read;
        if entry.is_empty() {
            self.marks.remove(id);
        }
        state
    }

    pub fn set_read(&mut self, id: &str, read: bool) {
        if !read {
            if let Some(entry) = self.marks.get_mut(id) {
                entry.read = false;
                if entry.is_empty() {
                    self.marks.remove(id);
                }
            }
            return;
        }
        let entry = self.marks.entry(id.to_string()).or_default();
        entry.read = true;
    }

    pub fn toggle_important(&mut self, id: &str) -> bool {
        let entry = self.marks.entry(id.to_string()).or_default();
        entry.important = !entry.important;
        let state = entry.important;
        if entry.is_empty() {
            self.marks.remove(id);
        }
        state
    }

    pub fn toggle_saved(&mut self, id: &str) -> bool {
        let entry = self.marks.entry(id.to_string()).or_default();
        entry.saved = !entry.saved;
        let state = entry.saved;
        if entry.is_empty() {
            self.marks.remove(id);
        }
        state
    }

    pub fn mark_all_read(&mut self, ids: &[String]) {
        for id in ids {
            let entry = self.marks.entry(id.clone()).or_default();
            entry.read = true;
        }
    }

    pub async fn save(&self) -> io::Result<()> {
        let mut out = String::new();
        for (id, m) in &self.marks {
            if m.is_empty() {
                continue;
            }
            let clean_id = id.replace(['\t', '\n', '\r'], " ");
            out.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                clean_id,
                u8::from(m.read),
                u8::from(m.saved),
                u8::from(m.important),
            ));
        }
        let tmp_path = Path::new(&self.path).with_extension("tmp");
        fs::write(&tmp_path, out).await?;
        fs::rename(&tmp_path, &self.path).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn marks_store_toggle_and_roundtrip() {
        let dir = std::env::temp_dir().join(format!(
            "rustrss_marks_test_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).await.unwrap();
        let path = dir.join("article_marks.tsv");

        let mut store = MarksStore::load(path.clone()).await;
        assert!(!store.get("a1").read);
        assert!(store.toggle_read("a1"));
        assert!(store.toggle_important("a1"));
        assert!(store.toggle_saved("a2"));
        store.mark_all_read(&["a3".to_string()]);
        store.save().await.unwrap();

        let reloaded = MarksStore::load(path).await;
        assert_eq!(
            reloaded.get("a1"),
            ArticleMark {
                read: true,
                saved: false,
                important: true,
            }
        );
        assert_eq!(
            reloaded.get("a2"),
            ArticleMark {
                read: false,
                saved: true,
                important: false,
            }
        );
        assert!(reloaded.get("a3").read);

        let _ = fs::remove_dir_all(&dir).await;
    }
}
