use super::{
    color32, depends_on, layer_relation, with_alpha, GraphMarquee, NodeDrag, OrngraverApp,
    WorkspacePane, WorkspaceView,
};
use crate::geometry::EvaluatedPath;
use crate::model::{Layer, LayerId, Source};
use crate::theme::{
    self, medium_font, type_color, ACCENT, ACCENT_SOFT, BORDER, BORDER_SOFT, CANVAS_BG, COPPER,
    CYAN, PANEL_ALT, TEXT, TEXT_FAINT, TEXT_MUTED,
};
use eframe::egui::{self, Align2, Color32, Pos2, Rect, Sense, Stroke};

const NODE_WIDTH: f32 = 184.0;
const NODE_OUTPUT_Y: f32 = 31.0;
const NODE_INPUT_Y: f32 = 58.0;
const NODE_INPUT_STEP: f32 = 20.0;
const STEERING: Color32 = Color32::from_rgb(183, 139, 239);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum InputRole {
    Parent,
    Steering,
    First,
    Second,
}

impl InputRole {
    fn label(self) -> &'static str {
        match self {
            Self::Parent => "path to follow",
            Self::Steering => "steering",
            Self::First => "first edge",
            Self::Second => "second edge",
        }
    }

    fn color(self) -> Color32 {
        match self {
            Self::Parent => ACCENT,
            Self::Steering => STEERING,
            Self::First => CYAN,
            Self::Second => COPPER,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum GraphHit {
    None,
    Node(LayerId),
    Output(LayerId),
    Input(LayerId, InputRole),
    Visibility(LayerId),
}

#[derive(Clone, Copy, Debug)]
struct GraphEdge {
    source: LayerId,
    target: LayerId,
    role: InputRole,
}

impl OrngraverApp {
    pub(super) fn center_graph_on_node(&mut self, id: LayerId) {
        if self.workspace_view == WorkspaceView::Artwork {
            return;
        }
        let Some((x, y)) = self.document.node_position(id) else {
            return;
        };
        let height = self.document.layer(id).map(node_height).unwrap_or(80.0);
        self.graph_pan = egui::vec2(
            -(x + NODE_WIDTH * 0.5) * self.graph_zoom,
            -(y + height * 0.5) * self.graph_zoom,
        );
        self.graph_needs_fit = false;
    }

    pub(super) fn recipe_graph_area(&mut self, ui: &mut egui::Ui) {
        self.document.ensure_node_positions();
        let size = ui.available_size();
        let (response, painter) = ui.allocate_painter(size, Sense::click_and_drag());
        if response.hovered() {
            self.workspace_focus = WorkspacePane::Recipe;
        }
        let graph_rect = response.rect;
        painter.rect_filled(graph_rect, 0.0, CANVAS_BG);

        if self.graph_needs_fit {
            self.fit_graph(graph_rect);
        }

        self.draw_graph_grid(&painter, graph_rect);
        let hover_pos = response
            .ctx
            .input(|input| input.pointer.hover_pos())
            .filter(|position| graph_rect.contains(*position));
        let hover_hit = hover_pos
            .map(|position| {
                if self.pending_wire.is_some() {
                    if let Some((id, role)) = self.hit_graph_input_drop(graph_rect, position) {
                        return GraphHit::Input(id, role);
                    }
                }
                self.hit_graph_target(graph_rect, position)
            })
            .unwrap_or(GraphHit::None);

        self.handle_graph_input(&response, graph_rect);
        self.draw_graph_edges(&painter, graph_rect, hover_pos);
        self.draw_graph_nodes(&painter, graph_rect, hover_hit);
        self.draw_graph_marquee(&painter, graph_rect);
        self.draw_graph_help(&painter, graph_rect);
        if self.workspace_view != WorkspaceView::Split {
            self.draw_graph_preview(&painter, graph_rect);
        }
    }

    fn fit_graph(&mut self, graph_rect: Rect) {
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for layer in &self.document.layers {
            let Some((x, y)) = self.document.node_position(layer.id) else {
                continue;
            };
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x + NODE_WIDTH);
            max_y = max_y.max(y + node_height(layer));
        }
        if !min_x.is_finite() {
            self.graph_needs_fit = false;
            return;
        }

        let width = (max_x - min_x).max(NODE_WIDTH);
        let height = (max_y - min_y).max(90.0);
        let zoom = ((graph_rect.width() - 76.0) / width)
            .min((graph_rect.height() - 82.0) / height)
            .clamp(0.48, 1.12);
        let center_x = (min_x + max_x) * 0.5;
        let center_y = (min_y + max_y) * 0.5;
        self.graph_zoom = zoom;
        self.graph_pan = egui::vec2(-center_x * zoom, -center_y * zoom);
        self.graph_needs_fit = false;
    }

    fn pan_graph_by(&mut self, delta: egui::Vec2) {
        if delta != egui::Vec2::ZERO {
            self.graph_pan += delta;
            self.graph_needs_fit = false;
        }
    }

    fn zoom_graph_at(&mut self, graph_rect: Rect, position: Pos2, zoom_delta: f32) {
        if zoom_delta <= 0.0 || zoom_delta == 1.0 {
            return;
        }
        let (before_x, before_y) = self.screen_to_graph(graph_rect, position);
        self.graph_zoom = (self.graph_zoom * zoom_delta).clamp(0.42, 1.65);
        self.graph_pan = position
            - graph_rect.center()
            - egui::vec2(before_x * self.graph_zoom, before_y * self.graph_zoom);
        self.graph_needs_fit = false;
    }

    fn graph_to_screen(&self, graph_rect: Rect, x: f32, y: f32) -> Pos2 {
        graph_rect.center() + self.graph_pan + egui::vec2(x * self.graph_zoom, y * self.graph_zoom)
    }

    fn screen_to_graph(&self, graph_rect: Rect, position: Pos2) -> (f32, f32) {
        let local = position - graph_rect.center() - self.graph_pan;
        (local.x / self.graph_zoom, local.y / self.graph_zoom)
    }

    fn graph_nodes_in_marquee(&self, graph_rect: Rect, marquee: Rect) -> Vec<LayerId> {
        self.document
            .layers
            .iter()
            .filter(|layer| self.graph_node_rect(graph_rect, layer).intersects(marquee))
            .map(|layer| layer.id)
            .collect()
    }

    fn finish_graph_marquee(&mut self, graph_rect: Rect, marquee: Rect, additive: bool) {
        let hit_ids = self.graph_nodes_in_marquee(graph_rect, marquee);
        let hit_count = hit_ids.len();
        if additive {
            let mut last_added = None;
            for id in hit_ids {
                if !self.node_is_selected(id) {
                    self.selected_nodes.push(id);
                    last_added = Some(id);
                }
            }
            if let Some(id) = last_added {
                self.selected = Some(id);
            }
            self.prune_node_selection();
        } else {
            self.replace_node_selection(hit_ids);
        }

        let count = self.selected_node_count();
        self.status = match (additive, hit_count, count) {
            (true, 0, 0) => "No nodes in the selection area.".to_string(),
            (true, 0, _) => "No new nodes in the selection area.".to_string(),
            (_, _, 1) => "Selected 1 node.".to_string(),
            (_, _, count) => format!("Selected {} nodes.", count),
        };
    }

    fn graph_node_rect(&self, graph_rect: Rect, layer: &Layer) -> Rect {
        let (x, y) = self.document.node_position(layer.id).unwrap_or((0.0, 0.0));
        let min = self.graph_to_screen(graph_rect, x, y);
        Rect::from_min_size(
            min,
            egui::vec2(
                NODE_WIDTH * self.graph_zoom,
                node_height(layer) * self.graph_zoom,
            ),
        )
    }

    fn begin_graph_node_drag(&mut self, graph_rect: Rect, position: Pos2, id: LayerId) {
        if !self.node_is_selected(id) {
            self.select_single_node(id);
        } else {
            self.selected = Some(id);
        }
        let Some((node_x, node_y)) = self.document.node_position(id) else {
            return;
        };
        let (graph_x, graph_y) = self.screen_to_graph(graph_rect, position);
        let mut start_positions = Vec::new();
        for selected_id in self.selected_nodes.clone() {
            if let Some((x, y)) = self.document.node_position(selected_id) {
                start_positions.push((selected_id, x, y));
            }
        }
        if !start_positions.iter().any(|(node_id, _, _)| *node_id == id) {
            start_positions.push((id, node_x, node_y));
        }
        let count = start_positions.len();
        self.graph_drag = Some(NodeDrag {
            anchor_id: id,
            offset: egui::vec2(graph_x - node_x, graph_y - node_y),
            start_positions,
        });
        if count > 1 {
            self.status = format!("Dragging {} nodes together.", count);
        }
    }

    fn update_graph_node_drag(&mut self, graph_rect: Rect, position: Pos2) {
        let Some(drag) = self.graph_drag.clone() else {
            return;
        };
        let Some((anchor_x, anchor_y)) = drag
            .start_positions
            .iter()
            .find(|(id, _, _)| *id == drag.anchor_id)
            .map(|(_, x, y)| (*x, *y))
        else {
            return;
        };
        let (graph_x, graph_y) = self.screen_to_graph(graph_rect, position);
        let snap = 4.0;
        let x = ((graph_x - drag.offset.x) / snap).round() * snap;
        let y = ((graph_y - drag.offset.y) / snap).round() * snap;
        let delta_x = x - anchor_x;
        let delta_y = y - anchor_y;
        for (id, start_x, start_y) in drag.start_positions {
            self.document
                .set_node_position(id, start_x + delta_x, start_y + delta_y);
        }
    }

    fn draw_graph_grid(&self, painter: &egui::Painter, graph_rect: Rect) {
        let step = 32.0 * self.graph_zoom;
        if step < 9.0 {
            return;
        }
        let minor = Color32::from_rgba_unmultiplied(82, 96, 118, 15);
        let major = Color32::from_rgba_unmultiplied(82, 96, 118, 28);
        let offset_x = (graph_rect.center().x + self.graph_pan.x).rem_euclid(step);
        let offset_y = (graph_rect.center().y + self.graph_pan.y).rem_euclid(step);
        let mut x = graph_rect.left() + offset_x;
        let mut index = 0usize;
        while x <= graph_rect.right() {
            let color = if index.is_multiple_of(4) {
                major
            } else {
                minor
            };
            painter.line_segment(
                [
                    Pos2::new(x, graph_rect.top()),
                    Pos2::new(x, graph_rect.bottom()),
                ],
                Stroke::new(0.65_f32, color),
            );
            x += step;
            index += 1;
        }
        let mut y = graph_rect.top() + offset_y;
        index = 0;
        while y <= graph_rect.bottom() {
            let color = if index.is_multiple_of(4) {
                major
            } else {
                minor
            };
            painter.line_segment(
                [
                    Pos2::new(graph_rect.left(), y),
                    Pos2::new(graph_rect.right(), y),
                ],
                Stroke::new(0.65_f32, color),
            );
            y += step;
            index += 1;
        }
    }

    fn hit_graph_target(&self, graph_rect: Rect, position: Pos2) -> GraphHit {
        let hit_radius = 8.0;
        for layer in self.document.layers.iter().rev() {
            let node_rect = self.graph_node_rect(graph_rect, layer);
            if !node_rect.expand(hit_radius).contains(position) {
                continue;
            }
            let visibility = visibility_icon_position(node_rect, self.graph_zoom);
            if position.distance(visibility) <= hit_radius {
                return GraphHit::Visibility(layer.id);
            }
            let output = output_port_position(node_rect, self.graph_zoom);
            if position.distance(output) <= hit_radius {
                return GraphHit::Output(layer.id);
            }
            for (index, role) in input_slots(layer).iter().enumerate() {
                let input = input_port_position(node_rect, self.graph_zoom, index);
                if position.distance(input) <= hit_radius {
                    return GraphHit::Input(layer.id, *role);
                }
            }
            if node_rect.contains(position) {
                return GraphHit::Node(layer.id);
            }
        }
        GraphHit::None
    }

    fn hit_graph_input_drop(
        &self,
        graph_rect: Rect,
        position: Pos2,
    ) -> Option<(LayerId, InputRole)> {
        for layer in self.document.layers.iter().rev() {
            let node_rect = self.graph_node_rect(graph_rect, layer);
            if !node_rect.expand(10.0).contains(position) {
                continue;
            }
            for (index, role) in input_slots(layer).iter().enumerate() {
                let input = input_port_position(node_rect, self.graph_zoom, index);
                let drop_rect = Rect::from_center_size(
                    input + egui::vec2(43.0 * self.graph_zoom, 0.0),
                    egui::vec2(102.0 * self.graph_zoom, (17.0 * self.graph_zoom).max(12.0)),
                );
                if drop_rect.contains(position) {
                    return Some((layer.id, *role));
                }
            }
        }
        None
    }

    fn handle_graph_input(&mut self, response: &egui::Response, graph_rect: Rect) {
        let (shift, alt, space, primary_down) = response.ctx.input(|input| {
            (
                input.modifiers.shift,
                input.modifiers.alt,
                input.key_down(egui::Key::Space),
                input.pointer.primary_down(),
            )
        });
        if !primary_down {
            self.graph_primary_pan = false;
        }
        let primary_started = response.drag_started_by(egui::PointerButton::Primary);
        let modified_primary_pan_started = primary_started && (alt || space);
        if modified_primary_pan_started {
            self.graph_primary_pan = true;
        }
        let pan_started = response.drag_started_by(egui::PointerButton::Secondary)
            || response.drag_started_by(egui::PointerButton::Middle)
            || modified_primary_pan_started;

        if primary_started && !pan_started {
            let start_position = response
                .ctx
                .input(|input| input.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos());
            if let Some(position) = start_position {
                match self.hit_graph_target(graph_rect, position) {
                    GraphHit::Node(id) => {
                        if shift {
                            self.graph_marquee = Some(GraphMarquee {
                                start: position,
                                current: position,
                            });
                        } else {
                            self.graph_marquee = None;
                            self.begin_graph_node_drag(graph_rect, position, id);
                        }
                    }
                    GraphHit::Output(id) => {
                        self.select_single_node(id);
                        self.pending_wire = Some(id);
                        self.status =
                            "Drop the wire on a labeled input; click an input to clear it."
                                .to_string();
                    }
                    GraphHit::None => {
                        self.graph_marquee = Some(GraphMarquee {
                            start: position,
                            current: position,
                        });
                    }
                    GraphHit::Input(_, _) | GraphHit::Visibility(_) => {}
                }
            }
        }

        let primary_dragging = response.dragged_by(egui::PointerButton::Primary);
        let modified_primary_pan = primary_dragging
            && self.graph_primary_pan
            && self.graph_drag.is_none()
            && self.graph_marquee.is_none()
            && self.pending_wire.is_none();
        let panning = response.dragged_by(egui::PointerButton::Secondary)
            || response.dragged_by(egui::PointerButton::Middle)
            || modified_primary_pan;
        if panning {
            self.graph_pan += response.drag_delta();
        } else if primary_dragging {
            if let Some(position) = response.interact_pointer_pos() {
                if let Some(marquee) = self.graph_marquee.as_mut() {
                    marquee.current = graph_rect.clamp(position);
                } else if self.graph_drag.is_some() {
                    self.update_graph_node_drag(graph_rect, position);
                }
            }
        }

        if response.drag_stopped_by(egui::PointerButton::Primary) {
            if self.graph_drag.is_some() {
                if let Some(position) = response.interact_pointer_pos() {
                    self.update_graph_node_drag(graph_rect, position);
                }
            }
            if let Some(source) = self.pending_wire.take() {
                if let Some(position) = response.interact_pointer_pos() {
                    if let Some((target, role)) = self.hit_graph_input_drop(graph_rect, position) {
                        self.connect_graph_input(source, target, role);
                    } else {
                        self.status = "Wire released without connecting it.".to_string();
                    }
                }
            }
            if let Some(mut marquee) = self.graph_marquee.take() {
                if let Some(position) = response.interact_pointer_pos() {
                    marquee.current = graph_rect.clamp(position);
                }
                self.finish_graph_marquee(
                    graph_rect,
                    Rect::from_two_pos(marquee.start, marquee.current),
                    shift,
                );
            }
            self.graph_drag = None;
            self.graph_primary_pan = false;
        }

        if response.hovered() && (space || self.graph_primary_pan) {
            response.ctx.set_cursor_icon(if panning {
                egui::CursorIcon::Grabbing
            } else {
                egui::CursorIcon::Grab
            });
        }

        if response.clicked() && !space {
            if let Some(position) = response.interact_pointer_pos() {
                match self.hit_graph_target(graph_rect, position) {
                    GraphHit::Node(id) | GraphHit::Output(id) => {
                        if shift {
                            self.toggle_node_selection(id);
                            let count = self.selected_node_count();
                            self.status = if count == 1 {
                                "Selected 1 node.".to_string()
                            } else {
                                format!("Selected {} nodes.", count)
                            };
                        } else {
                            self.select_single_node(id);
                        }
                    }
                    GraphHit::Visibility(id) => {
                        self.toggle_graph_layer_visibility(id);
                    }
                    GraphHit::Input(target, role) => {
                        self.disconnect_graph_input(target, role);
                    }
                    GraphHit::None => {
                        if !shift {
                            self.clear_node_selection();
                        }
                    }
                }
            }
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
                    self.zoom_graph_at(graph_rect, position, zoom_delta);
                }
            }
            if scroll_delta != egui::Vec2::ZERO {
                self.pan_graph_by(scroll_delta);
            }
        }
    }

    fn connect_graph_input(&mut self, source: LayerId, target: LayerId, role: InputRole) {
        if source == target || depends_on(&self.document, source, target) {
            self.status = "That connection would make a circular recipe.".to_string();
            return;
        }
        let source_name = self
            .document
            .layer(source)
            .map(|layer| layer.name.clone())
            .unwrap_or_else(|| "missing path".to_string());
        let target_name = self
            .document
            .layer(target)
            .map(|layer| layer.name.clone())
            .unwrap_or_else(|| "missing node".to_string());

        let mut connected = false;
        if let Some(layer) = self.document.layer_mut(target) {
            match (&mut layer.source, role) {
                (Source::Motion(motion), InputRole::Parent) => {
                    motion.parent = Some(source);
                    connected = true;
                }
                (Source::Motion(motion), InputRole::Steering) => {
                    motion.direction = Some(source);
                    connected = true;
                }
                (Source::Fill(fill), InputRole::First) => {
                    fill.first = Some(source);
                    connected = true;
                }
                (Source::Fill(fill), InputRole::Second) => {
                    fill.second = Some(source);
                    connected = true;
                }
                _ => {}
            }
        }

        if connected {
            self.select_single_node(target);
            self.geometry_dirty = true;
            self.status = format!("Connected {} to {}.", source_name, target_name);
        } else {
            self.status = "That input does not belong to this node.".to_string();
        }
    }

    fn toggle_graph_layer_visibility(&mut self, id: LayerId) {
        let Some(layer) = self.document.layer_mut(id) else {
            return;
        };
        layer.visible = !layer.visible;
        let visible = layer.visible;
        let name = layer.name.clone();
        self.select_single_node(id);
        self.status = if visible {
            format!("{} will appear in the finished artwork.", name)
        } else {
            format!("{} is now a construction-only path.", name)
        };
    }

    fn disconnect_graph_input(&mut self, target: LayerId, role: InputRole) {
        let target_name = self
            .document
            .layer(target)
            .map(|layer| layer.name.clone())
            .unwrap_or_else(|| "missing node".to_string());
        let mut disconnected = false;
        if let Some(layer) = self.document.layer_mut(target) {
            match (&mut layer.source, role) {
                (Source::Motion(motion), InputRole::Parent) if motion.parent.is_some() => {
                    motion.parent = None;
                    disconnected = true;
                }
                (Source::Motion(motion), InputRole::Steering) if motion.direction.is_some() => {
                    motion.direction = None;
                    disconnected = true;
                }
                (Source::Fill(fill), InputRole::First) if fill.first.is_some() => {
                    fill.first = None;
                    disconnected = true;
                }
                (Source::Fill(fill), InputRole::Second) if fill.second.is_some() => {
                    fill.second = None;
                    disconnected = true;
                }
                _ => {}
            }
        }
        self.select_single_node(target);
        if disconnected {
            self.geometry_dirty = true;
            self.status = format!("Cleared the {} input on {}.", role.label(), target_name);
        } else {
            self.status = format!(
                "The {} input on {} is already empty.",
                role.label(),
                target_name
            );
        }
    }

    fn draw_graph_edges(&self, painter: &egui::Painter, graph_rect: Rect, hover_pos: Option<Pos2>) {
        for edge in graph_edges(&self.document) {
            let Some(source_layer) = self.document.layer(edge.source) else {
                continue;
            };
            let Some(target_layer) = self.document.layer(edge.target) else {
                continue;
            };
            let source_rect = self.graph_node_rect(graph_rect, source_layer);
            let target_rect = self.graph_node_rect(graph_rect, target_layer);
            let input_index = input_index(target_layer, edge.role).unwrap_or(0);
            let from = output_port_position(source_rect, self.graph_zoom);
            let to = input_port_position(target_rect, self.graph_zoom, input_index);
            let involved = self.node_is_selected(edge.source) || self.node_is_selected(edge.target);
            let color = if involved {
                edge.role.color()
            } else {
                with_alpha(edge.role.color(), 128)
            };
            draw_wire(painter, from, to, color, if involved { 2.2 } else { 1.55 });
        }

        if let Some(source) = self.pending_wire {
            if let (Some(source_layer), Some(mouse)) = (self.document.layer(source), hover_pos) {
                let source_rect = self.graph_node_rect(graph_rect, source_layer);
                let from = output_port_position(source_rect, self.graph_zoom);
                draw_wire(painter, from, mouse, ACCENT, 2.4);
                painter.circle_stroke(mouse, 6.0, Stroke::new(1.3_f32, ACCENT));
            }
        }
    }

    fn draw_graph_nodes(&self, painter: &egui::Painter, graph_rect: Rect, hover_hit: GraphHit) {
        for layer in &self.document.layers {
            let node_rect = self.graph_node_rect(graph_rect, layer);
            if !node_rect.intersects(graph_rect.expand(80.0)) {
                continue;
            }
            let active = self.selected == Some(layer.id);
            let selected = self.node_is_selected(layer.id);
            let hovered = matches!(hover_hit, GraphHit::Node(id) if id == layer.id)
                || matches!(hover_hit, GraphHit::Output(id) if id == layer.id)
                || matches!(hover_hit, GraphHit::Visibility(id) if id == layer.id);
            let kind = layer.kind_label();
            let accent = type_color(kind);
            let zoom = self.graph_zoom;
            let font_scale = zoom.sqrt().clamp(0.82, 1.0);
            let corner = 7.0 * zoom;

            painter.rect_filled(
                node_rect.translate(egui::vec2(4.0, 5.0)),
                corner,
                Color32::from_black_alpha(58),
            );
            let fill = if active {
                ACCENT_SOFT
            } else if selected {
                Color32::from_rgb(24, 42, 62)
            } else if hovered {
                Color32::from_rgb(24, 31, 42)
            } else {
                Color32::from_rgb(18, 23, 31)
            };
            painter.rect_filled(node_rect, corner, fill);
            painter.rect_stroke(
                node_rect,
                corner,
                Stroke::new(
                    if active {
                        1.8_f32
                    } else if selected {
                        1.25_f32
                    } else {
                        1.0_f32
                    },
                    if active {
                        ACCENT
                    } else if selected {
                        with_alpha(ACCENT, 158)
                    } else if hovered {
                        Color32::from_rgb(78, 94, 116)
                    } else {
                        BORDER
                    },
                ),
                egui::StrokeKind::Inside,
            );
            painter.line_segment(
                [
                    node_rect.left_top() + egui::vec2(3.0 * zoom, 8.0 * zoom),
                    node_rect.left_bottom() + egui::vec2(3.0 * zoom, -8.0 * zoom),
                ],
                Stroke::new((3.0 * zoom).max(1.5), accent),
            );

            let badge_center = node_rect.left_top() + egui::vec2(18.0 * zoom, 17.0 * zoom);
            painter.circle_filled(badge_center, 8.2 * zoom, with_alpha(accent, 38));
            painter.circle_stroke(
                badge_center,
                8.2 * zoom,
                Stroke::new(1.0_f32, with_alpha(accent, 145)),
            );
            painter.text(
                badge_center,
                Align2::CENTER_CENTER,
                match kind {
                    "Guide" => "G",
                    "Movement" => "M",
                    "Fill" => "F",
                    _ => "·",
                },
                theme::medium_font(8.8 * font_scale),
                accent,
            );

            let title_x = node_rect.left() + 31.0 * zoom;
            painter.text(
                Pos2::new(title_x, node_rect.top() + 14.0 * zoom),
                Align2::LEFT_CENTER,
                ellipsize(&layer.name, 22),
                medium_font(11.6 * font_scale),
                if layer.visible { TEXT } else { TEXT_MUTED },
            );
            painter.text(
                Pos2::new(title_x, node_rect.top() + 31.0 * zoom),
                Align2::LEFT_CENTER,
                ellipsize(&layer_relation(&self.document, layer), 27),
                theme::medium_font(8.8 * font_scale),
                TEXT_FAINT,
            );

            let ink_pos = visibility_icon_position(node_rect, zoom);
            painter.circle_filled(ink_pos, 4.2 * zoom, color32(layer.color));
            painter.circle_stroke(
                ink_pos,
                5.5 * zoom,
                Stroke::new(
                    1.0_f32,
                    if layer.visible {
                        with_alpha(color32(layer.color), 160)
                    } else {
                        TEXT_FAINT
                    },
                ),
            );
            if !layer.visible {
                painter.line_segment(
                    [
                        ink_pos + egui::vec2(-4.5 * zoom, -4.5 * zoom),
                        ink_pos + egui::vec2(4.5 * zoom, 4.5 * zoom),
                    ],
                    Stroke::new(1.1_f32, TEXT_FAINT),
                );
            }

            let output = output_port_position(node_rect, zoom);
            let output_active = self.pending_wire == Some(layer.id);
            painter.circle_filled(output, 5.2 * zoom, accent);
            painter.circle_stroke(
                output,
                if output_active {
                    8.0 * zoom
                } else {
                    6.5 * zoom
                },
                Stroke::new(
                    if output_active { 1.8_f32 } else { 1.0_f32 },
                    if output_active {
                        TEXT
                    } else {
                        with_alpha(accent, 170)
                    },
                ),
            );

            for (index, role) in input_slots(layer).iter().enumerate() {
                let input = input_port_position(node_rect, zoom, index);
                let connected = input_source(layer, *role).is_some();
                let highlighted = matches!(hover_hit, GraphHit::Input(id, hit_role) if id == layer.id && hit_role == *role);
                painter.circle_filled(
                    input,
                    (4.8 * zoom).max(3.2),
                    if connected { role.color() } else { CANVAS_BG },
                );
                painter.circle_stroke(
                    input,
                    if highlighted { 7.6 * zoom } else { 6.1 * zoom },
                    Stroke::new(
                        if highlighted { 1.7_f32 } else { 1.0_f32 },
                        if highlighted { TEXT } else { role.color() },
                    ),
                );
                painter.text(
                    input + egui::vec2(10.0 * zoom, 0.0),
                    Align2::LEFT_CENTER,
                    role.label(),
                    theme::medium_font(8.4 * font_scale),
                    if connected { TEXT_MUTED } else { TEXT_FAINT },
                );
            }
        }
    }

    fn draw_graph_marquee(&self, painter: &egui::Painter, graph_rect: Rect) {
        let Some(marquee) = self.graph_marquee else {
            return;
        };
        let rect = Rect::from_two_pos(marquee.start, marquee.current).intersect(graph_rect);
        if rect.width() < 2.0 || rect.height() < 2.0 {
            return;
        }
        painter.rect_filled(
            rect,
            4.0,
            Color32::from_rgba_unmultiplied(104, 166, 255, 18),
        );
        painter.rect_stroke(
            rect,
            4.0,
            Stroke::new(1.2_f32, with_alpha(ACCENT, 178)),
            egui::StrokeKind::Inside,
        );

        let count = self.graph_nodes_in_marquee(graph_rect, rect).len();
        if count > 0 && rect.width() > 54.0 && rect.height() > 28.0 {
            let label = if count == 1 {
                "1 node".to_string()
            } else {
                format!("{} nodes", count)
            };
            let galley = painter.layout_no_wrap(label, medium_font(9.4), TEXT);
            let pill_size = galley.size() + egui::vec2(13.0, 8.0);
            let pill_max = Pos2::new(rect.right() - 5.0, rect.bottom() - 5.0);
            let pill = Rect::from_min_size(pill_max - pill_size, pill_size);
            painter.rect_filled(pill, 4.0, Color32::from_black_alpha(166));
            painter.rect_stroke(
                pill,
                4.0,
                Stroke::new(0.8_f32, with_alpha(ACCENT, 120)),
                egui::StrokeKind::Inside,
            );
            painter.galley(pill.min + egui::vec2(6.5, 4.0), galley, TEXT);
        }
    }

    fn draw_graph_help(&self, painter: &egui::Painter, graph_rect: Rect) {
        if graph_rect.width() < 330.0 || graph_rect.height() < 240.0 {
            return;
        }
        let full = "scroll pans  ·  pinch zooms  ·  space-drag pans  ·  drag empty space to select  ·  shift-click toggles";
        let compact = "scroll pans  ·  pinch zooms  ·  drag empty space selects";
        let minimal = "scroll pans · pinch zooms";
        let available_width = graph_rect.width() - 24.0;
        let mut galley = painter.layout_no_wrap(full.to_string(), medium_font(9.8), TEXT_MUTED);
        if galley.size().x + 18.0 > available_width {
            galley = painter.layout_no_wrap(compact.to_string(), medium_font(9.8), TEXT_MUTED);
        }
        if galley.size().x + 18.0 > available_width {
            galley = painter.layout_no_wrap(minimal.to_string(), medium_font(9.8), TEXT_MUTED);
        }
        let size = galley.size() + egui::vec2(18.0, 10.0);
        let rect = Rect::from_min_size(
            Pos2::new(
                graph_rect.left() + 12.0,
                graph_rect.bottom() - size.y - 10.0,
            ),
            size,
        );
        painter.rect_filled(rect, 5.0, Color32::from_black_alpha(134));
        painter.rect_stroke(
            rect,
            5.0,
            Stroke::new(1.0_f32, BORDER_SOFT),
            egui::StrokeKind::Inside,
        );
        painter.galley(rect.min + egui::vec2(9.0, 5.0), galley, TEXT_MUTED);
    }

    fn draw_graph_preview(&self, painter: &egui::Painter, graph_rect: Rect) {
        if graph_rect.width() < 620.0 || graph_rect.height() < 360.0 {
            return;
        }
        let card_size = egui::vec2(204.0, 166.0);
        let card = Rect::from_min_size(
            Pos2::new(
                graph_rect.right() - card_size.x - 12.0,
                graph_rect.bottom() - card_size.y - 10.0,
            ),
            card_size,
        );
        painter.rect_filled(
            card.translate(egui::vec2(3.0, 4.0)),
            7.0,
            Color32::from_black_alpha(58),
        );
        painter.rect_filled(card, 7.0, PANEL_ALT);
        painter.rect_stroke(
            card,
            7.0,
            Stroke::new(1.0_f32, BORDER),
            egui::StrokeKind::Inside,
        );
        painter.text(
            card.left_top() + egui::vec2(12.0, 13.0),
            Align2::LEFT_CENTER,
            "LIVE ARTWORK",
            theme::medium_font(9.0),
            TEXT_FAINT,
        );
        let inner = Rect::from_min_max(
            card.left_top() + egui::vec2(10.0, 28.0),
            card.right_bottom() - egui::vec2(10.0, 10.0),
        );
        painter.rect_filled(inner, 3.0, color32(self.document.background));

        let Some(geometry) = &self.geometry_cache else {
            return;
        };
        let scale = (inner.width() / self.document.width.max(1.0))
            .min(inner.height() / self.document.height.max(1.0))
            * 0.88;
        let preview_painter = painter.with_clip_rect(inner);
        for layer in &self.document.layers {
            if !layer.visible {
                continue;
            }
            let Some(paths) = geometry.layers.get(&layer.id) else {
                continue;
            };
            for path in paths {
                draw_preview_path(
                    &preview_painter,
                    inner,
                    scale,
                    path,
                    layer.stroke_width,
                    color32(layer.color),
                );
            }
        }
        painter.rect_stroke(
            inner,
            3.0,
            Stroke::new(1.0_f32, BORDER_SOFT),
            egui::StrokeKind::Inside,
        );
    }
}

