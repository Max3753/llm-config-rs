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
    style.spacing.item_spacing = egui::vec2(10.0, 8.0);
    style.spacing.button_padding = egui::vec2(12.0, 7.0);
    style.spacing.interact_size = egui::vec2(42.0, 30.0);
    style.visuals = egui::Visuals::dark();
    style.visuals.panel_fill = egui::Color32::from_rgb(24, 27, 32);
    style.visuals.window_fill = egui::Color32::from_rgb(27, 31, 37);
    style.visuals.extreme_bg_color = egui::Color32::from_rgb(15, 17, 21);
    style.visuals.faint_bg_color = egui::Color32::from_rgb(35, 40, 47);
    style.visuals.selection.bg_fill = egui::Color32::from_rgb(30, 94, 104);
    style.visuals.selection.stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(112, 220, 210));
    style.visuals.widgets.noninteractive.bg_fill = egui::Color32::from_rgb(31, 35, 42);
    style.visuals.widgets.noninteractive.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(192, 201, 208));
    style.visuals.widgets.inactive.bg_fill = egui::Color32::from_rgb(38, 44, 51);
    style.visuals.widgets.inactive.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(205, 214, 220));
    style.visuals.widgets.inactive.bg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(67, 78, 87));
    style.visuals.widgets.hovered.bg_fill = egui::Color32::from_rgb(47, 68, 72);
    style.visuals.widgets.hovered.bg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(83, 180, 171));
    style.visuals.widgets.active.bg_fill = egui::Color32::from_rgb(30, 94, 104);
    style.visuals.widgets.active.bg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(112, 220, 210));
    style.visuals.widgets.hovered.fg_stroke =
        egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(174, 241, 233));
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

fn default_manifest_path() -> String {
    std::env::var_os("LOCALAPPDATA")
        .map(|root| {
            std::path::PathBuf::from(root)
                .join("llm-config-rs")
                .join("llm.config.yaml")
        })
        .unwrap_or_else(|| std::path::PathBuf::from("llm.config.yaml"))
        .display()
        .to_string()
}

fn gui_settings_path() -> std::path::PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .map(std::path::PathBuf::from)
                .map(|home| home.join(".config"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("llm-config-rs")
        .join("gui-settings.json")
}

fn remembered_manifest_path() -> Option<String> {
    let settings = std::fs::read_to_string(gui_settings_path()).ok()?;
    let value: serde_json::Value = serde_json::from_str(&settings).ok()?;
    let path = value.get("last_manifest_path")?.as_str()?.trim();
    (!path.is_empty() && Path::new(path).is_file()).then(|| path.to_string())
}

fn remember_manifest_path(path: &str) -> Result<(), String> {
    let settings_path = gui_settings_path();
    let parent = settings_path
        .parent()
        .ok_or_else(|| "could not determine GUI settings directory".to_string())?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("could not create GUI settings directory: {error}"))?;
    let contents = serde_json::to_vec_pretty(&serde_json::json!({
        "last_manifest_path": path
    }))
    .map_err(|error| format!("could not serialize GUI settings: {error}"))?;
    std::fs::write(settings_path, contents)
        .map_err(|error| format!("could not save GUI settings: {error}"))
}

