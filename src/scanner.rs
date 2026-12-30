use crate::models::{FileEntry, ScanResult};
use jwalk::WalkDir;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

#[derive(Debug, Default)]
pub struct ScanProgress {
    pub files_scanned: AtomicU64,
    pub bytes_scanned: AtomicU64,
    pub errors: AtomicU64,
}

pub fn scan_directory(
    root: &Path,
    cancel: &AtomicBool,
    progress: Option<&ScanProgress>,
) -> ScanResult {
    let mut result = ScanResult {
        root: root.to_path_buf(),
        ..Default::default()
    };

    if !root.exists() {
        result.skipped_errors = 1;
        return result;
    }

    let mut dir_sizes: HashMap<PathBuf, u64> = HashMap::new();

    for entry_res in WalkDir::new(root)
        .follow_links(false)
        .skip_hidden(false)
        .sort(false)
    {
        if cancel.load(Ordering::Relaxed) {
            result.cancelled = true;
            break;
        }

        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => {
                result.skipped_errors += 1;
                if let Some(p) = progress {
                    p.errors.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
        };

        if !entry.file_type().is_file() {
            continue;
        }

        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(_) => {
                result.skipped_errors += 1;
                if let Some(p) = progress {
                    p.errors.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
        };

        let size = metadata.len();
        let path = entry.path();
        let modified_epoch_secs = metadata
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs());
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());

        result.total_files += 1;
        result.total_bytes += size;

        if let Some(p) = progress {
            p.files_scanned.fetch_add(1, Ordering::Relaxed);
            p.bytes_scanned.fetch_add(size, Ordering::Relaxed);
        }

        // Accumule la taille sur chaque dossier parent jusqu'à la racine du scan
        let mut cursor = path.parent();
        while let Some(dir) = cursor {
            *dir_sizes.entry(dir.to_path_buf()).or_insert(0) += size;
            if dir == root {
                break;
            }
            cursor = dir.parent();
        }

        result.files.push(FileEntry {
            path,
            size_bytes: size,
            modified_epoch_secs,
            extension,
        });
    }

    result.dir_sizes = dir_sizes;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ai_disk_cleaner_{label}_{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn scans_files_and_aggregates_dir_sizes() {
        let root = make_temp_dir("scan");
        let sub = root.join("sub");
        fs::create_dir_all(&sub).unwrap();
        fs::write(root.join("a.txt"), vec![1u8; 100]).unwrap();
        fs::write(sub.join("b.bin"), vec![2u8; 250]).unwrap();

        let cancel = AtomicBool::new(false);
        let progress = ScanProgress::default();
        let res = scan_directory(&root, &cancel, Some(&progress));

        assert!(!res.cancelled);
        assert_eq!(res.total_files, 2);
        assert_eq!(res.total_bytes, 350);
        assert_eq!(progress.files_scanned.load(Ordering::Relaxed), 2);
        assert_eq!(res.dir_sizes.get(&sub).copied(), Some(250));
        assert_eq!(res.dir_sizes.get(&root).copied(), Some(350));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn respects_cancel_flag() {
        let root = make_temp_dir("cancel");
        fs::write(root.join("a.txt"), vec![1u8; 10]).unwrap();

        let cancel = AtomicBool::new(true);
        let res = scan_directory(&root, &cancel, None);

        assert!(res.cancelled);
        assert_eq!(res.total_files, 0);

        let _ = fs::remove_dir_all(&root);
    }
}
