use crate::aggregator::{build_compact_summary, is_known_cache_path};
use crate::drives::{format_bytes, list_available_roots};
use crate::models::{CompactScanSummary, ScanResult};
use crate::scanner::{scan_directory, ScanProgress};
use eframe::egui;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActiveTab {
    Folders,
    Extensions,
    LargeFiles,
    AiAudit,
}

fn format_duration(d: Duration) -> String {
    let secs = d.as_secs_f64();
    if secs < 60.0 {
        format!("{secs:.2} s")
    } else {
        let total = d.as_secs();
        let mins = total / 60;
        let rem = total % 60;
        format!("{mins}m {rem:02}s")
    }
}

pub struct DiskCleanerApp {
    available_roots: Vec<PathBuf>,
    selected_path: String,
    scan_result: Option<ScanResult>,
    summary: Option<CompactScanSummary>,
    active_tab: ActiveTab,
    scanning: bool,
    cancel_flag: Arc<AtomicBool>,
    progress: Arc<ScanProgress>,
    rx: Option<Receiver<ScanResult>>,
    status_message: String,
    scan_start: Option<Instant>,
    scan_duration: Option<Duration>,
}

impl Default for DiskCleanerApp {
    fn default() -> Self {
        let available_roots = list_available_roots();
        let selected_path = available_roots
            .first()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();

        Self {
            available_roots,
            selected_path,
            scan_result: None,
            summary: None,
            active_tab: ActiveTab::Folders,
            scanning: false,
            cancel_flag: Arc::new(AtomicBool::new(false)),
            progress: Arc::new(ScanProgress::default()),
            rx: None,
            status_message: "Prêt. Choisis un disque ou un dossier puis lance le scan.".to_string(),
            scan_start: None,
            scan_duration: None,
        }
    }
}

impl DiskCleanerApp {
    fn start_scan(&mut self) {
        let root = PathBuf::from(self.selected_path.trim());
        if self.selected_path.trim().is_empty() || !root.exists() {
            self.status_message = format!("Chemin introuvable : {}", self.selected_path);
            return;
        }

        self.cancel_flag = Arc::new(AtomicBool::new(false));
        self.progress = Arc::new(ScanProgress::default());
        let cancel = Arc::clone(&self.cancel_flag);
        let progress = Arc::clone(&self.progress);

        let (tx, rx) = mpsc::channel();
        self.rx = Some(rx);
        self.scanning = true;
        self.scan_result = None;
        self.summary = None;
        self.scan_start = Some(Instant::now());
        self.scan_duration = None;
        self.status_message = format!("Scan en cours : {}", root.display());

        thread::spawn(move || {
            let res = scan_directory(&root, &cancel, Some(&progress));
            let _ = tx.send(res);
        });
    }

    fn cancel_scan(&mut self) {
        if self.scanning {
            self.cancel_flag.store(true, Ordering::Relaxed);
            self.status_message = "Annulation du scan en cours...".to_string();
        }
    }

    fn poll_scan(&mut self) {
        if let Some(rx) = &self.rx {
            if let Ok(res) = rx.try_recv() {
                self.scan_duration = self.scan_start.take().map(|t| t.elapsed());
                self.status_message = if res.cancelled {
                    format!(
                        "Scan annulé ({} fichiers, {}).",
                        res.total_files,
                        format_bytes(res.total_bytes)
                    )
                } else {
                    format!(
                        "Scan terminé : {} fichiers, {} ({} erreurs ignorées).",
                        res.total_files,
                        format_bytes(res.total_bytes),
                        res.skipped_errors
                    )
                };
                self.summary = Some(build_compact_summary(&res, 30, 30, 15));
                self.scan_result = Some(res);
                self.scanning = false;
                self.rx = None;
            }
        }
    }

