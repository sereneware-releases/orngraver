use crate::export::{render_png, render_svg};
use crate::geometry::{evaluate_document, EvaluatedPath, GeometryOutput, P2};
use crate::model::{
    Document, Fill, FillKind, Guide, GuideShape, Layer, LayerId, Motion, MotionKind, Repeat,
    Source, TemplateKind,
};
use crate::theme::{
    self, bottom_frame, card_frame, faint_text, medium_text, muted_text, panel_frame,
    section_label, semibold_text, top_frame, type_color, ACCENT, ACCENT_SOFT, BORDER, BORDER_SOFT,
    CANVAS_BG, CONTROL_BG, COPPER, CYAN, DANGER, PANEL_ALT, TEXT, TEXT_FAINT, TEXT_MUTED,
};
use eframe::egui::{self, Align2, Color32, Key, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

#[path = "graph_view.rs"]
mod graph_view;

const APP_NAME: &str = "Orngraver";
const PROJECT_EXTENSION: &str = "orngraver";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkspaceView {
    Artwork,
    Recipe,
    Split,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SplitOrientation {
    Vertical,
    Horizontal,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkspacePane {
    Artwork,
    Recipe,
}

const DEFAULT_SPLIT_RATIO: f32 = 0.56;
const MIN_SPLIT_RATIO: f32 = 0.24;
const MAX_SPLIT_RATIO: f32 = 0.76;
const SPLIT_DIVIDER_SIZE: f32 = 9.0;

#[derive(Clone, Debug)]
struct NodeDrag {
    anchor_id: LayerId,
    offset: Vec2,
    start_positions: Vec<(LayerId, f32, f32)>,
}

#[derive(Clone, Copy, Debug)]
struct GraphMarquee {
    start: Pos2,
    current: Pos2,
}

pub fn run() -> eframe::Result<()> {
    let mut screenshot_path = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--screenshot" {
            screenshot_path = args.next().map(PathBuf::from);
        }
    }

    let screenshot_enabled = screenshot_path.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(APP_NAME)
        .with_app_id("orngraver")
        .with_icon(app_icon())
        .with_inner_size([1440.0, 920.0])
        .with_min_inner_size([1080.0, 700.0]);
    if screenshot_enabled {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }

    let event_loop_builder: Option<eframe::EventLoopBuilderHook> = if screenshot_enabled {
        Some(Box::new(|builder| {
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::EventLoopBuilderExtMacOS;
                builder.with_activate_ignoring_other_apps(false);
            }
        }))
    } else {
        None
    };

    let options = eframe::NativeOptions {
        viewport,
        event_loop_builder,
        ..Default::default()
    };

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            configure_style(&cc.egui_ctx);
            Ok(Box::new(OrngraverApp::new(screenshot_path)))
        }),
    )
}

fn configure_style(ctx: &egui::Context) {
    theme::configure_style(ctx);
}

fn app_icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../assets/app-icon.png"))
        .expect("the embedded application icon must be a valid PNG")
}

struct ScreenshotState {
    path: PathBuf,
    frames: usize,
    requested: bool,
}

pub struct OrngraverApp {
    document: Document,
    selected: Option<LayerId>,
    selected_nodes: Vec<LayerId>,
    project_path: Option<PathBuf>,
    status: String,
    zoom: f32,
    pan: Vec2,
    cursor_world: Option<P2>,
    needs_fit: bool,
    show_grid: bool,
    show_construction: bool,
    workspace_view: WorkspaceView,
    split_orientation: SplitOrientation,
    split_ratio: f32,
    workspace_focus: WorkspacePane,
    graph_zoom: f32,
    graph_pan: Vec2,
    graph_drag: Option<NodeDrag>,
    graph_marquee: Option<GraphMarquee>,
    pending_wire: Option<LayerId>,
    graph_primary_pan: bool,
    graph_needs_fit: bool,
    geometry_cache: Option<GeometryOutput>,
    geometry_dirty: bool,
    undo_stack: Vec<Document>,
    redo_stack: Vec<Document>,
    pending_undo: Option<Document>,
    last_edit: Option<Instant>,
    pending_template: Option<TemplateKind>,
    suppress_edit_tracking: bool,
    screenshot: Option<ScreenshotState>,
}

impl OrngraverApp {
    fn new(screenshot_path: Option<PathBuf>) -> Self {
        let document = Document::template(TemplateKind::Rosette);
        let selected = document
            .layers
            .iter()
            .find(|layer| layer.name == "Outer border")
            .map(|layer| layer.id);
        Self {
            document,
            selected,
            selected_nodes: selected.into_iter().collect(),
            project_path: None,
            status: "Split view: drag the middle divider to resize the recipe and artwork."
                .to_string(),
            zoom: 3.0,
            pan: Vec2::ZERO,
            cursor_world: None,
            needs_fit: true,
            show_grid: true,
            show_construction: false,
            workspace_view: WorkspaceView::Split,
            split_orientation: SplitOrientation::Vertical,
            split_ratio: DEFAULT_SPLIT_RATIO,
            workspace_focus: WorkspacePane::Recipe,
            graph_zoom: 0.82,
            graph_pan: Vec2::ZERO,
            graph_drag: None,
            graph_marquee: None,
            pending_wire: None,
            graph_primary_pan: false,
            graph_needs_fit: true,
            geometry_cache: None,
            geometry_dirty: true,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            pending_undo: None,
            last_edit: None,
            pending_template: None,
            suppress_edit_tracking: false,
            screenshot: screenshot_path.map(|path| ScreenshotState {
                path,
                frames: 0,
                requested: false,
            }),
        }
    }

    fn recipe_zoom_active(&self) -> bool {
        match self.workspace_view {
            WorkspaceView::Recipe => true,
            WorkspaceView::Artwork => false,
            WorkspaceView::Split => self.workspace_focus == WorkspacePane::Recipe,
        }
    }

    fn node_is_selected(&self, id: LayerId) -> bool {
        self.selected_nodes.contains(&id)
    }

    fn selected_node_count(&self) -> usize {
        self.selected_nodes.len()
    }

    fn select_single_node(&mut self, id: LayerId) {
        if self.document.layer(id).is_none() {
            return;
        }
        self.selected = Some(id);
        self.selected_nodes.clear();
        self.selected_nodes.push(id);
    }

    fn clear_node_selection(&mut self) {
        self.selected = None;
        self.selected_nodes.clear();
    }

    fn toggle_node_selection(&mut self, id: LayerId) {
        if self.document.layer(id).is_none() {
            return;
        }
        if let Some(index) = self
            .selected_nodes
            .iter()
            .position(|candidate| *candidate == id)
        {
            self.selected_nodes.remove(index);
            if self.selected == Some(id) {
                self.selected = self.selected_nodes.last().copied();
            }
        } else {
            self.selected_nodes.push(id);
            self.selected = Some(id);
        }
    }

    fn replace_node_selection(&mut self, ids: Vec<LayerId>) {
        self.selected_nodes.clear();
        for id in ids {
            if self.document.layer(id).is_some() && !self.selected_nodes.contains(&id) {
                self.selected_nodes.push(id);
            }
        }
        self.selected = self.selected_nodes.last().copied();
    }

    fn remove_node_from_selection(&mut self, id: LayerId) {
        if let Some(index) = self
            .selected_nodes
            .iter()
            .position(|candidate| *candidate == id)
        {
            self.selected_nodes.remove(index);
        }
        if self.selected == Some(id) {
            self.selected = self.selected_nodes.last().copied();
        }
    }

    fn prune_node_selection(&mut self) {
        self.selected_nodes
            .retain(|id| self.document.layer(*id).is_some());
        match self.selected {
            Some(active) if self.document.layer(active).is_some() => {
                if !self.selected_nodes.contains(&active) {
                    self.selected_nodes.clear();
                    self.selected_nodes.push(active);
                }
            }
            Some(_) => {
                self.selected = self.selected_nodes.last().copied();
            }
            None if !self.selected_nodes.is_empty() => {
                self.selected = self.selected_nodes.last().copied();
            }
            None => {}
        }
    }

    fn ensure_geometry(&mut self) {
        if self.geometry_dirty || self.geometry_cache.is_none() {
            self.geometry_cache = Some(evaluate_document(&self.document));
            self.geometry_dirty = false;
        }
    }

    fn track_document_edit(&mut self, before: Document) {
        let geometry_changed = !geometry_same(&before, &self.document);
        if self.pending_undo.is_none() {
            self.pending_undo = Some(before);
        }
        self.last_edit = Some(Instant::now());
        if geometry_changed {
            self.geometry_dirty = true;
        }
    }

    fn flush_pending_undo(&mut self, force: bool) {
        let should_flush = force
            || self
                .last_edit
                .map(|time| time.elapsed() > Duration::from_millis(550))
                .unwrap_or(false);
        if should_flush {
            if let Some(document) = self.pending_undo.take() {
                if self.undo_stack.last() != Some(&document) {
                    self.undo_stack.push(document);
                    if self.undo_stack.len() > 60 {
                        self.undo_stack.remove(0);
                    }
                }
                self.redo_stack.clear();
                self.last_edit = None;
            }
        }
    }

    fn undo(&mut self) {
        self.flush_pending_undo(true);
        if let Some(previous) = self.undo_stack.pop() {
            self.redo_stack.push(self.document.clone());
            self.document = previous;
            self.clear_node_selection();
            self.graph_drag = None;
            self.graph_marquee = None;
            self.pending_wire = None;
            self.geometry_dirty = true;
            self.suppress_edit_tracking = true;
            self.status = "Undid the last change.".to_string();
        } else {
            self.status = "Nothing to undo.".to_string();
        }
    }

    fn redo(&mut self) {
        if let Some(next) = self.redo_stack.pop() {
            self.undo_stack.push(self.document.clone());
            self.document = next;
            self.clear_node_selection();
            self.graph_drag = None;
            self.graph_marquee = None;
            self.pending_wire = None;
            self.geometry_dirty = true;
            self.suppress_edit_tracking = true;
            self.status = "Redid the change.".to_string();
        } else {
            self.status = "Nothing to redo.".to_string();
        }
    }

    fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        let (save, open, undo, redo, duplicate, delete) = ctx.input(|input| {
            (
                input.modifiers.command && input.key_pressed(Key::S),
                input.modifiers.command && input.key_pressed(Key::O),
                input.modifiers.command && !input.modifiers.shift && input.key_pressed(Key::Z),
                input.modifiers.command && input.modifiers.shift && input.key_pressed(Key::Z),
                input.modifiers.command && input.key_pressed(Key::D),
                input.key_pressed(Key::Delete) || input.key_pressed(Key::Backspace),
            )
        });
        if save {
            self.save_project(false);
        }
        if open {
            self.open_project();
        }
        if undo {
            self.undo();
        }
        if redo {
            self.redo();
        }
        if duplicate && !ctx.wants_keyboard_input() {
            if let Some(id) = self.selected {
                if let Some(copy_id) = self.document.duplicate_layer(id) {
                    self.select_single_node(copy_id);
                }
                self.geometry_dirty = true;
            }
        }
        if delete && !ctx.wants_keyboard_input() {
            if let Some(id) = self.selected {
                self.document.remove_layer(id);
                self.remove_node_from_selection(id);
                self.geometry_dirty = true;
            }
        }
    }

    fn draw_interface(&mut self, ctx: &egui::Context) {
        self.top_bar(ctx);
        self.layers_panel(ctx);
        self.inspector_panel(ctx);
        self.status_bar(ctx);
        self.canvas_panel(ctx);
    }

    fn top_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_bar")
            .frame(top_frame())
            .exact_height(36.0)
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.add_space(1.0);
                    let (mark_rect, _) =
                        ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::hover());
                    draw_brand_mark(ui.painter(), mark_rect);
                    ui.add_space(7.0);
                    ui.label(semibold_text("ORNGRAVER", 12.5, TEXT));
                    ui.add_space(10.0);
                    ui.separator();

                    ui.menu_button(medium_text("New pattern", 11.5, TEXT), |ui| {
                        ui.set_min_width(230.0);
                        for (index, template) in TemplateKind::ALL.into_iter().enumerate() {
                            if ui
                                .button(medium_text(template.label(), 12.0, TEXT))
                                .clicked()
                            {
                                self.pending_template = Some(template);
                                ui.close();
                            }
                            ui.label(faint_text(template.description()));
                            if index + 1 < TemplateKind::ALL.len() {
                                ui.separator();
                            }
                        }
                    });

                    if ui
                        .add(
                            egui::Button::new(medium_text("Open…", 11.5, TEXT_MUTED))
                                .min_size(egui::vec2(54.0, 24.0)),
                        )
                        .on_hover_text("Open a saved Orngraver project")
                        .clicked()
                    {
                        self.open_project();
                    }
                    if ui
                        .add(
                            egui::Button::new(medium_text("Save", 11.5, TEXT))
                                .fill(ACCENT_SOFT)
                                .stroke(Stroke::new(1.0_f32, ACCENT))
                                .min_size(egui::vec2(50.0, 24.0)),
                        )
                        .on_hover_text("Save this project")
                        .clicked()
                    {
                        self.save_project(false);
                    }
                    if ui
                        .add(
                            egui::Button::new(medium_text("Save as…", 11.5, TEXT_MUTED))
                                .min_size(egui::vec2(66.0, 24.0)),
                        )
                        .clicked()
                    {
                        self.save_project(true);
                    }
                    ui.separator();
                    if ui
                        .add(
                            egui::Button::new(medium_text("PNG", 11.5, TEXT_MUTED))
                                .min_size(egui::vec2(42.0, 24.0)),
                        )
                        .on_hover_text("Export a high-resolution picture")
                        .clicked()
                    {
                        self.export_png();
                    }
                    if ui
                        .add(
                            egui::Button::new(medium_text("SVG", 11.5, TEXT_MUTED))
                                .min_size(egui::vec2(40.0, 24.0)),
                        )
                        .on_hover_text("Export editable vector artwork")
                        .clicked()
                    {
                        self.export_svg();
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let recipe_view = self.recipe_zoom_active();
                        if ui
                            .add(
                                egui::Button::new(medium_text("Fit", 11.5, TEXT_MUTED))
                                    .min_size(egui::vec2(36.0, 24.0)),
                            )
                            .clicked()
                        {
                            if recipe_view {
                                self.graph_needs_fit = true;
                            } else {
                                self.needs_fit = true;
                            }
                        }
                        let mut zoom_percent = if recipe_view {
                            self.graph_zoom * 100.0
                        } else {
                            self.zoom * 100.0
                        };
                        if ui
                            .add_sized(
                                [66.0, 24.0],
                                egui::DragValue::new(&mut zoom_percent)
                                    .speed(1.0)
                                    .range(if recipe_view {
                                        42.0..=165.0
                                    } else {
                                        8.0..=3000.0
                                    })
                                    .max_decimals(0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            if recipe_view {
                                self.graph_zoom = (zoom_percent / 100.0).clamp(0.42, 1.65);
                                self.graph_needs_fit = false;
                            } else {
                                self.zoom = (zoom_percent / 100.0).clamp(0.08, 30.0);
                                self.needs_fit = false;
                            }
                        }
                        if self.workspace_view == WorkspaceView::Split {
                            ui.label(faint_text(if recipe_view {
                                "map zoom"
                            } else {
                                "art zoom"
                            }));
                        }
                        if self.workspace_view != WorkspaceView::Recipe {
                            toggle_chip(ui, &mut self.show_construction, "Construction");
                            toggle_chip(ui, &mut self.show_grid, "Grid");
                        }
                    });
                });
            });
    }

    fn layers_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::left("layers_panel")
            .frame(panel_frame())
            .default_width(272.0)
            .width_range(238.0..=360.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(semibold_text("PAINT ORDER", 10.5, TEXT_FAINT));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(faint_text(format!("{} layers", self.document.layers.len())));
                    });
                });
                ui.add_space(7.0);

                let button_width = ((ui.available_width() - 14.0) / 3.0).max(58.0);
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [button_width, 25.0],
                            egui::Button::new(medium_text("+ Guide", 11.5, TEXT_MUTED)),
                        )
                        .on_hover_text("Add a circle, line, rectangle or spiral guide")
                        .clicked()
                    {
                        self.add_guide();
                    }
                    if ui
                        .add_sized(
                            [button_width, 25.0],
                            egui::Button::new(medium_text("+ Motion", 11.5, TEXT_MUTED)),
                        )
                        .on_hover_text("Add waves, coils or another movement on a path")
                        .clicked()
                    {
                        self.add_motion();
                    }
                    if ui
                        .add_sized(
                            [button_width, 25.0],
                            egui::Button::new(medium_text("+ Fill", 11.5, TEXT_MUTED)),
                        )
                        .on_hover_text("Fill the space between two existing paths")
                        .clicked()
                    {
                        self.add_fill();
                    }
                });
                ui.add_space(9.0);

                let mut action: Option<(usize, &'static str)> = None;
                let row_count = self.document.layers.len();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for index in 0..row_count {
                            let (id, name, kind, visible, ink, stroke_width, relation) = {
                                let layer = &self.document.layers[index];
                                (
                                    layer.id,
                                    layer.name.clone(),
                                    layer.kind_label(),
                                    layer.visible,
                                    layer.color,
                                    layer.stroke_width,
                                    layer_relation(&self.document, layer),
                                )
                            };
                            let is_active = self.selected == Some(id);
                            let in_selection = self.node_is_selected(id);
                            let mut row_clicked = false;
                            let fill = if is_active {
                                ACCENT_SOFT
                            } else if in_selection {
                                Color32::from_rgb(22, 36, 52)
                            } else if index % 2 == 0 {
                                PANEL_ALT
                            } else {
                                Color32::from_rgb(16, 21, 28)
                            };
                            let mut frame =
                                card_frame(fill).outer_margin(egui::Margin::symmetric(0, 3));
                            if is_active {
                                frame = frame.stroke(Stroke::new(1.0_f32, ACCENT));
                            } else if in_selection {
                                frame = frame.stroke(Stroke::new(1.0_f32, with_alpha(ACCENT, 128)));
                            }
                            frame.show(ui, |ui| {
                                fill_available_width(ui);
                                ui.horizontal(|ui| {
                                    let mut visible_now = visible;
                                    if ui.checkbox(&mut visible_now, "").changed() {
                                        self.document.layers[index].visible = visible_now;
                                        self.geometry_dirty = true;
                                    }
                                    type_badge(ui, kind);
                                    ui.vertical(|ui| {
                                        let title_color = if visible { TEXT } else { TEXT_FAINT };
                                        let title = ui.add(
                                            egui::Label::new(medium_text(
                                                name.clone(),
                                                12.0,
                                                title_color,
                                            ))
                                            .sense(Sense::click())
                                            .truncate(),
                                        );
                                        let subtitle = ui.add(
                                            egui::Label::new(faint_text(relation.clone()))
                                                .sense(Sense::click())
                                                .truncate(),
                                        );
                                        row_clicked = title.clicked() || subtitle.clicked();
                                    });

                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            let (swatch_rect, _) = ui.allocate_exact_size(
                                                egui::vec2(4.0, 27.0),
                                                Sense::hover(),
                                            );
                                            ui.painter().rect_filled(
                                                swatch_rect,
                                                2.0,
                                                if visible {
                                                    color32(ink)
                                                } else {
                                                    with_alpha(color32(ink), 82)
                                                },
                                            );
                                        },
                                    );
                                });

                                if is_active {
                                    ui.add_space(5.0);
                                    ui.horizontal(|ui| {
                                        let mut color = color32(self.document.layers[index].color);
                                        if ui.color_edit_button_srgba(&mut color).changed() {
                                            self.document.layers[index].color =
                                                color_to_array(color);
                                            self.geometry_dirty = true;
                                        }
                                        ui.label(faint_text("ink"));
                                        let mut width = stroke_width;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut width)
                                                    .speed(0.01)
                                                    .range(0.05..=3.0)
                                                    .max_decimals(2)
                                                    .suffix(" pt"),
                                            )
                                            .changed()
                                        {
                                            self.document.layers[index].stroke_width = width;
                                            self.geometry_dirty = true;
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        if layer_action_button(
                                            ui,
                                            LayerActionIcon::MoveUp,
                                            "Move up in paint order",
                                        )
                                        .clicked()
                                        {
                                            action = Some((index, "up"));
                                        }
                                        if layer_action_button(
                                            ui,
                                            LayerActionIcon::MoveDown,
                                            "Move down in paint order",
                                        )
                                        .clicked()
                                        {
                                            action = Some((index, "down"));
                                        }
                                        if layer_action_button(
                                            ui,
                                            LayerActionIcon::Duplicate,
                                            "Duplicate this layer",
                                        )
                                        .clicked()
                                        {
                                            action = Some((index, "copy"));
                                        }
                                        if layer_action_button(
                                            ui,
                                            LayerActionIcon::Delete,
                                            "Delete this layer",
                                        )
                                        .clicked()
                                        {
                                            action = Some((index, "delete"));
                                        }
                                    });
                                }
                            });
                            if row_clicked {
                                self.select_single_node(id);
                            }
                        }
                    });

                if let Some((index, action)) = action {
                    match action {
                        "up" if index > 0 => self.document.layers.swap(index, index - 1),
                        "down" if index + 1 < self.document.layers.len() => {
                            self.document.layers.swap(index, index + 1)
                        }
                        "copy" => {
                            let id = self.document.layers[index].id;
                            if let Some(copy_id) = self.document.duplicate_layer(id) {
                                self.select_single_node(copy_id);
                            }
                        }
                        "delete" => {
                            let id = self.document.layers[index].id;
                            self.document.remove_layer(id);
                            self.remove_node_from_selection(id);
                        }
                        _ => {}
                    }
                    self.geometry_dirty = true;
                }
            });
    }

    fn inspector_panel(&mut self, ctx: &egui::Context) {
        egui::SidePanel::right("inspector_panel")
            .frame(panel_frame())
            .default_width(332.0)
            .width_range(292.0..=440.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if let Some(id) = self.selected {
                            if self.document.layer(id).is_none() {
                                self.remove_node_from_selection(id);
                            }
                        }

                        if let Some(id) = self.selected {
                            let selection_count = self.selected_node_count();
                            let Some((kind, relation)) = self.document.layer(id).map(|layer| {
                                (layer.kind_label(), layer_relation(&self.document, layer))
                            }) else {
                                return;
                            };

                            ui.horizontal(|ui| {
                                type_badge(ui, kind);
                                ui.vertical(|ui| {
                                    ui.label(semibold_text("LAYER", 10.5, TEXT_FAINT));
                                    ui.label(faint_text(relation));
                                    if selection_count > 1 {
                                        ui.label(faint_text(format!(
                                            "{} nodes selected",
                                            selection_count
                                        )));
                                    }
                                });
                            });
                            ui.add_space(8.0);

                            let options = dependency_options(&self.document, id);
                            if let Some(layer) = self.document.layer_mut(id) {
                                section_label(ui, "Identity");
                                card_frame(PANEL_ALT).show(ui, |ui| {
                                    fill_available_width(ui);
                                    let name_width = (ui.available_width() - 96.0).max(100.0);
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [88.0, 19.0],
                                            egui::Label::new(muted_text("Name")),
                                        );
                                        ui.add_sized(
                                            [name_width, 22.0],
                                            egui::TextEdit::singleline(&mut layer.name),
                                        );
                                    });
                                    ui.checkbox(
                                        &mut layer.visible,
                                        medium_text("Draw in finished artwork", 11.5, TEXT_MUTED),
                                    );
                                });

                                section_label(ui, "Ink and stroke");
                                card_frame(PANEL_ALT).show(ui, |ui| {
                                    fill_available_width(ui);
                                    ui.horizontal(|ui| {
                                        ui.add_sized(
                                            [88.0, 19.0],
                                            egui::Label::new(muted_text("Ink")),
                                        );
                                        let mut color = color32(layer.color);
                                        if ui.color_edit_button_srgba(&mut color).changed() {
                                            layer.color = color_to_array(color);
                                        }
                                        ui.label(faint_text("color and opacity"));
                                    });
                                    drag(
                                        ui,
                                        "Stroke",
                                        &mut layer.stroke_width,
                                        0.01,
                                        0.05..=4.0,
                                        " pt",
                                    );
                                });

                                section_label(ui, "Construction");
                                match &mut layer.source {
                                    Source::Guide(guide) => guide_editor(ui, guide),
                                    Source::Motion(motion) => motion_editor(ui, motion, &options),
                                    Source::Fill(fill) => fill_editor(ui, fill, &options),
                                }
                            }
                        } else {
                            self.document_overview(ui);
                        }
                    });
            });
    }

    fn document_overview(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(semibold_text("ARTWORK", 10.5, TEXT_FAINT));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(faint_text("document setup"));
            });
        });
        ui.add_space(7.0);
        card_frame(PANEL_ALT).show(ui, |ui| {
            fill_available_width(ui);
            drag(
                ui,
                "Width",
                &mut self.document.width,
                0.5,
                40.0..=2000.0,
                " pt",
            );
            drag(
                ui,
                "Height",
                &mut self.document.height,
                0.5,
                40.0..=2000.0,
                " pt",
            );
            ui.horizontal(|ui| {
                ui.add_sized([88.0, 18.0], egui::Label::new(muted_text("Paper")));
                let mut color = color32(self.document.background);
                if ui.color_edit_button_srgba(&mut color).changed() {
                    self.document.background = color_to_array(color);
                }
                ui.label(faint_text("print surface"));
            });
        });

        section_label(ui, "Construction logic");
        method_card(
            ui,
            "01",
            "Guide",
            "A circle grows rosettes, a line grows borders, a rectangle grows frames, and a spiral grows medallions.",
        );
        method_card(
            ui,
            "02",
            "Movement",
            "Waves, coils, eights, petals, teeth and offsets travel along a guide and become new precise paths.",
        );
        method_card(
            ui,
            "03",
            "Fill",
            "A woven fill travels between two paths, producing the fine lattice associated with security printing.",
        );
        method_card(
            ui,
            "04",
            "Repeat",
            "Copies can shift, rotate, scale, change phase, change frequency or morph across a blend.",
        );

        ui.add_space(8.0);
        card_frame(Color32::from_rgb(14, 25, 31)).show(ui, |ui| {
            fill_available_width(ui);
            ui.label(medium_text("Direct editing", 11.5, CYAN));
            ui.label(
                faint_text(
                    "Click any visible line in the artwork to select its layer. Drag or scroll to pan; pinch to zoom around the pointer.",
                ),
            );
        });
    }

    fn status_bar(&mut self, ctx: &egui::Context) {
        self.ensure_geometry();
        egui::TopBottomPanel::bottom("status_bar")
            .frame(bottom_frame())
            .exact_height(28.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(muted_text(&self.status));
                    if let Some(point) = self.cursor_world {
                        ui.separator();
                        ui.label(faint_text(format!(
                            "x {:.1} pt · y {:.1} pt",
                            point.x, point.y
                        )));
                    }
                    if let Some(geometry) = &self.geometry_cache {
                        if let Some(warning) = geometry.warnings.first() {
                            ui.separator();
                            ui.label(medium_text(warning, 10.5, COPPER));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut path_count = 0usize;
                        let mut point_count = 0usize;
                        if let Some(geometry) = &self.geometry_cache {
                            for paths in geometry.layers.values() {
                                path_count += paths.len();
                                point_count +=
                                    paths.iter().map(|path| path.points.len()).sum::<usize>();
                            }
                        }
                        let view_zoom = if self.recipe_zoom_active() {
                            self.graph_zoom
                        } else {
                            self.zoom
                        };
                        ui.label(faint_text(format!(
                            "{} paths · {} points · {:.0}%",
                            path_count,
                            point_count,
                            view_zoom * 100.0
                        )));
                    });
                });
            });
    }

    fn workspace_header(&mut self, ui: &mut egui::Ui) {
        egui::Frame::new()
            .fill(Color32::from_rgb(11, 15, 20))
            .stroke(Stroke::new(1.0_f32, BORDER_SOFT))
            .inner_margin(egui::Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (view, label) in [
                        (WorkspaceView::Recipe, "Recipe map"),
                        (WorkspaceView::Artwork, "Artwork"),
                        (WorkspaceView::Split, "Split"),
                    ] {
                        let selected = self.workspace_view == view;
                        let fill = if selected { ACCENT_SOFT } else { CONTROL_BG };
                        let stroke = if selected {
                            Stroke::new(1.0_f32, ACCENT)
                        } else {
                            Stroke::new(1.0_f32, BORDER)
                        };
                        let color = if selected { TEXT } else { TEXT_MUTED };
                        if ui
                            .add(
                                egui::Button::new(medium_text(label, 11.0, color))
                                    .fill(fill)
                                    .stroke(stroke)
                                    .min_size(egui::vec2(76.0, 24.0)),
                            )
                            .clicked()
                            && self.workspace_view != view
                        {
                            self.workspace_view = view;
                            self.status = match view {
                                WorkspaceView::Recipe => {
                                    "Recipe map: drag empty space to select nodes; drag a selected node to move the group."
                                        .to_string()
                                }
                                WorkspaceView::Artwork => {
                                    "Artwork view: click a line to edit its recipe step."
                                        .to_string()
                                }
                                WorkspaceView::Split => {
                                    "Split view: drag the middle divider to resize the panes."
                                        .to_string()
                                }
                            };
                        }
                    }

                    if self.workspace_view == WorkspaceView::Split {
                        ui.separator();
                        for (orientation, label, tooltip) in [
                            (
                                SplitOrientation::Vertical,
                                "Vertical",
                                "Vertical split: recipe on the left, artwork on the right",
                            ),
                            (
                                SplitOrientation::Horizontal,
                                "Horizontal",
                                "Horizontal split: recipe on top, artwork underneath",
                            ),
                        ] {
                            let selected = self.split_orientation == orientation;
                            let fill = if selected { ACCENT_SOFT } else { CONTROL_BG };
                            let stroke = if selected {
                                Stroke::new(1.0_f32, ACCENT)
                            } else {
                                Stroke::new(1.0_f32, BORDER)
                            };
                            if ui
                                .add(
                                    egui::Button::new(medium_text(label, 10.6, TEXT_MUTED))
                                        .fill(fill)
                                        .stroke(stroke)
                                        .min_size(egui::vec2(
                                            if orientation == SplitOrientation::Vertical {
                                                55.0
                                            } else {
                                                69.0
                                            },
                                            23.0,
                                        )),
                                )
                                .on_hover_text(tooltip)
                                .clicked()
                            {
                                self.split_orientation = orientation;
                                self.status = match orientation {
                                    SplitOrientation::Vertical => {
                                        "Vertical split: recipe left, artwork right.".to_string()
                                    }
                                    SplitOrientation::Horizontal => {
                                        "Horizontal split: recipe above, artwork below.".to_string()
                                    }
                                };
                            }
                        }
                        if ui
                            .add(
                                egui::Button::new(medium_text("Center", 10.6, TEXT_MUTED))
                                    .min_size(egui::vec2(48.0, 23.0)),
                            )
                            .on_hover_text("Give the recipe and artwork equal space")
                            .clicked()
                        {
                            self.split_ratio = 0.5;
                            self.status = "Centered the recipe and artwork panes.".to_string();
                        }
                        ui.separator();
                    }

                    if self.workspace_view == WorkspaceView::Recipe {
                        ui.separator();
                        if ui
                            .add(
                                egui::Button::new(medium_text("+ Guide", 10.8, TEXT_MUTED))
                                    .min_size(egui::vec2(55.0, 23.0)),
                            )
                            .clicked()
                        {
                            self.add_guide();
                        }
                        if ui
                            .add(
                                egui::Button::new(medium_text("+ Motion", 10.8, TEXT_MUTED))
                                    .min_size(egui::vec2(61.0, 23.0)),
                            )
                            .clicked()
                        {
                            self.add_motion();
                        }
                        if ui
                            .add(
                                egui::Button::new(medium_text("+ Fill", 10.8, TEXT_MUTED))
                                    .min_size(egui::vec2(45.0, 23.0)),
                            )
                            .clicked()
                        {
                            self.add_fill();
                        }
                        ui.separator();
                    }

                    if self.workspace_view != WorkspaceView::Artwork {
                        if ui
                            .add(
                                egui::Button::new(medium_text("Arrange", 10.8, TEXT_MUTED))
                                    .min_size(egui::vec2(56.0, 23.0)),
                            )
                            .on_hover_text("Rebuild a tidy left-to-right recipe layout")
                            .clicked()
                        {
                            self.document.auto_arrange_nodes();
                            self.graph_needs_fit = true;
                            self.status = "Arranged the recipe map.".to_string();
                        }
                        if ui
                            .add(
                                egui::Button::new(medium_text("Fit map", 10.8, TEXT_MUTED))
                                    .min_size(egui::vec2(51.0, 23.0)),
                            )
                            .clicked()
                        {
                            self.graph_needs_fit = true;
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hint = match self.workspace_view {
                            WorkspaceView::Recipe => "scroll pans · pinch zooms · drag empty space selects",
                            WorkspaceView::Artwork => "live guilloche preview",
                            WorkspaceView::Split => "drag middle divider",
                        };
                        if ui.available_width() > 76.0 {
                            ui.label(faint_text(hint));
                        }
                    });
                });
            });
    }

    fn canvas_panel(&mut self, ctx: &egui::Context) {
        self.ensure_geometry();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(CANVAS_BG)
                    .inner_margin(egui::Margin::ZERO),
            )
            .show(ctx, |ui| {
                self.workspace_header(ui);
                match self.workspace_view {
                    WorkspaceView::Recipe => self.recipe_graph_area(ui),
                    WorkspaceView::Artwork => self.artwork_area(ui),
                    WorkspaceView::Split => self.split_workspace_area(ui),
                }
            });
    }

    fn split_workspace_area(&mut self, ui: &mut egui::Ui) {
        let content_rect = ui.available_rect_before_wrap();
        if content_rect.width() < 24.0 || content_rect.height() < 24.0 {
            return;
        }
        ui.allocate_rect(content_rect, Sense::hover());
        ui.painter().rect_filled(content_rect, 0.0, CANVAS_BG);

        let panes = split_workspace_rects(content_rect, self.split_orientation, self.split_ratio);

        let mut recipe_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("recipe_split_pane")
                .max_rect(panes.recipe),
        );
        recipe_ui.shrink_clip_rect(panes.recipe);
        self.recipe_graph_area(&mut recipe_ui);

        let mut artwork_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("artwork_split_pane")
                .max_rect(panes.artwork),
        );
        artwork_ui.shrink_clip_rect(panes.artwork);
        self.artwork_area(&mut artwork_ui);

        let divider_hit_rect = match self.split_orientation {
            SplitOrientation::Vertical => panes.divider.expand2(egui::vec2(3.0, 0.0)),
            SplitOrientation::Horizontal => panes.divider.expand2(egui::vec2(0.0, 3.0)),
        };
        let divider_response = ui
            .interact(
                divider_hit_rect,
                ui.id().with("workspace_split_divider"),
                Sense::click_and_drag(),
            )
            .on_hover_text("Drag to resize the recipe and artwork · double-click to center");

        if divider_response.hovered() || divider_response.dragged() {
            ui.ctx().set_cursor_icon(match self.split_orientation {
                SplitOrientation::Vertical => egui::CursorIcon::ResizeHorizontal,
                SplitOrientation::Horizontal => egui::CursorIcon::ResizeVertical,
            });
        }
        if divider_response.dragged() {
            if let Some(position) = divider_response.interact_pointer_pos() {
                self.split_ratio =
                    split_ratio_for_position(content_rect, self.split_orientation, position);
            }
        }
        if divider_response.double_clicked() {
            self.split_ratio = 0.5;
        }
        if divider_response.drag_stopped() || divider_response.double_clicked() {
            self.status = format!(
                "Recipe pane {:.0}% · artwork pane {:.0}%.",
                self.split_ratio * 100.0,
                (1.0 - self.split_ratio) * 100.0
            );
        }

        let painter = ui.painter();
        let active = divider_response.dragged();
        let hovered = divider_response.hovered();
        let line_color = if active {
            ACCENT
        } else if hovered {
            TEXT_MUTED
        } else {
            BORDER
        };
        let center = panes.divider.center();
        match self.split_orientation {
            SplitOrientation::Vertical => {
                painter.line_segment(
                    [
                        Pos2::new(center.x, panes.divider.top() + 3.0),
                        Pos2::new(center.x, panes.divider.bottom() - 3.0),
                    ],
                    Stroke::new(1.0_f32, line_color),
                );
            }
            SplitOrientation::Horizontal => {
                painter.line_segment(
                    [
                        Pos2::new(panes.divider.left() + 3.0, center.y),
                        Pos2::new(panes.divider.right() - 3.0, center.y),
                    ],
                    Stroke::new(1.0_f32, line_color),
                );
            }
        }
        let handle_size = match self.split_orientation {
            SplitOrientation::Vertical => egui::vec2(5.0, 44.0),
            SplitOrientation::Horizontal => egui::vec2(44.0, 5.0),
        };
        let handle = Rect::from_center_size(center, handle_size);
        painter.rect_filled(
            handle,
            3.0,
            if active || hovered {
                ACCENT_SOFT
            } else {
                CONTROL_BG
            },
        );
        painter.rect_stroke(
            handle,
            3.0,
            Stroke::new(1.0_f32, line_color),
            egui::StrokeKind::Inside,
        );
        for offset in [-8.0, 0.0, 8.0] {
            let dot = match self.split_orientation {
                SplitOrientation::Vertical => center + egui::vec2(0.0, offset),
                SplitOrientation::Horizontal => center + egui::vec2(offset, 0.0),
            };
            painter.circle_filled(dot, 1.15, if active { TEXT } else { TEXT_MUTED });
        }
    }

    fn artwork_area(&mut self, ui: &mut egui::Ui) {
        let size = ui.available_size();
        let (response, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        if response.hovered() {
            self.workspace_focus = WorkspacePane::Artwork;
        }
        let outer_rect = response.rect;
        painter.rect_filled(outer_rect, 0.0, CANVAS_BG);

        const RULER_SIZE: f32 = 24.0;
        let mut canvas_rect = Rect::from_min_max(
            Pos2::new(
                outer_rect.left() + RULER_SIZE,
                outer_rect.top() + RULER_SIZE,
            ),
            outer_rect.right_bottom() - egui::vec2(1.0, 1.0),
        );
        if canvas_rect.width() < 40.0 || canvas_rect.height() < 40.0 {
            canvas_rect = outer_rect;
        }

        if self.needs_fit {
            let fit_x = (canvas_rect.width() - 90.0) / self.document.width.max(1.0);
            let fit_y = (canvas_rect.height() - 90.0) / self.document.height.max(1.0);
            self.zoom = fit_x.min(fit_y).clamp(0.15, 10.0);
            self.pan = Vec2::ZERO;
            self.needs_fit = false;
        }

        self.handle_canvas_input(&response, canvas_rect);

        let top_left = self.world_to_screen(
            canvas_rect,
            P2::new(-self.document.width * 0.5, self.document.height * 0.5),
        );
        let bottom_right = self.world_to_screen(
            canvas_rect,
            P2::new(self.document.width * 0.5, -self.document.height * 0.5),
        );
        let paper_rect = Rect::from_two_pos(top_left, bottom_right).intersect(canvas_rect);
        painter.rect_filled(
            paper_rect.translate(egui::vec2(8.0, 10.0)),
            3.0,
            Color32::from_black_alpha(54),
        );
        painter.rect_filled(
            paper_rect.translate(egui::vec2(3.0, 4.0)),
            3.0,
            Color32::from_black_alpha(44),
        );
        painter.rect_filled(paper_rect, 2.0, color32(self.document.background));

        let art_painter = painter.with_clip_rect(paper_rect);
        if self.show_grid {
            self.draw_grid(&art_painter, canvas_rect, paper_rect);
        }

        if let Some(geometry) = &self.geometry_cache {
            if let Some(selected) = self.selected {
                if let Some(layer) = self.document.layer(selected) {
                    if let Some(paths) = geometry.layers.get(&selected) {
                        let halo_width = layer.stroke_width + 3.2 / self.zoom.max(0.2);
                        for path in paths {
                            draw_evaluated_path(
                                &art_painter,
                                canvas_rect,
                                self.zoom,
                                self.pan,
                                path,
                                halo_width,
                                with_alpha(CYAN, 48),
                            );
                        }
                    }
                }
            }

            for layer in &self.document.layers {
                let visible_as_ghost =
                    !layer.visible && (self.show_construction || self.node_is_selected(layer.id));
                if !layer.visible && !visible_as_ghost {
                    continue;
                }
                let Some(paths) = geometry.layers.get(&layer.id) else {
                    continue;
                };
                let mut color = color32(layer.color);
                if visible_as_ghost {
                    color = with_alpha(color, 58);
                }
                for path in paths {
                    draw_evaluated_path(
                        &art_painter,
                        canvas_rect,
                        self.zoom,
                        self.pan,
                        path,
                        layer.stroke_width,
                        color,
                    );
                }
            }
        }

        painter.rect_stroke(
            paper_rect,
            2.0,
            Stroke::new(1.0_f32, Color32::from_rgb(64, 72, 84)),
            egui::StrokeKind::Inside,
        );

        self.draw_rulers(&painter, outer_rect, canvas_rect);

        let zoom_text = format!(
            "{:.0}%  ·  drag/scroll pan  ·  pinch zoom",
            self.zoom * 100.0
        );
        let font = theme::medium_font(10.0);
        let galley = painter.layout_no_wrap(zoom_text, font, TEXT_MUTED);
        let text_size = galley.size();
        let pill_size = text_size + egui::vec2(17.0, 9.0);
        let pill_rect = Rect::from_min_size(
            Pos2::new(
                outer_rect.right() - pill_size.x - 10.0,
                outer_rect.bottom() - pill_size.y - 8.0,
            ),
            pill_size,
        );
        painter.rect_filled(pill_rect, 5.0, Color32::from_black_alpha(146));
        painter.rect_stroke(
            pill_rect,
            5.0,
            Stroke::new(1.0_f32, BORDER_SOFT),
            egui::StrokeKind::Inside,
        );
        painter.galley(pill_rect.min + egui::vec2(8.0, 4.0), galley, TEXT_MUTED);
    }

    fn handle_canvas_input(&mut self, response: &egui::Response, rect: Rect) {
        let hover_pos = response.ctx.input(|input| input.pointer.hover_pos());
        self.cursor_world = if response.hovered() {
            hover_pos.map(|position| self.screen_to_world(rect, position))
        } else {
            None
        };

        if response.dragged() {
            self.pan_artwork_by(response.drag_delta());
        }

        if response.hovered() {
            let (zoom_delta, scroll_delta, zoom_position) = response.ctx.input(|input| {
                let zoom_position = input.pointer.hover_pos().or_else(|| {
                    input
                        .multi_touch()
                        .map(|touch| touch.center_pos)
                        .filter(|position| response.rect.contains(*position))
                });
                (input.zoom_delta(), input.smooth_scroll_delta, zoom_position)
            });
            if zoom_delta != 1.0 {
                if let Some(position) = zoom_position {
                    self.zoom_artwork_at(rect, position, zoom_delta);
                }
            }
            if scroll_delta != Vec2::ZERO {
                self.pan_artwork_by(scroll_delta);
                if let Some(position) = zoom_position {
                    self.cursor_world = Some(self.screen_to_world(rect, position));
                }
            }
        }

        if response.clicked() {
            if let Some(position) = response.interact_pointer_pos() {
                if let Some(id) = self.pick_layer(position, rect) {
                    self.select_single_node(id);
                } else {
                    self.clear_node_selection();
                }
            }
        }
    }

    fn draw_grid(&self, painter: &egui::Painter, rect: Rect, paper_rect: Rect) {
        let minor = Color32::from_rgba_unmultiplied(80, 96, 120, 17);
        let major = Color32::from_rgba_unmultiplied(80, 96, 120, 35);
        let step = 20.0f32;
        if step * self.zoom < 4.0 {
            return;
        }
        let half_w = self.document.width * 0.5;
        let half_h = self.document.height * 0.5;
        let mut x = (step * (-half_w / step).floor()).max(-5000.0);
        while x <= half_w {
            let a = self.world_to_screen(rect, P2::new(x, -half_h));
            let b = self.world_to_screen(rect, P2::new(x, half_h));
            let color = if x.abs() < 0.01 || (x / 100.0).fract().abs() < 0.01 {
                major
            } else {
                minor
            };
            painter.line_segment([a, b], Stroke::new(0.7_f32, color));
            x += step;
        }
        let mut y = (step * (-half_h / step).floor()).max(-5000.0);
        while y <= half_h {
            let a = self.world_to_screen(rect, P2::new(-half_w, y));
            let b = self.world_to_screen(rect, P2::new(half_w, y));
            let color = if y.abs() < 0.01 || (y / 100.0).fract().abs() < 0.01 {
                major
            } else {
                minor
            };
            painter.line_segment([a, b], Stroke::new(0.7_f32, color));
            y += step;
        }
        let center = self.world_to_screen(rect, P2::zero());
        if paper_rect.contains(center) {
            let cross_stroke = Stroke::new(1.0_f32, Color32::from_rgb(120, 126, 136));
            painter.line_segment(
                [
                    center + egui::vec2(-4.0, 0.0),
                    center + egui::vec2(4.0, 0.0),
                ],
                cross_stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(0.0, -4.0),
                    center + egui::vec2(0.0, 4.0),
                ],
                cross_stroke,
            );
        }
    }

    fn draw_rulers(&self, painter: &egui::Painter, outer_rect: Rect, canvas_rect: Rect) {
        const RULER_SIZE: f32 = 24.0;
        if outer_rect.width() < RULER_SIZE * 3.0 || outer_rect.height() < RULER_SIZE * 3.0 {
            return;
        }

        let ruler_bg = Color32::from_rgb(11, 15, 20);
        let top_rect = Rect::from_min_max(
            outer_rect.left_top(),
            Pos2::new(outer_rect.right(), outer_rect.top() + RULER_SIZE),
        );
        let left_rect = Rect::from_min_max(
            outer_rect.left_top(),
            Pos2::new(outer_rect.left() + RULER_SIZE, outer_rect.bottom()),
        );
        painter.rect_filled(top_rect, 0.0, ruler_bg);
        painter.rect_filled(left_rect, 0.0, ruler_bg);
        painter.line_segment(
            [
                Pos2::new(canvas_rect.left(), outer_rect.top()),
                Pos2::new(canvas_rect.left(), outer_rect.bottom()),
            ],
            Stroke::new(1.0_f32, BORDER_SOFT),
        );
        painter.line_segment(
            [
                Pos2::new(outer_rect.left(), canvas_rect.top()),
                Pos2::new(outer_rect.right(), canvas_rect.top()),
            ],
            Stroke::new(1.0_f32, BORDER_SOFT),
        );

        let minor_step = nice_step((15.0 / self.zoom).max(0.01));
        let tick_minor = Stroke::new(0.7_f32, Color32::from_rgb(52, 62, 76));
        let tick_major = Stroke::new(0.9_f32, Color32::from_rgb(91, 103, 121));
        let font = theme::medium_font(8.5);

        let left_world = self.screen_to_world(canvas_rect, canvas_rect.left_top()).x;
        let right_world = self.screen_to_world(canvas_rect, canvas_rect.right_top()).x;
        let start_index = (left_world.min(right_world) / minor_step).floor() as i32;
        let end_index = (left_world.max(right_world) / minor_step).ceil() as i32;
        for index in start_index..=end_index {
            let value = index as f32 * minor_step;
            let x = self.world_to_screen(canvas_rect, P2::new(value, 0.0)).x;
            if x < canvas_rect.left() - 1.0 || x > canvas_rect.right() + 1.0 {
                continue;
            }
            let major = index.rem_euclid(5) == 0;
            let tick = if major { 9.0 } else { 5.0 };
            painter.line_segment(
                [
                    Pos2::new(x, canvas_rect.top() - tick),
                    Pos2::new(x, canvas_rect.top()),
                ],
                if major { tick_major } else { tick_minor },
            );
            if major {
                painter.text(
                    Pos2::new(x + 3.0, outer_rect.top() + 3.0),
                    Align2::LEFT_TOP,
                    format_ruler_value(value),
                    font.clone(),
                    TEXT_FAINT,
                );
            }
        }

        let bottom_world = self
            .screen_to_world(canvas_rect, canvas_rect.left_bottom())
            .y;
        let top_world = self.screen_to_world(canvas_rect, canvas_rect.left_top()).y;
        let start_index = (bottom_world.min(top_world) / minor_step).floor() as i32;
        let end_index = (bottom_world.max(top_world) / minor_step).ceil() as i32;
        for index in start_index..=end_index {
            let value = index as f32 * minor_step;
            let y = self.world_to_screen(canvas_rect, P2::new(0.0, value)).y;
            if y < canvas_rect.top() - 1.0 || y > canvas_rect.bottom() + 1.0 {
                continue;
            }
            let major = index.rem_euclid(5) == 0;
            let tick = if major { 9.0 } else { 5.0 };
            painter.line_segment(
                [
                    Pos2::new(canvas_rect.left() - tick, y),
                    Pos2::new(canvas_rect.left(), y),
                ],
                if major { tick_major } else { tick_minor },
            );
            if major {
                painter.text(
                    Pos2::new(canvas_rect.left() - 4.0, y),
                    Align2::RIGHT_CENTER,
                    format_ruler_value(value),
                    font.clone(),
                    TEXT_FAINT,
                );
            }
        }

        let corner = Rect::from_min_size(outer_rect.left_top(), egui::vec2(RULER_SIZE, RULER_SIZE));
        painter.rect_filled(corner, 0.0, ruler_bg);
        painter.text(
            corner.center(),
            Align2::CENTER_CENTER,
            "pt",
            theme::medium_font(8.5),
            TEXT_FAINT,
        );
    }

    fn pan_artwork_by(&mut self, delta: Vec2) {
        if delta != Vec2::ZERO {
            self.pan += delta;
            self.needs_fit = false;
        }
    }

    fn zoom_artwork_at(&mut self, rect: Rect, position: Pos2, zoom_delta: f32) {
        if zoom_delta <= 0.0 || zoom_delta == 1.0 {
            return;
        }
        let before = self.screen_to_world(rect, position);
        self.zoom = (self.zoom * zoom_delta).clamp(0.08, 30.0);
        self.pan =
            position - rect.center() - egui::vec2(before.x * self.zoom, -before.y * self.zoom);
        self.needs_fit = false;
        self.cursor_world = Some(self.screen_to_world(rect, position));
    }

    fn world_to_screen(&self, rect: Rect, point: P2) -> Pos2 {
        let center = rect.center() + self.pan;
        Pos2::new(
            center.x + point.x * self.zoom,
            center.y - point.y * self.zoom,
        )
    }

    fn screen_to_world(&self, rect: Rect, position: Pos2) -> P2 {
        let center = rect.center() + self.pan;
        P2::new(
            (position.x - center.x) / self.zoom,
            (center.y - position.y) / self.zoom,
        )
    }

    fn pick_layer(&self, position: Pos2, rect: Rect) -> Option<LayerId> {
        let geometry = self.geometry_cache.as_ref()?;
        let mut best: Option<(LayerId, f32)> = None;
        for layer in self.document.layers.iter().rev() {
            if !layer.visible && !self.show_construction {
                continue;
            }
            let Some(paths) = geometry.layers.get(&layer.id) else {
                continue;
            };
            for path in paths {
                let mut screen_points: Vec<Pos2> = path
                    .points
                    .iter()
                    .map(|point| self.world_to_screen(rect, *point))
                    .collect();
                if path.closed && !screen_points.is_empty() {
                    let first = screen_points[0];
                    screen_points.push(first);
                }
                for segment in screen_points.windows(2) {
                    let distance = distance_to_segment(position, segment[0], segment[1]);
                    let pick_width = 5.5 + layer.stroke_width * self.zoom * 0.5;
                    if distance < pick_width
                        && best
                            .map(|(_, best_distance)| distance < best_distance)
                            .unwrap_or(true)
                    {
                        best = Some((layer.id, distance));
                    }
                }
            }
        }
        best.map(|(id, _)| id)
    }

    fn template_confirmation(&mut self, ctx: &egui::Context) {
        let Some(template) = self.pending_template else {
            return;
        };
        let mut open = true;
        let mut replace = false;
        let mut cancel = false;
        egui::Window::new("Start from this pattern?")
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Replace the current artwork with “{}”?",
                    template.label()
                ));
                ui.label(
                    RichText::new("You can undo this after the change.")
                        .small()
                        .color(Color32::GRAY),
                );
                ui.horizontal(|ui| {
                    if ui.button("Replace artwork").clicked() {
                        replace = true;
                    }
                    if ui.button("Keep current artwork").clicked() {
                        cancel = true;
                    }
                });
            });
        if replace {
            self.document = Document::template(template);
            self.clear_node_selection();
            self.graph_drag = None;
            self.graph_marquee = None;
            self.pending_wire = None;
            self.project_path = None;
            self.geometry_dirty = true;
            self.needs_fit = true;
            self.graph_needs_fit = true;
            self.status = format!("Started a new {}.", template.label().to_lowercase());
            self.pending_template = None;
        } else if cancel || !open {
            self.pending_template = None;
        }
    }

    fn add_guide(&mut self) {
        let mut layer = Layer::new(0, "New guide", Source::Guide(Guide::default()));
        layer.color = [95, 105, 118, 255];
        layer.stroke_width = 0.5;
        let id = self.document.add_layer(layer);
        self.select_single_node(id);
        self.center_graph_on_node(id);
        self.geometry_dirty = true;
    }

    fn add_motion(&mut self) {
        let parent = self
            .selected
            .or_else(|| self.document.layers.first().map(|layer| layer.id));
        let Some(parent) = parent else {
            self.add_guide();
            return;
        };
        let motion = Motion::new(MotionKind::Sine, parent);
        let mut layer = Layer::new(0, "New movement", Source::Motion(motion));
        layer.color = [38, 76, 142, 255];
        let id = self.document.add_layer(layer);
        self.select_single_node(id);
        self.center_graph_on_node(id);
        self.geometry_dirty = true;
    }

    fn add_fill(&mut self) {
        let ids: Vec<LayerId> = self.document.layers.iter().map(|layer| layer.id).collect();
        if ids.len() < 2 {
            self.status = "A fill needs two existing paths first.".to_string();
            return;
        }
        let first = self
            .selected
            .filter(|id| ids.contains(id))
            .unwrap_or(ids[ids.len() - 2]);
        let second = ids
            .iter()
            .copied()
            .find(|id| *id != first)
            .unwrap_or(ids[0]);
        let mut layer = Layer::new(
            0,
            "New fill",
            Source::Fill(Fill::new(FillKind::Sine, first, second)),
        );
        layer.color = [221, 111, 66, 255];
        layer.stroke_width = 0.3;
        let id = self.document.add_layer(layer);
        self.select_single_node(id);
        self.center_graph_on_node(id);
        self.geometry_dirty = true;
    }

    fn save_project(&mut self, save_as: bool) {
        let path = if !save_as {
            self.project_path.clone()
        } else {
            None
        };
        let path = path.or_else(|| {
            rfd::FileDialog::new()
                .add_filter("Orngraver project", &[PROJECT_EXTENSION])
                .set_file_name("untitled.orngraver")
                .save_file()
        });
        let Some(path) = path.map(|path| ensure_extension(path, PROJECT_EXTENSION)) else {
            return;
        };
        match serde_json::to_string_pretty(&self.document) {
            Ok(json) => match fs::write(&path, json) {
                Ok(()) => {
                    self.project_path = Some(path.clone());
                    self.status = format!("Saved project to {}.", path.display());
                }
                Err(error) => self.status = format!("Could not save: {}", error),
            },
            Err(error) => self.status = format!("Could not prepare project: {}", error),
        }
    }

    fn open_project(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Orngraver project", &[PROJECT_EXTENSION])
            .pick_file()
        else {
            return;
        };
        match fs::read_to_string(&path)
            .map_err(|error| error.to_string())
            .and_then(|text| {
                serde_json::from_str::<Document>(&text).map_err(|error| error.to_string())
            }) {
            Ok(mut document) => {
                document.ensure_node_positions();
                self.document = document;
                self.project_path = Some(path.clone());
                self.clear_node_selection();
                self.graph_drag = None;
                self.graph_marquee = None;
                self.pending_wire = None;
                self.geometry_dirty = true;
                self.needs_fit = true;
                self.graph_needs_fit = true;
                self.status = format!("Opened {}.", path.display());
            }
            Err(error) => self.status = format!("Could not open project: {}", error),
        }
    }

    fn export_svg(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("SVG vector artwork", &["svg"])
            .set_file_name("guilloche.svg")
            .save_file()
            .map(|path| ensure_extension(path, "svg"))
        else {
            return;
        };
        self.ensure_geometry();
        let Some(geometry) = &self.geometry_cache else {
            return;
        };
        let svg = render_svg(&self.document, geometry);
        match fs::write(&path, svg) {
            Ok(()) => self.status = format!("Exported vector artwork to {}.", path.display()),
            Err(error) => self.status = format!("Could not export SVG: {}", error),
        }
    }

    fn export_png(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("PNG image", &["png"])
            .set_file_name("guilloche.png")
            .save_file()
            .map(|path| ensure_extension(path, "png"))
        else {
            return;
        };
        self.ensure_geometry();
        let Some(geometry) = &self.geometry_cache else {
            return;
        };
        self.status = "Rendering PNG…".to_string();
        let image = render_png(&self.document, geometry, 2.5);
        match image.save(&path) {
            Ok(()) => self.status = format!("Exported picture to {}.", path.display()),
            Err(error) => self.status = format!("Could not export PNG: {}", error),
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(state) = &mut self.screenshot else {
            return;
        };
        state.frames += 1;
        if state.frames == 120 && !state.requested {
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(Default::default()));
            state.requested = true;
        }

        let screenshot = ctx.input(|input| {
            input
                .events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
                .next_back()
        });

        let mut finished = false;
        if let Some(image) = screenshot {
            if let Some(parent) = state.path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            let result = image::save_buffer(
                &state.path,
                image.as_raw(),
                image.width() as u32,
                image.height() as u32,
                image::ColorType::Rgba8,
            );
            match result {
                Ok(()) => println!("saved screenshot to {}", state.path.display()),
                Err(error) => eprintln!("could not save screenshot: {}", error),
            }
            finished = true;
        } else if state.frames > 260 {
            eprintln!("timed out waiting for screenshot");
            finished = true;
        }

        if finished {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            ctx.request_repaint();
        }
    }
}

