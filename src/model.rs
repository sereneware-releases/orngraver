use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

pub type LayerId = u64;

pub const INK_BLUE: [u8; 4] = [38, 76, 142, 255];
pub const INK_ORANGE: [u8; 4] = [221, 111, 66, 255];
pub const INK_TEAL: [u8; 4] = [31, 128, 128, 255];
pub const INK_VIOLET: [u8; 4] = [119, 73, 145, 255];
pub const INK_GRAY: [u8; 4] = [110, 116, 124, 255];
pub const PAPER: [u8; 4] = [252, 250, 245, 255];

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Document {
    pub width: f32,
    pub height: f32,
    pub background: [u8; 4],
    pub layers: Vec<Layer>,
    pub next_layer_id: LayerId,
    pub node_positions: Vec<NodePosition>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct NodePosition {
    pub layer_id: LayerId,
    pub x: f32,
    pub y: f32,
}

impl Default for Document {
    fn default() -> Self {
        Self {
            width: 640.0,
            height: 640.0,
            background: PAPER,
            layers: Vec::new(),
            next_layer_id: 1,
            node_positions: Vec::new(),
        }
    }
}

fn dependency_depths(document: &Document) -> HashMap<LayerId, usize> {
    fn depth_for(
        id: LayerId,
        document: &Document,
        memo: &mut HashMap<LayerId, usize>,
        visiting: &mut HashSet<LayerId>,
    ) -> usize {
        if let Some(depth) = memo.get(&id) {
            return *depth;
        }
        if !visiting.insert(id) {
            return 0;
        }
        let Some(layer) = document.layer(id) else {
            visiting.remove(&id);
            return 0;
        };
        let inputs: Vec<LayerId> = match &layer.source {
            Source::Guide(_) => Vec::new(),
            Source::Motion(motion) => [motion.parent, motion.direction]
                .into_iter()
                .flatten()
                .collect(),
            Source::Fill(fill) => [fill.first, fill.second].into_iter().flatten().collect(),
        };
        let depth = if inputs.is_empty() {
            match &layer.source {
                Source::Guide(_) => 0,
                Source::Motion(_) | Source::Fill(_) => 1,
            }
        } else {
            inputs
                .into_iter()
                .map(|input| depth_for(input, document, memo, visiting))
                .max()
                .unwrap_or(0)
                + 1
        };
        visiting.remove(&id);
        memo.insert(id, depth);
        depth
    }

    let mut memo = HashMap::new();
    for layer in &document.layers {
        let mut visiting = HashSet::new();
        depth_for(layer.id, document, &mut memo, &mut visiting);
    }
    memo
}

impl Document {
    pub fn blank() -> Self {
        let mut doc = Self::default();
        let guide = Guide {
            width: 160.0,
            height: 160.0,
            ..Guide::default()
        };
        let id = doc.add_layer(Layer::new(0, "Circle guide", Source::Guide(guide)));
        if let Some(layer) = doc.layer_mut(id) {
            layer.color = INK_GRAY;
            layer.stroke_width = 0.5;
        }
        doc
    }

    pub fn add_layer(&mut self, mut layer: Layer) -> LayerId {
        let position = self.position_for_new_source(&layer.source);
        let id = self.next_layer_id;
        self.next_layer_id += 1;
        layer.id = id;
        self.layers.push(layer);
        self.node_positions.push(NodePosition {
            layer_id: id,
            x: position.0,
            y: position.1,
        });
        id
    }

    pub fn node_position(&self, id: LayerId) -> Option<(f32, f32)> {
        self.node_positions
            .iter()
            .find(|position| position.layer_id == id)
            .map(|position| (position.x, position.y))
    }

    pub fn set_node_position(&mut self, id: LayerId, x: f32, y: f32) {
        if let Some(position) = self
            .node_positions
            .iter_mut()
            .find(|position| position.layer_id == id)
        {
            position.x = x;
            position.y = y;
        } else {
            self.node_positions
                .push(NodePosition { layer_id: id, x, y });
        }
    }

    pub fn ensure_node_positions(&mut self) {
        self.node_positions.retain(|position| {
            self.layers
                .iter()
                .any(|layer| layer.id == position.layer_id)
        });
        let ids: Vec<LayerId> = self.layers.iter().map(|layer| layer.id).collect();
        for id in ids {
            if self.node_position(id).is_some() {
                continue;
            }
            let Some(layer) = self.layer(id) else {
                continue;
            };
            let source = layer.source.clone();
            let (x, y) = self.position_for_new_source(&source);
            self.node_positions
                .push(NodePosition { layer_id: id, x, y });
        }
    }

    pub fn auto_arrange_nodes(&mut self) {
        const COLUMN_GAP: f32 = 236.0;
        const ROW_GAP: f32 = 116.0;
        let depths = dependency_depths(self);
        let mut columns: HashMap<usize, Vec<LayerId>> = HashMap::new();
        for layer in &self.layers {
            let depth = depths.get(&layer.id).copied().unwrap_or(0);
            columns.entry(depth).or_default().push(layer.id);
        }
        self.node_positions.clear();
        for (depth, mut ids) in columns {
            ids.sort_unstable();
            for (row, id) in ids.into_iter().enumerate() {
                self.node_positions.push(NodePosition {
                    layer_id: id,
                    x: depth as f32 * COLUMN_GAP,
                    y: row as f32 * ROW_GAP,
                });
            }
        }
    }

    fn position_for_new_source(&self, source: &Source) -> (f32, f32) {
        const COLUMN_GAP: f32 = 236.0;
        let dependency_position = |id: Option<LayerId>| id.and_then(|id| self.node_position(id));
        let kind_count = |wanted: fn(&Source) -> bool| {
            self.layers
                .iter()
                .filter(|layer| wanted(&layer.source))
                .count() as f32
                * 116.0
        };
        let guide_y = kind_count(|source| matches!(source, Source::Guide(_)));
        let motion_y = kind_count(|source| matches!(source, Source::Motion(_)));
        let fill_y = kind_count(|source| matches!(source, Source::Fill(_)));
        let (x, y) = match source {
            Source::Guide(_) => (0.0, guide_y),
            Source::Motion(motion) => {
                let parent = dependency_position(motion.parent);
                let direction = dependency_position(motion.direction);
                match (parent, direction) {
                    (Some((x, y)), Some((direction_x, _))) => (x.max(direction_x) + COLUMN_GAP, y),
                    (Some((x, y)), None) => (x + COLUMN_GAP, y),
                    (None, Some((x, y))) => (x + COLUMN_GAP, y),
                    (None, None) => (COLUMN_GAP, motion_y),
                }
            }
            Source::Fill(fill) => {
                let first = dependency_position(fill.first);
                let second = dependency_position(fill.second);
                match (first, second) {
                    (Some((first_x, first_y)), Some((second_x, second_y))) => (
                        first_x.max(second_x) + COLUMN_GAP,
                        (first_y + second_y) * 0.5,
                    ),
                    (Some((x, y)), None) | (None, Some((x, y))) => (x + COLUMN_GAP, y),
                    (None, None) => (COLUMN_GAP * 2.0, fill_y),
                }
            }
        };
        self.free_node_position_near(x, y)
    }

    fn free_node_position_near(&self, x: f32, y: f32) -> (f32, f32) {
        const ROW_GAP: f32 = 116.0;
        for row in 0..80 {
            let candidate_y = y + row as f32 * ROW_GAP;
            let occupied = self.node_positions.iter().any(|position| {
                (position.x - x).abs() < 150.0 && (position.y - candidate_y).abs() < 76.0
            });
            if !occupied {
                return (x, candidate_y);
            }
        }
        (x, y + 80.0 * ROW_GAP)
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|layer| layer.id == id)
    }

    pub fn remove_layer(&mut self, id: LayerId) {
        self.layers.retain(|layer| layer.id != id);
        self.node_positions
            .retain(|position| position.layer_id != id);
        for layer in &mut self.layers {
            match &mut layer.source {
                Source::Motion(motion) => {
                    if motion.parent == Some(id) {
                        motion.parent = None;
                    }
                    if motion.direction == Some(id) {
                        motion.direction = None;
                    }
                }
                Source::Fill(fill) => {
                    if fill.first == Some(id) {
                        fill.first = None;
                    }
                    if fill.second == Some(id) {
                        fill.second = None;
                    }
                }
                Source::Guide(_) => {}
            }
        }
    }

    pub fn duplicate_layer(&mut self, id: LayerId) -> Option<LayerId> {
        let source_layer = self.layer(id)?.clone();
        let source_position = self.node_position(id);
        let mut copy = source_layer;
        copy.name = format!("{} copy", copy.name);
        copy.id = 0;
        let copy_id = self.add_layer(copy);
        if let Some((x, y)) = source_position {
            self.set_node_position(copy_id, x + 34.0, y + 44.0);
        }
        Some(copy_id)
    }

    pub fn template(name: TemplateKind) -> Self {
        let mut document = match name {
            TemplateKind::Rosette => Self::rosette_template(),
            TemplateKind::Border => Self::border_template(),
            TemplateKind::LinearWeave => Self::linear_weave_template(),
            TemplateKind::CircularRipples => Self::circular_ripples_template(),
            TemplateKind::RadialLattice => Self::radial_lattice_template(),
            TemplateKind::SpiralMedallion => Self::spiral_medallion_template(),
            TemplateKind::Blank => Self::blank(),
        };
        document.auto_arrange_nodes();
        document
    }

    fn rosette_template() -> Self {
        let mut doc = Self {
            width: 220.0,
            height: 220.0,
            ..Self::default()
        };

        let base = doc.add_visible_layer(
            "Circle guide",
            Source::Guide(Guide::ellipse(100.0, 100.0)),
            false,
            INK_GRAY,
            0.5,
        );

        let outer = doc.add_visible_layer(
            "Outer coils",
            Source::Motion(
                Motion::new(MotionKind::Cycloid, base)
                    .frequency(6.0)
                    .phase(90.0)
                    .amplitude(8.0)
                    .side_size(5.0)
                    .base_offset(-28.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );

        let middle = doc.add_visible_layer(
            "Middle waves",
            Source::Motion(
                Motion::new(MotionKind::Sine, base)
                    .frequency(12.0)
                    .phase(90.0)
                    .amplitude(3.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );

        let inner = doc.add_visible_layer(
            "Inner coils",
            Source::Motion(
                Motion::new(MotionKind::Cycloid, base)
                    .frequency(12.0)
                    .phase(90.0)
                    .amplitude(2.0)
                    .side_size(-0.5)
                    .base_offset(30.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );

        let center = doc.add_visible_layer(
            "Center waves",
            Source::Motion(
                Motion::new(MotionKind::Sine, base)
                    .frequency(12.0)
                    .phase(90.0)
                    .amplitude(0.2)
                    .base_offset(49.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );

        let outer_edge = doc.add_visible_layer(
            "Outer border",
            Source::Motion(Motion::new(MotionKind::Offset, outer).base_offset(-7.0)),
            true,
            INK_BLUE,
            0.9,
        );

        let inner_edge = doc.add_visible_layer(
            "Inner band edge",
            Source::Motion(Motion::new(MotionKind::Offset, middle).base_offset(7.0)),
            false,
            INK_GRAY,
            0.5,
        );

        let mut border_fill = Fill::new(FillKind::Blend, outer_edge, outer);
        border_fill.ratio = 0.0;
        border_fill.first_clearance = 18.0;
        border_fill.repeat.count = 5;
        border_fill.repeat.ratio_step = 25.0;
        doc.add_visible_layer(
            "Border lace",
            Source::Fill(border_fill),
            true,
            INK_ORANGE,
            0.38,
        );

        let mut outer_fill = Fill::new(FillKind::Sine, middle, outer);
        outer_fill.frequency = 24.0;
        outer_fill.first_clearance = 2.0;
        outer_fill.second_clearance = 2.0;
        outer_fill.repeat.count = 12;
        outer_fill.repeat.phase_step = 30.0;
        doc.add_visible_layer(
            "Outer weave",
            Source::Fill(outer_fill),
            true,
            INK_BLUE,
            0.28,
        );

        let mut ring_fill = Fill::new(FillKind::Eight, inner_edge, middle);
        ring_fill.frequency = 90.0;
        ring_fill.side_size = -1.2;
        ring_fill.repeat.count = 2;
        ring_fill.repeat.phase_step = 180.0;
        doc.add_visible_layer(
            "Ring ribbon",
            Source::Fill(ring_fill),
            true,
            INK_ORANGE,
            0.28,
        );

        let mut inner_fill = Fill::new(FillKind::Sine, inner, inner_edge);
        inner_fill.frequency = 12.0;
        inner_fill.first_clearance = 2.0;
        inner_fill.second_clearance = 2.0;
        inner_fill.repeat.count = 12;
        inner_fill.repeat.phase_step = 30.0;
        doc.add_visible_layer(
            "Inner weave",
            Source::Fill(inner_fill),
            true,
            INK_BLUE,
            0.28,
        );

        let mut center_fill = Fill::new(FillKind::Blend, center, inner);
        center_fill.repeat.count = 15;
        center_fill.repeat.ratio_step = 100.0 / 14.0;
        doc.add_visible_layer(
            "Center lace",
            Source::Fill(center_fill),
            true,
            INK_ORANGE,
            0.28,
        );

        doc
    }

    fn border_template() -> Self {
        let mut doc = Self {
            width: 760.0,
            height: 190.0,
            ..Self::default()
        };
        let mut line = Guide::line(720.0);
        line.center_y = -22.0;
        let base = doc.add_visible_layer("Border guide", Source::Guide(line), false, INK_GRAY, 0.5);

        let top = doc.add_visible_layer(
            "Top waves",
            Source::Motion(
                Motion::new(MotionKind::Sine, base)
                    .frequency(12.0)
                    .phase(90.0)
                    .amplitude(6.0)
                    .base_offset(40.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );
        let middle = doc.add_visible_layer(
            "Middle waves",
            Source::Motion(
                Motion::new(MotionKind::Sine, base)
                    .frequency(24.0)
                    .phase(90.0)
                    .amplitude(2.0)
                    .base_offset(22.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );
        let bottom = doc.add_visible_layer(
            "Bottom waves",
            Source::Motion(
                Motion::new(MotionKind::Sine, base)
                    .frequency(36.0)
                    .phase(90.0)
                    .amplitude(2.0)
                    .base_offset(10.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );

        let mut top_fill = Fill::new(FillKind::Sine, middle, top);
        top_fill.frequency = 36.0;
        top_fill.first_clearance = 3.0;
        top_fill.second_clearance = 3.0;
        top_fill.repeat.count = 8;
        top_fill.repeat.phase_step = 45.0;
        doc.add_visible_layer("Top weave", Source::Fill(top_fill), true, INK_BLUE, 0.3);

        let mut lower_fill = Fill::new(FillKind::Sine, bottom, middle);
        lower_fill.frequency = 36.0;
        lower_fill.repeat.count = 8;
        lower_fill.repeat.phase_step = 45.0;
        doc.add_visible_layer(
            "Lower weave",
            Source::Fill(lower_fill),
            true,
            INK_ORANGE,
            0.3,
        );

        let mut bottom_fill = Fill::new(FillKind::Blend, base, bottom);
        bottom_fill.first_clearance = 4.0;
        bottom_fill.second_clearance = 4.0;
        bottom_fill.repeat.count = 6;
        bottom_fill.repeat.ratio_step = 20.0;
        doc.add_visible_layer(
            "Bottom lace",
            Source::Fill(bottom_fill),
            true,
            INK_BLUE,
            0.32,
        );

        doc
    }

    fn linear_weave_template() -> Self {
        let mut doc = Self {
            width: 760.0,
            height: 520.0,
            ..Self::default()
        };
        let mut line = Guide::line(760.0);
        line.center_y = -250.0;
        line.repeat.count = 73;
        line.repeat.dy = 7.0;
        let base = doc.add_visible_layer("Weave guide", Source::Guide(line), false, INK_GRAY, 0.5);

        let mut first = Motion::new(MotionKind::Sine, base);
        first.frequency = 48.0;
        first.amplitude = 6.0;
        doc.add_visible_layer("Blue weave", Source::Motion(first), true, INK_BLUE, 0.32);

        let mut second = Motion::new(MotionKind::Cycloid, base);
        second.frequency = 48.0;
        second.phase = 180.0;
        second.amplitude = 6.0;
        second.side_size = -3.0;
        doc.add_visible_layer(
            "Copper weave",
            Source::Motion(second),
            true,
            INK_ORANGE,
            0.32,
        );
        doc
    }

    fn circular_ripples_template() -> Self {
        let mut doc = Self::default();
        let base = doc.add_visible_layer(
            "Center guide",
            Source::Guide(Guide::ellipse(20.0, 20.0)),
            false,
            INK_GRAY,
            0.5,
        );

        let mut ripples = Motion::new(MotionKind::Sine, base);
        ripples.frequency = 7.0;
        ripples.amplitude = 5.0;
        ripples.repeat.count = 68;
        ripples.repeat.offset_step = -4.4;
        ripples.repeat.frequency_step = 1.0;
        ripples.repeat.rotate_step = 0.45;
        doc.add_visible_layer(
            "Expanding ripples",
            Source::Motion(ripples),
            true,
            INK_BLUE,
            0.34,
        );

        let mut counter = Motion::new(MotionKind::Cycloid, base);
        counter.frequency = 9.0;
        counter.phase = 180.0;
        counter.amplitude = 3.5;
        counter.side_size = 1.5;
        counter.repeat.count = 50;
        counter.repeat.offset_step = -5.5;
        counter.repeat.frequency_step = 1.0;
        counter.repeat.rotate_step = -0.35;
        doc.add_visible_layer(
            "Counter ripples",
            Source::Motion(counter),
            true,
            INK_ORANGE,
            0.25,
        );
        doc
    }

    fn radial_lattice_template() -> Self {
        let mut doc = Self::default();
        let mut line = Guide::line(560.0);
        line.repeat.count = 36;
        line.repeat.rotate_step = 10.0;
        let base = doc.add_visible_layer("Radial guide", Source::Guide(line), false, INK_GRAY, 0.5);

        let mut rays = Motion::new(MotionKind::Sine, base);
        rays.frequency = 18.0;
        rays.amplitude = 10.0;
        doc.add_visible_layer("Blue rays", Source::Motion(rays), true, INK_BLUE, 0.34);

        let mut coils = Motion::new(MotionKind::Cycloid, base);
        coils.frequency = 18.0;
        coils.phase = 180.0;
        coils.amplitude = 10.0;
        coils.side_size = 4.0;
        doc.add_visible_layer(
            "Copper coils",
            Source::Motion(coils),
            true,
            INK_ORANGE,
            0.26,
        );
        doc
    }

    fn spiral_medallion_template() -> Self {
        let mut doc = Self {
            width: 300.0,
            height: 300.0,
            ..Self::default()
        };
        let spiral = Guide {
            shape: GuideShape::Spiral,
            rotations: 5.0,
            radius_start: 8.0,
            radius_end: 105.0,
            ..Guide::default()
        };
        let base =
            doc.add_visible_layer("Spiral guide", Source::Guide(spiral), false, INK_GRAY, 0.5);

        let first = doc.add_visible_layer(
            "Spiral coils",
            Source::Motion(
                Motion::new(MotionKind::Cycloid, base)
                    .frequency(64.0)
                    .amplitude(4.0)
                    .side_size(2.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );
        let second = doc.add_visible_layer(
            "Spiral counterwave",
            Source::Motion(
                Motion::new(MotionKind::Sine, base)
                    .frequency(64.0)
                    .phase(180.0)
                    .amplitude(4.0)
                    .base_offset(4.0),
            ),
            false,
            INK_GRAY,
            0.5,
        );

        let mut fill = Fill::new(FillKind::Sine, first, second);
        fill.frequency = 128.0;
        fill.repeat.count = 24;
        fill.repeat.phase_step = 15.0;
        doc.add_visible_layer("Spiral lace", Source::Fill(fill), true, INK_VIOLET, 0.26);
        doc.add_visible_layer(
            "Spiral outline",
            Source::Motion(Motion::new(MotionKind::Offset, first).base_offset(3.0)),
            true,
            INK_TEAL,
            0.55,
        );
        doc
    }

    fn add_visible_layer(
        &mut self,
        name: &str,
        source: Source,
        visible: bool,
        color: [u8; 4],
        stroke_width: f32,
    ) -> LayerId {
        let mut layer = Layer::new(0, name, source);
        layer.visible = visible;
        layer.color = color;
        layer.stroke_width = stroke_width;
        self.add_layer(layer)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TemplateKind {
    Rosette,
    Border,
    LinearWeave,
    CircularRipples,
    RadialLattice,
    SpiralMedallion,
    Blank,
}

impl TemplateKind {
    pub const ALL: [Self; 7] = [
        Self::Rosette,
        Self::Border,
        Self::LinearWeave,
        Self::CircularRipples,
        Self::RadialLattice,
        Self::SpiralMedallion,
        Self::Blank,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Rosette => "Rosette medallion",
            Self::Border => "Certificate border",
            Self::LinearWeave => "Linear weave",
            Self::CircularRipples => "Circular ripples",
            Self::RadialLattice => "Radial lattice",
            Self::SpiralMedallion => "Spiral medallion",
            Self::Blank => "Blank canvas",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Rosette => "Concentric woven bands around a lace center",
            Self::Border => "A linear certificate band with woven fills",
            Self::LinearWeave => "Two opposing wave trains repeated upward",
            Self::CircularRipples => "Concentric waves growing outward from a center",
            Self::RadialLattice => "Wave spokes rotated into a circular lattice",
            Self::SpiralMedallion => "Coils and lace following a spiral path",
            Self::Blank => "Start with one plain circular guide",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layer {
    pub id: LayerId,
    pub name: String,
    pub visible: bool,
    pub color: [u8; 4],
    pub stroke_width: f32,
    pub source: Source,
}

impl Default for Layer {
    fn default() -> Self {
        Self {
            id: 0,
            name: "Layer".to_string(),
            visible: true,
            color: INK_BLUE,
            stroke_width: 0.35,
            source: Source::Guide(Guide::default()),
        }
    }
}

impl Layer {
    pub fn new(id: LayerId, name: impl Into<String>, source: Source) -> Self {
        Self {
            id,
            name: name.into(),
            source,
            ..Self::default()
        }
    }

    pub fn kind_label(&self) -> &'static str {
        match &self.source {
            Source::Guide(_) => "Guide",
            Source::Motion(_) => "Movement",
            Source::Fill(_) => "Fill",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum Source {
    Guide(Guide),
    Motion(Motion),
    Fill(Fill),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum GuideShape {
    Ellipse,
    Line,
    Rectangle,
    Spiral,
}

impl GuideShape {
    pub const ALL: [Self; 4] = [Self::Ellipse, Self::Line, Self::Rectangle, Self::Spiral];

    pub fn label(self) -> &'static str {
        match self {
            Self::Ellipse => "Ellipse / circle",
            Self::Line => "Line",
            Self::Rectangle => "Rectangle",
            Self::Spiral => "Spiral",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Guide {
    pub shape: GuideShape,
    pub width: f32,
    pub height: f32,
    pub length: f32,
    pub angle: f32,
    pub center_x: f32,
    pub center_y: f32,
    pub arc_start: f32,
    pub arc_length: f32,
    pub rotations: f32,
    pub radius_start: f32,
    pub radius_end: f32,
    pub reverse: bool,
    pub repeat: Repeat,
}

impl Default for Guide {
    fn default() -> Self {
        Self {
            shape: GuideShape::Ellipse,
            width: 100.0,
            height: 100.0,
            length: 100.0,
            angle: 0.0,
            center_x: 0.0,
            center_y: 0.0,
            arc_start: 0.0,
            arc_length: 360.0,
            rotations: 1.0,
            radius_start: 0.0,
            radius_end: 100.0,
            reverse: false,
            repeat: Repeat::default(),
        }
    }
}

impl Guide {
    pub fn ellipse(width: f32, height: f32) -> Self {
        Self {
            width,
            height,
            ..Self::default()
        }
    }

    pub fn line(length: f32) -> Self {
        Self {
            shape: GuideShape::Line,
            length,
            ..Self::default()
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MotionKind {
    Sine,
    Cycloid,
    Eight,
    Saw,
    Brace,
    Spade,
    Star,
    Notch,
    Offset,
    Polygon,
}

impl MotionKind {
    pub const ALL: [Self; 10] = [
        Self::Sine,
        Self::Cycloid,
        Self::Eight,
        Self::Saw,
        Self::Brace,
        Self::Spade,
        Self::Star,
        Self::Notch,
        Self::Offset,
        Self::Polygon,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sine => "Smooth wave",
            Self::Cycloid => "Coils",
            Self::Eight => "Figure eight",
            Self::Saw => "Saw teeth",
            Self::Brace => "Brace loops",
            Self::Spade => "Petals",
            Self::Star => "Zigzag star",
            Self::Notch => "Notched steps",
            Self::Offset => "Parallel offset",
            Self::Polygon => "Polygon chords",
        }
    }

    pub fn uses_amplitude(self) -> bool {
        !matches!(self, Self::Offset | Self::Polygon)
    }

    pub fn uses_side_size(self) -> bool {
        matches!(
            self,
            Self::Cycloid | Self::Eight | Self::Saw | Self::Brace | Self::Spade
        )
    }

    pub fn uses_frequency(self) -> bool {
        !matches!(self, Self::Offset)
    }

    pub fn uses_rhythm_effects(self) -> bool {
        matches!(
            self,
            Self::Sine | Self::Cycloid | Self::Eight | Self::Saw | Self::Brace
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Motion {
    pub parent: Option<LayerId>,
    pub direction: Option<LayerId>,
    pub kind: MotionKind,
    pub frequency: f32,
    pub phase: f32,
    pub amplitude: f32,
    pub side_size: f32,
    pub base_offset: f32,
    pub directional_offset: f32,
    pub directional_angle: f32,
    pub freq_mod_periods: f32,
    pub freq_mod_phase: f32,
    pub freq_mod_amount: f32,
    #[serde(alias = "symmetry_fragments")]
    pub symmetry_frequency: f32,
    pub symmetry_phase: f32,
    pub repeat: Repeat,
}

impl Default for Motion {
    fn default() -> Self {
        Self {
            parent: None,
            direction: None,
            kind: MotionKind::Sine,
            frequency: 1.0,
            phase: 0.0,
            amplitude: 1.0,
            side_size: 0.0,
            base_offset: 0.0,
            directional_offset: 0.0,
            directional_angle: 0.0,
            freq_mod_periods: 0.0,
            freq_mod_phase: 0.0,
            freq_mod_amount: 0.0,
            symmetry_frequency: 0.0,
            symmetry_phase: 0.0,
            repeat: Repeat::default(),
        }
    }
}

impl Motion {
    pub fn new(kind: MotionKind, parent: LayerId) -> Self {
        Self {
            kind,
            parent: Some(parent),
            ..Self::default()
        }
    }

    pub fn frequency(mut self, value: f32) -> Self {
        self.frequency = value;
        self
    }

    pub fn phase(mut self, value: f32) -> Self {
        self.phase = value;
        self
    }

    pub fn amplitude(mut self, value: f32) -> Self {
        self.amplitude = value;
        self
    }

    pub fn side_size(mut self, value: f32) -> Self {
        self.side_size = value;
        self
    }

    pub fn base_offset(mut self, value: f32) -> Self {
        self.base_offset = value;
        self
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum FillKind {
    Sine,
    Cycloid,
    Eight,
    Saw,
    Brace,
    Spade,
    Star,
    Notch,
    Blend,
}

impl FillKind {
    pub const ALL: [Self; 9] = [
        Self::Sine,
        Self::Cycloid,
        Self::Eight,
        Self::Saw,
        Self::Brace,
        Self::Spade,
        Self::Star,
        Self::Notch,
        Self::Blend,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Sine => "Smooth weave",
            Self::Cycloid => "Coiled weave",
            Self::Eight => "Figure-eight weave",
            Self::Saw => "Saw weave",
            Self::Brace => "Brace weave",
            Self::Spade => "Petal weave",
            Self::Star => "Zigzag fill",
            Self::Notch => "Notched fill",
            Self::Blend => "Blend / morph",
        }
    }

    pub fn uses_frequency(self) -> bool {
        !matches!(self, Self::Blend)
    }

    pub fn uses_side_size(self) -> bool {
        matches!(
            self,
            Self::Cycloid | Self::Eight | Self::Saw | Self::Brace | Self::Spade
        )
    }

    pub fn uses_rhythm_effects(self) -> bool {
        matches!(
            self,
            Self::Sine | Self::Cycloid | Self::Eight | Self::Saw | Self::Brace
        )
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fill {
    pub first: Option<LayerId>,
    pub second: Option<LayerId>,
    pub kind: FillKind,
    pub frequency: f32,
    pub phase: f32,
    pub side_size: f32,
    pub ratio: f32,
    pub first_clearance: f32,
    pub second_clearance: f32,
    pub freq_mod_periods: f32,
    pub freq_mod_phase: f32,
    pub freq_mod_amount: f32,
    #[serde(alias = "symmetry_fragments")]
    pub symmetry_frequency: f32,
    pub symmetry_phase: f32,
    pub repeat: Repeat,
}

impl Default for Fill {
    fn default() -> Self {
        Self {
            first: None,
            second: None,
            kind: FillKind::Sine,
            frequency: 1.0,
            phase: 0.0,
            side_size: 0.0,
            ratio: 0.0,
            first_clearance: 0.0,
            second_clearance: 0.0,
            freq_mod_periods: 0.0,
            freq_mod_phase: 0.0,
            freq_mod_amount: 0.0,
            symmetry_frequency: 0.0,
            symmetry_phase: 0.0,
            repeat: Repeat::default(),
        }
    }
}

impl Fill {
    pub fn new(kind: FillKind, first: LayerId, second: LayerId) -> Self {
        Self {
            kind,
            first: Some(first),
            second: Some(second),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Repeat {
    pub count: u32,
    pub dx: f32,
    pub dy: f32,
    pub rotate_step: f32,
    pub scale_step: f32,
    pub frequency_step: f32,
    pub phase_step: f32,
    pub amplitude_step: f32,
    pub side_step: f32,
    pub offset_step: f32,
    pub directional_offset_step: f32,
    pub direction_angle_step: f32,
    pub first_clearance_step: f32,
    pub second_clearance_step: f32,
    pub ratio_step: f32,
    pub symmetry_frequency_step: f32,
    pub symmetry_phase_step: f32,
    pub freq_mod_periods_step: f32,
    pub freq_mod_phase_step: f32,
    pub freq_mod_amount_step: f32,
}

impl Default for Repeat {
    fn default() -> Self {
        Self {
            count: 1,
            dx: 0.0,
            dy: 0.0,
            rotate_step: 0.0,
            scale_step: 0.0,
            frequency_step: 0.0,
            phase_step: 0.0,
            amplitude_step: 0.0,
            side_step: 0.0,
            offset_step: 0.0,
            directional_offset_step: 0.0,
            direction_angle_step: 0.0,
            first_clearance_step: 0.0,
            second_clearance_step: 0.0,
            ratio_step: 0.0,
            symmetry_frequency_step: 0.0,
            symmetry_phase_step: 0.0,
            freq_mod_periods_step: 0.0,
            freq_mod_phase_step: 0.0,
            freq_mod_amount_step: 0.0,
        }
    }
}

impl Repeat {
    pub fn clear_motion_steps(&mut self) {
        self.frequency_step = 0.0;
        self.phase_step = 0.0;
        self.amplitude_step = 0.0;
        self.side_step = 0.0;
        self.offset_step = 0.0;
        self.directional_offset_step = 0.0;
        self.direction_angle_step = 0.0;
        self.first_clearance_step = 0.0;
        self.second_clearance_step = 0.0;
        self.ratio_step = 0.0;
        self.symmetry_frequency_step = 0.0;
        self.symmetry_phase_step = 0.0;
        self.freq_mod_periods_step = 0.0;
        self.freq_mod_phase_step = 0.0;
        self.freq_mod_amount_step = 0.0;
    }

    pub fn clear_geometry_steps(&mut self) {
        self.dx = 0.0;
        self.dy = 0.0;
        self.rotate_step = 0.0;
        self.scale_step = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_have_a_position_for_every_node() {
        for template in TemplateKind::ALL {
            let document = Document::template(template);
            assert_eq!(
                document.node_positions.len(),
                document.layers.len(),
                "{} has missing node positions",
                template.label()
            );
            for layer in &document.layers {
                assert!(
                    document.node_position(layer.id).is_some(),
                    "{} is missing {}",
                    template.label(),
                    layer.name
                );
            }
        }
    }

    #[test]
    fn automatic_node_layout_avoids_exact_overlap() {
        let document = Document::template(TemplateKind::Rosette);
        for (index, first) in document.node_positions.iter().enumerate() {
            for second in document.node_positions.iter().skip(index + 1) {
                let close_x = (first.x - second.x).abs() < 150.0;
                let close_y = (first.y - second.y).abs() < 76.0;
                assert!(
                    !(close_x && close_y),
                    "nodes {:?} and {:?} overlap",
                    first,
                    second
                );
            }
        }
    }

    #[test]
    fn auto_arrange_is_independent_of_paint_order() {
        let mut document = Document::template(TemplateKind::Rosette);
        document.auto_arrange_nodes();
        let expected: Vec<(LayerId, (f32, f32))> = document
            .layers
            .iter()
            .map(|layer| (layer.id, document.node_position(layer.id).unwrap()))
            .collect();

        document.layers.reverse();
        document.auto_arrange_nodes();

        for (id, position) in expected {
            assert_eq!(document.node_position(id), Some(position));
        }
    }

    #[test]
    fn saved_projects_without_a_node_layout_can_be_repaired() {
        let mut document = Document::template(TemplateKind::Border);
        document.node_positions.clear();
        let mut value = serde_json::to_value(&document).unwrap();
        value.as_object_mut().unwrap().remove("node_positions");
        let mut loaded: Document = serde_json::from_value(value).unwrap();
        assert!(loaded.node_positions.is_empty());
        loaded.ensure_node_positions();
        assert_eq!(loaded.node_positions.len(), loaded.layers.len());
    }

    #[test]
    fn older_integer_symmetry_fragments_load_as_frequency() {
        let motion: Motion = serde_json::from_str(r#"{"symmetry_fragments":2}"#).unwrap();
        assert_eq!(motion.symmetry_frequency, 2.0);
        let fill: Fill = serde_json::from_str(r#"{"symmetry_fragments":2.5}"#).unwrap();
        assert_eq!(fill.symmetry_frequency, 2.5);
    }

    #[test]
    fn older_repeat_settings_without_translation_and_edge_steps_load_with_zero_steps() {
        let repeat: Repeat =
            serde_json::from_str(r#"{"count":3,"frequency_step":2.0,"phase_step":15.0}"#).unwrap();
        assert_eq!(repeat.count, 3);
        assert_eq!(repeat.frequency_step, 2.0);
        assert_eq!(repeat.phase_step, 15.0);
        assert_eq!(repeat.directional_offset_step, 0.0);
        assert_eq!(repeat.direction_angle_step, 0.0);
        assert_eq!(repeat.first_clearance_step, 0.0);
        assert_eq!(repeat.second_clearance_step, 0.0);
        assert_eq!(repeat.symmetry_frequency_step, 0.0);
        assert_eq!(repeat.symmetry_phase_step, 0.0);
        assert_eq!(repeat.freq_mod_periods_step, 0.0);
        assert_eq!(repeat.freq_mod_phase_step, 0.0);
        assert_eq!(repeat.freq_mod_amount_step, 0.0);
    }
}
