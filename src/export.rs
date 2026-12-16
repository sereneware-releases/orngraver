use crate::geometry::{EvaluatedPath, GeometryOutput, P2};
use crate::model::Document;
use image::{ImageBuffer, Rgba};
use std::fmt::Write as _;

pub fn render_svg(doc: &Document, geometry: &GeometryOutput) -> String {
    let mut svg = String::new();
    let _ = writeln!(
        svg,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\">",
        fmt(doc.width),
        fmt(doc.height),
        fmt(doc.width),
        fmt(doc.height)
    );
    let _ = writeln!(
        svg,
        "  <rect width=\"100%\" height=\"100%\" fill=\"{}\"/>",
        hex_color(doc.background)
    );

    for layer in &doc.layers {
        if !layer.visible {
            continue;
        }
        let Some(paths) = geometry.layers.get(&layer.id) else {
            continue;
        };
        for path in paths {
            if path.points.len() < 2 {
                continue;
            }
            let data = path_data(path, doc.width, doc.height);
            let opacity = layer.color[3] as f32 / 255.0;
            let _ = writeln!(
                svg,
                "  <path d=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{}\" stroke-opacity=\"{}\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>",
                data,
                hex_color(layer.color),
                fmt(layer.stroke_width),
                fmt(opacity)
            );
        }
    }
    svg.push_str("</svg>\n");
    svg
}

fn path_data(path: &EvaluatedPath, width: f32, height: f32) -> String {
    let mut data = String::new();
    for (index, point) in path.points.iter().enumerate() {
        let (x, y) = document_to_output(*point, width, height);
        if index == 0 {
            let _ = write!(data, "M {} {}", fmt(x), fmt(y));
        } else {
            let _ = write!(data, " L {} {}", fmt(x), fmt(y));
        }
    }
    if path.closed {
        data.push_str(" Z");
    }
    data
}

fn document_to_output(point: P2, width: f32, height: f32) -> (f32, f32) {
    (point.x + width * 0.5, height * 0.5 - point.y)
}