    fn draw_folders_tab(&self, ui: &mut egui::Ui, summary: &CompactScanSummary) {
        if summary.top_dirs.is_empty() {
            ui.label("Aucun dossier trouvé.");
            return;
        }

        let max_size = summary
            .top_dirs
            .first()
            .map(|d| d.size_bytes.max(1))
            .unwrap_or(1);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for dir in &summary.top_dirs {
                let ratio = (dir.size_bytes as f32 / max_size as f32).clamp(0.0, 1.0);
                let is_cache = is_known_cache_path(&dir.path);

                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        if is_cache {
                            ui.colored_label(egui::Color32::from_rgb(245, 166, 35), "[CACHE]");
                        }
                        ui.label(&dir.path);
                    });
                    ui.add(
                        egui::ProgressBar::new(ratio)
                            .text(format_bytes(dir.size_bytes))
                            .show_percentage(),
                    );
                });
            }
        });
    }

    fn draw_extensions_tab(&self, ui: &mut egui::Ui, summary: &CompactScanSummary) {
        if summary.by_extension.is_empty() {
            ui.label("Aucune extension trouvée.");
            return;
        }

        let total = summary.total_bytes.max(1);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for ext in &summary.by_extension {
                let ratio = (ext.size_bytes as f32 / total as f32).clamp(0.0, 1.0);
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        ui.strong(&ext.extension);
                        ui.label(format!(
                            "({} fichiers) — {}",
                            ext.file_count,
                            format_bytes(ext.size_bytes)
                        ));
                    });
                    ui.add(egui::ProgressBar::new(ratio).show_percentage());
                });
            }
        });
    }

    fn draw_large_files_tab(&self, ui: &mut egui::Ui, summary: &CompactScanSummary) {
        if summary.top_files.is_empty() {
            ui.label("Aucun fichier trouvé.");
            return;
        }

        let max_size = summary
            .top_files
            .first()
            .map(|f| f.size_bytes.max(1))
            .unwrap_or(1);

        egui::ScrollArea::vertical().show(ui, |ui| {
            for file in &summary.top_files {
                let ratio = (file.size_bytes as f32 / max_size as f32).clamp(0.0, 1.0);
                let ext = file.extension.as_deref().unwrap_or("-");

                ui.group(|ui| {
                    ui.label(&file.path);
                    ui.horizontal(|ui| {
                        ui.label(format!("Ext: {ext}"));
                        ui.separator();
                        ui.label(format_bytes(file.size_bytes));
                    });
                    ui.add(egui::ProgressBar::new(ratio));
                });
            }
        });
    }

    fn draw_ai_audit_tab(&self, ui: &mut egui::Ui) {
        ui.heading("Audit IA local (Ollama — qwen3:14b)");
        ui.add_space(6.0);
        ui.label("La connexion à Ollama (GET /api/tags, POST /api/chat) et le nettoyage sécurisé (Simulation / Corbeille) seront branchés au Jalon 3.");
        ui.add_space(10.0);
        ui.add_enabled(false, egui::Button::new("Audit des optimisations (Jalon 3)"));
    }
}

impl eframe::App for DiskCleanerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_scan();

        if self.scanning {
            ui.ctx().request_repaint();
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("Racine :");
                egui::ComboBox::from_id_salt("roots_combo")
                    .selected_text(&self.selected_path)
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        for root in &self.available_roots {
                            let text = root.to_string_lossy().into_owned();
                            ui.selectable_value(&mut self.selected_path, text.clone(), text);
                        }
                    });

                ui.add(
                    egui::TextEdit::singleline(&mut self.selected_path)
                        .hint_text("Chemin à scanner...")
                        .desired_width(320.0),
                );

                if ui
                    .add_enabled(!self.scanning, egui::Button::new("Scanner"))
                    .clicked()
                {
                    self.start_scan();
                }

                if ui
                    .add_enabled(self.scanning, egui::Button::new("Annuler"))
                    .clicked()
                {
                    self.cancel_scan();
                }
            });

            ui.add_space(4.0);
            if self.scanning {
                let files = self.progress.files_scanned.load(Ordering::Relaxed);
                let bytes = self.progress.bytes_scanned.load(Ordering::Relaxed);
                let errs = self.progress.errors.load(Ordering::Relaxed);
                let elapsed = self
                    .scan_start
                    .map(|t| format_duration(t.elapsed()))
                    .unwrap_or_default();

                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label(format!(
                        "{files} fichiers | {} | {errs} erreurs ignorées",
                        format_bytes(bytes)
                    ));
                    ui.separator();
                    ui.label(format!("⏱ {elapsed}"));
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label(&self.status_message);
                    if let Some(d) = self.scan_duration {
                        ui.separator();
                        ui.label(format!("⏱ {}", format_duration(d)));
                    }
                });
            }

            ui.separator();

            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.active_tab, ActiveTab::Folders, "Dossiers");
                ui.selectable_value(&mut self.active_tab, ActiveTab::Extensions, "Extensions");
                ui.selectable_value(&mut self.active_tab, ActiveTab::LargeFiles, "Gros fichiers");
                ui.selectable_value(&mut self.active_tab, ActiveTab::AiAudit, "Audit IA");
            });
            ui.separator();

            match self.active_tab {
                ActiveTab::AiAudit => self.draw_ai_audit_tab(ui),
                _ => match &self.summary {
                    Some(summary) => match self.active_tab {
                        ActiveTab::Folders => self.draw_folders_tab(ui, summary),
                        ActiveTab::Extensions => self.draw_extensions_tab(ui, summary),
                        ActiveTab::LargeFiles => self.draw_large_files_tab(ui, summary),
                        ActiveTab::AiAudit => unreachable!(),
                    },
                    None => {
                        ui.label("Aucun résultat pour l'instant. Lance un scan.");
                    }
                },
            }
        });
    }
}