fn input_slots(layer: &Layer) -> Vec<InputRole> {
    match &layer.source {
        Source::Guide(_) => Vec::new(),
        Source::Motion(_) => vec![InputRole::Parent, InputRole::Steering],
        Source::Fill(_) => vec![InputRole::First, InputRole::Second],
    }
}

fn input_index(layer: &Layer, role: InputRole) -> Option<usize> {
    input_slots(layer)
        .iter()
        .position(|candidate| *candidate == role)
}

fn input_source(layer: &Layer, role: InputRole) -> Option<LayerId> {
    match (&layer.source, role) {
        (Source::Motion(motion), InputRole::Parent) => motion.parent,
        (Source::Motion(motion), InputRole::Steering) => motion.direction,
        (Source::Fill(fill), InputRole::First) => fill.first,
        (Source::Fill(fill), InputRole::Second) => fill.second,
        _ => None,
    }
}

fn graph_edges(document: &crate::model::Document) -> Vec<GraphEdge> {
    let mut edges = Vec::new();
    for layer in &document.layers {
        match &layer.source {
            Source::Guide(_) => {}
            Source::Motion(motion) => {
                if let Some(source) = motion.parent {
                    edges.push(GraphEdge {
                        source,
                        target: layer.id,
                        role: InputRole::Parent,
                    });
                }
                if let Some(source) = motion.direction {
                    edges.push(GraphEdge {
                        source,
                        target: layer.id,
                        role: InputRole::Steering,
                    });
                }
            }
            Source::Fill(fill) => {
                if let Some(source) = fill.first {
                    edges.push(GraphEdge {
                        source,
                        target: layer.id,
                        role: InputRole::First,
                    });
                }
                if let Some(source) = fill.second {
                    edges.push(GraphEdge {
                        source,
                        target: layer.id,
                        role: InputRole::Second,
                    });
                }
            }
        }
    }
    edges
}

