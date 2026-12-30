use crate::models::CleanupAction;
use crate::safety::{validate_action, SafetyError};
use std::collections::HashSet;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionMode {
    DryRun,
    Trash,
}

#[derive(Debug, Clone)]
pub struct ActionLogEntry {
    pub description: String,
    pub ok: bool,
}

pub fn execute_action(
    action: &CleanupAction,
    mode: ExecutionMode,
    allowed_scan_paths: Option<&HashSet<String>>,
) -> ActionLogEntry {
    if let Err(err) = validate_action(action, allowed_scan_paths) {
        let msg = match err {
            SafetyError::ParentTraversal => "Refusé : traversée '..' interdite",
            SafetyError::BlockedSystemPath(_) => "Refusé : chemin système protégé",
            SafetyError::BlockedUserProfileRoot(_) => "Refusé : racine du profil utilisateur protégée",
            SafetyError::NotInScanResults(_) => "Refusé : chemin absent du dernier scan",
        };
        return ActionLogEntry {
            description: msg.to_string(),
            ok: false,
        };
    }

    let target: &Path = match action {
        CleanupAction::TrashFile { path }
        | CleanupAction::ClearCacheDir { path }
        | CleanupAction::DeleteFilePermanent { path } => path,
    };

    match mode {
        ExecutionMode::DryRun => ActionLogEntry {
            description: format!("[SIMULATION] Action autorisée sur : {}", target.display()),
            ok: true,
        },
        ExecutionMode::Trash => match trash::delete(target) {
            Ok(()) => ActionLogEntry {
                description: format!("[CORBEILLE] Déplacé vers la corbeille : {}", target.display()),
                ok: true,
            },
            Err(e) => ActionLogEntry {
                description: format!("[ERREUR] Échec pour {} : {e}", target.display()),
                ok: false,
            },
        },
    }
}
