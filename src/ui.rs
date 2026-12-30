use crate::aggregator::{build_compact_summary, is_known_cache_path};
use crate::drives::{format_bytes, list_available_roots};
use crate::models::{CompactScanSummary, ScanResult};
use crate::ollama::{default_models_dir, list_local_models, run_audit, AuditResult, DEFAULT_OLLAMA_URL};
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
    Settings,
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

fn resolve_browse_start_dir(selected_path: &str, available_roots: &[PathBuf]) -> Option<PathBuf> {
    let trimmed = selected_path.trim();
    if !trimmed.is_empty() {
        let candidate = PathBuf::from(trimmed);
        if candidate.is_dir() {
            return Some(candidate);
        }

        // Extrait la lettre de lecteur (ex: "B:\foo\bar" ou "B:" -> "B:\")
        let bytes = trimmed.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let drive_root = PathBuf::from(format!("{}:\\", (bytes[0] as char).to_ascii_uppercase()));
            if drive_root.exists() {
                return Some(drive_root);
            }
        }
    }

    available_roots.first().cloned()
}

struct AppIcons {
    browse: egui::TextureHandle,
    scan: egui::TextureHandle,
    cancel: egui::TextureHandle,
    tab_folders: egui::TextureHandle,
    tab_extensions: egui::TextureHandle,
    tab_large_files: egui::TextureHandle,
    tab_ai: egui::TextureHandle,
    settings: egui::TextureHandle,
    refresh: egui::TextureHandle,
    ai_run: egui::TextureHandle,
    trash: egui::TextureHandle,
}

fn load_icon_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> egui::TextureHandle {
    let img = image::load_from_memory(bytes)
        .unwrap_or_else(|e| panic!("Impossible de décoder l'icône {name}: {e}"))
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    let pixels = img.into_raw();
    let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
    ctx.load_texture(name, color_image, egui::TextureOptions::LINEAR)
}

impl AppIcons {
    fn load(ctx: &egui::Context) -> Self {
        Self {
            browse: load_icon_texture(ctx, "icon_browse", include_bytes!("../assets/icons/browse.png")),
            scan: load_icon_texture(ctx, "icon_scan", include_bytes!("../assets/icons/scan.png")),
            cancel: load_icon_texture(ctx, "icon_cancel", include_bytes!("../assets/icons/cancel.png")),
            tab_folders: load_icon_texture(ctx, "icon_tab_folders", include_bytes!("../assets/icons/tab_folders.png")),
            tab_extensions: load_icon_texture(ctx, "icon_tab_extensions", include_bytes!("../assets/icons/tab_extensions.png")),
            tab_large_files: load_icon_texture(ctx, "icon_tab_large_files", include_bytes!("../assets/icons/tab_large_files.png")),
            tab_ai: load_icon_texture(ctx, "icon_tab_ai", include_bytes!("../assets/icons/tab_ai.png")),
            settings: load_icon_texture(ctx, "icon_settings", include_bytes!("../assets/icons/settings.png")),
            refresh: load_icon_texture(ctx, "icon_refresh", include_bytes!("../assets/icons/refresh.png")),
            ai_run: load_icon_texture(ctx, "icon_ai_run", include_bytes!("../assets/icons/ai_run.png")),
            trash: load_icon_texture(ctx, "icon_trash", include_bytes!("../assets/icons/trash.png")),
        }
    }
}

fn icon_button(
    ui: &mut egui::Ui,
    texture: &egui::TextureHandle,
    tooltip: &str,
    size: f32,
    fill: Option<egui::Color32>,
    enabled: bool,
) -> egui::Response {
    let img = egui::Image::new(texture)
        .fit_to_exact_size(egui::vec2(size, size));
    let mut btn = egui::Button::image(img)
        .min_size(egui::vec2(size + 14.0, size + 14.0))
        .corner_radius(egui::CornerRadius::same(8));
    if let Some(color) = fill {
        btn = btn.fill(if enabled {
            color
        } else {
            color.linear_multiply(0.35)
        });
    }
    ui.add_enabled(enabled, btn).on_hover_text(tooltip)
}

#[cfg(windows)]
fn get_disk_capacity_gb(path: &str) -> Option<f64> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let trimmed = path.trim();
    let root = if trimmed.len() >= 2 && trimmed.as_bytes()[0].is_ascii_alphabetic() && trimmed.as_bytes()[1] == b':' {
        format!("{}:\\", (trimmed.as_bytes()[0] as char).to_ascii_uppercase())
    } else {
        trimmed.to_string()
    };

    let wide: Vec<u16> = OsStr::new(&root).encode_wide().chain(std::iter::once(0)).collect();
    let mut free_avail = 0u64;
    let mut total_bytes = 0u64;
    let mut total_free = 0u64;

    let ok = unsafe {
        GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total_bytes, &mut total_free)
    };
    if ok != 0 && total_bytes > 0 {
        Some(total_bytes as f64 / 1_073_741_824.0)
    } else {
        None
    }
}

#[cfg(not(windows))]
fn get_disk_capacity_gb(_path: &str) -> Option<f64> {
    None
}