impl eframe::App for OrngraverApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.flush_pending_undo(false);
        let before = self.document.clone();
        self.handle_shortcuts(ctx);
        self.draw_interface(ctx);
        self.template_confirmation(ctx);
        if self.document != before && !self.suppress_edit_tracking {
            self.track_document_edit(before);
        }
        self.suppress_edit_tracking = false;
        self.flush_pending_undo(false);
        self.handle_screenshot(ctx);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum LayerActionIcon {
    MoveUp,
    MoveDown,
    Duplicate,
    Delete,
}

fn layer_action_button(ui: &mut egui::Ui, icon: LayerActionIcon, tooltip: &str) -> egui::Response {
    let response = ui
        .add(egui::Button::new("").min_size(egui::vec2(28.0, 24.0)))
        .on_hover_text(tooltip);
    paint_layer_action_icon(ui, &response, icon);
    response
}

fn paint_layer_action_icon(ui: &egui::Ui, response: &egui::Response, icon: LayerActionIcon) {
    let visuals = ui.style().interact(response);
    let color = if icon == LayerActionIcon::Delete {
        DANGER
    } else {
        visuals.fg_stroke.color
    };
    let background = visuals.bg_fill;
    let painter = ui.painter();
    let center = response.rect.center();
    let stroke = Stroke::new(1.5_f32, color);

    match icon {
        LayerActionIcon::MoveUp => {
            let top = center + egui::vec2(0.0, -5.8);
            painter.line_segment([center + egui::vec2(0.0, 5.8), top], stroke);
            painter.line_segment([top, center + egui::vec2(-4.2, -1.5)], stroke);
            painter.line_segment([top, center + egui::vec2(4.2, -1.5)], stroke);
        }
        LayerActionIcon::MoveDown => {
            let bottom = center + egui::vec2(0.0, 5.8);
            painter.line_segment([center + egui::vec2(0.0, -5.8), bottom], stroke);
            painter.line_segment([bottom, center + egui::vec2(-4.2, 1.5)], stroke);
            painter.line_segment([bottom, center + egui::vec2(4.2, 1.5)], stroke);
        }
        LayerActionIcon::Duplicate => {
            let rear =
                Rect::from_center_size(center + egui::vec2(2.0, -2.0), egui::vec2(11.0, 10.0));
            let front =
                Rect::from_center_size(center + egui::vec2(-2.0, 2.0), egui::vec2(11.0, 10.0));
            painter.rect_stroke(rear, 2.0, stroke, egui::StrokeKind::Inside);
            painter.rect_filled(front, 2.0, background);
            painter.rect_stroke(front, 2.0, stroke, egui::StrokeKind::Inside);
        }
        LayerActionIcon::Delete => {
            painter.line_segment(
                [
                    center + egui::vec2(-5.8, -4.8),
                    center + egui::vec2(5.8, -4.8),
                ],
                stroke,
            );
            painter.line_segment(
                [
                    center + egui::vec2(-2.0, -6.8),
                    center + egui::vec2(2.0, -6.8),
                ],
                stroke,
            );
            let bin = Rect::from_center_size(center + egui::vec2(0.0, 1.8), egui::vec2(10.8, 10.8));
            painter.rect_filled(bin, 1.5, background);
            painter.rect_stroke(bin, 1.5, stroke, egui::StrokeKind::Inside);
            for x in [-2.0, 2.0] {
                painter.line_segment(
                    [center + egui::vec2(x, -0.6), center + egui::vec2(x, 4.4)],
                    Stroke::new(1.1_f32, color),
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct SplitPaneRects {
    recipe: Rect,
    artwork: Rect,
    divider: Rect,
}

fn split_divider_size(total: f32) -> f32 {
    if total >= SPLIT_DIVIDER_SIZE + 2.0 {
        SPLIT_DIVIDER_SIZE
    } else {
        (total * 0.2).clamp(0.0, total)
    }
}

fn clamp_split_ratio(ratio: f32) -> f32 {
    ratio.clamp(MIN_SPLIT_RATIO, MAX_SPLIT_RATIO)
}

fn split_workspace_rects(rect: Rect, orientation: SplitOrientation, ratio: f32) -> SplitPaneRects {
    let ratio = clamp_split_ratio(ratio);
    match orientation {
        SplitOrientation::Vertical => {
            let divider = split_divider_size(rect.width());
            let usable = (rect.width() - divider).max(0.0);
            let recipe_width = (usable * ratio).round().clamp(0.0, usable);
            let recipe_right = rect.left() + recipe_width;
            let divider_right = recipe_right + divider;
            SplitPaneRects {
                recipe: Rect::from_min_max(rect.min, Pos2::new(recipe_right, rect.bottom())),
                divider: Rect::from_min_max(
                    Pos2::new(recipe_right, rect.top()),
                    Pos2::new(divider_right, rect.bottom()),
                ),
                artwork: Rect::from_min_max(Pos2::new(divider_right, rect.top()), rect.max),
            }
        }
        SplitOrientation::Horizontal => {
            let divider = split_divider_size(rect.height());
            let usable = (rect.height() - divider).max(0.0);
            let recipe_height = (usable * ratio).round().clamp(0.0, usable);
            let recipe_bottom = rect.top() + recipe_height;
            let divider_bottom = recipe_bottom + divider;
            SplitPaneRects {
                recipe: Rect::from_min_max(rect.min, Pos2::new(rect.right(), recipe_bottom)),
                divider: Rect::from_min_max(
                    Pos2::new(rect.left(), recipe_bottom),
                    Pos2::new(rect.right(), divider_bottom),
                ),
                artwork: Rect::from_min_max(Pos2::new(rect.left(), divider_bottom), rect.max),
            }
        }
    }
}

fn split_ratio_for_position(rect: Rect, orientation: SplitOrientation, position: Pos2) -> f32 {
    let (total, divider, along) = match orientation {
        SplitOrientation::Vertical => (
            rect.width(),
            split_divider_size(rect.width()),
            position.x - rect.left(),
        ),
        SplitOrientation::Horizontal => (
            rect.height(),
            split_divider_size(rect.height()),
            position.y - rect.top(),
        ),
    };
    let usable = (total - divider).max(1.0);
    clamp_split_ratio((along - divider * 0.5) / usable)
}

#[cfg(test)]
mod split_layout_tests {
    use super::*;

    #[test]
    fn vertical_split_is_contiguous_and_gives_both_panes_width() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(900.0, 600.0));
        let panes = split_workspace_rects(rect, SplitOrientation::Vertical, 0.5);

        assert_eq!(panes.recipe.left(), rect.left());
        assert_eq!(panes.recipe.right(), panes.divider.left());
        assert_eq!(panes.divider.right(), panes.artwork.left());
        assert_eq!(panes.artwork.right(), rect.right());
        assert!((panes.recipe.width() - 446.0).abs() <= 1.0);
        assert_eq!(panes.divider.width(), SPLIT_DIVIDER_SIZE);
        assert!(panes.artwork.width() > 440.0);
    }

    #[test]
    fn horizontal_split_is_contiguous_and_gives_both_panes_height() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(900.0, 600.0));
        let panes = split_workspace_rects(rect, SplitOrientation::Horizontal, 0.5);

        assert_eq!(panes.recipe.top(), rect.top());
        assert_eq!(panes.recipe.bottom(), panes.divider.top());
        assert_eq!(panes.divider.bottom(), panes.artwork.top());
        assert_eq!(panes.artwork.bottom(), rect.bottom());
        assert!((panes.recipe.height() - 296.0).abs() <= 1.0);
        assert_eq!(panes.divider.height(), SPLIT_DIVIDER_SIZE);
        assert!(panes.artwork.height() > 290.0);
    }

    #[test]
    fn split_ratio_is_clamped_so_neither_pane_vanishes() {
        let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 600.0));
        let smallest = split_workspace_rects(rect, SplitOrientation::Vertical, 0.0);
        let largest = split_workspace_rects(rect, SplitOrientation::Vertical, 1.0);

        assert!(smallest.recipe.width() > 200.0);
        assert!(smallest.artwork.width() > 650.0);
        assert!(largest.recipe.width() > 650.0);
        assert!(largest.artwork.width() > 200.0);
    }

    #[test]
    fn dragging_the_divider_tracks_the_pointer() {
        let rect = Rect::from_min_size(Pos2::new(10.0, 20.0), egui::vec2(900.0, 600.0));
        let vertical = split_workspace_rects(rect, SplitOrientation::Vertical, 0.5);
        let vertical_ratio = split_ratio_for_position(
            rect,
            SplitOrientation::Vertical,
            Pos2::new(vertical.divider.center().x, 100.0),
        );
        assert!((vertical_ratio - 0.5).abs() < 0.01);

        let horizontal = split_workspace_rects(rect, SplitOrientation::Horizontal, 0.5);
        let horizontal_ratio = split_ratio_for_position(
            rect,
            SplitOrientation::Horizontal,
            Pos2::new(100.0, horizontal.divider.center().y),
        );
        assert!((horizontal_ratio - 0.5).abs() < 0.01);
    }

    #[test]
    fn the_studio_opens_in_a_vertical_split_workspace() {
        let app = OrngraverApp::new(None);

        assert_eq!(app.workspace_view, WorkspaceView::Split);
        assert_eq!(app.split_orientation, SplitOrientation::Vertical);
        assert_eq!(app.workspace_focus, WorkspacePane::Recipe);
        assert_eq!(app.split_ratio, DEFAULT_SPLIT_RATIO);
    }
}

