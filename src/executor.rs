use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeleteMode {
    Trash,
    Permanent,
}

#[derive(Debug, Default)]
pub struct ExecutionReport {
    pub deleted_paths: Vec<String>,
    pub errors: Vec<(String, String)>,
}

pub fn execute_deletion(paths: &[String], mode: DeleteMode) -> ExecutionReport {
    let mut report = ExecutionReport::default();

    for path_str in paths {
        let res = match mode {
            DeleteMode::Permanent => delete_permanent(Path::new(path_str)),
            DeleteMode::Trash => move_to_trash(path_str),
        };

        match res {
            Ok(()) => report.deleted_paths.push(path_str.clone()),
            Err(err) => report.errors.push((path_str.clone(), err)),
        }
    }

    report
}

fn delete_permanent(path: &Path) -> Result<(), String> {
    if !path.exists() {
        return Err("Introuvable (déjà supprimé ou déplacé)".to_string());
    }
    if path.is_dir() {
        fs::remove_dir_all(path).map_err(|e| e.to_string())
    } else {
        fs::remove_file(path).map_err(|e| e.to_string())
    }
}

#[cfg(target_os = "windows")]
fn move_to_trash(path_str: &str) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;

    #[repr(C)]
    #[allow(non_snake_case)]
    struct ShFileOpStructW {
        hwnd: *mut std::ffi::c_void,
        wFunc: u32,
        pFrom: *const u16,
        pTo: *const u16,
        fFlags: u16,
        fAnyOperationsAborted: i32,
        hNameMappings: *mut std::ffi::c_void,
        lpszProgressTitle: *const u16,
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHFileOperationW(lp_file_op: *mut ShFileOpStructW) -> i32;
    }

    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u16 = 0x0004;
    const FOF_NOCONFIRMATION: u16 = 0x0010;
    const FOF_ALLOWUNDO: u16 = 0x0040;
    const FOF_NOERRORUI: u16 = 0x0400;

    let p = Path::new(path_str);
    if !p.exists() {
        return Err("Introuvable (déjà supprimé ou déplacé)".to_string());
    }

    // Résout les lecteurs virtuels (ex: subst B: -> C:\B) pour que la corbeille Windows fonctionne
    let resolved = fs::canonicalize(p)
        .map(|cp| {
            let s = cp.to_string_lossy().into_owned();
            if let Some(stripped) = s.strip_prefix("\\\\?\\UNC\\") {
                format!("\\\\{stripped}")
            } else if let Some(stripped) = s.strip_prefix("\\\\?\\") {
                stripped.to_string()
            } else {
                s
            }
        })
        .unwrap_or_else(|_| path_str.replace('/', "\\"));

    // SHFileOperationW exige une chaîne UTF-16 terminée par un double \0
    let mut wide: Vec<u16> = OsStr::new(&resolved).encode_wide().collect();
    wide.push(0);
    wide.push(0);

    let mut op = ShFileOpStructW {
        hwnd: ptr::null_mut(),
        wFunc: FO_DELETE,
        pFrom: wide.as_ptr(),
        pTo: ptr::null(),
        fFlags: FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT,
        fAnyOperationsAborted: 0,
        hNameMappings: ptr::null_mut(),
        lpszProgressTitle: ptr::null(),
    };

    let code = unsafe { SHFileOperationW(&mut op) };
    if code == 0 && op.fAnyOperationsAborted == 0 {
        Ok(())
    } else if op.fAnyOperationsAborted != 0 {
        Err("Opération annulée par le système".to_string())
    } else {
        Err(format!("Erreur Windows SHFileOperationW (code 0x{code:X})"))
    }
}

#[cfg(not(target_os = "windows"))]
fn move_to_trash(_path_str: &str) -> Result<(), String> {
    Err("La corbeille Windows n'est disponible que sous Windows.".to_string())
}