fn node_height(layer: &Layer) -> f32 {
    let inputs = input_slots(layer).len();
    if inputs == 0 {
        66.0
    } else {
        NODE_INPUT_Y + inputs as f32 * NODE_INPUT_STEP + 9.0
    }
}

fn visibility_icon_position(node_rect: Rect, zoom: f32) -> Pos2 {
    node_rect.right_top() + egui::vec2(-15.0 * zoom, 15.0 * zoom)
}

fn output_port_position(node_rect: Rect, zoom: f32) -> Pos2 {
    Pos2::new(node_rect.right(), node_rect.top() + NODE_OUTPUT_Y * zoom)
}

fn input_port_position(node_rect: Rect, zoom: f32, index: usize) -> Pos2 {
    Pos2::new(
        node_rect.left(),
        node_rect.top() + (NODE_INPUT_Y + index as f32 * NODE_INPUT_STEP) * zoom,
    )
}

fn draw_wire(painter: &egui::Painter, from: Pos2, to: Pos2, color: Color32, width: f32) {
    let bend = ((to.x - from.x).abs() * 0.46).clamp(42.0, 132.0);
    let control_a = from + egui::vec2(bend, 0.0);
    let control_b = to - egui::vec2(bend, 0.0);
    let mut points = Vec::with_capacity(25);
    for index in 0..=24 {
        let t = index as f32 / 24.0;
        points.push(cubic_point(from, control_a, control_b, to, t));
    }
    painter.add(egui::Shape::line(points, Stroke::new(width, color)));
}

