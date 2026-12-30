use crate::models::CleanupAction;
use std::collections::HashSet;
use std::path::Path;

const BLOCKED_WINDOWS_PREFIXES: &[&str] = &[
    "c:\\windows\\system32",
    "c:\\windows\\syswow64",
    "c:\\windows\\winsxs",
    "c:\\program files",
    "c:\\program files (x86)",
    "c:\\efi",
    "c:\\boot",
    "c:\\recovery",
    "c:\\system volume information",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SafetyError {
    ParentTraversal,
    BlockedSystemPath(String),
    BlockedUserProfileRoot(String),
    NotInScanResults(String),
}

pub fn normalize_windows_style(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\").to_ascii_lowercase();
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s
}

fn has_parent_traversal(path: &str) -> bool {
    path.replace('/', "\\")
        .split('\\')
        .any(|segment| segment == "..")
}

fn is_blocked_prefix(norm: &str, prefix: &str) -> bool {
    norm == prefix || norm.starts_with(&format!("{prefix}\\"))
}

fn is_user_profile_root(norm: &str) -> bool {
    let parts: Vec<&str> = norm.split('\\').filter(|s| !s.is_empty()).collect();
    parts.len() == 3 && parts[0].ends_with(':') && parts[1] == "users"
}

pub fn validate_path_str(path_str: &str, allowed_scan_paths: Option<&HashSet<String>>) -> Result<(), SafetyError> {
    if has_parent_traversal(path_str) {
        return Err(SafetyError::ParentTraversal);
    }

    let norm = normalize_windows_style(path_str);

    for prefix in BLOCKED_WINDOWS_PREFIXES {
        if is_blocked_prefix(&norm, prefix) {
            return Err(SafetyError::BlockedSystemPath(path_str.to_string()));
        }
    }

    if is_user_profile_root(&norm) {
        return Err(SafetyError::BlockedUserProfileRoot(path_str.to_string()));
    }

    if let Some(allowed) = allowed_scan_paths {
        if !allowed.contains(&norm) {
            return Err(SafetyError::NotInScanResults(path_str.to_string()));
        }
    }

    Ok(())
}

pub fn validate_action(
    action: &CleanupAction,
    allowed_scan_paths: Option<&HashSet<String>>,
) -> Result<(), SafetyError> {
    let target: &Path = match action {
        CleanupAction::TrashFile { path }
        | CleanupAction::ClearCacheDir { path }
        | CleanupAction::DeleteFilePermanent { path } => path,
    };
    validate_path_str(&target.to_string_lossy(), allowed_scan_paths)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn blocks_critical_windows_paths() {
        assert!(matches!(
            validate_path_str("C:\\Windows\\System32\\drivers\\etc\\hosts", None),
            Err(SafetyError::BlockedSystemPath(_))
        ));
        assert!(matches!(
            validate_path_str("c:/program files/App/file.dll", None),
            Err(SafetyError::BlockedSystemPath(_))
        ));
        assert!(matches!(
            validate_path_str("C:\\Windows\\WinSxS", None),
            Err(SafetyError::BlockedSystemPath(_))
        ));
    }

    #[test]
    fn blocks_user_root_and_traversal() {
        assert!(matches!(
            validate_path_str("C:\\Users\\david\\", None),
            Err(SafetyError::BlockedUserProfileRoot(_))
        ));
        assert!(matches!(
            validate_path_str("C:\\Temp\\..\\Windows\\System32", None),
            Err(SafetyError::ParentTraversal)
        ));
    }

    #[test]
    fn requires_path_to_exist_in_scan() {
        let mut allowed = HashSet::new();
        allowed.insert(normalize_windows_style("C:\\Users\\david\\AppData\\Local\\Temp\\old.tmp"));

        let ok_action = CleanupAction::TrashFile {
            path: PathBuf::from("C:\\Users\\david\\AppData\\Local\\Temp\\old.tmp"),
        };
        assert!(validate_action(&ok_action, Some(&allowed)).is_ok());

        let bad_action = CleanupAction::TrashFile {
            path: PathBuf::from("C:\\Users\\david\\Documents\\secret.pdf"),
        };
        assert!(matches!(
            validate_action(&bad_action, Some(&allowed)),
            Err(SafetyError::NotInScanResults(_))
        ));
    }
}
