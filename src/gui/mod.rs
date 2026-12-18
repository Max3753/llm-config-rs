use crate::config::{ApiKind, Manifest, Model, Provider};
use crate::plan::{ChangeKind, ProviderChange, build_codex_plan, build_dsh_plan, build_plan};
use eframe::egui;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Language {
    English,
    Chinese,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum KeyChannel {
    Environment,
    File,
}

impl KeyChannel {
    fn prefix(self) -> &'static str {
        match self {
            Self::Environment => "env",
            Self::File => "file",
        }
    }
}

pub fn run(manifest_path: String) -> Result<(), String> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 840.0])
            .with_min_inner_size([980.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "llm-config-rs",
        options,
        Box::new(move |creation_context| {
            install_cjk_font(&creation_context.egui_ctx);
            configure_ui(&creation_context.egui_ctx);
            Ok(Box::new(GuiApp::new(manifest_path)))
        }),
    )
    .map_err(|error| error.to_string())
}

fn configure_ui(context: &egui::Context) {
    let mut style = (*context.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 8.0);
    style.spacing.button_padding = egui::vec2(10.0, 6.0);
    style.spacing.interact_size = egui::vec2(40.0, 28.0);
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = egui::Color32::from_rgb(24, 27, 32);
    style.visuals.window_fill = egui::Color32::from_rgb(29, 33, 39);
    style.visuals.extreme_bg_color = egui::Color32::from_rgb(15, 17, 21);
    style.visuals.faint_bg_color = egui::Color32::from_rgb(35, 40, 47);
    style.visuals.selection.bg_fill = egui::Color32::from_rgb(30, 94, 104);
    style.visuals.selection.stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(112, 220, 210));
    style.visuals.hyperlink_color = egui::Color32::from_rgb(112, 220, 210);
    context.set_style(style);
}

fn normalize_path_input(value: &str) -> String {
    let mut path = value.trim().to_string();
    let quoted = [('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')];
    for (opening, closing) in quoted {
        if path.starts_with(opening) && path.ends_with(closing) && path.len() >= 2 {
            path = path[opening.len_utf8()..path.len() - closing.len_utf8()]
                .trim()
                .to_string();
            break;
        }
    }
    path
}

fn install_cjk_font(context: &egui::Context) {
    let candidates = cjk_font_candidates();
    let Some(font_path) = candidates.into_iter().find(|path| path.is_file()) else {
        return;
    };
    let Ok(font_bytes) = std::fs::read(font_path) else {
        return;
    };

    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "system-cjk".to_string(),
        egui::FontData::from_owned(font_bytes).into(),
    );
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        if let Some(family_fonts) = fonts.families.get_mut(&family) {
            family_fonts.push("system-cjk".to_string());
        }
    }
    context.set_fonts(fonts);
}

fn cjk_font_candidates() -> Vec<std::path::PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let fonts_dir = std::env::var_os("WINDIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from(r"C:\Windows"))
            .join("Fonts");
        return ["Deng.ttf", "simhei.ttf"]
            .into_iter()
            .map(|name| fonts_dir.join(name))
            .collect();
    }

    #[cfg(target_os = "macos")]
    {
        return [
            "/System/Library/Fonts/Supplemental/Songti.ttc",
            "/System/Library/Fonts/PingFang.ttc",
        ]
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    }

    #[cfg(target_os = "linux")]
    {
        return [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        ]
        .into_iter()
        .map(std::path::PathBuf::from)
        .collect();
    }

    #[allow(unreachable_code)]
    Vec::new()
}

mod diagnostics;
mod editor;
mod navigation;
mod plan_view;
mod state;
mod targets;
mod write;

use state::GuiApp;

#[derive(Clone, Copy, PartialEq, Eq)]
enum WorkspaceView {
    Overview,
    Edit,
    Targets,
    Preview,
    Diagnostics,
}