#[cfg(test)]
mod artwork_navigation_tests {
    use super::*;

    struct ArtworkInputHarness {
        app: OrngraverApp,
        ctx: egui::Context,
        screen_rect: Rect,
        outer_rect: Option<Rect>,
        time: f64,
    }

    impl ArtworkInputHarness {
        fn new() -> Self {
            let mut app = OrngraverApp::new(None);
            app.zoom = 2.0;
            app.pan = Vec2::ZERO;
            app.needs_fit = false;
            let ctx = egui::Context::default();
            crate::theme::configure_style(&ctx);
            let mut harness = Self {
                app,
                ctx,
                screen_rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)),
                outer_rect: None,
                time: 0.0,
            };
            harness.frame(Vec::new());
            harness
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(self.screen_rect),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut latest_outer_rect = None;
            let _ = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    latest_outer_rect = Some(ui.available_rect_before_wrap());
                    self.app.artwork_area(ui);
                });
            });
            self.outer_rect = latest_outer_rect;
        }

        fn canvas_rect(&self) -> Rect {
            let outer_rect = self.outer_rect.expect("artwork harness is initialized");
            Rect::from_min_max(
                Pos2::new(outer_rect.left() + 24.0, outer_rect.top() + 24.0),
                outer_rect.right_bottom() - egui::vec2(1.0, 1.0),
            )
        }

        fn scroll(&mut self, position: Pos2, delta: Vec2) {
            self.frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }

        fn pinch(&mut self, position: Pos2, factor: f32) {
            self.frame(vec![
                egui::Event::PointerMoved(position),
                egui::Event::Zoom(factor),
            ]);
        }
    }

    #[test]
    fn scrolling_pans_the_artwork_without_changing_zoom() {
        let mut harness = ArtworkInputHarness::new();
        let position = harness.screen_rect.center();
        let zoom_before = harness.app.zoom;

        harness.scroll(position, egui::vec2(4.0, 3.0));

        assert_eq!(harness.app.zoom, zoom_before);
        assert!((harness.app.pan.x - 4.0).abs() < 0.01);
        assert!((harness.app.pan.y - 3.0).abs() < 0.01);
    }

    #[test]
    fn pinch_zooms_the_artwork_around_the_pointer() {
        let mut harness = ArtworkInputHarness::new();
        let canvas_rect = harness.canvas_rect();
        let position = canvas_rect.center() + egui::vec2(80.0, 40.0);
        let before = harness.app.screen_to_world(canvas_rect, position);

        harness.pinch(position, 1.25);

        assert!((harness.app.zoom - 2.5).abs() < 0.001);
        let after = harness.app.screen_to_world(canvas_rect, position);
        assert!((after.x - before.x).abs() < 0.01);
        assert!((after.y - before.y).abs() < 0.01);
    }
}