fn choose_manifest_save_path(current: &str) -> Option<String> {
    let current = normalize_path_input(current);
    let current_path = std::path::Path::new(&current);
    let mut dialog = rfd::FileDialog::new()
        .add_filter("YAML manifest", &["yaml", "yml"])
        .set_title("Choose manifest output path");
    if let Some(parent) = current_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
    {
        dialog = dialog.set_directory(parent);
    }
    if let Some(file_name) = current_path.file_name().and_then(|name| name.to_str()) {
        dialog = dialog.set_file_name(file_name);
    }
    dialog.save_file().map(|path| path.display().to_string())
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
                    .inner_margin(egui::Margin::symmetric(16.0, 11.0)),
            )
            .show(context, |ui| {
                ui.horizontal(|ui| {
                    egui::Frame::none()
                        .fill(egui::Color32::from_rgb(30, 94, 104))
                        .inner_margin(egui::Margin::symmetric(8.0, 5.0))
                        .show(ui, |ui| {
                            ui.label(
                                egui::RichText::new("LC")
                                    .strong()
                                    .color(egui::Color32::from_rgb(226, 250, 247)),
                            );
                        });
                    ui.vertical(|ui| {
                        ui.heading(egui::RichText::new("llm-config-rs").strong());
                        ui.small(
                            egui::RichText::new(tr(
                                self.language,
                                "LOCAL CONFIGURATION CONTROL CENTER",
                                "本地配置控制中心",
                            ))
                            .color(egui::Color32::from_rgb(139, 157, 165)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .selectable_label(self.language == Language::Chinese, "中文")
                            .clicked()
                        {
                            self.language = Language::Chinese;
                        }
                        if ui
                            .selectable_label(self.language == Language::English, "English")
                            .clicked()
                        {
                            self.language = Language::English;
                        }
                        ui.separator();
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
                                egui::Color32::LIGHT_BLUE,
                            );
                        } else if self.reachability_error.is_none() && !self.reachability.is_empty()
                        {
                            status_badge(
                                ui,
                                tr(self.language, "Checks ready", "检查完成"),
                                egui::Color32::LIGHT_GREEN,
                            );
                        }
                    });
                });
                ui.add_space(9.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        egui::RichText::new(tr(self.language, "Manifest", "配置清单")).strong(),
                    );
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
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.reachability_error.is_some() {
                            status_badge(
                                ui,
                                tr(self.language, "Diagnostics issue", "诊断异常"),
                                egui::Color32::LIGHT_RED,
                            );
                        } else if self.manifest.is_some() {
                            status_badge(
                                ui,
                                tr(self.language, "Workspace ready", "工作区就绪"),
                                egui::Color32::LIGHT_GREEN,
                            );
                        } else {
                            status_badge(
                                ui,
                                tr(self.language, "Choose a manifest", "请选择配置清单"),
                                egui::Color32::GRAY,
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

        egui::SidePanel::left("provider-navigation")
            .resizable(true)
            .default_width(250.0)
            .min_width(205.0)
            .show(context, |ui| self.draw_provider_list(ui));

        egui::TopBottomPanel::bottom("write-workflow")
            .frame(
                egui::Frame::side_top_panel(&context.style())
                    .inner_margin(egui::Margin::symmetric(14.0, 8.0)),
            )
            .show(context, |ui| self.draw_manifest_write(ui));

        egui::CentralPanel::default().show(context, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("inspector-scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let available_width = ui.available_width();
                    ui.set_min_width(available_width);
                    ui.add_space(8.0);
                    self.draw_workspace_summary(ui);
                    ui.add_space(10.0);
                    self.draw_inspector_toolbar(ui);
                    ui.add_space(8.0);
                    match self.active_view {
                        WorkspaceView::Overview => self.draw_overview(ui),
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
    fn draw_overview(&mut self, ui: &mut egui::Ui) {
        self.draw_provider_matrix(ui);
    }

    fn draw_inspector_toolbar(&mut self, ui: &mut egui::Ui) {
        let language = self.language;
        ui.horizontal_wrapped(|ui| {
            for (view, label_en, label_zh) in [
                (WorkspaceView::Overview, "Providers", "服务商"),
                (WorkspaceView::Targets, "Targets", "目标"),
                (WorkspaceView::Preview, "Preview", "预览"),
                (WorkspaceView::Diagnostics, "Diagnostics", "诊断"),
            ] {
                if view_tab(
                    ui,
                    self.active_view == view,
                    tr(language, label_en, label_zh),
                ) {
                    self.active_view = view;
                }
            }
            ui.separator();
            if ui
                .add_enabled(
                    self.selected_provider.is_some() && self.manifest.is_some(),
                    egui::Button::new(tr(language, "Edit selected", "编辑所选")),
                )
                .clicked()
            {
                self.start_edit_provider();
                self.active_view = WorkspaceView::Edit;
            }
            if ui
                .add_enabled(
                    self.selected_provider.as_deref().is_some_and(|id| {
                        self.manifest
                            .as_ref()
                            .and_then(|manifest| manifest.providers.get(id))
                            .is_some_and(|provider| provider.preset.is_none())
                    }),
                    egui::Button::new(tr(language, "Duplicate for another API", "复制为另一协议")),
                )
                .clicked()
            {
                self.start_duplicate_provider();
            }
            if ui
                .add_enabled(
                    self.manifest.is_some()
                        || self
                            .import_preview
                            .as_ref()
                            .is_some_and(|preview| preview.entries.is_empty()),
                    egui::Button::new(tr(language, "New provider", "新增服务商")),
                )
                .clicked()
            {
                self.start_new_provider();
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
    let fill = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 28);
    let stroke = egui::Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 105);
    egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, stroke))
        .inner_margin(egui::Margin::symmetric(7.0, 3.0))
        .show(ui, |ui| ui.label(text.into().color(color).strong()));
}

fn view_tab(ui: &mut egui::Ui, selected: bool, label: &'static str) -> bool {
    let fill = if selected {
        egui::Color32::from_rgb(31, 67, 70)
    } else {
        egui::Color32::TRANSPARENT
    };
    let stroke = if selected {
        egui::Color32::from_rgb(76, 174, 166)
    } else {
        egui::Color32::TRANSPARENT
    };
    egui::Frame::none()
        .fill(fill)
        .stroke(egui::Stroke::new(1.0_f32, stroke))
        .inner_margin(egui::Margin::symmetric(10.0, 5.0))
        .show(ui, |ui| ui.selectable_label(selected, label))
        .inner
        .clicked()
}

fn metric_tile(ui: &mut egui::Ui, label: &'static str, value: String, detail: impl Into<String>) {
    egui::Frame::none()
        .fill(egui::Color32::from_rgb(28, 33, 39))
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(54, 66, 75),
        ))
        .inner_margin(egui::Margin::symmetric(12.0, 9.0))
        .show(ui, |ui| {
            ui.small(egui::RichText::new(label).color(egui::Color32::from_rgb(155, 171, 180)));
            ui.label(
                egui::RichText::new(value)
                    .size(22.0)
                    .strong()
                    .color(egui::Color32::from_rgb(224, 239, 241)),
            );
            ui.small(
                egui::RichText::new(detail.into()).color(egui::Color32::from_rgb(130, 145, 153)),
            );
        });
}

fn surface_frame(ui: &egui::Ui) -> egui::Frame {
    egui::Frame::group(&ui.style())
        .fill(egui::Color32::from_rgb(29, 34, 41))
        .stroke(egui::Stroke::new(
            1.0_f32,
            egui::Color32::from_rgb(51, 61, 70),
        ))
        .inner_margin(egui::Margin::symmetric(12.0, 11.0))
}

fn section_title(
    ui: &mut egui::Ui,
    title: impl Into<egui::RichText>,
    description: impl Into<egui::RichText>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.strong(title);
        ui.label(description.into().weak());
    });
}

fn is_error_message(message: &str) -> bool {
    [
        "failed",
        "Failed",
        "error",
        "Error",
        "invalid",
        "Invalid",
        "失败",
        "错误",
        "无效",
        "请",
        "不可",
        "不存在",
        "already exists",
    ]
    .iter()
    .any(|marker| message.contains(marker))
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
                        key_by_target: provider.key_by_target.clone(),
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
