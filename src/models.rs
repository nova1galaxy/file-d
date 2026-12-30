use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileEntry {
    pub path: PathBuf,
    pub size_bytes: u64,
    pub modified_epoch_secs: Option<u64>,
    pub extension: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanResult {
    pub root: PathBuf,
    pub total_files: u64,
    pub total_bytes: u64,
    pub skipped_errors: u64,
    pub cancelled: bool,
    pub files: Vec<FileEntry>,
    pub dir_sizes: HashMap<PathBuf, u64>,
    #[serde(default)]
    pub extension_stats: HashMap<String, (u64, u64)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirSummary {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileSummary {
    pub path: String,
    pub size_bytes: u64,
    pub extension: Option<String>,
    pub modified_epoch_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionSummary {
    pub extension: String,
    pub file_count: u64,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactScanSummary {
    pub root: String,
    pub total_files: u64,
    pub total_bytes: u64,
    pub skipped_errors: u64,
    pub top_dirs: Vec<DirSummary>,
    pub top_files: Vec<FileSummary>,
    pub by_extension: Vec<ExtensionSummary>,
    pub known_caches: Vec<DirSummary>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RiskLevel {
    Low,
    Moderate,
    High,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum CleanupAction {
    TrashFile { path: PathBuf },
    ClearCacheDir { path: PathBuf },
    DeleteFilePermanent { path: PathBuf },
}