fn cubic_point(p0: Pos2, p1: Pos2, p2: Pos2, p3: Pos2, t: f32) -> Pos2 {
    let mt = 1.0 - t;
    let a = mt * mt * mt;
    let b = 3.0 * mt * mt * t;
    let c = 3.0 * mt * t * t;
    let d = t * t * t;
    Pos2::new(
        a * p0.x + b * p1.x + c * p2.x + d * p3.x,
        a * p0.y + b * p1.y + c * p2.y + d * p3.y,
    )
}

fn draw_preview_path(
    painter: &egui::Painter,
    rect: Rect,
    scale: f32,
    path: &EvaluatedPath,
    stroke_width: f32,
    color: Color32,
) {
    if path.points.len() < 2 {
        return;
    }
    let stride = (path.points.len() / 520).max(1);
    let center = rect.center();
    let mut points = Vec::with_capacity(path.points.len() / stride + 2);
    for point in path.points.iter().step_by(stride) {
        points.push(Pos2::new(
            center.x + point.x * scale,
            center.y - point.y * scale,
        ));
    }
    if path.closed {
        if let Some(first) = points.first().copied() {
            points.push(first);
        }
    }
    painter.add(egui::Shape::line(
        points,
        Stroke::new((stroke_width * scale).max(0.45), color),
    ));
}