#[cfg(test)]
mod app_icon_tests {
    use super::*;

    #[test]
    fn embedded_app_icon_is_a_square_rgba_image() {
        let icon = app_icon();

        assert_eq!(icon.width, 512);
        assert_eq!(icon.height, 512);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
        let (pixels, remainder) = icon.rgba.as_chunks::<4>();
        assert!(remainder.is_empty());
        assert!(pixels.iter().any(|pixel| pixel[3] == 0));
        assert!(pixels.iter().any(|pixel| pixel[3] == 255));
    }
}

fn geometry_same(first: &Document, second: &Document) -> bool {
    first.width == second.width
        && first.height == second.height
        && first.background == second.background
        && first.layers == second.layers
}

fn ensure_extension(path: PathBuf, extension: &str) -> PathBuf {
    if path.extension().is_some() {
        path
    } else {
        path.with_extension(extension)
    }
}

fn fill_available_width(ui: &mut egui::Ui) {
    let width = ui.available_width();
    ui.set_width(width);
}

fn method_card(ui: &mut egui::Ui, number: &str, title: &str, body: &str) {
    card_frame(PANEL_ALT)
        .outer_margin(egui::Margin::symmetric(0, 3))
        .show(ui, |ui| {
            fill_available_width(ui);
            ui.horizontal_top(|ui| {
                egui::Frame::new()
                    .fill(ACCENT_SOFT)
                    .corner_radius(egui::CornerRadius::same(4))
                    .inner_margin(egui::Margin::symmetric(5, 3))
                    .show(ui, |ui| {
                        ui.label(semibold_text(number, 9.0, ACCENT));
                    });
                ui.add_space(3.0);
                ui.vertical(|ui| {
                    ui.label(medium_text(title, 12.0, TEXT));
                    ui.label(faint_text(body));
                });
            });
        });
}

