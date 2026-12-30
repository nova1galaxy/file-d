use std::path::PathBuf;
use std::sync::{Arc, atomic::{AtomicBool, Ordering}, mpsc};
use eframe::egui;
use crate::drives::{list_available_roots, format_bytes};
use crate::scanner::scan_directory;
use crate::aggregator::is_known_cache_path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveTab {
    Folders,
    Extensions,
    LargeFiles,
    AiAudit,
}

#[derive(Default)]
struct DiskCleanerApp {
    available_roots: Vec<PathBuf>,
    selected_path: String,
    scan_result: Option<ScanResult>,
    summary: Option<CompactScanSummary>,
    active_tab: ActiveTab,
    scanning: bool,
    cancel_flag: Arc<AtomicBool>,
    progress: Arc<ScanProgress>,
    rx: Option<mpsc::Receiver<ScanResult>>,
}

impl eframe::App for DiskClean端 {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // 1. Initialisation des racines disponibles
        if self.available_roots.is_empty() {
            self.available_roots = list_available_roots();
            if let Some(root) = self.available_roots.first() {
                self.selected_path = root.to_string_lossy().to_string();
            }
        }

        // 2. Vérification des résultats de scan
        if let Some(rx) = &mut self.rx {
            if let Ok(result) = rx.try_recv() {
                self.scan_result = Some(result);
                self.summary = Some(build_compact_summary(&result, 30, 30, 15));
                self.scanning = false;
            }
        }

        // 3. UI principal
        egui::TopBottomPanel::new("main_toolbar", egui::Align::LEFT).show(ctx, |ui| {
            // Sélecteur de racine
            if !self.available_roots.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Racine : ");
                    egui::ComboBox::new("root_selector", "")
                        .selected_text(&self.selected_path)
                        .show_ui(ui, |ui| {
                            for root in &self.available_roots {
                                let root_str = root.to_string_lossy();
                                if ui.selectable_value(&mut self.selected_path, root_str.clone(), root_str.as_ref()) {
                                    self.selected_path = root_str;
                                }
                            }
                        });
                });
            }

            // Champ personnalisé
            ui.horizontal(|ui| {
                ui.label("Dossier personnalisé : ");
                egui::TextEdit::singleline(&mut self.selected_path).desired_width(300.0).ui(ui);
            });

            // Boutons d'action
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !self.scanning {
                    if ui.button("Scanner").clicked() {
                        let selected = PathBuf::from(&self.selected_path);
                        let (tx, rx) = mpsc::channel();
                        self.rx = Some(rx);
                        self.cancel_flag = Arc::new(AtomicBool::new(false));
                        self.progress = Arc::new(ScanProgress::default());
                        self.scanning = true;

                        let cancel_flag = self.cancel_flag.clone();
                        let progress = self.progress.clone();
                        let tx_clone = tx.clone();

                        std::thread::spawn(move || {
                            let result = scan_directory(&selected, &cancel_flag, &progress);
                            tx_clone.send(result).ok();
                        });
                    }
                } else {
                    if ui.button("Annuler").clicked() {
                        self.cancel_flag.store(true, Ordering::Relaxed);
                    }
                }
            });
        });

        // 4. Barre de progression
        if self.scanning {
            let progress = self.progress.load();
            egui::TopBottomPanel::new("progress_bar", egui::Align::LEFT).show(ctx, |ui| {
                ui.allocate_space(egui::Vec2::new(ui.available_width(), 30.0));
                ui.horizontal(|ui| {
                    ui.label(format!("Scanning: {} fichiers | {}", progress.files_scanned, format_bytes(progress.total_size)));
                    let progress_bar = egui::ProgressBar::new(progress.files_scanned as f32 / 1000.0);
                    ui.add(progress_bar);
                });
            });
        }

        // 5. Onglets
        egui::TopBottomPanel::new("tabs", egui::Align::LEFT).show(ctx, |ui| {
            ui.horizontal(|ui| {
                let tab_names = [
                    "Dossiers",
                    "Extensions",
                    "Gros fichiers",
                    "Audit IA",
                ];
                let tab_buttons: Vec<_> = tab_names.iter().map(|&name| {
                    egui::Button::new(name).frame(egui::Frame::none()).min_size(egui::Vec2::new(80.0, 20.0))
                }).collect();

                for (i, btn) in tab_buttons.into_iter().enumerate() {
                    if ui.add(btn).clicked() {
                        self.active_tab = match i {
                            0 => ActiveTab::Folders,
                            1 => ActiveTab::Extensions,
                            2 => ActiveTab::LargeFiles,
                            3 => ActiveTab::AiAudit,
                            _ => self.active_tab,
                        };
                    }
                }
            });
        });

        // 6. Contenu des onglets
        egui::CentralPanel::default().show(ctx, |ui| {
            match self.active_tab {
                ActiveTab::Folders => {
                    if let Some(summary) = &self.summary {
                        ui.label("Dossiers : ");
                        for dir in &summary.top_dirs {
                            let is_cache = is_known_cache_path(&dir.path);
                            ui.horizontal(|ui| {
                                ui.label(format!("{} ({})", dir.name, format_bytes(dir.size)));
                                if is_cache {
                                    ui.label("[CACHE]");
                                }
                                ui.add(egui::ProgressBar::new(dir.size as f32 / summary.total_size as f32));
                            });
                        }
                    }
                },
                ActiveTab::Extensions => {
                    if let Some(summary) = &self.summary {
                        ui.label("Extensions : ");
                        for (ext, files) in &summary.by_extension {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} ({} fichiers) - {}", ext, files.len(), format_bytes(files.iter().map(|f| f.size).sum()))));
                                ui.add(egui::ProgressBar::new(files.iter().map(|f| f.size).sum() as f32 / summary.total_size as f32));
                            });
                        }
                    }
                },
                ActiveTab::LargeFiles => {
                    if let Some(summary) = &self.summary {
                        ui.label("Gros fichiers : ");
                        for file in &summary.top_files {
                            ui.horizontal(|ui| {
                                ui.label(format!("{} ({}) - {}", file.path.display(), file.ext, format_bytes(file.size)));
                                ui.add(egui::ProgressBar::new(file.size as f32 / summary.total_size as f32));
                            });
                        }
                    }
                },
                ActiveTab::AiAudit => {
                    ui.label("Audit IA (connecté à Qwen3:14b) - Fonctionnalité disponible au Jalon 3");
                    if ui.button("Audit des optimisations").clicked() {
                        // À implémenter au Jalon 3
                    }
                },
            }
        });
    }
}