impl eframe::App for GuiApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_results();
        if self.reachability_pending || self.model_fetching {
            context.request_repaint_after(std::time::Duration::from_millis(100));
        }

        let mut reload_manifest = false;
        egui::TopBottomPanel::top("workspace-command-bar")
            .frame(
                egui::Frame::side_top_panel(&context.style())
                    .inner_margin(egui::Margin::symmetric(14.0, 10.0)),
            )
            .show(context, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.heading("llm-config-rs");
                    ui.separator();
                    ui.label(tr(self.language, "Manifest", "配置清单"));
                    ui.add(
                        egui::TextEdit::singleline(&mut self.manifest_path)
                            .desired_width(420.0)
                            .hint_text(tr(
                                self.language,
                                "Path, optionally wrapped in quotes",
                                "路径可带引号，例如“D:\\work\\manifest.yaml”",
                            )),
                    );
                    if ui
                        .button(tr(self.language, "Open / reload", "打开 / 重新加载"))
                        .clicked()
                    {
                        reload_manifest = true;
                    }
                    ui.separator();
                    if ui
                        .selectable_label(self.language == Language::English, "English")
                        .clicked()
                    {
                        self.language = Language::English;
                    }
                    if ui
                        .selectable_label(self.language == Language::Chinese, "中文")
                        .clicked()
                    {
                        self.language = Language::Chinese;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.manifest_dirty {
                            status_badge(
                                ui,
                                tr(self.language, "Draft changes", "有草稿修改"),
                                egui::Color32::YELLOW,
                            );
                        }
                        if self.reachability_pending {
                            status_badge(
                                ui,
                                tr(self.language, "Checking", "检测中"),
                                egui::Color32::GRAY,
                            );
                        } else if self.reachability_error.is_some() {
                            status_badge(
                                ui,
                                tr(self.language, "Diagnostics issue", "诊断异常"),
                                egui::Color32::LIGHT_RED,
                            );
                        } else {
                            status_badge(
                                ui,
                                tr(self.language, "Ready", "就绪"),
                                egui::Color32::LIGHT_GREEN,
                            );
                        }
                    });
                });
                if let Some(error) = &self.load_error {
                    ui.colored_label(
                        egui::Color32::LIGHT_RED,
                        format!(
                            "{}: {error}",
                            tr(self.language, "Manifest issue", "配置问题")
                        ),
                    );
                }
            });
        if reload_manifest {
            self.reload_manifest();
        }

        egui::TopBottomPanel::bottom("write-workflow")
            .frame(
                egui::Frame::side_top_panel(&context.style())
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show(context, |ui| self.draw_manifest_write(ui));

        egui::SidePanel::left("provider-navigation")
            .resizable(true)
            .default_width(260.0)
            .min_width(220.0)
            .show(context, |ui| self.draw_provider_list(ui));

        egui::CentralPanel::default().show(context, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("inspector-scroll")
                .show(ui, |ui| {
                    ui.add_space(8.0);
                    self.draw_workspace_summary(ui);
                    ui.add_space(10.0);
                    self.draw_inspector_toolbar(ui);
                    ui.add_space(8.0);
                    match self.active_view {
                        WorkspaceView::Overview => {
                            self.draw_provider_details(ui);
                            ui.add_space(12.0);
                            ui.collapsing(tr(self.language, "Diagnostics", "诊断"), |ui| {
                                self.draw_diagnostics(ui)
                            });
                            ui.collapsing(
                                tr(self.language, "Read-only change plan", "只读变更计划"),
                                |ui| self.draw_plan(ui),
                            );
                        }
                        WorkspaceView::Edit => self.draw_editor(ui),
                        WorkspaceView::Targets => self.draw_local_config_paths(ui),
                        WorkspaceView::Preview => self.draw_plan(ui),
                        WorkspaceView::Diagnostics => self.draw_diagnostics(ui),
                    }
                    ui.add_space(12.0);
                });
        });
    }
}

