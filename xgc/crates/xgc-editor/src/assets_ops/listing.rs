//! 计数、列表、卡片和选择操作共用同一筛选条件。每次扫描重建标签，查询变化才更新下标。
use super::{AssetEntry, AssetKind};
use std::collections::{BTreeSet, HashMap};

pub(crate) fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |p| p.0)
}

/// 在完整清单上比较后缀，不能因为搜索暂时排除了另一项就隐藏消歧信息。
fn distinguish(files: &[AssetEntry]) -> HashMap<String, String> {
    fn suffixes(path: &str) -> impl Iterator<Item = &str> {
        path.rmatch_indices('/')
            .map(|(i, _)| &path[i + 1..])
            .chain([path])
    }
    let mut counts = HashMap::new();
    for file in files {
        for suffix in suffixes(&file.path) {
            *counts.entry(suffix).or_insert(0usize) += 1;
        }
    }
    let mut labels = HashMap::new();
    for file in files {
        let mut parts = suffixes(&file.path);
        if counts[parts.next().unwrap()] < 2 {
            continue;
        }
        let tag = parts.find(|p| counts[p] == 1).map_or_else(
            || format!("./{}", parent(&file.path)),
            |p| parent(p).to_string(),
        );
        labels.insert(file.path.clone(), tag);
    }
    labels
}

#[derive(PartialEq)]
pub(crate) struct Filter {
    query: String,
    folder: String,
    kinds: BTreeSet<AssetKind>,
    visit: Option<String>,
}

impl Filter {
    pub(crate) fn new(
        folder: &str,
        kinds: &BTreeSet<AssetKind>,
        query: &str,
        visit: Option<&str>,
    ) -> Self {
        Self {
            folder: folder.to_owned(),
            kinds: kinds.clone(),
            query: query.to_owned(),
            visit: visit.map(str::to_owned),
        }
    }

    pub(crate) fn matches(&self, path: &str, kind: AssetKind) -> bool {
        if let Some(visit) = &self.visit {
            return path == visit;
        }
        (self.folder.is_empty()
            || path
                .strip_prefix(&self.folder)
                .is_some_and(|s| s.starts_with('/')))
            && (self.kinds.is_empty() || self.kinds.contains(&kind))
            && (self.query.is_empty() || path.to_lowercase().contains(&self.query))
    }
}

#[derive(Default)]
pub(crate) struct Listing {
    filter: Option<Filter>,
    pub(crate) rows: Vec<usize>,
    pub(crate) labels: HashMap<String, String>,
}

impl Listing {
    pub(crate) fn new(files: &[AssetEntry]) -> Self {
        Self {
            labels: distinguish(files),
            ..Default::default()
        }
    }

    pub(crate) fn update(&mut self, files: &[AssetEntry], key: Filter) {
        if self.filter.as_ref() == Some(&key) {
            return;
        }
        self.rows.clear();
        if let Some(path) = key.visit.as_deref() {
            if let Ok(index) = files.binary_search_by(|f| f.path.as_str().cmp(path)) {
                self.rows.push(index);
            }
        } else {
            for (index, file) in files.iter().enumerate() {
                if key.matches(&file.path, file.kind) {
                    self.rows.push(index);
                }
            }
        }
        self.filter = Some(key);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_and_target_share_folder_kinds_and_temporary_location() {
        let files = [
            "Art/A/AI/Brain.lua",
            "Art/B/AI/Brain.lua",
            "Art/B/Tint.mat",
            "Art/BB/Tint.mat",
        ]
        .map(|path| AssetEntry {
            path: path.into(),
            kind: AssetKind::from_path(path),
        });
        let kinds = BTreeSet::from([AssetKind::Script, AssetKind::Material]);
        let mut listing = Listing::new(&files);
        let filter = |query, visit| Filter::new("Art/B", &kinds, query, visit);
        listing.update(&files, filter("", None));
        assert_eq!(listing.rows, [1, 2]);
        assert_eq!(listing.labels["Art/A/AI/Brain.lua"], "A/AI");
        assert_eq!(listing.labels["Art/B/AI/Brain.lua"], "B/AI");
        listing.update(&files, filter("tint", None));
        assert_eq!(listing.rows, [2]);
        let location = filter("tint", Some("Art/A/AI/Brain.lua"));
        assert!(location.matches(&files[0].path, files[0].kind));
        assert!(!location.matches(&files[2].path, files[2].kind));
        listing.update(&files, location);
        assert_eq!(listing.rows, [0]);
        listing.update(&files, filter("", Some("Art/missing")));
        assert!(listing.rows.is_empty());
        listing.update(&files, filter("tint", None));
        assert_eq!(listing.rows, [2]);
        listing = Listing::new(&files[..2]);
        listing.update(&files[..2], filter("tint", None));
        assert!(listing.rows.is_empty());
    }
}
