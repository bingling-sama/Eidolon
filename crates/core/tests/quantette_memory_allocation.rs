//! Memory allocation quantification for the quantette GIF quantization path (Issue #26).
//!
//! Measures the per-frame allocation profile of the quantette Wu / k-means pipelines
//! (with Floyd-Steinberg dithering) on the same 800x600 gradient used by the legacy
//! baseline in `gif_memory_allocation.rs` (47 calls, 501,920 B). Runs in its own
//! integration-test process for `#[global_allocator]` hygiene so the tracking windows
//! cannot be polluted by the legacy baseline test.
//!
//! The `quantette_frame` helper mirrors the production integration
//! `output.rs::quantette_gif_frame`; keep the two in sync.

#![cfg(not(target_arch = "wasm32"))]

use quantette::deps::palette::Srgb;
use quantette::kmeans::KmeansOptions;
use quantette::{dither::FloydSteinberg, ImageRef, Pipeline, QuantizeMethod};
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, Default)]
struct AllocationStats {
    alloc_calls: usize,
    alloc_bytes: usize,
    realloc_calls: usize,
    realloc_expansion_bytes: usize,
    peak_live_bytes: usize,
}

impl AllocationStats {
    fn total_calls(&self) -> usize {
        self.alloc_calls + self.realloc_calls
    }

    fn total_requested_bytes(&self) -> usize {
        self.alloc_bytes + self.realloc_expansion_bytes
    }
}

/// Zero-overhead tracking allocator instrumenting heap allocations during dedicated test windows.
struct TrackingAllocator {
    tracking: AtomicBool,
    alloc_calls: AtomicUsize,
    alloc_bytes: AtomicUsize,
    realloc_calls: AtomicUsize,
    realloc_expansion_bytes: AtomicUsize,
    /// High-water mark of bytes allocated-but-not-yet-freed inside the window.
    live_bytes: AtomicUsize,
    peak_live_bytes: AtomicUsize,
}

impl TrackingAllocator {
    const fn new() -> Self {
        Self {
            tracking: AtomicBool::new(false),
            alloc_calls: AtomicUsize::new(0),
            alloc_bytes: AtomicUsize::new(0),
            realloc_calls: AtomicUsize::new(0),
            realloc_expansion_bytes: AtomicUsize::new(0),
            live_bytes: AtomicUsize::new(0),
            peak_live_bytes: AtomicUsize::new(0),
        }
    }

    fn start_tracking(&self) {
        self.alloc_calls.store(0, Ordering::SeqCst);
        self.alloc_bytes.store(0, Ordering::SeqCst);
        self.realloc_calls.store(0, Ordering::SeqCst);
        self.realloc_expansion_bytes.store(0, Ordering::SeqCst);
        self.live_bytes.store(0, Ordering::SeqCst);
        self.peak_live_bytes.store(0, Ordering::SeqCst);
        self.tracking.store(true, Ordering::SeqCst);
    }

    fn stop_tracking(&self) -> AllocationStats {
        self.tracking.store(false, Ordering::SeqCst);
        AllocationStats {
            alloc_calls: self.alloc_calls.load(Ordering::SeqCst),
            alloc_bytes: self.alloc_bytes.load(Ordering::SeqCst),
            realloc_calls: self.realloc_calls.load(Ordering::SeqCst),
            realloc_expansion_bytes: self.realloc_expansion_bytes.load(Ordering::SeqCst),
            peak_live_bytes: self.peak_live_bytes.load(Ordering::SeqCst),
        }
    }

    fn note_alloc(&self, size: usize) {
        self.alloc_bytes.fetch_add(size, Ordering::Relaxed);
        self.alloc_calls.fetch_add(1, Ordering::Relaxed);
        let live = self.live_bytes.fetch_add(size, Ordering::Relaxed) + size;
        self.peak_live_bytes.fetch_max(live, Ordering::Relaxed);
    }

