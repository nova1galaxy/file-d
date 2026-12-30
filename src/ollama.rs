use crate::models::CompactScanSummary;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const DEFAULT_OLLAMA_URL: &str = "http://127.0.0.1:11434";

pub fn default_models_dir() -> PathBuf {
    if let Ok(env_dir) = std::env::var("OLLAMA_MODELS") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }

    #[cfg(windows)]
    {
        if let Ok(profile) = std::env::var("USERPROFILE") {
            return PathBuf::from(profile).join(".ollama").join("models");
        }
        PathBuf::from("C:\\")
    }

    #[cfg(not(windows))]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home).join(".ollama").join("models");
        }
        PathBuf::from("/")
    }
}

/// Liste les modèles présents dans `dir` de manière NON récursive.
/// Ne retourne rien si le dossier n'existe pas ou ne contient pas de modèles.
pub fn list_local_models(dir: &Path) -> Vec<String> {
    if !dir.is_dir() {
        return Vec::new();
    }

    let mut models = Vec::new();

    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if matches!(name.as_str(), "blobs" | "manifests" | "manifests-v2" | "metadata")
                || name.starts_with('.')
            {
                continue;
            }
            models.push(name);
        }
    }

    let library_dirs = [
        dir.join("manifests").join("registry.ollama.ai").join("library"),
        dir.join("manifests-v2").join("ollama.com").join("library"),
    ];

    for library_dir in library_dirs {
        if !library_dir.is_dir() {
            continue;
        }
        if let Ok(model_entries) = std::fs::read_dir(library_dir) {
            for model_entry in model_entries.flatten() {
                if !model_entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    continue;
                }
                let model_name = model_entry.file_name().to_string_lossy().into_owned();
                let mut found_tag = false;
                if let Ok(tag_entries) = std::fs::read_dir(model_entry.path()) {
                    for tag_entry in tag_entries.flatten() {
                        if tag_entry.file_type().map(|t| t.is_file()).unwrap_or(false) {
                            let tag = tag_entry.file_name().to_string_lossy().into_owned();
                            let full = format!("{model_name}:{tag}");
                            if !models.contains(&full) {
                                models.push(full);
                            }
                            found_tag = true;
                        }
                    }
                }
                if !found_tag && !models.contains(&model_name) {
                    models.push(model_name);
                }
            }
        }
    }

    models.sort_unstable();
    models
}