fn guide_editor(ui: &mut egui::Ui, guide: &mut Guide) {
    ui.label(medium_text("Guide path", 12.0, TEXT));
    combo_row(ui, "Shape", guide.shape.label(), |ui| {
        for shape in GuideShape::ALL {
            ui.selectable_value(&mut guide.shape, shape, shape.label());
        }
    });

    match guide.shape {
        GuideShape::Ellipse => {
            slider(ui, "Width", &mut guide.width, 2.0..=500.0, " pt");
            slider(ui, "Height", &mut guide.height, 2.0..=500.0, " pt");
            slider(ui, "Rotation", &mut guide.angle, -180.0..=180.0, "°");
            slider(ui, "Arc start", &mut guide.arc_start, -360.0..=360.0, "°");
            slider(
                ui,
                "Arc length",
                &mut guide.arc_length,
                -1080.0..=1080.0,
                "°",
            );
        }
        GuideShape::Line => {
            slider(ui, "Length", &mut guide.length, 2.0..=1000.0, " pt");
            slider(ui, "Angle", &mut guide.angle, -180.0..=180.0, "°");
        }
        GuideShape::Rectangle => {
            slider(ui, "Width", &mut guide.width, 2.0..=700.0, " pt");
            slider(ui, "Height", &mut guide.height, 2.0..=700.0, " pt");
            slider(ui, "Rotation", &mut guide.angle, -180.0..=180.0, "°");
            slider(ui, "Path start", &mut guide.arc_start, -360.0..=360.0, "°");
            slider(
                ui,
                "Path length",
                &mut guide.arc_length,
                -360.0..=360.0,
                "°",
            );
        }
        GuideShape::Spiral => {
            slider(ui, "Turns", &mut guide.rotations, 0.25..=16.0, "");
            slider(
                ui,
                "Start radius",
                &mut guide.radius_start,
                0.0..=300.0,
                " pt",
            );
            slider(ui, "End radius", &mut guide.radius_end, 0.0..=500.0, " pt");
            slider(ui, "Rotation", &mut guide.angle, -180.0..=180.0, "°");
        }
    }
    drag(
        ui,
        "Center X",
        &mut guide.center_x,
        0.5,
        -500.0..=500.0,
        " pt",
    );
    drag(
        ui,
        "Center Y",
        &mut guide.center_y,
        0.5,
        -500.0..=500.0,
        " pt",
    );
    ui.checkbox(&mut guide.reverse, "Travel in the opposite direction");
    ui.separator();
    repeat_editor(ui, &mut guide.repeat, RepeatSteps::guide());
}

