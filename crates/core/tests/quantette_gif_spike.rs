//! Spike (Issue #26): end-to-end feasibility check for integrating quantette
//! (MIT/Apache-2.0) as the GIF quantization backend.
//!
//! Quantizes a >256-color gradient frame with a reserved transparent palette slot,
//! assembles a `gif::Frame` by hand, and verifies the GIF decodes with correct
//! dimensions, 256-entry palette, transparent index, and alpha semantics. The output
//! file is kept in the temp dir (path printed) for visual inspection.
//!
//! This is spike scaffolding: it is expected to be replaced by the real
//! `output.rs` integration (keeping the exact-palette fast path for <=256-color
//! frames) once the library decision is confirmed.

#![cfg(not(target_arch = "wasm32"))]

use image::{ImageBuffer, Rgba, RgbaImage};
use quantette::deps::palette::Srgb;
use quantette::kmeans::KmeansOptions;
use quantette::{dither::FloydSteinberg, ImageRef, Pipeline, QuantizeMethod};

const WIDTH: u32 = 64;
const HEIGHT: u32 = 64;
const TRANSPARENT_INDEX: u8 = 255;

fn gradient_rgba(width: usize, height: usize) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let x = i % width;
            let y = i / width;
            let r = (x * 4) % 256;
            let g = (y * 4) % 256;
            let b = ((x + y) * 2) % 256;
            let a = if y >= height / 2 { 0 } else { 255 };
            [r as u8, g as u8, b as u8, a]
        })
        .collect()
}

#[test]
fn quantette_spike_writes_decodable_gif_with_transparency() {
    let rgba = gradient_rgba(WIDTH as usize, HEIGHT as usize);

    // RGB view (stride 4 -> 3); fully transparent pixels are set to black so they
    // cluster in one palette entry that the transparent index replaces.
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.chunks_exact(4) {
        if px[3] == 0 {
            rgb.extend_from_slice(&[0, 0, 0]);
        } else {
            rgb.extend_from_slice(&px[..3]);
        }
    }

    let srgb: &[Srgb<u8>] = bytemuck::cast_slice(&rgb);
    let image = ImageRef::new(WIDTH, HEIGHT, srgb).expect("valid 64x64 image");
    let indexed = Pipeline::new()
        .palette_size(255u16.try_into().expect("255 is a valid palette size"))
        .quantize_method(KmeansOptions::new())
        .parallel(true)
        .ditherer(FloydSteinberg::new())
        .input_image(image)
        .output_srgb8_indexed_image();

    assert_eq!(indexed.width(), WIDTH);
    assert_eq!(indexed.height(), HEIGHT);
    assert_eq!(indexed.indices().len(), (WIDTH * HEIGHT) as usize);

    // GIF palette: 255 quantized colors + one reserved transparent entry.
    let mut palette_rgb = Vec::with_capacity(256 * 3);
    for color in indexed.palette() {
        palette_rgb.extend_from_slice(&[color.red, color.green, color.blue]);
    }
    // quantette may legitimately return fewer colors than requested (e.g. 192);
    // the GIF encoder pads the table to the next power of two.
    assert_eq!(palette_rgb.len() % 3, 0);
    assert!(
        (2..=255).contains(&(palette_rgb.len() / 3)),
        "unexpected palette size {}",
        palette_rgb.len() / 3
    );
    palette_rgb.extend_from_slice(&[0, 0, 0]);

    let mut indices = indexed.indices().to_vec();
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        if px[3] == 0 {
            indices[i] = TRANSPARENT_INDEX;
        }
    }

    let path = std::env::temp_dir().join(format!(
        "eidolon-quantette-spike-{}.gif",
        std::process::id()
    ));
    {
        let file = std::fs::File::create(&path).expect("create spike GIF");
        let mut encoder = gif::Encoder::new(
            std::io::BufWriter::new(file),
            WIDTH as u16,
            HEIGHT as u16,
            &[],
        )
        .expect("create GIF encoder");
        encoder
            .set_repeat(gif::Repeat::Infinite)
            .expect("set repeat");
        let frame = gif::Frame {
            width: WIDTH as u16,
            height: HEIGHT as u16,
            delay: 25,
            dispose: gif::DisposalMethod::Keep,
            transparent: Some(TRANSPARENT_INDEX),
            palette: Some(palette_rgb),
            buffer: std::borrow::Cow::Owned(indices),
            ..Default::default()
        };
        encoder.write_frame(&frame).expect("write spike frame");
    }

    // Indexed decode: palette must be the full 256-entry table and the transparent
    // index must round-trip.
    let mut decoder = gif::DecodeOptions::new()
        .read_info(std::io::Cursor::new(std::fs::read(&path).unwrap()))
        .expect("decode spike GIF");
    assert_eq!(decoder.width(), WIDTH as u16);
    assert_eq!(decoder.height(), HEIGHT as u16);
    let frame = decoder.read_next_frame().unwrap().expect("one frame");
    assert_eq!(
        frame.palette.as_ref().expect("local palette").len(),
        256 * 3
    );
    assert_eq!(frame.transparent, Some(TRANSPARENT_INDEX));

    // RGBA decode: opaque half stays opaque, transparent half stays transparent.
    let mut options = gif::DecodeOptions::new();
    options.set_color_output(gif::ColorOutput::RGBA);
    let mut decoder = options
        .read_info(std::io::Cursor::new(std::fs::read(&path).unwrap()))
        .expect("decode spike GIF as RGBA");
    let frame = decoder.read_next_frame().unwrap().expect("one frame");
    let buffer = frame.buffer.as_ref();
    assert_eq!(buffer.len(), (WIDTH * HEIGHT * 4) as usize);
    for y in 0..HEIGHT as usize {
        for x in 0..WIDTH as usize {
            let alpha = buffer[(y * WIDTH as usize + x) * 4 + 3];
            if y >= HEIGHT as usize / 2 {
                assert_eq!(alpha, 0, "transparent half must stay transparent");
            } else {
                assert_eq!(alpha, 255, "opaque half must stay opaque");
            }
        }
    }

    eprintln!("quantette spike GIF written to {path:?} for visual inspection");
}