/// Retire les blocs `<think>...</think>` émis par certains modèles de raisonnement.
pub fn strip_think_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;

    while let Some(start) = rest.find("<think>") {
        out.push_str(&rest[..start]);
        if let Some(end) = rest[start..].find("</think>") {
            rest = &rest[start + end + "</think>".len()..];
        } else {
            return out.trim().to_string();
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditItem {
    pub path: String,
    pub size_gb: f64,
    pub reason: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub selected: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditResult {
    pub summary: String,
    pub max_potential_gb: f64,
    pub items: Vec<AuditItem>,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    stream: bool,
    format: &'a str,
    messages: Vec<ChatMessage<'a>>,
}

#[derive(Deserialize)]
struct ChatResponseMessage {
    content: String,
}

#[derive(Deserialize)]
struct ChatResponse {
    message: ChatResponseMessage,
}

pub fn run_audit(
    base_url: &str,
    model: &str,
    summary: &CompactScanSummary,
    target_gb: f64,
    scanned_root: &str,
) -> Result<AuditResult, String> {
    let url = format!("{}/api/chat", base_url.trim_end_matches('/'));
    let summary_json =
        serde_json::to_string_pretty(summary).map_err(|e| format!("Erreur JSON : {e}"))?;

    let total_gb = summary.total_bytes as f64 / 1_073_741_824.0;
    let is_system_drive = scanned_root
        .trim()
        .to_ascii_uppercase()
        .starts_with("C:");
    let drive_kind = if is_system_drive {
        "disque système Windows (C:)"
    } else {
        "disque secondaire / de données (non-système)"
    };

    let system_prompt = "Tu es un assistant d'optimisation de stockage disque sous Windows. \
Analyse le résumé JSON fourni en tenant compte explicitement de la lettre du lecteur, de sa nature \
(disque système C: vs autre disque), de la taille totale occupée et de l'objectif de libération en Go. \
RÈGLES STRICTES :\n\
1. Tout fichier ou dossier du scan (y compris personnel, jeu, média, archive) peut être proposé.\n\
2. INCLUSION ET INTÉGRITÉ DES JEUX ET LOGICIELS : N'EXCLUS PAS les jeux et logiciels ! \
Propose-les au contraire pour donner un maximum de choix à l'utilisateur (même décochés par défaut). \
En revanche, NE PROPOSE JAMAIS un sous-fichier ou sous-dossier interne (ex. StreamingAssets, AudioAssets, \
AssetBundles, Paks, .dll) : propose UNIQUEMENT le dossier racine complet du jeu ou du logiciel \
(ex. C:\\Program Files\\HoYoPlay\\games\\Genshin Impact game). \
Ne propose pas non plus en même temps un dossier parent ET ses sous-dossiers. \
De plus, NE PROPOSE JAMAIS un dossier conteneur regroupant plusieurs jeux ou logiciels \
(ex. steamapps\\common, steamapps, SteamLibrary, Epic Games, HoYoPlay\\games) : \
propose uniquement chaque jeu ou logiciel individuellement (ex. C:\\SteamLibrary\\steamapps\\common\\NomDuJeu).\n\
3. SÉLECTION PAR DÉFAUT : NE COCHE PAS tout. Mets \"selected\": true uniquement sur le sous-ensemble \
pertinent permettant d'atteindre l'objectif (>= objectif, marge supérieure autorisée, pas inférieure), \
et laisse \"selected\": false sur le reste.\n\
4. Réponds UNIQUEMENT en JSON valide respectant exactement ce schéma :\n\
{\n\
  \"summary\": \"Synthèse concise en français\",\n\
  \"max_potential_gb\": 123.45,\n\
  \"items\": [\n\
    {\n\
      \"path\": \"C:\\\\chemin\\\\exact\",\n\
      \"size_gb\": 12.3,\n\
      \"category\": \"cache | temp | logiciel | jeu | media | archive | autre\",\n\
      \"reason\": \"Explication courte en français\",\n\
      \"selected\": false\n\
    }\n\
  ]\n\
}\n\
Propose entre 12 et 25 pistes variées et non redondantes (incluant jeux, logiciels, caches, temp, archives, médias) quand le scan le permet.";

    let user_prompt = format!(
        "Disque / dossier scanné : {scanned_root} ({drive_kind}).\n\
Taille totale scannée : {total_gb:.2} Go.\n\
Objectif de stockage à libérer (STRICT, minimum à atteindre) : {target_gb:.2} Go.\n\
Voici le résumé compact du scan à analyser :\n```json\n{summary_json}\n```"
    );

    let payload = ChatRequest {
        model,
        stream: false,
        format: "json",
        messages: vec![
            ChatMessage {
                role: "system",
                content: system_prompt,
            },
            ChatMessage {
                role: "user",
                content: &user_prompt,
            },
        ],
    };

    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(300))
        .build();

    let resp = agent
        .post(&url)
        .send_json(payload)
        .map_err(|e| format!("Impossible de contacter Ollama ({url}) : {e}"))?;

    let parsed: ChatResponse = resp
        .into_json()
        .map_err(|e| format!("Réponse Ollama invalide : {e}"))?;

    let cleaned = strip_think_tags(&parsed.message.content);
    let mut result: AuditResult = serde_json::from_str(&cleaned)
        .map_err(|e| format!("JSON retourné par l'IA invalide : {e}\nBrut : {cleaned}"))?;

    // Filtre de sécurité : ne jamais proposer un dossier conteneur regroupant plusieurs jeux (ex. steamapps\common)
    result.items.retain(|item| {
        let p = item.path.trim().trim_end_matches(['\\', '/']).to_lowercase().replace('/', "\\");
        !(p.ends_with("\\steamapps\\common")
            || p.ends_with("\\steamapps")
            || p.ends_with("\\steamlibrary")
            || p.ends_with("\\epic games")
            || p.ends_with("\\hoyoplay\\games"))
    });

    // Recalcule proprement la sélection par défaut pour respecter l'objectif sans tout cocher :
    // 1. On garde d'abord les éléments que l'IA avait déjà cochés, jusqu'à atteindre target_gb.
    // 2. Si ça ne suffit pas, on coche les suivants non cochés jusqu'à atteindre target_gb.
    // 3. Dès que l'objectif est atteint, tous les éléments restants restent décochés.
    let mut selected_sum = 0.0_f64;
    if target_gb <= 0.0 {
        for item in &mut result.items {
            item.selected = false;
        }
    } else {
        for item in &mut result.items {
            if item.selected {
                if selected_sum < target_gb {
                    selected_sum += item.size_gb;
                } else {
                    item.selected = false;
                }
            }
        }
        if selected_sum < target_gb {
            for item in &mut result.items {
                if !item.selected {
                    item.selected = true;
                    selected_sum += item.size_gb;
                    if selected_sum >= target_gb {
                        break;
                    }
                }
            }
        }
    }

    if result.max_potential_gb <= 0.0 {
        result.max_potential_gb = result.items.iter().map(|i| i.size_gb).sum();
    }

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_think_blocks() {
        let raw = "<think>raisonnement interne</think>\nVoici le résultat.";
        assert_eq!(strip_think_tags(raw), "Voici le résultat.");
    }

    #[test]
    fn list_local_models_missing_dir_is_empty() {
        let models = list_local_models(Path::new("/chemin/inexistant/ai_disk_cleaner"));
        assert!(models.is_empty());
    }
}
