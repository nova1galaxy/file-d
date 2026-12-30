use crate::models::{FileEntry, ScanResult};
use std::cmp::Ordering as CmpOrdering;
use std::collections::{BinaryHeap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
#[cfg(any(not(windows), test))]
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

struct WorkerState {
    direct_dir_sizes: HashMap<PathBuf, u64>,
    extension_stats: HashMap<String, (u64, u64)>,
    top_files: BinaryHeap<HeapFile>,
    total_files: u64,
    total_bytes: u64,
    skipped_errors: u64,
}

impl Default for WorkerState {
    fn default() -> Self {
        Self {
            direct_dir_sizes: HashMap::new(),
            extension_stats: HashMap::new(),
            top_files: BinaryHeap::with_capacity(TOP_FILES_LIMIT + 1),
            total_files: 0,
            total_bytes: 0,
            skipped_errors: 0,
        }
    }
}

impl WorkerState {
    fn record_file(
        &mut self,
        parent: &Path,
        file_name: &std::ffi::OsStr,
        size: u64,
        modified_epoch_secs: Option<u64>,
        progress: Option<&ScanProgress>,
    ) {
        self.total_files += 1;
        self.total_bytes += size;

        if let Some(p) = progress {
            p.files_scanned.fetch_add(1, Ordering::Relaxed);
            p.bytes_scanned.fetch_add(size, Ordering::Relaxed);
        }

        if let Some(total) = self.direct_dir_sizes.get_mut(parent) {
            *total += size;
        } else {
            self.direct_dir_sizes.insert(parent.to_path_buf(), size);
        }

        let ext_opt = Path::new(file_name)
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase());
        let ext_key = ext_opt.as_deref().unwrap_or("<sans_extension>");
        if let Some(entry) = self.extension_stats.get_mut(ext_key) {
            entry.0 += 1;
            entry.1 += size;
        } else {
            self.extension_stats.insert(ext_key.to_string(), (1, size));
        }

        let keep = self.top_files.len() < TOP_FILES_LIMIT
            || self
                .top_files
                .peek()
                .map(|min| size > min.0.size_bytes)
                .unwrap_or(false);

        if keep {
            let full_path = parent.join(file_name);
            self.top_files.push(HeapFile(FileEntry {
                path: full_path,
                size_bytes: size,
                modified_epoch_secs,
                extension: ext_opt,
            }));
            if self.top_files.len() > TOP_FILES_LIMIT {
                self.top_files.pop();
            }
        }
    }

    #[cfg(windows)]
    fn merge(&mut self, other: WorkerState) {
        self.total_files += other.total_files;
        self.total_bytes += other.total_bytes;
        self.skipped_errors += other.skipped_errors;

        for (dir, size) in other.direct_dir_sizes {
            *self.direct_dir_sizes.entry(dir).or_insert(0) += size;
        }

        for (ext, (count, bytes)) in other.extension_stats {
            let entry = self.extension_stats.entry(ext).or_insert((0, 0));
            entry.0 += count;
            entry.1 += bytes;
        }

        for hf in other.top_files {
            let keep = self.top_files.len() < TOP_FILES_LIMIT
                || self
                    .top_files
                    .peek()
                    .map(|min| hf.0.size_bytes > min.0.size_bytes)
                    .unwrap_or(false);
            if keep {
                self.top_files.push(hf);
                if self.top_files.len() > TOP_FILES_LIMIT {
                    self.top_files.pop();
                }
            }
        }
    }
}