fn motion_editor(ui: &mut egui::Ui, motion: &mut Motion, options: &[(LayerId, String)]) {
    ui.label(medium_text("Movement", 12.0, TEXT));
    parent_combo(ui, "Follows", &mut motion.parent, options);
    parent_combo(ui, "Steering path", &mut motion.direction, options);
    ui.label(faint_text(
        "Steering can use a smoother path for rotation while the movement still follows its parent.",
    ));
    combo_row(ui, "Movement", motion.kind.label(), |ui| {
        for kind in MotionKind::ALL {
            ui.selectable_value(&mut motion.kind, kind, kind.label());
        }
    });

    if motion.kind.uses_frequency() {
        slider(ui, "Wave count", &mut motion.frequency, 0.0..=140.0, "");
        slider(ui, "Phase", &mut motion.phase, -180.0..=180.0, "°");
    }
    if motion.kind.uses_amplitude() {
        slider(ui, "Height", &mut motion.amplitude, -40.0..=40.0, " pt");
    }
    if motion.kind.uses_side_size() {
        slider(ui, "Coil width", &mut motion.side_size, -30.0..=30.0, " pt");
    }
    drag(
        ui,
        "Across offset",
        &mut motion.base_offset,
        0.1,
        -120.0..=120.0,
        " pt",
    );
    drag(
        ui,
        "Along offset",
        &mut motion.directional_offset,
        0.1,
        -80.0..=80.0,
        " pt",
    );
    slider(
        ui,
        "Direction angle",
        &mut motion.directional_angle,
        -180.0..=180.0,
        "°",
    );

    if motion.kind.uses_rhythm_effects() {
        fx_editor(
            ui,
            &mut motion.freq_mod_periods,
            &mut motion.freq_mod_phase,
            &mut motion.freq_mod_amount,
            &mut motion.symmetry_frequency,
            &mut motion.symmetry_phase,
        );
    }
    ui.separator();
    repeat_editor(ui, &mut motion.repeat, RepeatSteps::motion(motion.kind));
}

fn fill_editor(ui: &mut egui::Ui, fill: &mut Fill, options: &[(LayerId, String)]) {
    ui.label(medium_text("Fill between two paths", 12.0, TEXT));
    parent_combo(ui, "First edge", &mut fill.first, options);
    parent_combo(ui, "Second edge", &mut fill.second, options);
    combo_row(ui, "Fill style", fill.kind.label(), |ui| {
        for kind in FillKind::ALL {
            ui.selectable_value(&mut fill.kind, kind, kind.label());
        }
    });

    if fill.kind.uses_frequency() {
        slider(ui, "Weave count", &mut fill.frequency, 0.0..=160.0, "");
        slider(ui, "Phase", &mut fill.phase, -180.0..=180.0, "°");
    } else {
        slider(ui, "Blend position", &mut fill.ratio, 0.0..=100.0, "%");
    }
    if fill.kind.uses_side_size() {
        slider(ui, "Coil width", &mut fill.side_size, -20.0..=20.0, " pt");
    }
    slider(
        ui,
        "Clear first edge",
        &mut fill.first_clearance,
        0.0..=45.0,
        "%",
    );
    slider(
        ui,
        "Clear second edge",
        &mut fill.second_clearance,
        0.0..=45.0,
        "%",
    );

    if fill.kind.uses_rhythm_effects() {
        fx_editor(
            ui,
            &mut fill.freq_mod_periods,
            &mut fill.freq_mod_phase,
            &mut fill.freq_mod_amount,
            &mut fill.symmetry_frequency,
            &mut fill.symmetry_phase,
        );
    }
    ui.separator();
    repeat_editor(ui, &mut fill.repeat, RepeatSteps::fill(fill.kind));
}

fn fx_editor(
    ui: &mut egui::Ui,
    periods: &mut f32,
    phase: &mut f32,
    amount: &mut f32,
    frequency: &mut f32,
    symmetry_phase: &mut f32,
) {
    egui::CollapsingHeader::new(medium_text("Rhythm effects", 11.5, TEXT_MUTED))
        .default_open(false)
        .show(ui, |ui| {
            ui.label(faint_text(
                "Frequency modulation makes some regions tighter and others looser.",
            ));
            slider(ui, "Modulation areas", periods, 0.0..=12.0, "");
            slider(ui, "Modulation phase", phase, -180.0..=180.0, "°");
            slider(ui, "Modulation amount", amount, 0.0..=40.0, "");
            ui.separator();
            ui.label(faint_text(
                "Symmetry mirrors alternating forward and reversed wave-time segments.",
            ));
            slider(ui, "Mirror frequency", frequency, 0.0..=12.0, "");
            slider(ui, "Mirror phase", symmetry_phase, -180.0..=180.0, "°");
        });
}

#[derive(Clone, Copy)]
struct RepeatSteps {
    wave_count_phase: bool,
    height: bool,
    width: bool,
    offset: bool,
    along_offset: bool,
    direction_angle: bool,
    clearance: bool,
    rhythm: bool,
    blend: bool,
}

impl RepeatSteps {
    fn guide() -> Self {
        Self {
            wave_count_phase: false,
            height: false,
            width: false,
            offset: false,
            along_offset: false,
            direction_angle: false,
            clearance: false,
            rhythm: false,
            blend: false,
        }
    }

    fn motion(kind: MotionKind) -> Self {
        Self {
            wave_count_phase: kind.uses_frequency(),
            height: kind.uses_amplitude(),
            width: kind.uses_side_size(),
            offset: true,
            along_offset: true,
            direction_angle: !matches!(kind, MotionKind::Polygon | MotionKind::Offset),
            clearance: false,
            rhythm: kind.uses_rhythm_effects(),
            blend: false,
        }
    }

    fn fill(kind: FillKind) -> Self {
        Self {
            wave_count_phase: kind.uses_frequency(),
            height: false,
            width: kind.uses_side_size(),
            offset: false,
            along_offset: false,
            direction_angle: false,
            clearance: true,
            rhythm: kind.uses_rhythm_effects(),
            blend: kind == FillKind::Blend,
        }
    }
}

#[cfg(test)]
mod repeat_step_tests {
    use super::*;

    #[test]
    fn motion_repeat_steps_follow_the_kind_rules() {
        let offset = RepeatSteps::motion(MotionKind::Offset);
        assert!(!offset.wave_count_phase && !offset.height && !offset.width);
        assert!(offset.offset && offset.along_offset && !offset.direction_angle);

        let polygon = RepeatSteps::motion(MotionKind::Polygon);
        assert!(polygon.wave_count_phase && !polygon.height && !polygon.width);
        assert!(polygon.offset && polygon.along_offset && !polygon.direction_angle);

        let cycloid = RepeatSteps::motion(MotionKind::Cycloid);
        assert!(cycloid.wave_count_phase && cycloid.height && cycloid.width);
        assert!(cycloid.offset && cycloid.along_offset && cycloid.direction_angle);
        assert!(cycloid.rhythm);
        assert!(!offset.rhythm && !polygon.rhythm);
    }

    #[test]
    fn fill_repeat_steps_follow_the_kind_rules() {
        let sine = RepeatSteps::fill(FillKind::Sine);
        assert!(sine.wave_count_phase && !sine.width && sine.clearance && !sine.blend);

        let cycloid = RepeatSteps::fill(FillKind::Cycloid);
        assert!(cycloid.wave_count_phase && cycloid.width && cycloid.clearance && !cycloid.blend);

        let blend = RepeatSteps::fill(FillKind::Blend);
        assert!(!blend.wave_count_phase && !blend.width && blend.clearance && blend.blend);
        assert!(sine.rhythm && cycloid.rhythm && !blend.rhythm);
    }
}

fn repeat_editor(ui: &mut egui::Ui, repeat: &mut Repeat, steps: RepeatSteps) {
    egui::CollapsingHeader::new(medium_text("Repeat copies", 11.5, TEXT_MUTED))
        .default_open(repeat.count > 1)
        .show(ui, |ui| {
            ui.label(faint_text("Each copy changes by the step values below."));
            integer_row(ui, "Copies", &mut repeat.count, 1..=160);
            if repeat.count > 1 {
                drag(
                    ui,
                    "Shift X / copy",
                    &mut repeat.dx,
                    0.1,
                    -80.0..=80.0,
                    " pt",
                );
                drag(
                    ui,
                    "Shift Y / copy",
                    &mut repeat.dy,
                    0.1,
                    -80.0..=80.0,
                    " pt",
                );
                slider(
                    ui,
                    "Rotate / copy",
                    &mut repeat.rotate_step,
                    -30.0..=30.0,
                    "°",
                );
                slider(ui, "Scale / copy", &mut repeat.scale_step, -8.0..=8.0, "%");

                let wave_count_phase = steps.wave_count_phase;
                let height = steps.height;
                let width = steps.width;
                let offset = steps.offset;
                let along_offset = steps.along_offset;
                let direction_angle = steps.direction_angle;
                let clearance = steps.clearance;
                let rhythm = steps.rhythm;
                let blend = steps.blend;
                if wave_count_phase {
                    drag(
                        ui,
                        "Count step",
                        &mut repeat.frequency_step,
                        0.1,
                        -20.0..=20.0,
                        "",
                    );
                    drag(
                        ui,
                        "Phase step",
                        &mut repeat.phase_step,
                        0.5,
                        -180.0..=180.0,
                        "°",
                    );
                }
                if height {
                    drag(
                        ui,
                        "Height step",
                        &mut repeat.amplitude_step,
                        0.1,
                        -20.0..=20.0,
                        " pt",
                    );
                }
                if width {
                    drag(
                        ui,
                        "Width step",
                        &mut repeat.side_step,
                        0.1,
                        -20.0..=20.0,
                        " pt",
                    );
                }
                if offset {
                    drag(
                        ui,
                        "Across step",
                        &mut repeat.offset_step,
                        0.1,
                        -40.0..=40.0,
                        " pt",
                    );
                }
                if along_offset {
                    drag(
                        ui,
                        "Along step",
                        &mut repeat.directional_offset_step,
                        0.1,
                        -40.0..=40.0,
                        " pt",
                    );
                }
                if direction_angle {
                    drag(
                        ui,
                        "Direction step",
                        &mut repeat.direction_angle_step,
                        0.5,
                        -180.0..=180.0,
                        "°",
                    );
                }
                if clearance {
                    drag(
                        ui,
                        "First edge step",
                        &mut repeat.first_clearance_step,
                        0.5,
                        -100.0..=100.0,
                        "%",
                    );
                    drag(
                        ui,
                        "Second edge step",
                        &mut repeat.second_clearance_step,
                        0.5,
                        -100.0..=100.0,
                        "%",
                    );
                }
                if rhythm {
                    drag(
                        ui,
                        "Mod areas step",
                        &mut repeat.freq_mod_periods_step,
                        0.1,
                        -12.0..=12.0,
                        "",
                    );
                    drag(
                        ui,
                        "Mod phase step",
                        &mut repeat.freq_mod_phase_step,
                        0.5,
                        -180.0..=180.0,
                        "°",
                    );
                    drag(
                        ui,
                        "Mod amount step",
                        &mut repeat.freq_mod_amount_step,
                        0.1,
                        -20.0..=20.0,
                        "",
                    );
                    drag(
                        ui,
                        "Mirror frequency step",
                        &mut repeat.symmetry_frequency_step,
                        0.1,
                        -12.0..=12.0,
                        "",
                    );
                    drag(
                        ui,
                        "Mirror phase step",
                        &mut repeat.symmetry_phase_step,
                        0.5,
                        -180.0..=180.0,
                        "°",
                    );
                }
                if blend {
                    drag(
                        ui,
                        "Blend step",
                        &mut repeat.ratio_step,
                        0.5,
                        -100.0..=100.0,
                        "%",
                    );
                }
                if wave_count_phase || blend {
                    ui.horizontal(|ui| {
                        if wave_count_phase && ui.button("Spread phase evenly").clicked() {
                            repeat.phase_step = 360.0 / repeat.count.max(1) as f32;
                        }
                        if blend && ui.button("Spread blend evenly").clicked() {
                            repeat.ratio_step = if repeat.count > 1 {
                                100.0 / (repeat.count - 1) as f32
                            } else {
                                0.0
                            };
                        }
                    });
                    if ui.button("Clear wave steps").clicked() {
                        repeat.clear_motion_steps();
                    }
                }
                if ui.button("Clear shifts").clicked() {
                    repeat.clear_geometry_steps();
                }
            }
        });
}