fn draw_storage_donut(
    ui: &mut egui::Ui,
    disk_capacity_gb: f64,
    used_gb: f64,
    target_gb: f64,
    selected_gb: f64,
    size: f32,
) {
    let cap = disk_capacity_gb.max(used_gb).max(0.01);
    let used_frac = (used_gb / cap).clamp(0.0, 1.0) as f32;
    let selected_frac = (selected_gb / cap).clamp(0.0, used_frac as f64) as f32;
    let target_frac = (target_gb / cap).clamp(0.0, 1.0) as f32;

    let desired = egui::vec2(size, size);
    let (rect, _resp) = ui.allocate_exact_size(desired, egui::Sense::hover());
    let center = rect.center();
    let radius = size * 0.41;
    let thickness = (size * 0.13).clamp(12.0, 26.0);
    let painter = ui.painter();

    let start_angle = -std::f32::consts::FRAC_PI_2;
    let steps = 120;

    // 1. Fond gris = espace libre / inoccupé sur le disque
    let gray = egui::Color32::from_gray(68);
    for i in 0..steps {
        let a0 = start_angle + (i as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = start_angle + ((i + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        let p0 = center + egui::vec2(a0.cos(), a0.sin()) * radius;
        let p1 = center + egui::vec2(a1.cos(), a1.sin()) * radius;
        painter.line_segment([p0, p1], egui::Stroke::new(thickness, gray));
    }

    // 2. Arc bleu = espace réellement occupé
    let blue = egui::Color32::from_rgb(59, 130, 246);
    let blue_steps = ((steps as f32) * used_frac).round() as usize;
    for i in 0..blue_steps {
        let a0 = start_angle + (i as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = start_angle + ((i + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        let p0 = center + egui::vec2(a0.cos(), a0.sin()) * radius;
        let p1 = center + egui::vec2(a1.cos(), a1.sin()) * radius;
        painter.line_segment([p0, p1], egui::Stroke::new(thickness, blue));
    }

    // 3. Arc vert par-dessus le bleu = espace sélectionné pour suppression
    let green = egui::Color32::from_rgb(46, 204, 113);
    let green_steps = ((steps as f32) * selected_frac).round() as usize;
    for i in 0..green_steps {
        let a0 = start_angle + (i as f32 / steps as f32) * std::f32::consts::TAU;
        let a1 = start_angle + ((i + 1) as f32 / steps as f32) * std::f32::consts::TAU;
        let p0 = center + egui::vec2(a0.cos(), a0.sin()) * radius;
        let p1 = center + egui::vec2(a1.cos(), a1.sin()) * radius;
        painter.line_segment([p0, p1], egui::Stroke::new(thickness, green));
    }

    // 4. Barre repère blanche = objectif figé au moment de l'audit
    let target_angle = start_angle + target_frac * std::f32::consts::TAU;
    let dir = egui::vec2(target_angle.cos(), target_angle.sin());
    let inner = center + dir * (radius - thickness * 0.72);
    let outer = center + dir * (radius + thickness * 0.72);
    painter.line_segment([inner, outer], egui::Stroke::new(3.5, egui::Color32::WHITE));

    // 5. Texte central
    let remaining_gb = (used_gb - selected_gb).max(0.0);
    painter.text(
        center - egui::vec2(0.0, 7.0),
        egui::Align2::CENTER_CENTER,
        format!("{selected_gb:.1} Go"),
        egui::FontId::proportional(14.5),
        green,
    );
    painter.text(
        center + egui::vec2(0.0, 10.0),
        egui::Align2::CENTER_CENTER,
        format!("reste {remaining_gb:.1}"),
        egui::FontId::proportional(11.0),
        ui.visuals().weak_text_color(),
    );
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeleteConfirmMode {
    Permanent,
    Trash,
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
    ollama_url: String,
    models_dir: String,
    available_models: Vec<String>,
    selected_model: Option<String>,
    audit_running: bool,
    audit_rx: Option<Receiver<Result<AuditResult, String>>>,
    audit_output: Option<AuditResult>,
    target_gb: f64,
    audit_target_gb: f64,
    recommended_gb: f64,
    max_recommended_gb: f64,
    anim_from_gb: f64,
    anim_to_gb: f64,
    anim_current_gb: f64,
    anim_start: Option<Instant>,
    audit_error: Option<String>,
    icons: Option<AppIcons>,
    dark_mode: bool,
    show_delete_modal: bool,
    right_panel_width: f32,
    delete_confirm_mode: Option<DeleteConfirmMode>,
    last_delete_status: Option<String>,
}

impl Default for DiskCleanerApp {
    fn default() -> Self {
        let available_roots = list_available_roots();
        let selected_path = available_roots
            .first()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let default_dir = default_models_dir();
        let available_models = list_local_models(&default_dir);
        let selected_model = available_models.first().cloned();
        let models_dir_str = default_dir.to_string_lossy().into_owned();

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
            ollama_url: DEFAULT_OLLAMA_URL.to_string(),
            models_dir: models_dir_str,
            available_models,
            selected_model,
            audit_running: false,
            audit_rx: None,
            audit_output: None,
            target_gb: 0.0,
            audit_target_gb: 0.0,
            recommended_gb: 0.0,
            max_recommended_gb: 0.0,
            anim_from_gb: 0.0,
            anim_to_gb: 0.0,
            anim_current_gb: 0.0,
            anim_start: None,
            audit_error: None,
            icons: None,
            dark_mode: true,
            show_delete_modal: false,
            right_panel_width: 360.0,
            delete_confirm_mode: None,
            last_delete_status: None,
        }
    }
}

impl DiskCleanerApp {
    fn browse_folder(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        if let Some(start_dir) = resolve_browse_start_dir(&self.selected_path, &self.available_roots) {
            dialog = dialog.set_directory(start_dir);
        }
        if let Some(folder) = dialog.pick_folder() {
            self.selected_path = folder.to_string_lossy().into_owned();
        }
    }

    fn start_scan(&mut self) {
        self.start_scan_inner(true);
    }

    fn start_scan_inner(&mut self, reset_audit: bool) {
        if reset_audit {
            self.audit_output = None;
            self.audit_error = None;
            self.audit_target_gb = 0.0;
            self.anim_from_gb = 0.0;
            self.anim_to_gb = 0.0;
            self.anim_current_gb = 0.0;
            self.anim_start = None;
        }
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

        let list_w = ui.available_width();
                let list_h = ui.available_height();
                egui::ScrollArea::both()
                    .id_salt("audit_items_scroll")
                    .max_width(list_w)
                    .max_height(list_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                    ui.set_min_width(list_w);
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

    fn refresh_models(&mut self) {
        let dir = PathBuf::from(self.models_dir.trim());
        self.available_models = list_local_models(&dir);
        if let Some(current) = &self.selected_model {
            if !self.available_models.contains(current) {
                self.selected_model = self.available_models.first().cloned();
            }
        } else {
            self.selected_model = self.available_models.first().cloned();
        }
    }

    fn browse_models_dir(&mut self) {
        let mut dialog = rfd::FileDialog::new();
        let current = PathBuf::from(self.models_dir.trim());
        if current.is_dir() {
            dialog = dialog.set_directory(current);
        }
        if let Some(folder) = dialog.pick_folder() {
            self.models_dir = folder.to_string_lossy().into_owned();
            self.refresh_models();
        }
    }

    fn start_audit(&mut self) {
        let Some(summary) = self.summary.clone() else {
            self.audit_error = Some("Lance d'abord un scan avant de demander un audit IA.".to_string());
            return;
        };
        let Some(model) = self.selected_model.clone() else {
            self.audit_error = Some("Aucun modèle IA sélectionné.".to_string());
            return;
        };

        let url = self.ollama_url.clone();
        let target_gb = self.target_gb;
        let scanned_root = self.selected_path.clone();
        self.audit_target_gb = target_gb;
        let (tx, rx) = mpsc::channel();
        self.audit_rx = Some(rx);
        self.audit_running = true;
        self.audit_error = None;
        self.audit_output = None;

        thread::spawn(move || {
            let res = run_audit(&url, &model, &summary, target_gb, &scanned_root);
            let _ = tx.send(res);
        });
    }

    fn poll_audit(&mut self) {
        if let Some(rx) = &self.audit_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(audit) => {
                        let initial_selected: f64 = audit.items.iter().filter(|i| i.selected).map(|i| i.size_gb).sum();
                        self.anim_from_gb = 0.0;
                        self.anim_to_gb = initial_selected;
                        self.anim_current_gb = 0.0;
                        self.anim_start = Some(Instant::now());
                        self.audit_output = Some(audit);
                    }
                    Err(err) => self.audit_error = Some(err),
                }
                self.audit_running = false;
                self.audit_rx = None;
            }
        }
    }

    fn draw_ai_audit_tab(&mut self, ui: &mut egui::Ui) {
        let icons = self.icons.as_ref().unwrap();
        let refresh_tex = icons.refresh.clone();
        let ai_run_tex = icons.ai_run.clone();

        ui.vertical_centered(|ui| {
            ui.heading("Audit IA local (Ollama)");
            ui.add_space(6.0);
        });

        if let Some(summary) = &self.summary {
            let max_gb = (summary.total_bytes as f64 / 1_073_741_824.0).max(0.1);
            let expected_rec = (max_gb * 0.30).clamp(0.1, max_gb);
            if (self.recommended_gb - expected_rec).abs() > 0.5 || self.recommended_gb <= 0.0 {
                self.recommended_gb = expected_rec;
                self.max_recommended_gb = (max_gb * 0.65).clamp(expected_rec, max_gb);
                if self.target_gb <= 0.0 {
                    self.target_gb = self.recommended_gb;
                }
            }
            if self.target_gb > max_gb {
                self.target_gb = max_gb;
            }
            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 34.0),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Objectif à libérer :");
                        let slider_resp = ui.add(
                            egui::Slider::new(&mut self.target_gb, 0.0..=max_gb)
                                .show_value(false),
                        );
                        let rect = slider_resp.rect;
                        let pad = 6.0_f32;
                        let usable_w = (rect.width() - pad * 2.0).max(1.0);
                        let painter = ui.painter();

                        let rec_frac = (self.recommended_gb / max_gb).clamp(0.0, 1.0) as f32;
                        let rec_x = rect.left() + pad + usable_w * rec_frac;
                        let rec_rect = egui::Rect::from_center_size(
                            egui::pos2(rec_x, rect.center().y),
                            egui::vec2(6.0, rect.height() + 4.0),
                        );
                        painter.line_segment(
                            [egui::pos2(rec_x, rect.top() - 2.0), egui::pos2(rec_x, rect.bottom() + 2.0)],
                            egui::Stroke::new(3.0, egui::Color32::from_rgb(59, 130, 246)),
                        );
                        ui.interact(rec_rect, ui.scope_id().with("tip_rec"), egui::Sense::hover())
                            .on_hover_text(format!("Objectif recommandé : {:.1} Go", self.recommended_gb));

                        let max_rec_frac = (self.max_recommended_gb / max_gb).clamp(0.0, 1.0) as f32;
                        let max_rec_x = rect.left() + pad + usable_w * max_rec_frac;
                        let max_rec_rect = egui::Rect::from_center_size(
                            egui::pos2(max_rec_x, rect.center().y),
                            egui::vec2(6.0, rect.height() + 4.0),
                        );
                        painter.line_segment(
                            [egui::pos2(max_rec_x, rect.top() - 2.0), egui::pos2(max_rec_x, rect.bottom() + 2.0)],
                            egui::Stroke::new(3.0, egui::Color32::from_rgb(231, 76, 60)),
                        );
                        ui.interact(max_rec_rect, ui.scope_id().with("tip_max_rec"), egui::Sense::hover())
                            .on_hover_text(format!("Déconseillé au-delà de {:.1} Go (risque de timeout ou de choix limités)", self.max_recommended_gb));
                        ui.add(
                            egui::DragValue::new(&mut self.target_gb)
                                .range(0.0..=max_gb)
                                .speed(0.5)
                                .suffix(" Go"),
                        );
                        ui.label(format!("/ {max_gb:.1} Go"));
                    });
                },
            );
            ui.add_space(4.0);
        }

        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 44.0),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.horizontal(|ui| {
                    ui.label("Modèle :");
                    let selected_label = self
                        .selected_model
                        .clone()
                        .unwrap_or_else(|| "Aucun modèle".to_string());

                    egui::ComboBox::from_id_salt("ai_model_combo")
                        .selected_text(selected_label)
                        .width(240.0)
                        .show_ui(ui, |ui| {
                            if self.available_models.is_empty() {
                                ui.label("Aucun modèle trouvé dans le dossier configuré.");
                            } else {
                                for m in &self.available_models {
                                    ui.selectable_value(&mut self.selected_model, Some(m.clone()), m);
                                }
                            }
                        });

                    if icon_button(ui, &refresh_tex, "Recharger les modèles", 20.0, None, true).clicked() {
                        self.refresh_models();
                    }

                    let can_run = !self.audit_running && self.summary.is_some() && self.selected_model.is_some();
                    if icon_button(
                        ui,
                        &ai_run_tex,
                        "Lancer l'audit IA",
                        24.0,
                        Some(egui::Color32::from_rgb(99, 102, 241)),
                        can_run,
                    )
                    .clicked()
                    {
                        self.start_audit();
                    }
                });
            },
        );

        ui.add_space(6.0);
        if self.available_models.is_empty() {
            ui.colored_label(
                egui::Color32::from_rgb(245, 166, 35),
                "Aucun modèle détecté. Vérifie le chemin dans l'onglet Paramètres.",
            );
        }

        if self.audit_running {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new("Analyse en cours auprès d'Ollama...").strong());
                    ui.label(
                        egui::RichText::new(
                            "Cette opération peut prendre de quelques secondes à plusieurs minutes selon le modèle utilisé, la VRAM de votre carte graphique (ou, à défaut, votre RAM et votre processeur) ainsi que la taille de l'objectif demandé."
                        )
                        .small()
                        .color(ui.visuals().weak_text_color()),
                    );
                });
            });
        }

        if let Some(err) = &self.audit_error {
            ui.colored_label(egui::Color32::from_rgb(220, 80, 80), err);
        }

        if let Some(audit) = &mut self.audit_output {
            let total_gb = self
                .summary
                .as_ref()
                .map(|s| s.total_bytes as f64 / 1_073_741_824.0)
                .unwrap_or(0.0);
            let selected_gb: f64 = audit
                .items
                .iter()
                .filter(|i| i.selected)
                .map(|i| i.size_gb)
                .sum();

            // Déclencher l'animation ease-out-expo (1s) si le total sélectionné a changé
            if (selected_gb - self.anim_to_gb).abs() > 0.001 {
                self.anim_from_gb = self.anim_current_gb;
                self.anim_to_gb = selected_gb;
                self.anim_start = Some(Instant::now());
            }
            if let Some(start) = self.anim_start {
                let t = (start.elapsed().as_secs_f32() / 1.0).clamp(0.0, 1.0);
                let eased = if t >= 1.0 {
                    1.0
                } else {
                    1.0 - 2.0_f32.powf(-10.0 * t)
                };
                self.anim_current_gb =
                    self.anim_from_gb + (self.anim_to_gb - self.anim_from_gb) * (eased as f64);
                if t >= 1.0 {
                    self.anim_current_gb = self.anim_to_gb;
                    self.anim_start = None;
                } else {
                    ui.ctx().request_repaint();
                }
            }

            let disk_cap_gb = get_disk_capacity_gb(&self.selected_path).unwrap_or(total_gb);
            let badge_color = ui.visuals().weak_text_color();
            let trash_tex = self.icons.as_ref().unwrap().trash.clone();
            let audit_target_gb = self.audit_target_gb;
            let anim_current_gb = self.anim_current_gb;
            let summary_text = audit.summary.clone();
            let max_potential_gb = audit.max_potential_gb;
            let mut open_delete_modal = false;

            let mut render_summary_panel = |ui: &mut egui::Ui, vertical: bool, donut_size: f32| {
                let mut draw_text_and_btn = |ui: &mut egui::Ui| {
                    ui.label(egui::RichText::new(&summary_text).strong().size(14.5));
                    ui.add_space(6.0);
                    let status_color = if selected_gb >= audit_target_gb {
                        egui::Color32::from_rgb(46, 204, 113)
                    } else {
                        egui::Color32::from_rgb(245, 166, 35)
                    };
                    ui.colored_label(
                        status_color,
                        format!(
                            "Sélectionné : {selected_gb:.2} Go / Objectif : {audit_target_gb:.2} Go"
                        ),
                    );
                    ui.label(format!(
                        "Gain potentiel maximum possible : {max_potential_gb:.2} Go"
                    ));
                    ui.add_space(8.0);
                    if icon_button(
                        ui,
                        &trash_tex,
                        "Supprimer la sélection",
                        32.0,
                        Some(egui::Color32::from_rgb(231, 76, 60)),
                        selected_gb > 0.0,
                    ).clicked() {
                        open_delete_modal = true;
                    }
                };

                if vertical {
                    ui.vertical_centered(|ui| {
                        draw_storage_donut(ui, disk_cap_gb, total_gb, audit_target_gb, anim_current_gb, donut_size);
                        ui.add_space(10.0);
                        draw_text_and_btn(ui);
                    });
                } else {
                    ui.horizontal(|ui| {
                        draw_storage_donut(ui, disk_cap_gb, total_gb, audit_target_gb, anim_current_gb, donut_size);
                        ui.add_space(12.0);
                        ui.vertical(|ui| draw_text_and_btn(ui));
                    });
                }
            };

            let render_items_list = |ui: &mut egui::Ui, audit: &mut AuditResult| {
                let mut groups: std::collections::BTreeMap<String, Vec<usize>> = std::collections::BTreeMap::new();
                for (idx, item) in audit.items.iter().enumerate() {
                    let cat = if item.category.trim().is_empty() {
                        "autre".to_string()
                    } else {
                        item.category.trim().to_lowercase()
                    };
                    groups.entry(cat).or_default().push(idx);
                }

                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (cat, indices) in groups {
                        let all_selected = !indices.is_empty()
                            && indices.iter().all(|&i| audit.items[i].selected);
                        let mut cat_checked = all_selected;

                        let cat_total: f64 = indices.iter().map(|&i| audit.items[i].size_gb).sum();
                        let cat_selected: f64 = indices
                            .iter()
                            .filter(|&&i| audit.items[i].selected)
                            .map(|&i| audit.items[i].size_gb)
                            .sum::<f64>()
                            .max(0.0);
                        let header = format!(
                            "{}  ({} élément(s) — {:.2} Go / {:.2} Go sélectionnés)",
                            cat.to_uppercase(),
                            indices.len(),
                            cat_total,
                            cat_selected
                        );

                        let state_id = ui.make_persistent_id(format!("audit_cat_{cat}"));
                        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            state_id,
                            true,
                        );

                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut cat_checked, "").changed() {
                                let target_state = !all_selected;
                                for &idx in &indices {
                                    audit.items[idx].selected = target_state;
                                }
                            }
                            let toggle_btn = state.show_toggle_button(
                                ui,
                                egui::collapsing_header::paint_default_icon,
                            );
                            let label_resp = ui.add(
                                egui::Label::new(egui::RichText::new(header).strong())
                                    .sense(egui::Sense::click()),
                            );
                            if label_resp.clicked() && !toggle_btn.clicked() {
                                state.toggle(ui);
                            }
                        });

                        state.show_body_unindented(ui, |ui| {
                            ui.indent(state_id, |ui| {
                                for idx in indices {
                                    let item = &mut audit.items[idx];
                                    ui.group(|ui| {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut item.selected, "");
                                            ui.label(
                                                egui::RichText::new(format!("{:.2} Go", item.size_gb))
                                                    .strong()
                                                    .color(egui::Color32::from_rgb(39, 174, 96)),
                                            );
                                            ui.label(
                                                egui::RichText::new(format!("[{cat}]"))
                                                    .small()
                                                    .color(badge_color),
                                            );
                                            ui.label(egui::RichText::new(&item.path).monospace());
                                        });
                                        if !item.reason.is_empty() {
                                            ui.label(&item.reason);
                                        }
                                    });
                                    ui.add_space(4.0);
                                }
                            });
                        });
                        ui.add_space(6.0);
                    }
                });
            };

            ui.separator();
            let avail_w = ui.available_width();
            if avail_w >= 1050.0 {
                let full_rect = ui.available_rect_before_wrap();
                let sep_w = 10.0_f32;
                let max_right = (full_rect.width() * 0.65).max(320.0);
                self.right_panel_width = self.right_panel_width.clamp(240.0, max_right);
                let right_w = self.right_panel_width;
                let left_w = (full_rect.width() - right_w - sep_w).max(200.0);
                let donut_size = (right_w * 0.52).clamp(110.0, 220.0);

                // Réserve tout l'espace d'un bloc pour empêcher le contenu de décaler les colonnes
                ui.allocate_exact_size(full_rect.size(), egui::Sense::hover());

                let left_rect = egui::Rect::from_min_size(
                    full_rect.min,
                    egui::vec2(left_w, full_rect.height()),
                );
                let sep_rect = egui::Rect::from_min_size(
                    egui::pos2(left_rect.max.x, full_rect.min.y),
                    egui::vec2(sep_w, full_rect.height()),
                );
                let right_rect = egui::Rect::from_min_size(
                    egui::pos2(sep_rect.max.x, full_rect.min.y),
                    egui::vec2(right_w, full_rect.height()),
                );

                // Colonne de gauche : strictement bornée + clippée (scroll horizontal/vertical local)
                let mut left_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(left_rect)
                        .layout(egui::Layout::top_down(egui::Align::Min)),
                );
                left_ui.set_clip_rect(left_rect);
                left_ui.set_min_width(left_w);
                left_ui.set_max_width(left_w);
                render_items_list(&mut left_ui, audit);

                // Barre de séparation déplaçable horizontalement
                let sep_resp = ui.interact(sep_rect, ui.scope_id().with("audit_split_sep"), egui::Sense::drag());
                if sep_resp.hovered() || sep_resp.dragged() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
                }
                if sep_resp.dragged() {
                    self.right_panel_width = (self.right_panel_width - sep_resp.drag_delta().x)
                        .clamp(240.0, max_right);
                }
                let line_color = if sep_resp.hovered() || sep_resp.dragged() {
                    egui::Color32::from_rgb(59, 130, 246)
                } else {
                    ui.visuals().widgets.noninteractive.bg_stroke.color
                };
                ui.painter().line_segment(
                    [egui::pos2(sep_rect.center().x, sep_rect.top()), egui::pos2(sep_rect.center().x, sep_rect.bottom())],
                    egui::Stroke::new(if sep_resp.hovered() || sep_resp.dragged() { 2.5 } else { 1.0 }, line_color),
                );

                // Colonne de droite : strictement bornée + clippée
                let mut right_ui = ui.new_child(
                    egui::UiBuilder::new()
                        .max_rect(right_rect)
                        .layout(egui::Layout::top_down(egui::Align::Center)),
                );
                right_ui.set_clip_rect(right_rect);
                right_ui.add_space(12.0);
                render_summary_panel(&mut right_ui, true, donut_size);
            } else {
                render_summary_panel(ui, false, 140.0);
                ui.separator();
                render_items_list(ui, audit);
            }

            if let Some(status) = &self.last_delete_status {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(status).small().strong());
            }
            if open_delete_modal {
                self.show_delete_modal = true;
                self.delete_confirm_mode = None;
            }

        // Fenêtre séparée de choix de suppression et de confirmation finale
        if self.show_delete_modal {
            let mut close_modal = false;
            let mut trigger_rescan = false;
            let selected_items: Vec<(String, f64)> = audit
                .items
                .iter()
                .filter(|i| i.selected)
                .map(|i| (i.path.clone(), i.size_gb))
                .collect();
            let total_sel_gb: f64 = selected_items.iter().map(|(_, s)| *s).sum();

            egui::Window::new("Supprimer la sélection")
                .collapsible(false)
                .resizable(true)
                .default_width(520.0)
                .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                .show(ui.ctx(), |ui| {
                    match self.delete_confirm_mode {
                        None => {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} élément(s) sélectionné(s) — Taille totale : {total_sel_gb:.2} Go",
                                    selected_items.len()
                                ))
                                .strong(),
                            );
                            ui.add_space(6.0);
                            egui::ScrollArea::vertical()
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    for (path, size_gb) in &selected_items {
                                        ui.label(format!("• {size_gb:.2} Go — {path}"));
                                    }
                                });
                            ui.add_space(10.0);
                            ui.label(
                                egui::RichText::new(
                                    "Comment voulez-vous supprimer les fichiers sélectionnés ?"
                                )
                                .strong(),
                            );
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                let perm_btn = egui::Button::new(
                                    egui::RichText::new("Supprimer définitivement")
                                        .color(egui::Color32::WHITE),
                                )
                                .fill(egui::Color32::from_rgb(200, 45, 45));
                                if ui.add(perm_btn).clicked() {
                                    self.delete_confirm_mode = Some(DeleteConfirmMode::Permanent);
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Déplacer vers la corbeille").clicked() {
                                        self.delete_confirm_mode = Some(DeleteConfirmMode::Trash);
                                    }
                                    if ui.button("Annuler").clicked() {
                                        close_modal = true;
                                    }
                                });
                            });
                        }
                        Some(DeleteConfirmMode::Permanent) => {
                            ui.label(
                                egui::RichText::new("Dernière confirmation — Suppression définitive")
                                    .strong()
                                    .color(egui::Color32::from_rgb(231, 76, 60)),
                            );
                            ui.add_space(8.0);
                            ui.label(format!(
                                "Vous êtes sur le point de supprimer définitivement {} élément(s) ({total_sel_gb:.2} Go). Cette action est IRRÉVERSIBLE : les fichiers ne passeront pas par la corbeille et ne pourront pas être récupérés simplement.",
                                selected_items.len()
                            ));
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                if ui.button("Refuser").clicked() {
                                    close_modal = true;
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let confirm_btn = egui::Button::new(
                                        egui::RichText::new("Confirmer la suppression")
                                            .color(egui::Color32::WHITE),
                                    )
                                    .fill(egui::Color32::from_rgb(200, 45, 45));
                                    if ui.add(confirm_btn).clicked() {
                                        let paths: Vec<String> = selected_items.iter().map(|(p, _)| p.clone()).collect();
                                        let report = crate::executor::execute_deletion(&paths, crate::executor::DeleteMode::Permanent);
                                        audit.items.retain(|i| !report.deleted_paths.contains(&i.path) && std::path::Path::new(&i.path).exists());
                                        if !report.deleted_paths.is_empty() {
                                            trigger_rescan = true;
                                        }
                                        self.last_delete_status = Some(format!(
                                            "Suppression définitive : {} supprimé(s), {} erreur(s).",
                                            report.deleted_paths.len(),
                                            report.errors.len()
                                        ));
                                        close_modal = true;
                                    }
                                });
                            });
                        }
                        Some(DeleteConfirmMode::Trash) => {
                            ui.label(
                                egui::RichText::new("Dernière confirmation — Déplacement vers la corbeille")
                                    .strong(),
                            );
                            ui.add_space(8.0);
                            ui.label(format!(
                                "Les {} élément(s) sélectionné(s) ({total_sel_gb:.2} Go) seront déplacés dans la corbeille Windows.
Par défaut, Windows conserve les fichiers dans la corbeille jusqu'à ce qu'elle soit vidée manuellement ou pleine. Si l'Assistant Stockage (Storage Sense) est activé, ils sont supprimés automatiquement au bout de 30 jours (ou selon votre réglage).",
                                selected_items.len()
                            ));
                            ui.add_space(12.0);
                            ui.horizontal(|ui| {
                                if ui.button("Refuser").clicked() {
                                    close_modal = true;
                                }
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.button("Confirmer le déplacement").clicked() {
                                        let paths: Vec<String> = selected_items.iter().map(|(p, _)| p.clone()).collect();
                                        let report = crate::executor::execute_deletion(&paths, crate::executor::DeleteMode::Trash);
                                        audit.items.retain(|i| !report.deleted_paths.contains(&i.path) && std::path::Path::new(&i.path).exists());
                                        if !report.deleted_paths.is_empty() {
                                            trigger_rescan = true;
                                        }
                                        self.last_delete_status = Some(format!(
                                            "Corbeille : {} déplacé(s), {} erreur(s).",
                                            report.deleted_paths.len(),
                                            report.errors.len()
                                        ));
                                        close_modal = true;
                                    }
                                });
                            });
                        }
                    }
                });

            if close_modal {
                self.show_delete_modal = false;
                self.delete_confirm_mode = None;
            }
            if trigger_rescan {
                self.start_scan_inner(false);
            }
        }

        }
    }

    fn draw_settings_tab(&mut self, ui: &mut egui::Ui) {
        let icons = self.icons.as_ref().unwrap();
        let browse_tex = icons.browse.clone();
        let refresh_tex = icons.refresh.clone();

        ui.vertical_centered(|ui| {
            ui.add_space(12.0);
            ui.heading("Paramètres");
            ui.add_space(12.0);
            ui.label("Dossier des modèles d'IA (scan non récursif) :");
            ui.add_space(4.0);
        });

        ui.horizontal(|ui| {
            let row_w = 380.0 + 34.0 + 34.0 + 24.0;
            let off = ((ui.available_width() - row_w) * 0.5).max(0.0);
            ui.add_space(off);
            ui.add(
                egui::TextEdit::singleline(&mut self.models_dir)
                    .hint_text("Chemin du dossier des modèles...")
                    .desired_width(380.0),
            );
            if icon_button(ui, &browse_tex, "Parcourir...", 20.0, None, true).clicked() {
                self.browse_models_dir();
            }
            if icon_button(ui, &refresh_tex, "Actualiser les modèles", 20.0, None, true).clicked() {
                self.refresh_models();
            }
        });

        ui.vertical_centered(|ui| {
            ui.add_space(6.0);
            ui.label(format!(
                "Modèles détectés : {}",
                if self.available_models.is_empty() {
                    "aucun".to_string()
                } else {
                    self.available_models.len().to_string()
                }
            ));

            ui.add_space(16.0);
            ui.label("URL de l'API Ollama :");
            ui.add_space(4.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.ollama_url)
                    .desired_width(280.0),
            );

            ui.add_space(16.0);
            ui.label("Thème de l'interface :");
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let tw = 120.0_f32;
                let off = ((ui.available_width() - tw) * 0.5).max(0.0);
                ui.add_space(off);
                ui.selectable_value(&mut self.dark_mode, true, "Sombre");
                ui.selectable_value(&mut self.dark_mode, false, "Clair");
            });
        });
    }
}