fn hex_color(color: [u8; 4]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

fn fmt(value: f32) -> String {
    let rounded = (value * 100.0).round() / 100.0;
    if (rounded - rounded.round()).abs() < 0.001 {
        format!("{}", rounded.round() as i32)
    } else {
        format!("{}", rounded)
    }
}

pub fn render_png(
    doc: &Document,
    geometry: &GeometryOutput,
    scale: f32,
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let scale = scale.max(0.25);
    let supersample = 2.0;
    let out_width = (doc.width * scale).round().max(1.0) as u32;
    let out_height = (doc.height * scale).round().max(1.0) as u32;
    let width = (out_width as f32 * supersample).round().max(1.0) as u32;
    let height = (out_height as f32 * supersample).round().max(1.0) as u32;
    let mut image = ImageBuffer::from_pixel(width, height, Rgba(doc.background));

    for layer in &doc.layers {
        if !layer.visible {
            continue;
        }
        let Some(paths) = geometry.layers.get(&layer.id) else {
            continue;
        };
        let stroke_width = (layer.stroke_width * scale * supersample).max(0.45);
        for path in paths {
            rasterize_path(
                &mut image,
                path,
                doc,
                scale * supersample,
                stroke_width,
                layer.color,
            );
        }
    }

    if width == out_width && height == out_height {
        image
    } else {
        image::imageops::resize(
            &image,
            out_width,
            out_height,
            image::imageops::FilterType::Lanczos3,
        )
    }
}

fn rasterize_path(
    image: &mut ImageBuffer<Rgba<u8>, Vec<u8>>,
    path: &EvaluatedPath,
    doc: &Document,
    pixel_scale: f32,
    stroke_width: f32,
    color: [u8; 4],
) {
    if path.points.len() < 2 {
        return;
    }
    let mut converted: Vec<(f32, f32)> = Vec::with_capacity(path.points.len() + 1);
    for point in &path.points {
        let (x, y) = document_to_output(*point, doc.width, doc.height);
        converted.push((x * pixel_scale, y * pixel_scale));
    }
    if path.closed {
        converted.push(converted[0]);
    }

    for segment in converted.windows(2) {
        draw_segment(image, segment[0], segment[1], stroke_width, color);
    }
}

fn draw_segment(
    image: &mut ImageBuffer<Rgba<u8>, Vec<u8>>,
    a: (f32, f32),
    b: (f32, f32),
    width: f32,
    color: [u8; 4],
) {
    let half = width * 0.5;
    let pad = half + 2.0;
    let min_x = ((a.0.min(b.0) - pad).floor() as i32).max(0);
    let max_x = ((a.0.max(b.0) + pad).ceil() as i32).min(image.width() as i32 - 1);
    let min_y = ((a.1.min(b.1) - pad).floor() as i32).max(0);
    let max_y = ((a.1.max(b.1) + pad).ceil() as i32).min(image.height() as i32 - 1);
    if min_x > max_x || min_y > max_y {
        return;
    }

    let dx = b.0 - a.0;
    let dy = b.1 - a.1;
    let len_sq = dx * dx + dy * dy;
    for py in min_y..=max_y {
        for px in min_x..=max_x {
            let x = px as f32 + 0.5;
            let y = py as f32 + 0.5;
            let distance = if len_sq <= 1e-6 {
                ((x - a.0) * (x - a.0) + (y - a.1) * (y - a.1)).sqrt()
            } else {
                let t = (((x - a.0) * dx + (y - a.1) * dy) / len_sq).clamp(0.0, 1.0);
                let cx = a.0 + dx * t;
                let cy = a.1 + dy * t;
                ((x - cx) * (x - cx) + (y - cy) * (y - cy)).sqrt()
            };
            let coverage = (half + 0.5 - distance).clamp(0.0, 1.0);
            if coverage > 0.0 {
                let alpha = (color[3] as f32 / 255.0) * coverage;
                blend_pixel(image, px as u32, py as u32, color, alpha);
            }
        }
    }
}

fn blend_pixel(
    image: &mut ImageBuffer<Rgba<u8>, Vec<u8>>,
    x: u32,
    y: u32,
    color: [u8; 4],
    alpha: f32,
) {
    let alpha = alpha.clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    let pixel = image.get_pixel_mut(x, y);
    for channel in 0..3 {
        let dst = pixel[channel] as f32;
        let src = color[channel] as f32;
        pixel[channel] = (src * alpha + dst * (1.0 - alpha))
            .round()
            .clamp(0.0, 255.0) as u8;
    }
    pixel[3] = 255;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::evaluate_document;
    use crate::model::{Guide, Layer, Motion, MotionKind, Source, INK_BLUE};

    fn simple_document() -> Document {
        let mut doc = Document {
            width: 200.0,
            height: 160.0,
            ..Document::default()
        };
        let guide = doc.add_layer(Layer::new(0, "Guide", Source::Guide(Guide::line(150.0))));
        doc.layer_mut(guide).unwrap().visible = false;
        let mut wave = Motion::new(MotionKind::Sine, guide);
        wave.frequency = 8.0;
        wave.amplitude = 10.0;
        let mut layer = Layer::new(0, "Wave", Source::Motion(wave));
        layer.color = INK_BLUE;
        doc.add_layer(layer);
        doc
    }

    #[test]
    fn svg_contains_visible_strokes_and_omits_hidden_ones() {
        let mut doc = simple_document();
        let geometry = evaluate_document(&doc);
        let svg = render_svg(&doc, &geometry);
        assert!(svg.contains("<svg"));
        assert_eq!(svg.matches("<path").count(), 1);

        doc.layers[1].visible = false;
        let svg = render_svg(&doc, &geometry);
        assert!(!svg.contains("<path"));
    }

    #[test]
    fn png_has_nonbackground_pixels() {
        let doc = simple_document();
        let geometry = evaluate_document(&doc);
        let image = render_png(&doc, &geometry, 0.5);
        assert_eq!(image.width(), 100);
        assert_eq!(image.height(), 80);
        let different = image
            .pixels()
            .filter(|pixel| pixel.0 != doc.background)
            .count();
        assert!(
            different > 100,
            "expected visible ink, found {different} changed pixels"
        );
    }

    #[test]
    fn project_round_trips_through_json() {
        let doc = simple_document();
        let json = serde_json::to_string_pretty(&doc).unwrap();
        let loaded: Document = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded, doc);
    }
}