/// Smooth shading ramp (like gradient lighting on a skin) with a wavy transparent
/// bottom region, at fine color steps so quantization differences become visible.
fn shading_ramp_rgba(width: usize, height: usize) -> Vec<u8> {
    (0..width * height)
        .flat_map(|i| {
            let x = (i % width) as f64;
            let y = (i / width) as f64;
            let lum = 60.0 + 170.0 * x / width as f64 + 18.0 * (y / 14.0).sin();
            let r = (lum * 1.02).clamp(0.0, 255.0) as u8;
            let g = (lum * 0.94).clamp(0.0, 255.0) as u8;
            let b = (lum * 0.86).clamp(0.0, 255.0) as u8;
            let boundary = height as f64 / 2.0 + 15.0 * (x / 40.0).sin();
            let a = if y > boundary { 0 } else { 255 };
            [r, g, b, a]
        })
        .collect()
}

fn reconstruct(
    width: u32,
    height: u32,
    palette: &[u8],
    indices: &[u8],
    transparent: Option<u8>,
) -> RgbaImage {
    ImageBuffer::from_fn(width, height, |x, y| {
        let idx = indices[(y * width + x) as usize];
        let alpha = if transparent == Some(idx) { 0 } else { 255 };
        let rgb = &palette[idx as usize * 3..idx as usize * 3 + 3];
        Rgba([rgb[0], rgb[1], rgb[2], alpha])
    })
}

fn quantette_panel(rgba: &[u8], method: QuantizeMethod) -> RgbaImage {
    let mut rgb = Vec::with_capacity(rgba.len() / 4 * 3);
    for px in rgba.chunks_exact(4) {
        if px[3] == 0 {
            rgb.extend_from_slice(&[0, 0, 0]);
        } else {
            rgb.extend_from_slice(&px[..3]);
        }
    }
    let srgb: &[Srgb<u8>] = bytemuck::cast_slice(&rgb);
    let image = ImageRef::new(320, 180, srgb).expect("valid image");
    let indexed = Pipeline::new()
        .palette_size(255u16.try_into().expect("255 valid"))
        .quantize_method(method)
        .parallel(true)
        .ditherer(FloydSteinberg::new())
        .input_image(image)
        .output_srgb8_indexed_image();
    let mut palette = Vec::with_capacity(256 * 3);
    for color in indexed.palette() {
        palette.extend_from_slice(&[color.red, color.green, color.blue]);
    }
    // Pad to the 256-entry table the GIF encoder writes (indices may reach 255).
    palette.extend_from_slice(&[0, 0, 0]);
    palette.resize(256 * 3, 0);
    let mut indices = indexed.indices().to_vec();
    for (i, px) in rgba.chunks_exact(4).enumerate() {
        if px[3] == 0 {
            indices[i] = 255;
        }
    }
    reconstruct(320, 180, &palette, &indices, Some(255))
}

/// Side-by-side visual comparison: original | legacy NeuQuant | quantette k-means
/// | quantette Wu. Written to the temp dir (path printed) for inspection.
#[test]
fn quantette_spike_visual_comparison() {
    let (w, h) = (320u32, 180u32);
    let rgba = shading_ramp_rgba(w as usize, h as usize);

    let mut original = RgbaImage::new(w, h);
    original.copy_from_slice(&rgba);

    let mut legacy_rgba = rgba.clone();
    let legacy = gif::Frame::from_rgba_speed(w as u16, h as u16, &mut legacy_rgba, 10);
    let legacy_panel = reconstruct(
        w,
        h,
        legacy.palette.as_ref().expect("legacy palette"),
        &legacy.buffer,
        legacy.transparent,
    );

    let kmeans_panel = quantette_panel(&rgba, QuantizeMethod::from(KmeansOptions::new()));
    let wu_panel = quantette_panel(&rgba, QuantizeMethod::Wu);

    let panels = [&original, &legacy_panel, &kmeans_panel, &wu_panel];
    let gap = 8u32;
    let mut canvas = RgbaImage::new(w * 4 + gap * 3, h);
    for (i, panel) in panels.iter().enumerate() {
        let x0 = i as u32 * (w + gap);
        image::imageops::replace(&mut canvas, *panel, x0 as i64, 0);
    }

    let path = std::env::temp_dir().join(format!(
        "eidolon-quantize-comparison-{}.png",
        std::process::id()
    ));
    canvas.save(&path).expect("save comparison PNG");
    eprintln!(
        "comparison written to {path:?} — panel order: original | legacy NeuQuant | quantette k-means | quantette Wu"
    );
}