impl GuiApp {
    fn draw_inspector_toolbar(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal_wrapped(|ui| {
            ui.strong(tr(language, "Inspector", "检查器"));
            if let Some(provider_id) = &self.selected_provider {
                ui.label(format!("/ {provider_id}"));
            }
            ui.separator();
            for (view, label_en, label_zh) in [
                (WorkspaceView::Overview, "Overview", "概览"),
                (WorkspaceView::Edit, "Edit", "编辑"),
                (WorkspaceView::Targets, "Targets", "目标"),
                (WorkspaceView::Preview, "Preview", "预览"),
                (WorkspaceView::Diagnostics, "Diagnostics", "诊断"),
            ] {
                if ui
                    .selectable_label(self.active_view == view, tr(language, label_en, label_zh))
                    .clicked()
                {
                    self.active_view = view;
                }
            }
        });
    }

    fn draw_diagnostics(&mut self, ui: &mut egui::Ui) {
        self.draw_secret_status(ui);
        ui.add_space(12.0);
        ui.collapsing(
            tr(
                self.language,
                "Local configuration discovery",
                "本地配置发现",
            ),
            |ui| {
                self.draw_local_config_paths(ui);
            },
        );
    }
}

fn tr(language: Language, english: &'static str, chinese: &'static str) -> &'static str {
    match language {
        Language::English => english,
        Language::Chinese => chinese,
    }
}

fn status_text(language: Language, status: Option<bool>) -> &'static str {
    match status {
        Some(true) => tr(language, "Available", "可用"),
        Some(false) => tr(language, "Missing", "缺失"),
        None => tr(language, "Not used", "未使用"),
    }
}

fn status_color(status: Option<bool>) -> egui::Color32 {
    match status {
        Some(true) => egui::Color32::LIGHT_GREEN,
        Some(false) => egui::Color32::LIGHT_RED,
        None => egui::Color32::GRAY,
    }
}

fn status_badge(ui: &mut egui::Ui, text: impl Into<egui::RichText>, color: egui::Color32) {
    ui.colored_label(color, text);
}

#[cfg(test)]
mod tests {
    use super::normalize_path_input;

    #[test]
    fn normalizes_quoted_manifest_paths() {
        assert_eq!(
            normalize_path_input(r#""D:\work\manifest.yaml""#),
            r"D:\work\manifest.yaml"
        );
        assert_eq!(
            normalize_path_input("“D:\\work\\manifest.yaml”"),
            r"D:\work\manifest.yaml"
        );
        assert_eq!(
            normalize_path_input("  D:\\work\\manifest.yaml  "),
            r"D:\work\manifest.yaml"
        );
    }
}

fn clone_manifest(manifest: &Manifest) -> Manifest {
    Manifest {
        version: manifest.version,
        providers: manifest
            .providers
            .iter()
            .map(|(id, provider)| {
                (
                    id.clone(),
                    Provider {
                        key: provider.key.clone(),
                        targets: provider.targets.clone(),
                        preset: provider.preset.clone(),
                        api: provider.api,
                        base_url: provider.base_url.clone(),
                        base_url_by_target: provider.base_url_by_target.clone(),
                        models: provider
                            .models
                            .iter()
                            .map(|model| Model {
                                id: model.id.clone(),
                                name: model.name.clone(),
                            })
                            .collect(),
                    },
                )
            })
            .collect(),
    }
}

fn change_kind_label(kind: &ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Add => "add",
        ChangeKind::Update => "update",
        ChangeKind::Unchanged => "unchanged",
    }
}

fn change_kind_color(kind: &ChangeKind) -> egui::Color32 {
    match kind {
        ChangeKind::Add => egui::Color32::LIGHT_GREEN,
        ChangeKind::Update => egui::Color32::YELLOW,
        ChangeKind::Unchanged => egui::Color32::GRAY,
    }
}