// Types utilisés (à définir dans d'autres modules)
struct ScanResult;
struct CompactScanSummary {
    top_dirs: Vec<DirSummary>,
    by_extension: Vec<(String, Vec<FileSummary>)>,
    top_files: Vec<FileSummary>,
    total_size: u64,
}
struct DirSummary {
    name: String,
    path: PathBuf,
    size: u64,
}
struct FileSummary {
    path: PathBuf,
    ext: String,
    size: u64,
}
struct ScanProgress {
    files_scanned: u64,
    total_size: u64,
}
impl Default for ScanProgress {
    fn default() -> Self {
        ScanProgress {
            files_scanned: 0,
            total_size: 0,
        }
    }
}
impl ScanProgress {
    fn load(&self) -> Self {
        self.clone()
    }
}
fn build_compact_summary(result: &ScanResult, top_dirs: usize, top_files: usize, max_ext: usize) -> CompactScanSummary {
    // Implémentation simplifiée
    CompactScanSummary {
        top_dirs: vec![DirSummary {
            name: "Exemple".to_string(),
            path: PathBuf::from("/chemin/exemple"),
            size: 1024 * 1024 * 1024,
        }],
        by_extension: vec![(".tmp".to_string(), vec![FileSummary {
            path: PathBuf::from("/tmp/fichier.tmp"),
            ext: ".tmp".to_string(),
            size: 1024 * 1024,
        }])],
        top_files: vec![FileSummary {
            path: PathBuf::from("/tmp/grand_fichier.tmp"),
            ext: ".tmp".to_string(),
            size: 1024 * 1024 * 1024,
        }],
        total_size: 1024 * 1024 * 1024 * 1024,
    }
}