impl eframe::App for DiskCleanerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui.ctx().set_visuals(if self.dark_mode {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        if self.icons.is_none() {
            self.icons = Some(AppIcons::load(ui.ctx()));
        }
        self.poll_scan();
        self.poll_audit();

        if self.scanning || self.audit_running {
            ui.ctx().request_repaint();
        }

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                let bar_width = 620.0_f32;
                let bar_offset = ((ui.available_width() - bar_width) * 0.5).max(0.0);
                ui.add_space(bar_offset);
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
                        .desired_width(280.0),
                );

                let icons = self.icons.as_ref().unwrap();
                let browse_tex = icons.browse.clone();
                let scan_tex = icons.scan.clone();
                if icon_button(ui, &browse_tex, "Parcourir...", 20.0, None, !self.scanning).clicked() {
                    self.browse_folder();
                }

                if icon_button(
                    ui,
                    &scan_tex,
                    "Scanner",
                    28.0,
                    Some(egui::Color32::from_rgb(46, 204, 113)),
                    !self.scanning,
                )
                .clicked()
                {
                    self.start_scan();
                }

                let cancel_tex = self.icons.as_ref().unwrap().cancel.clone();
                if icon_button(
                    ui,
                    &cancel_tex,
                    "Annuler",
                    22.0,
                    Some(egui::Color32::from_rgb(231, 76, 60)),
                    self.scanning,
                )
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
                let icons = self.icons.as_ref().unwrap();
                let f_tex = icons.tab_folders.clone();
                let e_tex = icons.tab_extensions.clone();
                let l_tex = icons.tab_large_files.clone();
                let a_tex = icons.tab_ai.clone();
                let s_tex = icons.settings.clone();
                let active_color = egui::Color32::from_rgb(14, 116, 144);

                let tab_btn = |ui: &mut egui::Ui, tex: &egui::TextureHandle, label: &str, active: bool, size: f32| -> bool {
                    let fill = if active { Some(active_color) } else { None };
                    icon_button(ui, tex, label, size, fill, true).clicked()
                };

                // Calcul de l'espacement pour centrer les 4 onglets principaux tout en gardant Paramètres à droite
                let total_tabs_width = (36.0 + 14.0) * 4.0 + 8.0 * 3.0;
                let side_offset = ((ui.available_width() - total_tabs_width) * 0.5).max(0.0);
                ui.add_space(side_offset);

                if tab_btn(ui, &f_tex, "Dossiers", self.active_tab == ActiveTab::Folders, 36.0) {
                    self.active_tab = ActiveTab::Folders;
                }
                ui.add_space(8.0);
                if tab_btn(ui, &e_tex, "Extensions", self.active_tab == ActiveTab::Extensions, 36.0) {
                    self.active_tab = ActiveTab::Extensions;
                }
                ui.add_space(8.0);
                if tab_btn(ui, &l_tex, "Gros fichiers", self.active_tab == ActiveTab::LargeFiles, 36.0) {
                    self.active_tab = ActiveTab::LargeFiles;
                }
                ui.add_space(8.0);
                if tab_btn(ui, &a_tex, "Audit IA", self.active_tab == ActiveTab::AiAudit, 36.0) {
                    self.active_tab = ActiveTab::AiAudit;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let s_fill = if self.active_tab == ActiveTab::Settings {
                        Some(active_color)
                    } else if self.dark_mode {
                        Some(egui::Color32::from_gray(115))
                    } else {
                        None
                    };
                    if icon_button(ui, &s_tex, "Paramètres", 28.0, s_fill, true).clicked() {
                        self.active_tab = ActiveTab::Settings;
                    }
                });
            });
            ui.separator();

            match self.active_tab {
                ActiveTab::AiAudit => self.draw_ai_audit_tab(ui),
                ActiveTab::Settings => self.draw_settings_tab(ui),
                _ => match &self.summary {
                    Some(summary) => match self.active_tab {
                        ActiveTab::Folders => self.draw_folders_tab(ui, summary),
                        ActiveTab::Extensions => self.draw_extensions_tab(ui, summary),
                        ActiveTab::LargeFiles => self.draw_large_files_tab(ui, summary),
                        ActiveTab::AiAudit | ActiveTab::Settings => unreachable!(),
                    },
                    None => {
                        ui.vertical_centered(|ui| { ui.add_space(24.0); ui.label("Aucun résultat pour l'instant. Lance un scan."); });
                    }
                },
            }
        });
    }
}
