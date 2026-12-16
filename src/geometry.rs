use crate::model::{
    Document, Fill, FillKind, Guide, GuideShape, LayerId, Motion, MotionKind, Repeat, Source,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const TAU: f32 = std::f32::consts::TAU;
const MAX_PATHS_PER_LAYER: usize = 1600;
const MAX_POINTS_PER_LAYER: usize = 900_000;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct P2 {
    pub x: f32,
    pub y: f32,
}

impl P2 {
    pub fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn zero() -> Self {
        Self::new(0.0, 0.0)
    }

    pub fn length(self) -> f32 {
        (self.x * self.x + self.y * self.y).sqrt()
    }

    pub fn normalized(self) -> Self {
        let len = self.length();
        if len > 1e-6 {
            Self::new(self.x / len, self.y / len)
        } else {
            Self::new(1.0, 0.0)
        }
    }

    pub fn rotate(self, radians: f32) -> Self {
        let (s, c) = radians.sin_cos();
        Self::new(self.x * c - self.y * s, self.x * s + self.y * c)
    }

    pub fn left_normal(self) -> Self {
        Self::new(-self.y, self.x)
    }

    pub fn lerp(self, other: Self, t: f32) -> Self {
        self + (other - self) * t
    }
}

impl std::ops::Add for P2 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl std::ops::Sub for P2 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl std::ops::Mul<f32> for P2 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

#[derive(Clone, Debug)]
pub struct EvaluatedPath {
    pub points: Vec<P2>,
    pub closed: bool,
    pub base_center: P2,
}

impl EvaluatedPath {
    fn new(points: Vec<P2>, closed: bool, base_center: P2) -> Self {
        Self {
            points,
            closed,
            base_center,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GeometryOutput {
    pub layers: HashMap<LayerId, Vec<EvaluatedPath>>,
    pub warnings: Vec<String>,
}

pub fn evaluate_document(doc: &Document) -> GeometryOutput {
    let mut output = GeometryOutput::default();
    let mut cache = HashMap::new();
    let mut visiting = HashSet::new();

    for layer in &doc.layers {
        let paths = eval_layer(
            layer.id,
            doc,
            &mut cache,
            &mut visiting,
            &mut output.warnings,
        );
        output.layers.insert(layer.id, paths);
    }

    output
}

fn eval_layer(
    id: LayerId,
    doc: &Document,
    cache: &mut HashMap<LayerId, Vec<EvaluatedPath>>,
    visiting: &mut HashSet<LayerId>,
    warnings: &mut Vec<String>,
) -> Vec<EvaluatedPath> {
    if let Some(paths) = cache.get(&id) {
        return paths.clone();
    }
    let Some(layer) = doc.layer(id) else {
        return Vec::new();
    };
    if !visiting.insert(id) {
        let warning = format!(
            "{} is part of a circular reference; it was not drawn",
            layer.name
        );
        if !warnings.contains(&warning) {
            warnings.push(warning);
        }
        return Vec::new();
    }

    let paths = match &layer.source {
        Source::Guide(guide) => eval_guide(guide),
        Source::Motion(motion) => {
            let parent_paths = motion
                .parent
                .map(|parent| eval_layer(parent, doc, cache, visiting, warnings))
                .unwrap_or_default();
            let direction_paths = motion
                .direction
                .map(|direction| eval_layer(direction, doc, cache, visiting, warnings))
                .unwrap_or_default();
            if parent_paths.is_empty() {
                Vec::new()
            } else {
                eval_motion(motion, &parent_paths, direction_paths.as_slice())
            }
        }
        Source::Fill(fill) => {
            let first_paths = fill
                .first
                .map(|parent| eval_layer(parent, doc, cache, visiting, warnings))
                .unwrap_or_default();
            let second_paths = fill
                .second
                .map(|parent| eval_layer(parent, doc, cache, visiting, warnings))
                .unwrap_or_default();
            if first_paths.is_empty() || second_paths.is_empty() {
                Vec::new()
            } else {
                eval_fill(fill, &first_paths, &second_paths)
            }
        }
    };

    visiting.remove(&id);
    cache.insert(id, paths.clone());
    paths
}

fn eval_guide(guide: &Guide) -> Vec<EvaluatedPath> {
    let count = guide.repeat.count.max(1) as usize;
    let mut result = Vec::new();
    for copy in 0..count {
        let mut path = guide_path(guide, 1600);
        let pivot = P2::new(guide.center_x, guide.center_y);
        apply_repeat_geometry(&mut path.points, &guide.repeat, copy, pivot);
        path.base_center = repeat_transformed_pivot(&guide.repeat, copy, pivot);
        result.push(path);
        if reached_cap(&result) {
            break;
        }
    }
    result
}

fn guide_path(guide: &Guide, samples: usize) -> EvaluatedPath {
    let direction = if guide.reverse { -1.0 } else { 1.0 };
    let mut points = Vec::with_capacity(samples);
    match guide.shape {
        GuideShape::Ellipse => {
            let closed = is_full_turn(guide.arc_length);
            let (arc_start, arc_delta) = ellipse_arc_parameters(guide);
            for i in 0..samples {
                let t = unit_t(i, samples, closed);
                let mut angle = (arc_start + arc_delta * t) * TAU;
                if guide.reverse {
                    angle = TAU - angle;
                }
                let rx = guide.width * 0.5;
                let ry = guide.height * 0.5;
                let local =
                    P2::new(rx * angle.cos(), ry * angle.sin()).rotate(guide.angle.to_radians());
                points.push(local + P2::new(guide.center_x, guide.center_y));
            }
            EvaluatedPath::new(
                resample(&points, samples, closed),
                closed,
                P2::new(guide.center_x, guide.center_y),
            )
        }
        GuideShape::Line => {
            let half = guide.length * 0.5;
            let direction_vec = P2::new(
                guide.angle.to_radians().cos(),
                guide.angle.to_radians().sin(),
            );
            let center = P2::new(guide.center_x, guide.center_y);
            let start = center - direction_vec * half;
            let end = center + direction_vec * half;
            if guide.reverse {
                EvaluatedPath::new(resample(&[end, start], samples, false), false, center)
            } else {
                EvaluatedPath::new(resample(&[start, end], samples, false), false, center)
            }
        }
        GuideShape::Rectangle => {
            let closed = is_full_turn(guide.arc_length);
            for i in 0..samples {
                let t = unit_t(i, samples, closed);
                points.push(rectangle_point(guide, direction, t));
            }
            EvaluatedPath::new(
                resample(&points, samples, closed),
                closed,
                P2::new(guide.center_x, guide.center_y),
            )
        }
        GuideShape::Spiral => {
            for i in 0..samples {
                let t = unit_t(i, samples, false);
                let theta = (guide.angle + direction * 360.0 * guide.rotations * t).to_radians();
                let radius = guide.radius_start + (guide.radius_end - guide.radius_start) * t;
                let local = P2::new(radius * theta.cos(), radius * theta.sin());
                points.push(local + P2::new(guide.center_x, guide.center_y));
            }
            EvaluatedPath::new(
                resample(&points, samples, false),
                false,
                P2::new(guide.center_x, guide.center_y),
            )
        }
    }
}

fn ellipse_decirclize(guide: &Guide, degrees: f32) -> f32 {
    let width = f64::from(guide.width.max(0.0));
    let height = f64::from(guide.height.max(0.0));
    if width <= 0.0 || height <= 0.0 {
        return degrees / 360.0;
    }
    let mut adjusted = f64::from(if guide.reverse {
        degrees + guide.angle
    } else {
        degrees - guide.angle
    });
    let mut half_turns = 0.0f64;
    while adjusted < -90.0 {
        adjusted += 180.0;
        half_turns -= std::f64::consts::PI;
    }
    while adjusted > 90.0 {
        adjusted -= 180.0;
        half_turns += std::f64::consts::PI;
    }
    (((adjusted.to_radians().tan() * (width / height)).atan() + half_turns) / std::f64::consts::TAU)
        as f32
}

fn ellipse_arc_parameters(guide: &Guide) -> (f32, f32) {
    let start = ellipse_decirclize(guide, guide.arc_start);
    if guide.arc_length <= 0.0 {
        return (start, 0.0);
    }
    let end = ellipse_decirclize(guide, guide.arc_start + guide.arc_length);
    (start, end - start)
}

fn rectangle_decirclize(guide: &Guide, degrees: f32) -> f32 {
    let width = guide.width.max(0.1);
    let height = guide.height.max(0.1);
    let hw = width * 0.5;
    let hh = height * 0.5;
    let adjusted = if guide.reverse {
        degrees + guide.angle
    } else {
        degrees - guide.angle
    };
    let whole_turns = (adjusted / 360.0).floor();
    let angle = (adjusted / 360.0 - whole_turns).rem_euclid(1.0) * TAU;
    let (sin, cos) = angle.sin_cos();
    let x_scale = if cos.abs() > 1e-7 {
        hw / cos.abs()
    } else {
        f32::INFINITY
    };
    let y_scale = if sin.abs() > 1e-7 {
        hh / sin.abs()
    } else {
        f32::INFINITY
    };
    let ray = x_scale.min(y_scale);
    let x = cos * ray;
    let y = sin * ray;

    let arc = (width / height).atan() / TAU;
    let corner = 0.25 - arc;
    let x_time_scale = if arc.abs() > 1e-6 { hw / arc } else { 0.0 };
    let y_time_scale = if corner.abs() > 1e-6 {
        hh / corner
    } else {
        0.0
    };
    let side_time = if x > hw - 0.001 && y >= 0.0 {
        y / y_time_scale
    } else if y > hh - 0.001 {
        0.25 - x / x_time_scale
    } else if x < -hw + 0.001 {
        0.5 - y / y_time_scale
    } else if y < -hh + 0.001 {
        0.75 + x / x_time_scale
    } else {
        1.0 + y / y_time_scale
    };
    whole_turns + side_time
}

fn rectangle_arc_parameters(guide: &Guide) -> (f32, f32) {
    let start = rectangle_decirclize(guide, guide.arc_start);
    if guide.arc_length <= 0.0 {
        return (start, 0.0);
    }
    let end = rectangle_decirclize(guide, guide.arc_start + guide.arc_length);
    (start, end - start)
}

fn rectangle_point_at_turn(guide: &Guide, turn: f32) -> P2 {
    let w = guide.width.max(0.1);
    let h = guide.height.max(0.1);
    let hw = w * 0.5;
    let hh = h * 0.5;

    let arc = (w / h).atan() / TAU;
    let corner = 0.25 - arc;
    let u = turn.rem_euclid(1.0);
    let x_scale = if arc.abs() > 1e-6 { hw / arc } else { 0.0 };
    let y_scale = if corner.abs() > 1e-6 {
        hh / corner
    } else {
        0.0
    };

    let (x, y) = if u < corner {
        (hw, u * y_scale)
    } else if u < 0.5 - corner {
        (-(u - 0.25) * x_scale, hh)
    } else if u < 0.5 + corner {
        (-hw, -(u - 0.5) * y_scale)
    } else if u < 1.0 - corner {
        ((u - 0.75) * x_scale, -hh)
    } else {
        (hw, (u - 1.0) * y_scale)
    };

    P2::new(x, y)
}

fn rectangle_point(guide: &Guide, _direction: f32, t: f32) -> P2 {
    let (arc_start, arc_delta) = rectangle_arc_parameters(guide);
    let mut turn = arc_start + arc_delta * t;
    if guide.reverse {
        turn = 1.0 - turn;
    }
    rectangle_point_at_turn(guide, turn).rotate(guide.angle.to_radians())
        + P2::new(guide.center_x, guide.center_y)
}

fn eval_motion(
    motion: &Motion,
    parent_paths: &[EvaluatedPath],
    direction_paths: &[EvaluatedPath],
) -> Vec<EvaluatedPath> {
    let mut result = Vec::new();
    let mut point_count = 0usize;
    let repeat_count = motion.repeat.count.max(1) as usize;
    let samples = desired_samples(motion_sampling_frequency_bound(motion, repeat_count));

    'outer: for (parent_index, parent) in parent_paths.iter().enumerate() {
        let base = resample(&parent.points, samples, parent.closed);
        let direction = if direction_paths.is_empty() {
            None
        } else {
            let direction_path = &direction_paths[parent_index.min(direction_paths.len() - 1)];
            Some((direction_path.points.as_slice(), direction_path.closed))
        };
        for copy in 0..repeat_count {
            let adjusted = adjusted_motion(motion, copy);
            let mut path = match adjusted.kind {
                MotionKind::Star => star_path(&base, parent.closed, &adjusted, direction),
                MotionKind::Notch => notch_path(&base, parent.closed, &adjusted, direction),
                MotionKind::Polygon => polygon_path(&base, parent.closed, &adjusted, direction),
                _ => continuous_motion_path(&base, parent.closed, &adjusted, direction),
            };
            let pivot = parent.base_center;
            apply_repeat_geometry(&mut path.points, &motion.repeat, copy, pivot);
            path.base_center = repeat_transformed_pivot(&motion.repeat, copy, pivot);
            point_count += path.points.len();
            result.push(path);
            if result.len() >= MAX_PATHS_PER_LAYER || point_count >= MAX_POINTS_PER_LAYER {
                break 'outer;
            }
        }
    }
    result
}

fn repeated_clamped_value(base: f32, step_value: f32, copy: usize) -> f32 {
    let mut value = base;
    for _ in 0..copy {
        value += step_value;
        if step_value != 0.0 && value < 0.0 {
            value = 0.0;
        }
    }
    value
}

fn motion_sampling_frequency_bound(motion: &Motion, repeat_count: usize) -> f32 {
    (0..repeat_count)
        .map(|copy| {
            let adjusted = adjusted_motion(motion, copy);
            adjusted.frequency.abs()
                + if adjusted.kind.uses_rhythm_effects() {
                    adjusted.freq_mod_amount.abs()
                } else {
                    0.0
                }
        })
        .fold(1.0, f32::max)
}

fn fill_sampling_frequency_bound(fill: &Fill, repeat_count: usize) -> f32 {
    (0..repeat_count)
        .map(|copy| {
            let adjusted = adjusted_fill(fill, copy);
            adjusted.frequency.abs()
                + if adjusted.kind.uses_rhythm_effects() {
                    adjusted.freq_mod_amount.abs()
                } else {
                    0.0
                }
        })
        .fold(1.0, f32::max)
}

fn adjusted_motion(motion: &Motion, copy: usize) -> Motion {
    let mut adjusted = motion.clone();
    let step = copy as f32;
    adjusted.frequency =
        repeated_clamped_value(motion.frequency, motion.repeat.frequency_step, copy);
    adjusted.phase += motion.repeat.phase_step * step;
    adjusted.amplitude += motion.repeat.amplitude_step * step;
    adjusted.side_size += motion.repeat.side_step * step;
    adjusted.base_offset += motion.repeat.offset_step * step;
    adjusted.directional_offset += motion.repeat.directional_offset_step * step;
    adjusted.directional_angle += motion.repeat.direction_angle_step * step;
    adjusted.symmetry_frequency = repeated_clamped_value(
        motion.symmetry_frequency,
        motion.repeat.symmetry_frequency_step,
        copy,
    );
    adjusted.symmetry_phase += motion.repeat.symmetry_phase_step * step;
    adjusted.freq_mod_periods = repeated_clamped_value(
        motion.freq_mod_periods,
        motion.repeat.freq_mod_periods_step,
        copy,
    );
    adjusted.freq_mod_phase += motion.repeat.freq_mod_phase_step * step;
    adjusted.freq_mod_amount += motion.repeat.freq_mod_amount_step * step;
    adjusted
}

fn continuous_motion_path(
    base: &[P2],
    closed: bool,
    motion: &Motion,
    direction: Option<(&[P2], bool)>,
) -> EvaluatedPath {
    let n = base.len();
    let rhythm_effects = motion.kind.uses_rhythm_effects();
    let mut points = Vec::with_capacity(n + 1);
    for i in 0..n {
        let t = unit_t(i, n, closed);
        let shaped_t = if rhythm_effects {
            symmetry_time(t, motion.symmetry_frequency, motion.symmetry_phase)
        } else {
            t
        };
        let (mod_periods, mod_phase, mod_amount) = if rhythm_effects {
            (
                motion.freq_mod_periods,
                motion.freq_mod_phase,
                motion.freq_mod_amount,
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        let theta = wave_theta(
            shaped_t,
            motion.frequency,
            motion.phase,
            mod_periods,
            mod_phase,
            mod_amount,
        );
        let (x, y) = motion_xy(motion.kind, theta, motion.amplitude, motion.side_size);
        let base_frame = frame_at(base, i, closed);
        let frame = frame_with_direction(base_frame, direction, t);
        points.push(place_in_frame(frame, x, y, motion));
    }
    EvaluatedPath::new(points, closed, P2::zero())
}

fn motion_xy(kind: MotionKind, theta: f32, amplitude: f32, side_size: f32) -> (f32, f32) {
    match kind {
        MotionKind::Sine => (0.0, amplitude * theta.sin()),
        MotionKind::Star | MotionKind::Notch | MotionKind::Polygon | MotionKind::Offset => {
            (0.0, 0.0)
        }
        MotionKind::Cycloid => (side_size * theta.cos(), amplitude * theta.sin()),
        MotionKind::Eight => (-side_size * (2.0 * theta).sin(), amplitude * theta.sin()),
        MotionKind::Saw => (side_size * (2.0 * theta).cos(), amplitude * theta.sin()),
        MotionKind::Brace => (
            side_size * (2.0 * theta).cos(),
            amplitude * (3.0 * theta).sin(),
        ),
        MotionKind::Spade => (side_size * theta.cos(), amplitude * triangle_wave(theta)),
    }
}

fn effective_piecewise_frequency(frequency: f32) -> f32 {
    if frequency == 0.0 {
        1.0
    } else {
        frequency
    }
}

struct PiecewiseSpec {
    frequency: f32,
    divisions: f32,
    phase_shift: f32,
    alternate_amplitude: bool,
}

fn star_path(
    base: &[P2],
    closed: bool,
    motion: &Motion,
    direction: Option<(&[P2], bool)>,
) -> EvaluatedPath {
    let frequency = effective_piecewise_frequency(motion.frequency);
    let spec = PiecewiseSpec {
        frequency,
        divisions: 2.0,
        phase_shift: (motion.phase + 90.0) / (360.0 * frequency),
        alternate_amplitude: true,
    };
    piecewise_vertex_path(base, closed, motion, direction, &spec)
}

fn notch_path(
    base: &[P2],
    closed: bool,
    motion: &Motion,
    direction: Option<(&[P2], bool)>,
) -> EvaluatedPath {
    let frequency = effective_piecewise_frequency(motion.frequency);
    let phase_shift = motion.phase / (360.0 * frequency);
    let mut points = Vec::with_capacity(base.len());
    for i in 0..base.len() {
        let t = unit_t(i, base.len(), closed);
        let index = ((t + phase_shift) * 2.0 * frequency).floor() as i64;
        let sign = if index.rem_euclid(2) == 0 { 1.0 } else { -1.0 };
        let base_frame = sample_frame(base, t, closed);
        let frame = frame_with_direction(base_frame, direction, t);
        points.push(place_in_frame(frame, 0.0, sign * motion.amplitude, motion));
    }
    EvaluatedPath::new(points, closed, P2::zero())
}

fn polygon_path(
    base: &[P2],
    closed: bool,
    motion: &Motion,
    direction: Option<(&[P2], bool)>,
) -> EvaluatedPath {
    let frequency = effective_piecewise_frequency(motion.frequency);
    let spec = PiecewiseSpec {
        frequency,
        divisions: 1.0,
        phase_shift: motion.phase / (360.0 * frequency),
        alternate_amplitude: false,
    };
    piecewise_vertex_path(base, closed, motion, direction, &spec)
}

fn piecewise_vertex_path(
    base: &[P2],
    closed: bool,
    motion: &Motion,
    direction: Option<(&[P2], bool)>,
    spec: &PiecewiseSpec,
) -> EvaluatedPath {
    if base.len() < 2 {
        return EvaluatedPath::new(base.to_vec(), closed, P2::zero());
    }
    let edge0 = spec.phase_shift * spec.divisions * spec.frequency;
    let edge1 = (1.0 + spec.phase_shift) * spec.divisions * spec.frequency;
    let first_index = (edge0.min(edge1).floor() as i32) - 1;
    let last_index = (edge0.max(edge1).ceil() as i32) + 1;
    let mut vertices = Vec::new();
    for index in first_index..=last_index {
        let t = index as f32 / (spec.divisions * spec.frequency) - spec.phase_shift;
        let base_frame = sample_frame(base, t, closed);
        let frame = frame_with_direction(base_frame, direction, t);
        let y = if spec.alternate_amplitude {
            if index.rem_euclid(2) == 0 {
                -motion.amplitude
            } else {
                motion.amplitude
            }
        } else {
            0.0
        };
        vertices.push((t, place_in_frame(frame, 0.0, y, motion)));
    }
    vertices.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut points = Vec::with_capacity(base.len());
    let mut vertex_index = 0usize;
    for i in 0..base.len() {
        let t = unit_t(i, base.len(), closed);
        while vertex_index + 2 < vertices.len() && vertices[vertex_index + 1].0 < t {
            vertex_index += 1;
        }
        let (t0, p0) = vertices[vertex_index];
        let (t1, p1) = vertices[(vertex_index + 1).min(vertices.len() - 1)];
        let span = t1 - t0;
        let u = if span.abs() > 1e-7 {
            ((t - t0) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        points.push(p0.lerp(p1, u));
    }
    EvaluatedPath::new(points, closed, P2::zero())
}

#[derive(Clone, Copy)]
struct Frame {
    point: P2,
    tangent: P2,
    normal: P2,
}

fn frame_with_direction(base_frame: Frame, direction: Option<(&[P2], bool)>, t: f32) -> Frame {
    if let Some((points, closed)) = direction {
        if points.len() > 1 {
            let direction_frame = sample_frame(points, t, closed);
            return Frame {
                point: base_frame.point,
                tangent: direction_frame.tangent,
                normal: direction_frame.normal,
            };
        }
    }
    base_frame
}

fn place_in_frame(frame: Frame, x: f32, y: f32, motion: &Motion) -> P2 {
    let angle = motion.directional_angle.to_radians();
    let (sin, cos) = angle.sin_cos();
    let local_x = x * cos - y * sin + motion.directional_offset;
    let local_y = x * sin + y * cos + motion.base_offset;
    frame.point + frame.tangent * local_x + frame.normal * local_y
}

fn eval_fill(
    fill: &Fill,
    first_paths: &[EvaluatedPath],
    second_paths: &[EvaluatedPath],
) -> Vec<EvaluatedPath> {
    let mut result = Vec::new();
    let mut point_count = 0usize;
    let repeat_count = fill.repeat.count.max(1) as usize;
    let samples = desired_samples(fill_sampling_frequency_bound(fill, repeat_count));
    let pairs = pair_instances(first_paths.len(), second_paths.len());

    'outer: for (first_index, second_index) in pairs {
        let first_source = &first_paths[first_index];
        let second_source = &second_paths[second_index];
        let closed = first_source.closed && second_source.closed;
        let first = resample(&first_source.points, samples, first_source.closed);
        let second = resample(&second_source.points, samples, second_source.closed);
        for copy in 0..repeat_count {
            let adjusted = adjusted_fill(fill, copy);
            let mut path = fill_path(&first, &second, closed, &adjusted);
            let pivot = first_source.base_center;
            apply_repeat_geometry(&mut path.points, &fill.repeat, copy, pivot);
            path.base_center = repeat_transformed_pivot(&fill.repeat, copy, pivot);
            point_count += path.points.len();
            result.push(path);
            if result.len() >= MAX_PATHS_PER_LAYER || point_count >= MAX_POINTS_PER_LAYER {
                break 'outer;
            }
        }
    }
    result
}

fn adjusted_fill(fill: &Fill, copy: usize) -> Fill {
    let mut adjusted = fill.clone();
    let step = copy as f32;
    adjusted.frequency = repeated_clamped_value(fill.frequency, fill.repeat.frequency_step, copy);
    adjusted.phase += fill.repeat.phase_step * step;
    adjusted.side_size += fill.repeat.side_step * step;
    adjusted.first_clearance += fill.repeat.first_clearance_step * step;
    adjusted.second_clearance += fill.repeat.second_clearance_step * step;
    adjusted.ratio = repeated_clamped_value(fill.ratio, fill.repeat.ratio_step, copy);
    adjusted.symmetry_frequency = repeated_clamped_value(
        fill.symmetry_frequency,
        fill.repeat.symmetry_frequency_step,
        copy,
    );
    adjusted.symmetry_phase += fill.repeat.symmetry_phase_step * step;
    adjusted.freq_mod_periods = repeated_clamped_value(
        fill.freq_mod_periods,
        fill.repeat.freq_mod_periods_step,
        copy,
    );
    adjusted.freq_mod_phase += fill.repeat.freq_mod_phase_step * step;
    adjusted.freq_mod_amount += fill.repeat.freq_mod_amount_step * step;
    adjusted
}

fn pair_instances(first_len: usize, second_len: usize) -> Vec<(usize, usize)> {
    if first_len == 0 || second_len == 0 {
        return Vec::new();
    }
    if first_len == second_len {
        return (0..first_len).map(|i| (i, i)).collect();
    }
    if first_len == 1 {
        return (0..second_len).map(|i| (0, i)).collect();
    }
    if second_len == 1 {
        return (0..first_len).map(|i| (i, 0)).collect();
    }
    let mut pairs = Vec::new();
    for first in 0..first_len {
        for second in 0..second_len {
            pairs.push((first, second));
            if pairs.len() >= 256 {
                return pairs;
            }
        }
    }
    pairs
}

fn fill_path(first: &[P2], second: &[P2], closed: bool, fill: &Fill) -> EvaluatedPath {
    let n = first.len().min(second.len());
    if n < 2 {
        return EvaluatedPath::new(Vec::new(), false, P2::zero());
    }

    let first_clear = fill.first_clearance / 100.0;
    let second_clear = fill.second_clearance / 100.0;
    let mut starts = Vec::with_capacity(n);
    let mut ends = Vec::with_capacity(n);
    let mut middles = Vec::with_capacity(n);

    for i in 0..n {
        let a = first[i];
        let b = second[i];
        let a2 = a.lerp(b, first_clear);
        let b2 = b.lerp(a, second_clear);
        starts.push(a2);
        ends.push(b2);
        middles.push(a2.lerp(b2, 0.5));
    }

    if fill.kind == FillKind::Star {
        return piecewise_star_fill_path(&starts, &ends, &middles, closed, fill);
    }

    let rhythm_effects = fill.kind.uses_rhythm_effects();
    let wave_frequency = if matches!(fill.kind, FillKind::Star | FillKind::Notch) {
        effective_piecewise_frequency(fill.frequency)
    } else {
        fill.frequency
    };
    let mut points = Vec::with_capacity(n + 1);
    for i in 0..n {
        let t = unit_t(i, n, closed);
        let shaped_t = if rhythm_effects {
            symmetry_time(t, fill.symmetry_frequency, fill.symmetry_phase)
        } else {
            t
        };
        let (mod_periods, mod_phase, mod_amount) = if rhythm_effects {
            (
                fill.freq_mod_periods,
                fill.freq_mod_phase,
                fill.freq_mod_amount,
            )
        } else {
            (0.0, 0.0, 0.0)
        };
        let theta = wave_theta(
            shaped_t,
            wave_frequency,
            fill.phase,
            mod_periods,
            mod_phase,
            mod_amount,
        );
        let (side, cross) = fill_xy(fill.kind, theta, fill.side_size, fill.ratio);
        if fill.kind == FillKind::Blend {
            points.push(starts[i].lerp(ends[i], fill.ratio / 100.0));
            continue;
        }
        let middle = middles[i];
        let half_gap = (starts[i] - ends[i]) * 0.5;
        let frame = frame_at(&middles, i, closed);
        points.push(middle + half_gap * cross + frame.tangent * side + frame.normal * cross);
    }

    EvaluatedPath::new(points, closed, P2::zero())
}

struct FillEdges<'a> {
    starts: &'a [P2],
    ends: &'a [P2],
    middles: &'a [P2],
    closed: bool,
}

fn fill_position_at(edges: &FillEdges<'_>, t: f32, x: f32, y: f32, fill: &Fill) -> P2 {
    let first = sample_frame(edges.starts, t, edges.closed).point;
    let second = sample_frame(edges.ends, t, edges.closed).point;
    let middle = first.lerp(second, 0.5);
    let half_gap = (first - second) * 0.5;
    let frame = sample_frame(edges.middles, t, edges.closed);
    middle + half_gap * y + frame.tangent * (fill.side_size * x) + frame.normal * y
}

fn piecewise_star_fill_path(
    starts: &[P2],
    ends: &[P2],
    middles: &[P2],
    closed: bool,
    fill: &Fill,
) -> EvaluatedPath {
    let n = starts.len().min(ends.len());
    if n < 2 {
        return EvaluatedPath::new(Vec::new(), closed, P2::zero());
    }
    let frequency = effective_piecewise_frequency(fill.frequency);
    let phase_shift = (fill.phase + 90.0) / (360.0 * frequency);
    let divisions = 2.0;
    let edge0 = phase_shift * divisions * frequency;
    let edge1 = (1.0 + phase_shift) * divisions * frequency;
    let first_index = (edge0.min(edge1).floor() as i32) - 1;
    let last_index = (edge0.max(edge1).ceil() as i32) + 1;
    let edges = FillEdges {
        starts,
        ends,
        middles,
        closed,
    };
    let mut vertices = Vec::new();
    for index in first_index..=last_index {
        let t = index as f32 / (divisions * frequency) - phase_shift;
        let y = if index.rem_euclid(2) == 0 { -1.0 } else { 1.0 };
        vertices.push((t, fill_position_at(&edges, t, 0.0, y, fill)));
    }
    vertices.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut points = Vec::with_capacity(n + 1);
    let mut vertex_index = 0usize;
    for i in 0..n {
        let t = unit_t(i, n, closed);
        while vertex_index + 2 < vertices.len() && vertices[vertex_index + 1].0 < t {
            vertex_index += 1;
        }
        let (t0, p0) = vertices[vertex_index];
        let (t1, p1) = vertices[(vertex_index + 1).min(vertices.len() - 1)];
        let span = t1 - t0;
        let u = if span.abs() > 1e-7 {
            ((t - t0) / span).clamp(0.0, 1.0)
        } else {
            0.0
        };
        points.push(p0.lerp(p1, u));
    }
    EvaluatedPath::new(points, closed, P2::zero())
}

fn fill_xy(kind: FillKind, theta: f32, side_size: f32, ratio: f32) -> (f32, f32) {
    match kind {
        FillKind::Sine => (0.0, theta.sin()),
        FillKind::Cycloid => (side_size * theta.cos(), theta.sin()),
        FillKind::Eight => (-side_size * (2.0 * theta).sin(), theta.sin()),
        FillKind::Saw => (side_size * (2.0 * theta).cos(), theta.sin()),
        FillKind::Brace => (side_size * (2.0 * theta).cos(), (3.0 * theta).sin()),
        FillKind::Spade => (side_size * theta.cos(), triangle_wave(theta)),
        FillKind::Star => (0.0, triangle_wave(theta)),
        FillKind::Notch => (
            0.0,
            if (theta / std::f32::consts::PI).floor() as i64 % 2 == 0 {
                1.0
            } else {
                -1.0
            },
        ),
        FillKind::Blend => (0.0, (ratio / 50.0) - 1.0),
    }
}

fn wave_theta(
    t: f32,
    frequency: f32,
    phase: f32,
    mod_periods: f32,
    mod_phase: f32,
    mod_amount: f32,
) -> f32 {
    let mut theta = phase.to_radians() + TAU * frequency * t;
    if mod_periods != 0.0 && mod_amount != 0.0 {
        theta +=
            (mod_amount / mod_periods) * (mod_periods * (TAU * t - mod_phase.to_radians())).sin();
    }
    theta
}

fn symmetry_time(t: f32, frequency: f32, phase: f32) -> f32 {
    if frequency == 0.0 {
        return t;
    }
    let fragment = TAU / frequency;
    let phase = phase.to_radians();
    let shifted = TAU * t - phase;
    let index = symmetry_segment_index(shifted / fragment);
    let inside = shifted - index as f32 * fragment;
    let mirrored = if index & 1 == 0 {
        inside
    } else {
        fragment - inside
    };
    (mirrored + phase) / TAU
}

fn symmetry_segment_index(ratio: f32) -> i64 {
    if ratio >= 0.0 {
        (ratio + 1e-7) as i64
    } else {
        (ratio - 0.9999999) as i64
    }
}

fn triangle_wave(theta: f32) -> f32 {
    (2.0 / std::f32::consts::PI) * theta.sin().asin()
}

fn repeat_transformed_pivot(repeat: &Repeat, copy: usize, pivot: P2) -> P2 {
    let step = copy as f32;
    pivot + P2::new(repeat.dx * step, repeat.dy * step)
}

fn apply_repeat_geometry(points: &mut [P2], repeat: &Repeat, copy: usize, pivot: P2) {
    if copy == 0 {
        return;
    }
    let step = copy as f32;
    let scale = (100.0 + repeat.scale_step * step) / 100.0;
    let rotation = (repeat.rotate_step * step).to_radians();
    let translation = P2::new(repeat.dx * step, repeat.dy * step);
    for point in points {
        let local = (*point - pivot) * scale;
        *point = pivot + local.rotate(rotation) + translation;
    }
}

fn desired_samples(frequency: f32) -> usize {
    let frequency = frequency.abs().max(1.0);
    ((frequency * 34.0) + 240.0).round().clamp(640.0, 4096.0) as usize
}

fn unit_t(i: usize, n: usize, closed: bool) -> f32 {
    if closed {
        i as f32 / n.max(1) as f32
    } else if n <= 1 {
        0.0
    } else {
        i as f32 / (n - 1) as f32
    }
}

fn is_full_turn(arc_length: f32) -> bool {
    arc_length.abs() > 1e-4 && arc_length.rem_euclid(360.0).abs() < 0.001
}

fn frame_at(points: &[P2], index: usize, closed: bool) -> Frame {
    let n = points.len();
    if n == 0 {
        return Frame {
            point: P2::zero(),
            tangent: P2::new(1.0, 0.0),
            normal: P2::new(0.0, 1.0),
        };
    }
    let index = index.min(n - 1);
    let (prev, next) = if closed {
        ((index + n - 1) % n, (index + 1) % n)
    } else {
        (index.saturating_sub(1), (index + 1).min(n - 1))
    };
    let tangent = (points[next] - points[prev]).normalized();
    Frame {
        point: points[index],
        tangent,
        normal: tangent.left_normal(),
    }
}

fn sample_frame(points: &[P2], t: f32, closed: bool) -> Frame {
    let n = points.len();
    if n == 0 {
        return Frame {
            point: P2::zero(),
            tangent: P2::new(1.0, 0.0),
            normal: P2::new(0.0, 1.0),
        };
    }
    if n == 1 {
        return Frame {
            point: points[0],
            tangent: P2::new(1.0, 0.0),
            normal: P2::new(0.0, 1.0),
        };
    }

    let (position, index) = if closed {
        let wrapped = t.rem_euclid(1.0) * n as f32;
        let index = wrapped.floor() as usize % n;
        (wrapped.fract(), index)
    } else if t < 0.0 {
        (t * (n - 1) as f32, 0)
    } else if t > 1.0 {
        (t * (n - 1) as f32 - (n - 2) as f32, n - 2)
    } else {
        let scaled = (t * (n - 1) as f32).min((n - 1) as f32 - 0.0001);
        (scaled.fract(), scaled.floor() as usize)
    };

    let next = if closed {
        (index + 1) % n
    } else {
        (index + 1).min(n - 1)
    };
    let point = points[index].lerp(points[next], position);
    let tangent = (points[next] - points[index]).normalized();
    Frame {
        point,
        tangent,
        normal: tangent.left_normal(),
    }
}

fn resample(points: &[P2], count: usize, closed: bool) -> Vec<P2> {
    if points.len() < 2 || count < 2 {
        return points.to_vec();
    }

    let n = points.len();
    let mut output = Vec::with_capacity(count);
    for i in 0..count {
        let position = if closed {
            i as f32 / count as f32 * n as f32
        } else {
            i as f32 / (count - 1) as f32 * (n - 1) as f32
        };
        let index = if closed {
            (position.floor() as usize) % n
        } else {
            (position.floor() as usize).min(n - 2)
        };
        let local = (position - position.floor()).clamp(0.0, 1.0);
        let next = if closed {
            (index + 1) % n
        } else {
            (index + 1).min(n - 1)
        };
        output.push(points[index].lerp(points[next], local));
    }
    output
}

fn reached_cap(paths: &[EvaluatedPath]) -> bool {
    paths.len() >= MAX_PATHS_PER_LAYER
        || paths.iter().map(|path| path.points.len()).sum::<usize>() >= MAX_POINTS_PER_LAYER
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Guide;

    #[test]
    fn full_circle_has_expected_extent() {
        let path = guide_path(&Guide::ellipse(100.0, 100.0), 720);
        let max_x = path
            .points
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_x = path
            .points
            .iter()
            .map(|p| p.x)
            .fold(f32::INFINITY, f32::min);
        assert!((max_x - 50.0).abs() < 1.0);
        assert!((min_x + 50.0).abs() < 1.0);
    }

    #[test]
    fn wave_moves_inward_on_circle_for_positive_offset() {
        let base = guide_path(&Guide::ellipse(100.0, 100.0), 720);
        let mut motion = Motion::new(MotionKind::Offset, 0);
        motion.base_offset = 10.0;
        let offset = continuous_motion_path(&base.points, true, &motion, None);
        let base_radius = base.points[0].length();
        let offset_radius = offset.points[0].length();
        assert!(offset_radius < base_radius);
    }

    #[test]
    fn direction_path_controls_rotation_without_moving_position() {
        let base_guide = Guide::line(150.0);
        let base = guide_path(&base_guide, 200);
        let mut steering_guide = Guide::line(150.0);
        steering_guide.angle = 90.0;
        let steering = guide_path(&steering_guide, 200);
        let mut motion = Motion::new(MotionKind::Offset, 0);
        motion.base_offset = 10.0;

        let directed = continuous_motion_path(
            &base.points,
            false,
            &motion,
            Some((&steering.points, false)),
        );
        let start = directed.points[0];
        assert!((start.x + 85.0).abs() < 0.2, "start.x was {}", start.x);
        assert!(start.y.abs() < 0.2, "start.y was {}", start.y);
    }

    #[test]
    fn repeated_guide_feeds_every_child_path() {
        let mut doc = Document::default();
        let mut guide = Guide::line(100.0);
        guide.repeat.count = 3;
        guide.repeat.dy = 10.0;
        let guide_id = doc.add_layer(crate::model::Layer::new(0, "Guide", Source::Guide(guide)));
        let motion_id = doc.add_layer(crate::model::Layer::new(
            0,
            "Wave",
            Source::Motion(Motion::new(MotionKind::Sine, guide_id)),
        ));
        let geometry = evaluate_document(&doc);
        assert_eq!(geometry.layers.get(&guide_id).map(Vec::len), Some(3));
        assert_eq!(geometry.layers.get(&motion_id).map(Vec::len), Some(3));
    }

    #[test]
    fn all_templates_generate_visible_geometry() {
        for template in crate::model::TemplateKind::ALL {
            let doc = Document::template(template);
            let geometry = evaluate_document(&doc);
            let mut visible_points = 0usize;
            let mut max_distance = 0.0f32;
            for layer in &doc.layers {
                if !layer.visible {
                    continue;
                }
                if let Some(paths) = geometry.layers.get(&layer.id) {
                    for path in paths {
                        visible_points += path.points.len();
                        for point in &path.points {
                            max_distance = max_distance.max(point.x.abs()).max(point.y.abs());
                        }
                    }
                }
            }
            println!(
                "{}: {visible_points} points, max distance {max_distance:.1}",
                template.label()
            );
            assert!(
                visible_points > 0,
                "{} generated no visible geometry",
                template.label()
            );
        }
    }

    #[test]
    fn rectangle_corners_follow_center_angle_time() {
        let guide = Guide {
            shape: GuideShape::Rectangle,
            width: 200.0,
            height: 100.0,
            ..Guide::default()
        };
        let arc = (2.0f32).atan() / TAU;
        let corner = 0.25 - arc;
        let upper_right = rectangle_point(&guide, 1.0, corner - 0.0001);
        let top_start = rectangle_point(&guide, 1.0, corner + 0.0001);
        assert!((upper_right.x - 100.0).abs() < 0.2);
        assert!((upper_right.y - 50.0).abs() < 0.2);
        assert!((top_start.x - 100.0).abs() < 0.2);
        assert!((top_start.y - 50.0).abs() < 0.2);
    }

    #[test]
    fn frequency_modulation_changes_instantaneous_frequency() {
        let epsilon = 0.0001;
        let derivative_at = |t: f32| {
            (wave_theta(t + epsilon, 10.0, 0.0, 1.0, 0.0, 5.0)
                - wave_theta(t, 10.0, 0.0, 1.0, 0.0, 5.0))
                / epsilon
        };
        assert!((derivative_at(0.0) - TAU * 15.0).abs() < TAU * 0.05);
        assert!((derivative_at(0.25) - TAU * 10.0).abs() < TAU * 0.05);
        assert!((derivative_at(0.5) - TAU * 5.0).abs() < TAU * 0.05);
    }

    #[test]
    fn ellipse_uses_eccentric_anomaly_not_geometric_degrees() {
        let mut guide = Guide::ellipse(200.0, 100.0);
        guide.angle = 0.0;
        let expected = (2.0f32).atan() / TAU;
        assert!((ellipse_decirclize(&guide, 45.0) - expected).abs() < 0.0001);
        assert!((ellipse_decirclize(&guide, 90.0) - 0.25).abs() < 0.0001);
    }

    #[test]
    fn star_vertices_are_phase_shifted_quarter_turns() {
        let base_guide = Guide::line(400.0);
        let base = guide_path(&base_guide, 480);
        let mut motion = Motion::new(MotionKind::Star, 0);
        motion.frequency = 1.0;
        motion.phase = 0.0;
        motion.amplitude = 20.0;
        let path = star_path(&base.points, false, &motion, None);
        let at_start = path.points[0];
        assert!(at_start.y.abs() < 1.0, "start y was {}", at_start.y);
        let quarter_index = ((path.points.len() - 1) as f32 * 0.25).round() as usize;
        let at_quarter = path.points[quarter_index];
        assert!(at_quarter.y > 15.0, "quarter y was {}", at_quarter.y);
    }

    #[test]
    fn fourier_harmonic_signs_match_expected_coefficients() {
        let (eight_x, eight_y) = motion_xy(MotionKind::Eight, 0.25, 10.0, 5.0);
        assert!(eight_x < 0.0 && eight_y > 0.0, "{eight_x}, {eight_y}");
        let (brace_x, brace_y) = motion_xy(MotionKind::Brace, 0.0, 10.0, 5.0);
        assert!((brace_x - 5.0).abs() < 0.001 && brace_y.abs() < 0.001);
        let (spade_x, spade_y) = motion_xy(MotionKind::Spade, 0.0, 10.0, 5.0);
        assert!((spade_x - 5.0).abs() < 0.001 && spade_y.abs() < 0.001);
    }

    #[test]
    fn constructor_defaults_are_used() {
        let motion = Motion::new(MotionKind::Sine, 0);
        assert_eq!(motion.amplitude, 1.0);
        assert_eq!(motion.side_size, 0.0);
        let fill = Fill::new(FillKind::Sine, 0, 1);
        assert_eq!(fill.frequency, 1.0);
        assert_eq!(fill.ratio, 0.0);
    }

    #[test]
    fn edge_clearance_percentages_are_not_clamped() {
        let first: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 0.0)).collect();
        let second: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 10.0)).collect();
        let mut fill = Fill::new(FillKind::Sine, 0, 1);
        fill.kind = FillKind::Blend;
        fill.first_clearance = 60.0;
        fill.ratio = 0.0;
        let path = fill_path(&first, &second, false, &fill);
        assert!(
            (path.points[0].y - 6.0).abs() < 0.001,
            "60% toward the opposite edge should remain y=6 for direct blend interpolation, got {}",
            path.points[0].y
        );
    }

    #[test]
    fn two_ancestor_wave_adds_unit_normal_component() {
        let first: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 0.0)).collect();
        let second: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 10.0)).collect();
        let mut fill = Fill::new(FillKind::Sine, 0, 1);
        fill.frequency = 1.0;
        fill.phase = 0.0;
        let path = fill_path(&first, &second, false, &fill);
        let quarter = path.points[path.points.len() / 4];
        assert!(
            (quarter.y - 1.0).abs() < 0.02,
            "first-edge crossing plus one raw y unit should be y=1, got {}",
            quarter.y
        );
    }

    #[test]
    fn star_fill_interpolates_edge_to_edge_vertices() {
        let first: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 0.0)).collect();
        let second: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 10.0)).collect();
        let mut fill = Fill::new(FillKind::Star, 0, 1);
        fill.frequency = 1.0;
        fill.phase = 0.0;
        let path = fill_path(&first, &second, false, &fill);
        assert!(
            (path.points[25].y - 1.0).abs() < 0.02,
            "{}",
            path.points[25].y
        );
        assert!(
            (path.points[75].y - 9.0).abs() < 0.02,
            "{}",
            path.points[75].y
        );
    }

    #[test]
    fn negative_repeat_frequency_and_ratio_are_clamped_to_zero() {
        let mut motion = Motion::new(MotionKind::Sine, 0);
        motion.frequency = 1.0;
        motion.repeat.frequency_step = -2.0;
        assert_eq!(adjusted_motion(&motion, 1).frequency, 0.0);

        let mut fill = Fill::new(FillKind::Sine, 0, 1);
        fill.ratio = 10.0;
        fill.repeat.ratio_step = -20.0;
        assert_eq!(adjusted_fill(&fill, 1).ratio, 0.0);
    }

    #[test]
    fn unmodified_negative_frequency_and_ratio_are_not_clamped() {
        let mut motion = Motion::new(MotionKind::Sine, 0);
        motion.frequency = -1.5;
        assert_eq!(adjusted_motion(&motion, 0).frequency, -1.5);
        assert_eq!(adjusted_motion(&motion, 2).frequency, -1.5);

        motion.repeat.frequency_step = 1.0;
        assert_eq!(adjusted_motion(&motion, 0).frequency, -1.5);

        let mut fill = Fill::new(FillKind::Blend, 0, 1);
        fill.ratio = -20.0;
        assert_eq!(adjusted_fill(&fill, 0).ratio, -20.0);
        assert_eq!(adjusted_fill(&fill, 2).ratio, -20.0);
    }

    #[test]
    fn positive_repeat_steps_resume_from_zero_after_a_clamped_negative_result() {
        let mut motion = Motion::new(MotionKind::Sine, 0);
        motion.frequency = -5.0;
        motion.repeat.frequency_step = 2.0;
        assert_eq!(adjusted_motion(&motion, 1).frequency, 0.0);
        assert_eq!(adjusted_motion(&motion, 2).frequency, 2.0);
        assert_eq!(adjusted_motion(&motion, 3).frequency, 4.0);

        let mut fill = Fill::new(FillKind::Blend, 0, 1);
        fill.ratio = -5.0;
        fill.repeat.ratio_step = 2.0;
        assert_eq!(adjusted_fill(&fill, 1).ratio, 0.0);
        assert_eq!(adjusted_fill(&fill, 2).ratio, 2.0);
    }

    #[test]
    fn repeat_scale_is_additive_percent_not_compounded() {
        let repeat = Repeat {
            scale_step: 10.0,
            ..Repeat::default()
        };
        let mut points = vec![P2::new(100.0, 0.0)];
        apply_repeat_geometry(&mut points, &repeat, 2, P2::zero());
        assert!((points[0].x - 120.0).abs() < 0.001);
    }

    #[test]
    fn repeated_guide_geometry_rotates_about_its_own_center() {
        let repeat = Repeat {
            rotate_step: 90.0,
            ..Repeat::default()
        };
        let mut points = vec![P2::new(110.0, 0.0)];
        apply_repeat_geometry(&mut points, &repeat, 1, P2::new(100.0, 0.0));
        assert!((points[0].x - 100.0).abs() < 0.001, "{}", points[0].x);
        assert!((points[0].y - 10.0).abs() < 0.001, "{}", points[0].y);
    }

    #[test]
    fn piecewise_frequency_zero_falls_back_to_one_without_clamping_fractions() {
        assert_eq!(effective_piecewise_frequency(0.0), 1.0);
        assert_eq!(effective_piecewise_frequency(0.5), 0.5);
    }

    #[test]
    fn open_frames_extrapolate_instead_of_clamping_phase_shifted_vertices() {
        let points = vec![P2::new(0.0, 0.0), P2::new(100.0, 0.0)];
        assert!((sample_frame(&points, -0.5, false).point.x + 50.0).abs() < 0.001);
        assert!((sample_frame(&points, 1.5, false).point.x - 150.0).abs() < 0.001);
    }

    #[test]
    fn nonpositive_arc_length_collapses_to_the_start_point() {
        let mut guide = Guide::ellipse(100.0, 100.0);
        guide.arc_length = -90.0;
        assert_eq!(ellipse_arc_parameters(&guide).1, 0.0);
        guide.shape = GuideShape::Rectangle;
        assert_eq!(rectangle_arc_parameters(&guide).1, 0.0);
    }

    #[test]
    fn spade_ignores_frequency_modulation_and_symmetry() {
        let base_guide = Guide::line(300.0);
        let base = guide_path(&base_guide, 240);
        let plain = Motion::new(MotionKind::Spade, 0);
        let mut modulated = plain.clone();
        modulated.freq_mod_periods = 1.0;
        modulated.freq_mod_amount = 8.0;
        modulated.symmetry_frequency = 2.0;
        modulated.symmetry_phase = 30.0;

        let plain_path = continuous_motion_path(&base.points, false, &plain, None);
        let modulated_path = continuous_motion_path(&base.points, false, &modulated, None);
        for (a, b) in plain_path.points.iter().zip(&modulated_path.points) {
            assert!((a.x - b.x).abs() < 1e-5, "{} vs {}", a.x, b.x);
            assert!((a.y - b.y).abs() < 1e-5, "{} vs {}", a.y, b.y);
        }
    }

    #[test]
    fn eligible_fourier_curves_use_frequency_modulation() {
        let base_guide = Guide::line(300.0);
        let base = guide_path(&base_guide, 240);
        let plain = Motion::new(MotionKind::Sine, 0);
        let mut modulated = plain.clone();
        modulated.freq_mod_periods = 1.0;
        modulated.freq_mod_amount = 8.0;

        let plain_path = continuous_motion_path(&base.points, false, &plain, None);
        let modulated_path = continuous_motion_path(&base.points, false, &modulated, None);
        let difference = plain_path
            .points
            .iter()
            .zip(&modulated_path.points)
            .map(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs())
            .fold(0.0f32, f32::max);
        assert!(difference > 0.01, "difference was {difference}");
    }

    #[test]
    fn fractional_symmetry_frequency_mirrors_time() {
        let t = 0.89;
        let frequency = 1.5;
        let phase_degrees: f32 = 35.0;
        let phase = phase_degrees.to_radians();
        let segment = TAU / frequency;
        let shifted = TAU * t - phase;
        let index = (shifted / segment).floor() as i64;
        let inside = shifted - index as f32 * segment;
        let mirrored = if index.rem_euclid(2) == 0 {
            inside
        } else {
            segment - inside
        };
        let expected = (mirrored + phase) / TAU;
        let actual = symmetry_time(t, frequency, phase_degrees);
        assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
        assert!(
            (actual - t).abs() > 1e-4,
            "fractional frequency had no effect"
        );
    }

    #[test]
    fn spade_fill_ignores_rhythm_effect_fields() {
        let first: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 0.0)).collect();
        let second: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 10.0)).collect();
        let mut fill = Fill::new(FillKind::Spade, 0, 1);
        fill.frequency = 3.0;
        let plain = fill_path(&first, &second, false, &fill);
        fill.freq_mod_periods = 1.0;
        fill.freq_mod_amount = 8.0;
        fill.symmetry_frequency = 2.5;
        fill.symmetry_phase = 20.0;
        let modulated = fill_path(&first, &second, false, &fill);
        for (a, b) in plain.points.iter().zip(&modulated.points) {
            assert!((a.x - b.x).abs() < 1e-5);
            assert!((a.y - b.y).abs() < 1e-5);
        }
    }

    #[test]
    fn motion_repeat_geometry_pivots_at_the_inherited_base_center() {
        let mut doc = Document::default();
        let mut guide = Guide::line(100.0);
        guide.center_x = 30.0;
        guide.center_y = 40.0;
        let guide_id = doc.add_layer(crate::model::Layer::new(0, "Guide", Source::Guide(guide)));
        let mut motion = Motion::new(MotionKind::Offset, guide_id);
        motion.repeat.count = 2;
        motion.repeat.rotate_step = 90.0;
        let motion_id = doc.add_layer(crate::model::Layer::new(
            0,
            "Offset",
            Source::Motion(motion),
        ));

        let geometry = evaluate_document(&doc);
        let paths = geometry.layers.get(&motion_id).unwrap();
        assert_eq!(paths.len(), 2);
        let pivot = P2::new(30.0, 40.0);
        let expected = pivot + (paths[0].points[0] - pivot).rotate(std::f32::consts::FRAC_PI_2);
        let actual = paths[1].points[0];
        assert!(
            (actual.x - expected.x).abs() < 0.01,
            "{actual:?} vs {expected:?}"
        );
        assert!(
            (actual.y - expected.y).abs() < 0.01,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn fill_repeat_pivot_is_inherited_through_the_first_parent_chain() {
        let mut doc = Document::default();
        let mut guide = Guide::line(100.0);
        guide.center_x = -20.0;
        guide.center_y = 15.0;
        let guide_id = doc.add_layer(crate::model::Layer::new(0, "Guide", Source::Guide(guide)));
        let motion_id = doc.add_layer(crate::model::Layer::new(
            0,
            "Motion",
            Source::Motion(Motion::new(MotionKind::Sine, guide_id)),
        ));
        let mut fill = Fill::new(FillKind::Blend, motion_id, guide_id);
        fill.repeat.count = 2;
        fill.repeat.rotate_step = 90.0;
        let fill_id = doc.add_layer(crate::model::Layer::new(0, "Fill", Source::Fill(fill)));

        let geometry = evaluate_document(&doc);
        let paths = geometry.layers.get(&fill_id).unwrap();
        assert_eq!(paths.len(), 2);
        let pivot = P2::new(-20.0, 15.0);
        let expected = pivot + (paths[0].points[0] - pivot).rotate(std::f32::consts::FRAC_PI_2);
        let actual = paths[1].points[0];
        assert!(
            (actual.x - expected.x).abs() < 0.01,
            "{actual:?} vs {expected:?}"
        );
        assert!(
            (actual.y - expected.y).abs() < 0.01,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn symmetry_segment_index_uses_boundary_tolerance() {
        assert_eq!(symmetry_segment_index(0.99999994), 1);
        assert_eq!(symmetry_segment_index(0.9999995), 0);
        assert_eq!(symmetry_segment_index(-0.00000005), 0);
        assert_eq!(symmetry_segment_index(-0.2), -1);
    }

    #[test]
    fn any_nonzero_frequency_modulation_amount_and_frequency_are_active() {
        let plain = wave_theta(0.27, 2.0, 10.0, 0.0, 0.0, 0.0);
        let modulated = wave_theta(0.27, 2.0, 10.0, 0.000001, 0.0, 0.000001);
        assert!((modulated - plain).abs() > 0.000000001);
    }

    #[test]
    fn repeat_pivot_follows_the_parent_copy_transform() {
        let mut doc = Document::default();
        let mut guide = Guide::line(100.0);
        guide.center_x = 30.0;
        guide.center_y = 40.0;
        guide.repeat.count = 2;
        guide.repeat.dx = 10.0;
        let guide_id = doc.add_layer(crate::model::Layer::new(0, "Guide", Source::Guide(guide)));
        let mut motion = Motion::new(MotionKind::Offset, guide_id);
        motion.repeat.count = 2;
        motion.repeat.rotate_step = 90.0;
        let motion_id = doc.add_layer(crate::model::Layer::new(
            0,
            "Offset",
            Source::Motion(motion),
        ));

        let geometry = evaluate_document(&doc);
        let paths = geometry.layers.get(&motion_id).unwrap();
        assert_eq!(paths.len(), 4);
        let pivot = P2::new(40.0, 40.0);
        let expected = pivot + (paths[2].points[0] - pivot).rotate(std::f32::consts::FRAC_PI_2);
        let actual = paths[3].points[0];
        assert!(
            (actual.x - expected.x).abs() < 0.01,
            "{actual:?} vs {expected:?}"
        );
        assert!(
            (actual.y - expected.y).abs() < 0.01,
            "{actual:?} vs {expected:?}"
        );
    }

    #[test]
    fn tooth_fill_frequency_zero_falls_back_to_one() {
        let first: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 0.0)).collect();
        let second: Vec<P2> = (0..=100).map(|i| P2::new(i as f32, 10.0)).collect();
        let mut fill = Fill::new(FillKind::Notch, 0, 1);
        fill.frequency = 0.0;
        fill.phase = 0.0;
        let path = fill_path(&first, &second, false, &fill);
        assert!(
            (path.points[0].y - 1.0).abs() < 0.02,
            "start y was {}",
            path.points[0].y
        );
        assert!(
            (path.points[50].y - 9.0).abs() < 0.02,
            "middle y was {}",
            path.points[50].y
        );
    }

    #[test]
    fn negative_symmetry_frequency_is_active() {
        let actual = symmetry_time(0.1, -1.5, 35.0);
        assert!(
            (actual - 0.09444444).abs() < 1e-6,
            "negative-frequency mirror time was {actual}"
        );
        assert_eq!(symmetry_time(0.1, 0.0, 35.0), 0.1);
    }

    #[test]
    fn constant_repeat_steps_cover_translation_and_edge_fields() {
        let mut motion = Motion::new(MotionKind::Sine, 0);
        motion.repeat.offset_step = 2.0;
        motion.repeat.directional_offset_step = 3.0;
        motion.repeat.direction_angle_step = 5.0;
        let adjusted = adjusted_motion(&motion, 2);
        assert_eq!(adjusted.base_offset, 4.0);
        assert_eq!(adjusted.directional_offset, 6.0);
        assert_eq!(adjusted.directional_angle, 10.0);

        let mut fill = Fill::new(FillKind::Sine, 0, 1);
        fill.first_clearance = 5.0;
        fill.second_clearance = 7.0;
        fill.repeat.first_clearance_step = 1.5;
        fill.repeat.second_clearance_step = -2.0;
        let adjusted = adjusted_fill(&fill, 2);
        assert_eq!(adjusted.first_clearance, 8.0);
        assert_eq!(adjusted.second_clearance, 3.0);
    }

    #[test]
    fn frequency_modulation_amount_increases_the_sampling_frequency_bound() {
        let mut motion = Motion::new(MotionKind::Sine, 0);
        motion.frequency = 2.0;
        motion.freq_mod_amount = 9.0;
        assert_eq!(motion_sampling_frequency_bound(&motion, 1), 11.0);

        motion.kind = MotionKind::Spade;
        assert_eq!(motion_sampling_frequency_bound(&motion, 1), 2.0);
    }

    #[test]
    fn constant_repeat_steps_cover_rhythm_effect_fields() {
        let mut motion = Motion::new(MotionKind::Sine, 0);
        motion.symmetry_frequency = 2.0;
        motion.symmetry_phase = 10.0;
        motion.freq_mod_periods = 3.0;
        motion.freq_mod_phase = 20.0;
        motion.freq_mod_amount = 4.0;
        motion.repeat.symmetry_frequency_step = 0.5;
        motion.repeat.symmetry_phase_step = 2.0;
        motion.repeat.freq_mod_periods_step = -1.0;
        motion.repeat.freq_mod_phase_step = 3.0;
        motion.repeat.freq_mod_amount_step = 0.25;
        let adjusted = adjusted_motion(&motion, 2);
        assert_eq!(adjusted.symmetry_frequency, 3.0);
        assert_eq!(adjusted.symmetry_phase, 14.0);
        assert_eq!(adjusted.freq_mod_periods, 1.0);
        assert_eq!(adjusted.freq_mod_phase, 26.0);
        assert_eq!(adjusted.freq_mod_amount, 4.5);

        let mut fill = Fill::new(FillKind::Sine, 0, 1);
        fill.freq_mod_periods = -3.0;
        fill.repeat.freq_mod_periods_step = 2.0;
        assert_eq!(adjusted_fill(&fill, 1).freq_mod_periods, 0.0);
        assert_eq!(adjusted_fill(&fill, 2).freq_mod_periods, 2.0);
    }
}