    fn note_dealloc(&self, size: usize) {
        self.live_bytes.fetch_sub(size, Ordering::Relaxed);
    }
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() && self.tracking.load(Ordering::Relaxed) {
            self.note_alloc(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if self.tracking.load(Ordering::Relaxed) {
            self.note_dealloc(layout.size());
        }
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = System.realloc(ptr, layout, new_size);
        if !new_ptr.is_null() && self.tracking.load(Ordering::Relaxed) {
            self.realloc_calls.fetch_add(1, Ordering::Relaxed);
            if new_size > layout.size() {
                self.realloc_expansion_bytes
                    .fetch_add(new_size - layout.size(), Ordering::Relaxed);
            }
            // Live-bytes bookkeeping: peak only ever rises on growth.
            if new_size >= layout.size() {
                let delta = new_size - layout.size();
                let live = self.live_bytes.fetch_add(delta, Ordering::Relaxed) + delta;
                self.peak_live_bytes.fetch_max(live, Ordering::Relaxed);
            } else {
                self.live_bytes
                    .fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator::new();

/// 800x600 RGBA gradient: 4096 unique opaque colors plus a fully transparent bottom
/// half, matching the legacy baseline input in `gif_memory_allocation.rs`.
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

/// Production-shaped quantette integration: RGB extraction into the reusable scratch
/// buffer, 255-color palette + reserved transparent slot at index 255, Floyd-Steinberg
/// dithering. Returns the padded 256-entry GIF palette and the index buffer.
fn quantette_frame(
    rgba: &[u8],
    scratch_rgb: &mut Vec<u8>,
    method: QuantizeMethod,
) -> (Vec<u8>, Vec<u8>) {
    scratch_rgb.clear();
    for px in rgba.as_chunks::<4>().0 {
        if px[3] == 0 {
            scratch_rgb.extend_from_slice(&[0, 0, 0]);
        } else {
            scratch_rgb.extend_from_slice(&px[..3]);
        }
    }
    let srgb: &[Srgb<u8>] = bytemuck::cast_slice(scratch_rgb);
    let image = ImageRef::new(800, 600, srgb).expect("valid 800x600 image");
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
    palette.extend_from_slice(&[0, 0, 0]);
    palette.resize(256 * 3, 0);

    let mut indices = indexed.indices().to_vec();
    for (i, px) in rgba.as_chunks::<4>().0.iter().enumerate() {
        if px[3] == 0 {
            indices[i] = 255;
        }
    }
    (palette, indices)
}

#[test]
fn quantette_wu_and_kmeans_allocation_profile() {
    let rgba = gradient_rgba(800, 600);
    let mut scratch = Vec::new();

    // Warm up the rayon pool and any lazy init so the measured windows are steady-state.
    let _ = quantette_frame(&rgba, &mut scratch, QuantizeMethod::Wu);
    let _ = quantette_frame(
        &rgba,
        &mut scratch,
        QuantizeMethod::from(KmeansOptions::new()),
    );

    for (name, method) in [
        ("wu", QuantizeMethod::Wu),
        ("kmeans", QuantizeMethod::from(KmeansOptions::new())),
    ] {
        ALLOCATOR.start_tracking();
        let (palette, indices) = quantette_frame(&rgba, &mut scratch, method.clone());
        let stats = ALLOCATOR.stop_tracking();
        std::hint::black_box((&palette, &indices));

        assert!(
            stats.total_requested_bytes() >= 480_000,
            "{name}: must allocate at least the 480_000-byte index buffer (got {} B)",
            stats.total_requested_bytes()
        );
        assert!(
            stats.total_requested_bytes() <= 64 * 1024 * 1024,
            "{name}: unexpected allocation volume (got {} B)",
            stats.total_requested_bytes()
        );

        // Steady-state allocation behavior must be deterministic.
        ALLOCATOR.start_tracking();
        let (palette2, indices2) = quantette_frame(&rgba, &mut scratch, method);
        let stats2 = ALLOCATOR.stop_tracking();
        std::hint::black_box((&palette2, &indices2));
        assert_eq!(
            stats.total_calls(),
            stats2.total_calls(),
            "{name} call count"
        );
        assert_eq!(
            stats.total_requested_bytes(),
            stats2.total_requested_bytes(),
            "{name} byte volume"
        );

        eprintln!(
            "quantette {name} (800x600, dithered, reused scratch): {} calls, {} reallocs, {} B churn, {:.2} MiB peak live",
            stats.alloc_calls,
            stats.realloc_calls,
            stats.total_requested_bytes(),
            stats.peak_live_bytes as f64 / (1024.0 * 1024.0)
        );
    }
}
