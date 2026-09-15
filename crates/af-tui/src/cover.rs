//! Album art: fetched once per item, decoded, and kept as terminal image
//! protocols for the most recently used albums.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

use ratatui_image::{picker::Picker, protocol::StatefulProtocol};

const MAX_ENTRIES: usize = 12;

enum Cover {
    Loading,
    Missing,
    Ready(Box<StatefulProtocol>),
}

pub struct CoverCache {
    picker:  Picker,
    entries: HashMap<String, Cover>,
    /// On-disk copies, handed to the desktop's media widget.
    paths:   HashMap<String, PathBuf>,
    recent:  VecDeque<String>,
}

impl CoverCache {
    pub fn new(picker: Picker) -> Self {
        Self { picker, entries: HashMap::new(), paths: HashMap::new(), recent: VecDeque::new() }
    }

    /// Mark `item_id` as used. Returns `true` when it has to be fetched.
    pub fn request(&mut self, item_id: &str) -> bool {
        if let Some(i) = self.recent.iter().position(|r| r == item_id) {
            let id = self.recent.remove(i).expect("index from position");
            self.recent.push_back(id);
            return false;
        }
        self.entries.insert(item_id.to_string(), Cover::Loading);
        self.recent.push_back(item_id.to_string());
        while self.recent.len() > MAX_ENTRIES {
            if let Some(old) = self.recent.pop_front() {
                self.entries.remove(&old);
                self.paths.remove(&old);
            }
        }
        true
    }

    /// Store a fetched image; `bytes` is `None` when the item has no art.
    pub fn insert(&mut self, item_id: String, bytes: Option<Vec<u8>>, path: Option<PathBuf>) {
        // Evicted while loading: nothing wants it any more.
        if !self.entries.contains_key(&item_id) { return; }

        let cover = bytes
            .and_then(|b| image::load_from_memory(&b)
                .map_err(|e| tracing::warn!("cover art for {item_id}: {e}"))
                .ok())
            .map_or(Cover::Missing, |img| Cover::Ready(Box::new(self.picker.new_resize_protocol(img))));
        if let (Cover::Ready(_), Some(path)) = (&cover, path) {
            self.paths.insert(item_id.clone(), path);
        }
        self.entries.insert(item_id, cover);
    }

    pub fn get_mut(&mut self, item_id: &str) -> Option<&mut StatefulProtocol> {
        match self.entries.get_mut(item_id) {
            Some(Cover::Ready(p)) => Some(p),
            _ => None,
        }
    }

    pub fn path(&self, item_id: &str) -> Option<&Path> {
        self.paths.get(item_id).map(PathBuf::as_path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbImage::new(2, 2)
            .write_to(&mut std::io::Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn cache() -> CoverCache {
        CoverCache::new(Picker::from_fontsize((8, 16)))
    }

    #[test]
    fn requests_each_item_once() {
        let mut c = cache();
        assert!(c.request("a"));
        assert!(!c.request("a"));
        assert!(c.get_mut("a").is_none(), "still loading");
    }

    #[test]
    fn decodes_images_and_remembers_missing_art() {
        let mut c = cache();
        c.request("a");
        c.request("b");
        c.insert("a".into(), Some(png()), Some(PathBuf::from("/tmp/a.jpg")));
        c.insert("b".into(), None, None);
        assert!(c.get_mut("a").is_some());
        assert_eq!(c.path("a"), Some(Path::new("/tmp/a.jpg")));
        assert!(c.get_mut("b").is_none());
        assert!(!c.request("b"), "missing art is not refetched");
    }

    #[test]
    fn evicts_least_recently_used() {
        let mut c = cache();
        for i in 0..MAX_ENTRIES {
            c.request(&i.to_string());
        }
        c.request("0"); // touch the oldest
        c.request("new");
        assert!(!c.request("0"));
        assert!(c.request("1"), "1 was evicted");
    }
}
