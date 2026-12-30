use crate::models::{CompactScanSummary, DirSummary, ExtensionSummary, FileSummary, ScanResult};
use std::collections::HashMap;

const KNOWN_CACHE_MARKERS: &[&str] = &[
    "node_modules",
    "/target",
    "\\target",
    "\\temp",
    "/temp",
    "softwaredistribution\\download",
    "__pycache__",
    ".gradle",
    ".cargo\\registry",
    ".cargo/registry",
    "pip\\cache",
    "pip/cache",
    "uv\\cache",
    "uv/cache",
];

pub fn is_known_cache_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    KNOWN_CACHE_MARKERS.iter().any(|m| lower.contains(m))
}

pub fn build_compact_summary(
    scan: &ScanResult,
    top_n_dirs: usize,
    top_n_files: usize,
    top_n_ext: usize,
) -> CompactScanSummary {
    let mut dirs: Vec<DirSummary> = scan
        .dir_sizes
        .iter()
        .map(|(p, &size)| DirSummary {
            path: p.to_string_lossy().into_owned(),
            size_bytes: size,
        })
        .collect();
    dirs.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    let known_caches: Vec<DirSummary> = dirs
        .iter()
        .filter(|d| is_known_cache_path(&d.path))
        .take(top_n_dirs)
        .cloned()
        .collect();

    let top_dirs: Vec<DirSummary> = dirs.into_iter().take(top_n_dirs).collect();

    let mut files: Vec<FileSummary> = scan
        .files
        .iter()
        .map(|f| FileSummary {
            path: f.path.to_string_lossy().into_owned(),
            size_bytes: f.size_bytes,
            extension: f.extension.clone(),
            modified_epoch_secs: f.modified_epoch_secs,
        })
        .collect();
    files.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    let top_files: Vec<FileSummary> = files.into_iter().take(top_n_files).collect();

    let ext_source: HashMap<String, (u64, u64)> = if !scan.extension_stats.is_empty() {
        scan.extension_stats.clone()
    } else {
        let mut ext_map: HashMap<String, (u64, u64)> = HashMap::new();
        for f in &scan.files {
            let key = f
                .extension
                .clone()
                .unwrap_or_else(|| "<sans_extension>".to_string());
            let entry = ext_map.entry(key).or_insert((0, 0));
            entry.0 += 1;
            entry.1 += f.size_bytes;
        }
        ext_map
    };

    let mut by_extension: Vec<ExtensionSummary> = ext_source
        .into_iter()
        .map(|(extension, (file_count, size_bytes))| ExtensionSummary {
            extension,
            file_count,
            size_bytes,
        })
        .collect();
    by_extension.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));
    by_extension.truncate(top_n_ext);

    CompactScanSummary {
        root: scan.root.to_string_lossy().into_owned(),
        total_files: scan.total_files,
        total_bytes: scan.total_bytes,
        skipped_errors: scan.skipped_errors,
        top_dirs,
        top_files,
        by_extension,
        known_caches,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::FileEntry;
    use std::path::PathBuf;

    #[test]
    fn summarizes_top_items_and_detects_cache() {
        let mut dir_sizes = HashMap::new();
        dir_sizes.insert(PathBuf::from("C:\\proj\\node_modules"), 5000);
        dir_sizes.insert(PathBuf::from("C:\\docs"), 1000);

        let scan = ScanResult {
            root: PathBuf::from("C:\\"),
            total_files: 2,
            total_bytes: 6000,
            skipped_errors: 0,
            cancelled: false,
            files: vec![
                FileEntry {
                    path: PathBuf::from("C:\\proj\\node_modules\\big.js"),
                    size_bytes: 5000,
                    modified_epoch_secs: Some(1_700_000_000),
                    extension: Some("js".into()),
                },
                FileEntry {
                    path: PathBuf::from("C:\\docs\\note.txt"),
                    size_bytes: 1000,
                    modified_epoch_secs: Some(1_700_000_100),
                    extension: Some("txt".into()),
                },
            ],
            dir_sizes,
            extension_stats: HashMap::new(),
        };

        let summary = build_compact_summary(&scan, 10, 10, 10);
        assert_eq!(summary.top_files[0].extension.as_deref(), Some("js"));
        assert_eq!(summary.known_caches.len(), 1);
        assert!(summary.known_caches[0].path.contains("node_modules"));
    }
}
