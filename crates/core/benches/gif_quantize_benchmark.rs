//! Headless GIF quantization micro-benchmarks (Issue #26).
//!
//! Measures quantization kernels in isolation on a synthetic 800x600 RGBA gradient
//! with more than 256 unique colors, forcing the NeuQuant path in
//! `gif::Frame::from_rgba_speed`. Deliberately split from `performance_benchmark.rs`
//! so it runs without a wgpu device (CI / GPU-less environments); the end-to-end
//! render + quantize + LZW benchmark `export_walk_gif_800x600_30fps` lives in that file.
//!
//! Besides the legacy baseline (`from_rgba_speed`), this file benchmarks the
//! production quantette integration (Issue #26, MIT/Apache-2.0): k-means and Wu
//! palette generation, each with Floyd-Steinberg dithering, on the same input.

use criterion::{criterion_group, criterion_main, BatchSize, Criterion};
use gif::Frame as GifFrame;
use quantette::deps::palette::Srgb;
use quantette::kmeans::KmeansOptions;
use quantette::{dither::FloydSteinberg, ImageRef, PaletteSize, Pipeline, QuantizeMethod};

const WIDTH: u32 = 800;
const HEIGHT: u32 = 600;

/// 800x600 RGBA gradient: 4096 unique opaque colors (64 reds x 64 greens) plus a
/// fully transparent bottom half, forcing `from_rgba_speed` past the exact-palette
/// branch and into `color_quant::NeuQuant`.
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

/// RGB view of the gradient (stride 4 -> 3), precomputed once for the quantette benches.
fn gradient_rgb(rgba: &[u8]) -> Vec<u8> {
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|px| px[..3].iter().copied())
        .collect()
}

fn bench_from_rgba_speed(c: &mut Criterion) {
    let pristine = gradient_rgba(WIDTH as usize, HEIGHT as usize);

    let mut group = c.benchmark_group("gif_quantize_800x600");
    group.sample_size(10);
    group.bench_function("from_rgba_speed", |b| {
        b.iter_batched(
            || pristine.clone(),
            |mut rgba| std::hint::black_box(GifFrame::from_rgba_speed(800, 600, &mut rgba, 10)),
            BatchSize::SmallInput,
        );
    });
    group.finish();
}

fn bench_quantette(c: &mut Criterion) {
    let rgba = gradient_rgba(WIDTH as usize, HEIGHT as usize);
    let rgb = gradient_rgb(&rgba);

    let quantize = |method: QuantizeMethod, srgb: &[Srgb<u8>]| {
        let image = ImageRef::new(WIDTH, HEIGHT, srgb).expect("valid 800x600 image");
        std::hint::black_box(
            Pipeline::new()
                .palette_size(PaletteSize::MAX)
                .quantize_method(method)
                .parallel(true)
                .ditherer(FloydSteinberg::new())
                .input_image(image)
                .output_srgb8_indexed_image(),
        )
    };

    let mut group = c.benchmark_group("quantette_800x600");
    group.sample_size(10);
    group.bench_function("kmeans_dither", |b| {
        let srgb: &[Srgb<u8>] = bytemuck::cast_slice(&rgb);
        b.iter(|| quantize(QuantizeMethod::from(KmeansOptions::new()), srgb));
    });
    group.bench_function("wu_dither", |b| {
        let srgb: &[Srgb<u8>] = bytemuck::cast_slice(&rgb);
        b.iter(|| quantize(QuantizeMethod::Wu, srgb));
    });
    group.finish();
}

criterion_group!(benches, bench_from_rgba_speed, bench_quantette);
criterion_main!(benches);
