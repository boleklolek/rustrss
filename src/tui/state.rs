use crate::feeds_store::FeedGroup;
use crate::marks::{ArticleMark, MarksStore};
use ratatui::widgets::ListState;
use std::collections::HashSet;
use std::process::{Command, Stdio};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MarkFilter {
    All,
    Unread,
    Important,
    Saved,
    Read,
}

impl MarkFilter {
    pub fn next(self) -> Self {
        match self {
            Self::All => Self::Unread,
            Self::Unread => Self::Important,
            Self::Important => Self::Saved,
            Self::Saved => Self::Read,
            Self::Read => Self::All,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Todos",
            Self::Unread => "Por leer",
            Self::Important => "Importantes",
            Self::Saved => "Guardados",
            Self::Read => "Leídos",
        }
    }

    pub fn matches(self, mark: ArticleMark) -> bool {
        match self {
            Self::All => true,
            Self::Unread => !mark.read,
            Self::Important => mark.important,
            Self::Saved => mark.saved,
            Self::Read => mark.read,
        }
    }
}

pub enum InputMode {
    Normal,
    Filter,
    ManageFeeds,
    AddFeed {
        return_to_manage: bool,
        target_topic: Option<String>,
    },
    AddFeedTopic {
        url: String,
        return_to_manage: bool,
    },
    EditFeed {
        index: usize,
    },
    RenameTopic {
        old_topic: String,
    },
    MoveFeedTopic {
        url: String,
    },
    ConfirmDeleteFeed {
        urls: Vec<String>,
        label: String,
        return_to_manage: bool,
    },
    Help,
}

#[derive(PartialEq, Eq)]
pub enum FocusPane {
    Tree,
    Articles,
}

#[derive(Clone)]
pub enum TreeNode {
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

pub struct AppState {
    pub list_state: ListState,
    pub tree_state: ListState,
    pub feed_list_state: ListState,
    pub feed_groups: Vec<FeedGroup>,
    pub collapsed_topics: HashSet<String>,
    pub focus: FocusPane,
    pub search_query: String,
    pub feed_input: String,
    pub mode: InputMode,
    pub preview_scroll: u16,
    pub marks: MarksStore,
    pub mark_filter: MarkFilter,
}

impl AppState {
    pub fn new(feed_groups: Vec<FeedGroup>, marks: MarksStore) -> Self {
        let mut list_state = ListState::default();
        list_state.select(Some(0));
        let mut tree_state = ListState::default();
        tree_state.select(Some(0));
        let mut feed_list_state = ListState::default();
        feed_list_state.select(Some(0));

        Self {
            list_state,
            tree_state,
            feed_list_state,
            feed_groups,
            collapsed_topics: HashSet::new(),
            focus: FocusPane::Articles,
            search_query: String::new(),
            feed_input: String::new(),
            mode: InputMode::Normal,
            preview_scroll: 0,
            marks,
            mark_filter: MarkFilter::All,
        }
    }
}

pub fn short_feed_label(url: &str) -> &str {
    url.strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url)
        .trim_end_matches('/')
}

pub fn clamp_selection(state: &mut ListState, total: usize) {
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

pub fn move_selection(state: &mut ListState, delta: isize, total: usize) {
    if total == 0 {
        return;
    }
    let current = state.selected().unwrap_or(0) as isize;
    let next = (current + delta).clamp(0, (total - 1) as isize) as usize;
    state.select(Some(next));
}

pub fn build_tree_nodes(groups: &[FeedGroup], collapsed: &HashSet<String>) -> Vec<TreeNode> {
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
