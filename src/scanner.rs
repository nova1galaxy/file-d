use crate::models::{FileEntry, ScanResult};
use jwalk::WalkDir;
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::UNIX_EPOCH;

const TOP_FILES_LIMIT: usize = 100;

#[derive(Debug, Default)]
pub struct ScanProgress {
    pub files_scanned: AtomicU64,
    pub bytes_scanned: AtomicU64,
    pub errors: AtomicU64,
}

struct HeapFile(FileEntry);

impl PartialEq for HeapFile {
    fn eq(&self, other: &Self) -> bool {
        self.0.size_bytes == other.0.size_bytes
    }
}

impl Eq for HeapFile {}

impl PartialOrd for HeapFile {
    fn partial_cmp(&self, other: &Self) -> Option<CmpOrdering> {
        Some(self.cmp(other))
    }
}

// Min-heap inversé : le plus petit fichier du Top N est au sommet pour être évincé vite.
impl Ord for HeapFile {
    fn cmp(&self, other: &Self) -> CmpOrdering {
        other.0.size_bytes.cmp(&self.0.size_bytes)
    }
}

#[cfg(windows)]
fn real_size_on_disk(path: &Path, logical_size: u64) -> u64 {
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCompressedFileSizeW(lp_file_name: *const u16, lp_file_size_high: *mut u32) -> u32;
    }

    const INVALID_FILE_SIZE: u32 = 0xFFFF_FFFF;

    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    wide.push(0);

    let mut high: u32 = 0;
    let low = unsafe { GetCompressedFileSizeW(wide.as_ptr(), &mut high) };
    if low == INVALID_FILE_SIZE
        && std::io::Error::last_os_error().raw_os_error().unwrap_or(0) != 0
    {
        return logical_size;
    }
    ((high as u64) << 32) | (low as u64)
}

#[cfg(not(windows))]
fn real_size_on_disk(_path: &Path, logical_size: u64) -> u64 {
    logical_size
}

fn rollup_dir_sizes(root: &Path, direct_sizes: HashMap<PathBuf, u64>) -> HashMap<PathBuf, u64> {
    let mut all_sizes: HashMap<PathBuf, u64> = HashMap::with_capacity(direct_sizes.len());

    // Remonte une seule fois par dossier unique (au lieu d'une fois par fichier).
    for (dir, size) in direct_sizes {
        if size == 0 {
            continue;
        }
        let mut cursor = Some(dir.as_path());
        while let Some(current) = cursor {
            if let Some(entry) = all_sizes.get_mut(current) {
                *entry += size;
            } else {
                all_sizes.insert(current.to_path_buf(), size);
            }
            if current == root {
                break;
            }
            cursor = current.parent();
        }
    }

    all_sizes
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

    let mut direct_dir_sizes: HashMap<PathBuf, u64> = HashMap::new();
    let mut extension_stats: HashMap<String, (u64, u64)> = HashMap::new();
    let mut top_files: BinaryHeap<HeapFile> = BinaryHeap::with_capacity(TOP_FILES_LIMIT + 1);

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

        let path = entry.path();
        let size = real_size_on_disk(&path, metadata.len());

        result.total_files += 1;
        result.total_bytes += size;

        if let Some(p) = progress {
            p.files_scanned.fetch_add(1, Ordering::Relaxed);
            p.bytes_scanned.fetch_add(size, Ordering::Relaxed);
        }

        // 1 seul accès HashMap par fichier (sans allocation si le dossier parent existe déjà).
        if let Some(parent) = path.parent() {
            if let Some(total) = direct_dir_sizes.get_mut(parent) {
                *total += size;
            } else {
                direct_dir_sizes.insert(parent.to_path_buf(), size);
            }
        }

        let ext_opt = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        let ext_key = ext_opt
            .as_deref()
            .unwrap_or("<sans_extension>");
        if let Some(entry) = extension_stats.get_mut(ext_key) {
            entry.0 += 1;
            entry.1 += size;
        } else {
            extension_stats.insert(ext_key.to_string(), (1, size));
        }

        // Ne garde que le Top N des plus gros fichiers en mémoire.
        let keep = top_files.len() < TOP_FILES_LIMIT
            || top_files
                .peek()
                .map(|min| size > min.0.size_bytes)
                .unwrap_or(false);

        if keep {
            let modified_epoch_secs = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs());

            top_files.push(HeapFile(FileEntry {
                path,
                size_bytes: size,
                modified_epoch_secs,
                extension: ext_opt,
            }));

            if top_files.len() > TOP_FILES_LIMIT {
                top_files.pop();
            }
        }
    }

    let mut files: Vec<FileEntry> = top_files.into_iter().map(|h| h.0).collect();
    files.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    result.dir_sizes = rollup_dir_sizes(root, direct_dir_sizes);
    result.extension_stats = extension_stats;
    result.files = files;
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::SystemTime;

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
        let deep = sub.join("deep");
        fs::create_dir_all(&deep).unwrap();
        fs::write(root.join("a.txt"), vec![1u8; 100]).unwrap();
        fs::write(deep.join("b.bin"), vec![2u8; 250]).unwrap();

        let cancel = AtomicBool::new(false);
        let progress = ScanProgress::default();
        let res = scan_directory(&root, &cancel, Some(&progress));

        assert!(!res.cancelled);
        assert_eq!(res.total_files, 2);
        assert_eq!(res.total_bytes, 350);
        assert_eq!(progress.files_scanned.load(Ordering::Relaxed), 2);
        assert_eq!(res.dir_sizes.get(&deep).copied(), Some(250));
        assert_eq!(res.dir_sizes.get(&sub).copied(), Some(250));
        assert_eq!(res.dir_sizes.get(&root).copied(), Some(350));
        assert_eq!(res.extension_stats.get("bin").copied(), Some((1, 250)));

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