fn ellipsize(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let shortened: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}…", shortened)
    } else {
        shortened
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer_id(app: &OrngraverApp, name: &str) -> LayerId {
        app.document
            .layers
            .iter()
            .find(|layer| layer.name == name)
            .unwrap_or_else(|| panic!("missing layer {name}"))
            .id
    }

    struct GraphInputHarness {
        app: OrngraverApp,
        ctx: egui::Context,
        screen_rect: Rect,
        graph_rect: Option<Rect>,
        shapes: Vec<egui::epaint::ClippedShape>,
        time: f64,
    }

    impl GraphInputHarness {
        fn new() -> Self {
            let mut app = OrngraverApp::new(None);
            app.graph_zoom = 1.0;
            app.graph_pan = egui::Vec2::ZERO;
            app.graph_needs_fit = false;
            let ctx = egui::Context::default();
            crate::theme::configure_style(&ctx);
            let mut harness = Self {
                app,
                ctx,
                screen_rect: Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 600.0)),
                graph_rect: None,
                shapes: Vec::new(),
                time: 0.0,
            };
            harness.frame(Vec::new(), egui::Modifiers::NONE);
            harness
        }

        fn frame(&mut self, events: Vec<egui::Event>, modifiers: egui::Modifiers) {
            self.time += 1.0 / 60.0;
            let input = egui::RawInput {
                screen_rect: Some(self.screen_rect),
                time: Some(self.time),
                modifiers,
                events,
                ..Default::default()
            };
            let mut latest_graph_rect = None;
            let output = self.ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    latest_graph_rect = Some(ui.available_rect_before_wrap());
                    self.app.recipe_graph_area(ui);
                });
            });
            self.graph_rect = latest_graph_rect;
            self.shapes = output.shapes;
        }

        fn graph_pos(&self, x: f32, y: f32) -> Pos2 {
            self.graph_rect
                .expect("graph harness is initialized")
                .center()
                + egui::vec2(x, y)
        }

        fn move_pointer(&mut self, position: Pos2, modifiers: egui::Modifiers) {
            self.frame(vec![egui::Event::PointerMoved(position)], modifiers);
        }

        fn press(&mut self, position: Pos2, modifiers: egui::Modifiers) {
            self.press_with(position, egui::PointerButton::Primary, modifiers);
        }

        fn release(&mut self, position: Pos2, modifiers: egui::Modifiers) {
            self.release_with(position, egui::PointerButton::Primary, modifiers);
        }

        fn press_with(
            &mut self,
            position: Pos2,
            button: egui::PointerButton,
            modifiers: egui::Modifiers,
        ) {
            self.frame(
                vec![egui::Event::PointerButton {
                    pos: position,
                    button,
                    pressed: true,
                    modifiers,
                }],
                modifiers,
            );
        }

        fn release_with(
            &mut self,
            position: Pos2,
            button: egui::PointerButton,
            modifiers: egui::Modifiers,
        ) {
            self.frame(
                vec![egui::Event::PointerButton {
                    pos: position,
                    button,
                    pressed: false,
                    modifiers,
                }],
                modifiers,
            );
        }

        fn key(&mut self, key: egui::Key, pressed: bool) {
            self.frame(
                vec![egui::Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
                egui::Modifiers::NONE,
            );
        }

        fn scroll(&mut self, position: Pos2, delta: egui::Vec2) {
            self.frame(
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                egui::Modifiers::NONE,
            );
        }

        fn pinch(&mut self, position: Pos2, factor: f32) {
            self.frame(
                vec![
                    egui::Event::PointerMoved(position),
                    egui::Event::Zoom(factor),
                ],
                egui::Modifiers::NONE,
            );
        }
    }

    #[test]
    fn graph_hit_testing_finds_ports_and_drop_rows() {
        let mut app = OrngraverApp::new(None);
        app.graph_zoom = 1.0;
        app.graph_pan = egui::Vec2::ZERO;
        let graph_rect = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(800.0, 600.0));
        let guide = layer_id(&app, "Circle guide");
        let outer = layer_id(&app, "Outer coils");
        let center = graph_rect.center();

        let output_hit =
            app.hit_graph_target(graph_rect, center + egui::vec2(NODE_WIDTH, NODE_OUTPUT_Y));
        assert_eq!(output_hit, GraphHit::Output(guide));

        let input_hit = app.hit_graph_target(graph_rect, center + egui::vec2(236.0, NODE_INPUT_Y));
        assert_eq!(input_hit, GraphHit::Input(outer, InputRole::Parent));

        let drop_hit =
            app.hit_graph_input_drop(graph_rect, center + egui::vec2(236.0 + 52.0, NODE_INPUT_Y));
        assert_eq!(drop_hit, Some((outer, InputRole::Parent)));

        let visibility_hit =
            app.hit_graph_target(graph_rect, center + egui::vec2(NODE_WIDTH - 15.0, 15.0));
        assert_eq!(visibility_hit, GraphHit::Visibility(guide));
    }

    #[test]
    fn graph_visibility_dot_toggles_finished_artwork_state() {
        let mut app = OrngraverApp::new(None);
        let guide = layer_id(&app, "Circle guide");
        let was_visible = app.document.layer(guide).unwrap().visible;

        app.toggle_graph_layer_visibility(guide);

        assert_eq!(app.document.layer(guide).unwrap().visible, !was_visible);
        assert_eq!(app.selected, Some(guide));
    }

    #[test]
    fn graph_connection_rewires_a_movement_parent() {
        let mut app = OrngraverApp::new(None);
        let center = layer_id(&app, "Center waves");
        let outer = layer_id(&app, "Outer coils");

        app.connect_graph_input(center, outer, InputRole::Parent);

        let outer_layer = app.document.layer(outer).unwrap();
        match &outer_layer.source {
            Source::Motion(motion) => assert_eq!(motion.parent, Some(center)),
            _ => panic!("Outer coils should be a movement"),
        }
        assert!(app.geometry_dirty);
    }

    #[test]
    fn graph_connection_rejects_circular_recipes() {
        let mut app = OrngraverApp::new(None);
        let guide = layer_id(&app, "Circle guide");
        let outer = layer_id(&app, "Outer coils");
        let border = layer_id(&app, "Outer border");

        app.connect_graph_input(border, outer, InputRole::Parent);

        let outer_layer = app.document.layer(outer).unwrap();
        match &outer_layer.source {
            Source::Motion(motion) => assert_eq!(motion.parent, Some(guide)),
            _ => panic!("Outer coils should be a movement"),
        }
    }

    #[test]
    fn graph_input_can_be_connected_and_cleared() {
        let mut app = OrngraverApp::new(None);
        let guide = layer_id(&app, "Circle guide");
        let outer = layer_id(&app, "Outer coils");

        app.connect_graph_input(guide, outer, InputRole::Steering);
        match &app.document.layer(outer).unwrap().source {
            Source::Motion(motion) => assert_eq!(motion.direction, Some(guide)),
            _ => panic!("Outer coils should be a movement"),
        }

        app.disconnect_graph_input(outer, InputRole::Steering);
        match &app.document.layer(outer).unwrap().source {
            Source::Motion(motion) => assert_eq!(motion.direction, None),
            _ => panic!("Outer coils should be a movement"),
        }
    }

    #[test]
    fn shift_style_toggle_builds_a_multiple_selection() {
        let mut app = OrngraverApp::new(None);
        let guide = layer_id(&app, "Circle guide");
        let outer = layer_id(&app, "Outer coils");

        app.select_single_node(guide);
        app.toggle_node_selection(outer);

        assert!(app.node_is_selected(guide));
        assert!(app.node_is_selected(outer));
        assert_eq!(app.selected, Some(outer));

        app.toggle_node_selection(outer);

        assert!(app.node_is_selected(guide));
        assert!(!app.node_is_selected(outer));
        assert_eq!(app.selected, Some(guide));
    }

    #[test]
    fn marquee_selects_intersecting_nodes_and_can_add_to_the_selection() {
        let mut app = OrngraverApp::new(None);
        app.graph_zoom = 1.0;
        app.graph_pan = egui::Vec2::ZERO;
        let graph_rect = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(800.0, 600.0));
        let center = graph_rect.center();
        let guide = layer_id(&app, "Circle guide");
        let outer = layer_id(&app, "Outer coils");
        let border = layer_id(&app, "Outer border");
        let marquee = Rect::from_two_pos(
            center + egui::vec2(-8.0, -8.0),
            center + egui::vec2(430.0, 92.0),
        );

        let hit_ids = app.graph_nodes_in_marquee(graph_rect, marquee);
        assert!(hit_ids.contains(&guide));
        assert!(hit_ids.contains(&outer));
        assert!(!hit_ids.contains(&border));

        app.finish_graph_marquee(graph_rect, marquee, false);
        assert!(app.node_is_selected(guide));
        assert!(app.node_is_selected(outer));
        assert!(!app.node_is_selected(border));

        app.select_single_node(border);
        app.finish_graph_marquee(graph_rect, marquee, true);
        assert!(app.node_is_selected(guide));
        assert!(app.node_is_selected(outer));
        assert!(app.node_is_selected(border));

        let empty = Rect::from_two_pos(
            center + egui::vec2(1200.0, 900.0),
            center + egui::vec2(1240.0, 940.0),
        );
        app.finish_graph_marquee(graph_rect, empty, false);
        assert_eq!(app.selected_node_count(), 0);
        assert_eq!(app.selected, None);
    }

    #[test]
    fn dragging_a_selected_node_moves_the_whole_selection_together() {
        let mut app = OrngraverApp::new(None);
        app.graph_zoom = 1.0;
        app.graph_pan = egui::Vec2::ZERO;
        let graph_rect = Rect::from_min_size(Pos2::new(0.0, 0.0), egui::vec2(800.0, 600.0));
        let center = graph_rect.center();
        let guide = layer_id(&app, "Circle guide");
        let outer = layer_id(&app, "Outer coils");
        let guide_start = app.document.node_position(guide).unwrap();
        let outer_start = app.document.node_position(outer).unwrap();

        app.select_single_node(guide);
        app.toggle_node_selection(outer);
        let pointer_start = center + egui::vec2(guide_start.0 + 12.0, guide_start.1 + 12.0);
        app.begin_graph_node_drag(graph_rect, pointer_start, guide);
        app.update_graph_node_drag(graph_rect, pointer_start + egui::vec2(37.0, 23.0));

        let guide_end = app.document.node_position(guide).unwrap();
        let outer_end = app.document.node_position(outer).unwrap();
        let guide_delta = (guide_end.0 - guide_start.0, guide_end.1 - guide_start.1);
        let outer_delta = (outer_end.0 - outer_start.0, outer_end.1 - outer_start.1);
        assert_eq!(guide_delta, outer_delta);
        assert_ne!(guide_delta, (0.0, 0.0));
    }

    #[test]
    fn mouse_drag_on_empty_space_marquee_selects_multiple_nodes() {
        let mut harness = GraphInputHarness::new();
        let guide = layer_id(&harness.app, "Circle guide");
        let outer = layer_id(&harness.app, "Outer coils");
        let border = layer_id(&harness.app, "Outer border");
        harness.app.clear_node_selection();
        let start = harness.graph_pos(-20.0, -20.0);
        let end = harness.graph_pos(430.0, 92.0);

        harness.move_pointer(start, egui::Modifiers::NONE);
        harness.press(start, egui::Modifiers::NONE);
        harness.move_pointer(end, egui::Modifiers::NONE);
        harness.release(end, egui::Modifiers::NONE);

        assert!(harness.app.node_is_selected(guide));
        assert!(harness.app.node_is_selected(outer));
        assert!(!harness.app.node_is_selected(border));
        assert_eq!(harness.app.graph_pan, egui::Vec2::ZERO);
    }

    #[test]
    fn mouse_marquee_paints_the_selection_rectangle_count_and_selected_nodes() {
        let mut harness = GraphInputHarness::new();
        let guide = layer_id(&harness.app, "Circle guide");
        harness.app.clear_node_selection();
        let start = harness.graph_pos(-20.0, -20.0);
        let end = harness.graph_pos(430.0, 92.0);

        harness.move_pointer(start, egui::Modifiers::NONE);
        harness.press(start, egui::Modifiers::NONE);
        harness.move_pointer(end, egui::Modifiers::NONE);

        let marquee_fill = Color32::from_rgba_unmultiplied(104, 166, 255, 18);
        assert!(harness.shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(shape)
                    if shape.fill == marquee_fill && shape.rect.width() > 300.0
            )
        }));
        assert!(harness.shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Text(shape) if shape.galley.job.text == "2 nodes"
            )
        }));

        harness.release(end, egui::Modifiers::NONE);

        let graph_rect = harness.graph_rect.unwrap();
        let guide_rect = harness.app.graph_node_rect(
            graph_rect,
            harness.app.document.layer(guide).expect("guide layer"),
        );
        let selected_fill = Color32::from_rgb(24, 42, 62);
        assert!(harness.shapes.iter().any(|clipped| {
            matches!(
                &clipped.shape,
                egui::Shape::Rect(shape) if shape.fill == selected_fill && shape.rect == guide_rect
            )
        }));
    }

    #[test]
    fn mouse_shift_drag_adds_marquee_nodes_to_the_selection() {
        let mut harness = GraphInputHarness::new();
        let guide = layer_id(&harness.app, "Circle guide");
        let outer = layer_id(&harness.app, "Outer coils");
        let border = layer_id(&harness.app, "Outer border");
        harness.app.select_single_node(border);
        let start = harness.graph_pos(-20.0, -20.0);
        let end = harness.graph_pos(430.0, 92.0);

        harness.move_pointer(start, egui::Modifiers::SHIFT);
        harness.press(start, egui::Modifiers::SHIFT);
        harness.move_pointer(end, egui::Modifiers::SHIFT);
        harness.release(end, egui::Modifiers::SHIFT);

        assert!(harness.app.node_is_selected(guide));
        assert!(harness.app.node_is_selected(outer));
        assert!(harness.app.node_is_selected(border));
    }

    #[test]
    fn mouse_shift_click_toggles_nodes_in_the_selection() {
        let mut harness = GraphInputHarness::new();
        let guide = layer_id(&harness.app, "Circle guide");
        let outer = layer_id(&harness.app, "Outer coils");
        let (outer_x, outer_y) = harness.app.document.node_position(outer).unwrap();
        let outer_body = harness.graph_pos(outer_x + 20.0, outer_y + 12.0);
        harness.app.select_single_node(guide);

        harness.move_pointer(outer_body, egui::Modifiers::SHIFT);
        harness.press(outer_body, egui::Modifiers::SHIFT);
        harness.release(outer_body, egui::Modifiers::SHIFT);

        assert!(harness.app.node_is_selected(guide));
        assert!(harness.app.node_is_selected(outer));

        harness.move_pointer(outer_body, egui::Modifiers::SHIFT);
        harness.press(outer_body, egui::Modifiers::SHIFT);
        harness.release(outer_body, egui::Modifiers::SHIFT);

        assert!(harness.app.node_is_selected(guide));
        assert!(!harness.app.node_is_selected(outer));
    }

    #[test]
    fn mouse_dragging_one_selected_node_moves_the_group() {
        let mut harness = GraphInputHarness::new();
        let guide = layer_id(&harness.app, "Circle guide");
        let outer = layer_id(&harness.app, "Outer coils");
        let guide_start = harness.app.document.node_position(guide).unwrap();
        let outer_start = harness.app.document.node_position(outer).unwrap();
        harness.app.select_single_node(guide);
        harness.app.toggle_node_selection(outer);
        let start = harness.graph_pos(guide_start.0 + 20.0, guide_start.1 + 12.0);
        let end = start + egui::vec2(37.0, 23.0);

        harness.move_pointer(start, egui::Modifiers::NONE);
        harness.press(start, egui::Modifiers::NONE);
        harness.move_pointer(end, egui::Modifiers::NONE);
        harness.release(end, egui::Modifiers::NONE);

        let guide_end = harness.app.document.node_position(guide).unwrap();
        let outer_end = harness.app.document.node_position(outer).unwrap();
        let guide_delta = (guide_end.0 - guide_start.0, guide_end.1 - guide_start.1);
        let outer_delta = (outer_end.0 - outer_start.0, outer_end.1 - outer_start.1);
        assert_eq!(guide_delta, outer_delta);
        assert_ne!(guide_delta, (0.0, 0.0));
    }

    #[test]
    fn mouse_alt_or_right_drag_pans_instead_of_selecting() {
        let mut harness = GraphInputHarness::new();
        harness.app.clear_node_selection();
        let start = harness.graph_pos(-120.0, -80.0);
        let end = start + egui::vec2(32.0, 18.0);

        harness.move_pointer(start, egui::Modifiers::ALT);
        harness.press_with(start, egui::PointerButton::Primary, egui::Modifiers::ALT);
        harness.move_pointer(end, egui::Modifiers::ALT);
        harness.release_with(end, egui::PointerButton::Primary, egui::Modifiers::ALT);

        assert!(harness.app.graph_pan.length() > 10.0);
        assert_eq!(harness.app.selected_node_count(), 0);

        harness.app.graph_pan = egui::Vec2::ZERO;
        harness.move_pointer(start, egui::Modifiers::NONE);
        harness.press_with(start, egui::PointerButton::Secondary, egui::Modifiers::NONE);
        harness.move_pointer(end, egui::Modifiers::NONE);
        harness.release_with(end, egui::PointerButton::Secondary, egui::Modifiers::NONE);

        assert!(harness.app.graph_pan.length() > 10.0);
        assert_eq!(harness.app.selected_node_count(), 0);
    }

    #[test]
    fn space_drag_pans_the_recipe_map_even_from_a_node() {
        let mut harness = GraphInputHarness::new();
        let guide = layer_id(&harness.app, "Circle guide");
        let guide_start = harness.app.document.node_position(guide).unwrap();
        harness.app.clear_node_selection();
        let start = harness.graph_pos(guide_start.0 + 20.0, guide_start.1 + 12.0);
        let end = start + egui::vec2(42.0, 27.0);

        harness.key(egui::Key::Space, true);
        harness.move_pointer(start, egui::Modifiers::NONE);
        harness.press(start, egui::Modifiers::NONE);
        harness.move_pointer(end, egui::Modifiers::NONE);
        harness.release(end, egui::Modifiers::NONE);
        harness.key(egui::Key::Space, false);

        assert!(harness.app.graph_pan.length() > 10.0);
        assert_eq!(harness.app.document.node_position(guide), Some(guide_start));
        assert_eq!(harness.app.selected_node_count(), 0);
    }

    #[test]
    fn scrolling_pans_the_recipe_map_without_changing_zoom() {
        let mut harness = GraphInputHarness::new();
        let position = harness.graph_pos(0.0, 0.0);
        let zoom_before = harness.app.graph_zoom;

        harness.scroll(position, egui::vec2(4.0, 3.0));

        assert_eq!(harness.app.graph_zoom, zoom_before);
        assert!((harness.app.graph_pan.x - 4.0).abs() < 0.01);
        assert!((harness.app.graph_pan.y - 3.0).abs() < 0.01);
    }

    #[test]
    fn pinch_zooms_the_recipe_map_around_the_pointer() {
        let mut harness = GraphInputHarness::new();
        let graph_rect = harness.graph_rect.unwrap();
        let position = harness.graph_pos(80.0, 40.0);
        let before = harness.app.screen_to_graph(graph_rect, position);

        harness.pinch(position, 1.25);

        assert!((harness.app.graph_zoom - 1.25).abs() < 0.001);
        let after = harness.app.screen_to_graph(graph_rect, position);
        assert!((after.0 - before.0).abs() < 0.01);
        assert!((after.1 - before.1).abs() < 0.01);
    }
}