fn rollup_dir_sizes(root: &Path, direct_sizes: HashMap<PathBuf, u64>) -> HashMap<PathBuf, u64> {
    let mut all_sizes: HashMap<PathBuf, u64> = HashMap::with_capacity(direct_sizes.len());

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

#[cfg(windows)]
mod win_fast {
    use super::*;
    use rayon::prelude::*;
    use std::cell::RefCell;
    use std::collections::HashSet;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::sync::Mutex;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FileIdExtdDirectoryInfo, GetFileInformationByHandleEx,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_ID_EXTD_DIR_INFO, FILE_LIST_DIRECTORY, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };

    const LIST_BUF_SIZE: usize = 64 * 1024;
    const WINDOWS_TO_UNIX_EPOCH_SECS: i64 = 11_644_473_600;

    thread_local! {
        static LIST_BUF: RefCell<Vec<u8>> = RefCell::new(vec![0u8; LIST_BUF_SIZE]);
    }

    fn filetime_to_unix_secs(ft: i64) -> Option<u64> {
        let secs = ft / 10_000_000 - WINDOWS_TO_UNIX_EPOCH_SECS;
        if secs >= 0 {
            Some(secs as u64)
        } else {
            None
        }
    }

    struct HandleGuard(HANDLE);
    impl Drop for HandleGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    fn to_wide_null(path: &Path) -> Vec<u16> {
        let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        wide.push(0);
        wide
    }

    fn scan_single_dir(
        dir: &Path,
        cancel: &AtomicBool,
        progress: Option<&ScanProgress>,
        state: &mut WorkerState,
        seen_hardlinks: &Mutex<HashSet<u128>>,
    ) -> Vec<PathBuf> {
        let mut subdirs = Vec::new();
        if cancel.load(Ordering::Relaxed) {
            return subdirs;
        }

        let wide = to_wide_null(dir);
        let handle = unsafe {
            CreateFileW(
                wide.as_ptr(),
                FILE_LIST_DIRECTORY,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };

        if handle == INVALID_HANDLE_VALUE {
            state.skipped_errors += 1;
            if let Some(p) = progress {
                p.errors.fetch_add(1, Ordering::Relaxed);
            }
            return subdirs;
        }
        let _guard = HandleGuard(handle);

        LIST_BUF.with(|buf_cell| {
            let mut buf = buf_cell.borrow_mut();
            loop {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }

                let ok = unsafe {
                    GetFileInformationByHandleEx(
                        handle,
                        FileIdExtdDirectoryInfo,
                        buf.as_mut_ptr() as *mut _,
                        buf.len() as u32,
                    )
                };

                if ok == 0 {
                    let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                    if err != ERROR_NO_MORE_FILES as i32 && err != 0 {
                        state.skipped_errors += 1;
                        if let Some(p) = progress {
                            p.errors.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                    break;
                }

                let mut offset = 0usize;
                loop {
                    let info = unsafe {
                        &*(buf.as_ptr().add(offset) as *const FILE_ID_EXTD_DIR_INFO)
                    };

                    let name_len = (info.FileNameLength as usize) / 2;
                    let name_slice = unsafe {
                        std::slice::from_raw_parts(info.FileName.as_ptr(), name_len)
                    };

                    // Ignorer "." et ".."
                    let is_dot = name_len == 1 && name_slice[0] == b'.' as u16;
                    let is_dotdot = name_len == 2
                        && name_slice[0] == b'.' as u16
                        && name_slice[1] == b'.' as u16;

                    if !is_dot && !is_dotdot {
                        let attrs = info.FileAttributes;
                        let is_reparse = (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0;
                        let is_dir = (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0;
                        let name = OsString::from_wide(name_slice);

                        if is_dir {
                            if !is_reparse {
                                subdirs.push(dir.join(&name));
                            }
                        } else if !is_reparse {
                            let file_id = u128::from_le_bytes(info.FileId.Identifier);
                            let mut is_duplicate = false;
                            if file_id != 0 {
                                if let Ok(mut set) = seen_hardlinks.lock() {
                                    if !set.insert(file_id) {
                                        is_duplicate = true;
                                    }
                                }
                            }

                            if !is_duplicate {
                                // Taille allouée sur disque (ou logique si AllocationSize == 0 sur petits fichiers résidents)
                                let alloc = info.AllocationSize.max(0) as u64;
                                let logical = info.EndOfFile.max(0) as u64;
                                let size = if alloc > 0 { alloc } else { logical };
                                let modified = filetime_to_unix_secs(info.LastWriteTime);
                                state.record_file(dir, &name, size, modified, progress);
                            }
                        }
                    }

                    if info.NextEntryOffset == 0 {
                        break;
                    }
                    offset += info.NextEntryOffset as usize;
                }
            }
        });

        subdirs
    }

    pub fn scan_windows(
        root: &Path,
        cancel: &AtomicBool,
        progress: Option<&ScanProgress>,
    ) -> WorkerState {
        let seen_hardlinks: Mutex<HashSet<u128>> = Mutex::new(HashSet::new());
        let threads = std::thread::available_parallelism()
            .map(|n| n.get().clamp(2, 8))
            .unwrap_or(4);

        let pool = rayon::ThreadPoolBuilder::new()
            .num_threads(threads)
            .start_handler(|_| unsafe {
                SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            })
            .build();

        let mut frontier = vec![root.to_path_buf()];
        let mut merged = WorkerState::default();

        let run_level = |dirs: Vec<PathBuf>| -> (WorkerState, Vec<PathBuf>) {
            dirs.into_par_iter()
                .map(|dir| {
                    let mut local = WorkerState::default();
                    let next = scan_single_dir(&dir, cancel, progress, &mut local, &seen_hardlinks);
                    (local, next)
                })
                .reduce(
                    || (WorkerState::default(), Vec::new()),
                    |(mut a_state, mut a_dirs), (b_state, b_dirs)| {
                        a_state.merge(b_state);
                        a_dirs.extend(b_dirs);
                        (a_state, a_dirs)
                    },
                )
        };

        while !frontier.is_empty() && !cancel.load(Ordering::Relaxed) {
            let (level_state, next_frontier) = match &pool {
                Ok(p) => p.install(|| run_level(frontier)),
                Err(_) => run_level(frontier),
            };
            merged.merge(level_state);
            frontier = next_frontier;
        }

        merged
    }
}

#[cfg(not(windows))]
fn scan_unix_recursive(
    dir: &Path,
    cancel: &AtomicBool,
    progress: Option<&ScanProgress>,
    state: &mut WorkerState,
) {
    if cancel.load(Ordering::Relaxed) {
        return;
    }

    let entries = match std::fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => {
            state.skipped_errors += 1;
            if let Some(p) = progress {
                p.errors.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
    };

    for entry_res in entries {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let entry = match entry_res {
            Ok(e) => e,
            Err(_) => {
                state.skipped_errors += 1;
                if let Some(p) = progress {
                    p.errors.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
        };

        let ft = match entry.file_type() {
            Ok(t) => t,
            Err(_) => {
                state.skipped_errors += 1;
                if let Some(p) = progress {
                    p.errors.fetch_add(1, Ordering::Relaxed);
                }
                continue;
            }
        };

        if ft.is_symlink() {
            continue;
        }

        if ft.is_dir() {
            scan_unix_recursive(&entry.path(), cancel, progress, state);
        } else if ft.is_file() {
            let metadata = match entry.metadata() {
                Ok(m) => m,
                Err(_) => {
                    state.skipped_errors += 1;
                    if let Some(p) = progress {
                        p.errors.fetch_add(1, Ordering::Relaxed);
                    }
                    continue;
                }
            };
            let modified = metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs());
            state.record_file(dir, &entry.file_name(), metadata.len(), modified, progress);
        }
    }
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

    #[cfg(windows)]
    let state = win_fast::scan_windows(root, cancel, progress);

    #[cfg(not(windows))]
    let state = {
        let mut s = WorkerState::default();
        scan_unix_recursive(root, cancel, progress, &mut s);
        s
    };

    if cancel.load(Ordering::Relaxed) {
        result.cancelled = true;
    }

    let mut files: Vec<FileEntry> = state.top_files.into_iter().map(|h| h.0).collect();
    files.sort_unstable_by(|a, b| b.size_bytes.cmp(&a.size_bytes));

    result.total_files = state.total_files;
    result.total_bytes = state.total_bytes;
    result.skipped_errors = state.skipped_errors;
    result.dir_sizes = rollup_dir_sizes(root, state.direct_dir_sizes);
    result.extension_stats = state.extension_stats;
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