fn parent_combo(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut Option<LayerId>,
    options: &[(LayerId, String)],
) {
    let selected = value
        .and_then(|id| {
            options
                .iter()
                .find(|(option_id, _)| *option_id == id)
                .map(|(_, name)| name.clone())
        })
        .unwrap_or_else(|| "None".to_string());
    combo_row(ui, label, selected, |ui| {
        ui.selectable_value(value, None, "None");
        for (id, name) in options {
            ui.selectable_value(value, Some(*id), name);
        }
    });
}

fn combo_row(
    ui: &mut egui::Ui,
    label: &str,
    selected: impl Into<String>,
    contents: impl FnOnce(&mut egui::Ui),
) {
    let total_width = ui.available_width();
    let label_width = 88.0;
    ui.horizontal(|ui| {
        ui.add_sized([label_width, 20.0], egui::Label::new(muted_text(label)));
        egui::ComboBox::from_id_salt(label)
            .width((total_width - label_width - 10.0).max(110.0))
            .selected_text(medium_text(selected.into(), 11.5, TEXT))
            .show_ui(ui, contents);
    });
}

fn control_label(ui: &mut egui::Ui, width: f32, label: &str) {
    let (label_rect, _) = ui.allocate_exact_size(egui::vec2(width, 22.0), Sense::hover());
    let mut label_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(label_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    label_ui.add(egui::Label::new(muted_text(label)).truncate());
}

fn integer_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut u32,
    range: std::ops::RangeInclusive<u32>,
) {
    let total_width = ui.available_width();
    let gap = 7.0;
    let value_width = 64.0;
    let label_width = (total_width - value_width - gap).max(36.0);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, 4.0);
        ui.spacing_mut().slider_width = total_width;
        ui.horizontal(|ui| {
            control_label(ui, label_width, label);
            ui.add_sized(
                [value_width, 22.0],
                egui::DragValue::new(value).speed(1.0).range(range.clone()),
            );
        });
        ui.add(
            egui::Slider::new(value, range)
                .show_value(false)
                .trailing_fill(true),
        );
    });
}

fn slider(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    let total_width = ui.available_width();
    let gap = 7.0;
    let value_width = 80.0;
    let label_width = (total_width - value_width - gap).max(42.0);
    let speed = ((*range.end() - *range.start()).abs() / 240.0).max(0.01);
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(gap, 4.0);
        ui.spacing_mut().slider_width = total_width;
        ui.horizontal(|ui| {
            control_label(ui, label_width, label);
            ui.add_sized(
                [value_width, 22.0],
                egui::DragValue::new(value)
                    .speed(speed)
                    .range(range.clone())
                    .max_decimals(2)
                    .suffix(suffix),
            );
        });
        ui.add(
            egui::Slider::new(value, range)
                .show_value(false)
                .max_decimals(2)
                .trailing_fill(true),
        );
    });
}

fn drag(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    speed: f32,
    range: std::ops::RangeInclusive<f32>,
    suffix: &str,
) {
    let total_width = ui.available_width();
    let label_width = 88.0;
    ui.horizontal(|ui| {
        ui.add_sized([label_width, 19.0], egui::Label::new(muted_text(label)));
        ui.add_sized(
            [(total_width - label_width - 9.0).max(76.0), 20.0],
            egui::DragValue::new(value)
                .speed(speed)
                .range(range)
                .max_decimals(2)
                .suffix(suffix),
        );
    });
}

fn draw_evaluated_path(
    painter: &egui::Painter,
    rect: Rect,
    zoom: f32,
    pan: Vec2,
    path: &EvaluatedPath,
    stroke_width: f32,
    color: Color32,
) {
    if path.points.len() < 2 {
        return;
    }
    let center = rect.center() + pan;
    let mut points: Vec<Pos2> = path
        .points
        .iter()
        .map(|point| Pos2::new(center.x + point.x * zoom, center.y - point.y * zoom))
        .collect();
    if path.closed {
        if let Some(first) = points.first().copied() {
            points.push(first);
        }
    }
    painter.add(egui::Shape::line(
        points,
        Stroke::new((stroke_width * zoom).max(0.48), color),
    ));
}

fn distance_to_segment(point: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.x * ab.x + ab.y * ab.y;
    if len_sq <= 0.0001 {
        return point.distance(a);
    }
    let t = (((point.x - a.x) * ab.x + (point.y - a.y) * ab.y) / len_sq).clamp(0.0, 1.0);
    let closest = a + ab * t;
    point.distance(closest)
}

fn dependency_options(document: &Document, layer_id: LayerId) -> Vec<(LayerId, String)> {
    document
        .layers
        .iter()
        .filter(|layer| layer.id != layer_id && !depends_on(document, layer.id, layer_id))
        .map(|layer| (layer.id, format!("{} · {}", layer.name, layer.kind_label())))
        .collect()
}

fn depends_on(document: &Document, start: LayerId, target: LayerId) -> bool {
    let mut seen = HashSet::new();
    depends_on_inner(document, start, target, &mut seen)
}

fn depends_on_inner(
    document: &Document,
    start: LayerId,
    target: LayerId,
    seen: &mut HashSet<LayerId>,
) -> bool {
    if start == target {
        return true;
    }
    if !seen.insert(start) {
        return false;
    }
    let Some(layer) = document.layer(start) else {
        return false;
    };
    match &layer.source {
        Source::Guide(_) => false,
        Source::Motion(motion) => {
            motion
                .parent
                .map(|parent| depends_on_inner(document, parent, target, seen))
                .unwrap_or(false)
                || motion
                    .direction
                    .map(|direction| depends_on_inner(document, direction, target, seen))
                    .unwrap_or(false)
        }
        Source::Fill(fill) => {
            fill.first
                .map(|parent| depends_on_inner(document, parent, target, seen))
                .unwrap_or(false)
                || fill
                    .second
                    .map(|parent| depends_on_inner(document, parent, target, seen))
                    .unwrap_or(false)
        }
    }
}

fn nice_step(raw: f32) -> f32 {
    let raw = raw.max(0.0001);
    let exponent = raw.log10().floor();
    let base = 10.0_f32.powf(exponent);
    for multiplier in [1.0, 2.0, 5.0, 10.0] {
        let step = base * multiplier;
        if step >= raw {
            return step;
        }
    }
    base * 10.0
}

fn format_ruler_value(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.01 {
        format!("{}", rounded.round() as i32)
    } else {
        format!("{:.1}", rounded)
    }
}

fn draw_brand_mark(painter: &egui::Painter, rect: Rect) {
    let center = rect.center();
    let scale = rect.width().min(rect.height()) / 22.0;
    let rosette_points = |base: f32, amplitude: f32, petals: usize, phase: f32, steps: usize| {
        let mut points = Vec::with_capacity(steps + 1);
        for index in 0..=steps {
            let angle = index as f32 / steps as f32 * std::f32::consts::TAU;
            let radius = (base + amplitude * (petals as f32 * angle + phase).cos()) * scale;
            points.push(Pos2::new(
                center.x + angle.cos() * radius,
                center.y + angle.sin() * radius,
            ));
        }
        points
    };

    for (phase, color, width) in [
        (0.0_f32, COPPER, 1.3_f32),
        (std::f32::consts::PI / 6.0, CYAN, 1.05_f32),
    ] {
        painter.add(egui::Shape::line(
            rosette_points(5.9, 2.7, 6, phase, 72),
            Stroke::new(width, color),
        ));
    }
    painter.add(egui::Shape::line(
        rosette_points(2.7, 0.8, 8, 0.0, 48),
        Stroke::new(0.9_f32, with_alpha(ACCENT, 190)),
    ));
    painter.circle_filled(center, 1.2 * scale, COPPER);
}

fn toggle_chip(ui: &mut egui::Ui, value: &mut bool, label: &str) {
    let fill = if *value { ACCENT_SOFT } else { CONTROL_BG };
    let stroke = if *value {
        Stroke::new(1.0_f32, ACCENT)
    } else {
        Stroke::new(1.0_f32, BORDER)
    };
    let color = if *value { TEXT } else { TEXT_MUTED };
    if ui
        .add(
            egui::Button::new(medium_text(label, 11.0, color))
                .fill(fill)
                .stroke(stroke)
                .min_size(egui::vec2(48.0, 24.0)),
        )
        .clicked()
    {
        *value = !*value;
    }
}

fn type_badge(ui: &mut egui::Ui, kind: &str) {
    let color = type_color(kind);
    let letter = match kind {
        "Guide" => "G",
        "Movement" => "M",
        "Fill" => "F",
        _ => "·",
    };
    egui::Frame::new()
        .fill(with_alpha(color, 28))
        .stroke(Stroke::new(1.0_f32, with_alpha(color, 120)))
        .corner_radius(egui::CornerRadius::same(3))
        .inner_margin(egui::Margin::symmetric(4, 1))
        .show(ui, |ui| {
            ui.label(semibold_text(letter, 9.0, color));
        });
}

fn layer_relation(document: &Document, layer: &Layer) -> String {
    let name_of = |id: Option<LayerId>| -> String {
        id.and_then(|id| document.layer(id))
            .map(|layer| layer.name.clone())
            .unwrap_or_else(|| "missing path".to_string())
    };
    match &layer.source {
        Source::Guide(guide) => guide.shape.label().to_string(),
        Source::Motion(motion) => {
            let mut text = format!("follows {}", name_of(motion.parent));
            if motion.direction.is_some() && motion.direction != motion.parent {
                text.push_str(&format!(" · steered by {}", name_of(motion.direction)));
            }
            text
        }
        Source::Fill(fill) => format!("{} ↔ {}", name_of(fill.first), name_of(fill.second)),
    }
}

fn color32(color: [u8; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(color[0], color[1], color[2], color[3])
}

fn color_to_array(color: Color32) -> [u8; 4] {
    [color.r(), color.g(), color.b(), color.a()]
}

fn with_alpha(color: Color32, alpha: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
}
