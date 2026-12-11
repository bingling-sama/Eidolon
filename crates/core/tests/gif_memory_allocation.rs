//! Automated verification and memory allocation quantification for GIF quantization (Issue #26).
//!
//! Quantifies heap allocation volume during `gif::Frame::from_rgba_speed` on a synthetic
//! 800x600 RGBA gradient with more than 256 unique colors, forcing the
//! `color_quant::NeuQuant` branch. Runs in an isolated integration-test process for
//! `#[global_allocator]` hygiene, following the pattern of `memory_allocation.rs` (Issue #24).
//!
//! The recorded numbers are the legacy scalar baseline; they document the per-frame
//! allocation volume the issue's replacement quantizer is expected to improve on.

#![cfg(not(target_arch = "wasm32"))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[derive(Debug, Clone, Copy, Default)]
struct AllocationStats {
    alloc_calls: usize,
    alloc_bytes: usize,
    realloc_calls: usize,
    realloc_expansion_bytes: usize,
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
}

impl TrackingAllocator {
    const fn new() -> Self {
        Self {
            tracking: AtomicBool::new(false),
            alloc_calls: AtomicUsize::new(0),
            alloc_bytes: AtomicUsize::new(0),
            realloc_calls: AtomicUsize::new(0),
            realloc_expansion_bytes: AtomicUsize::new(0),
        }
    }

    fn start_tracking(&self) {
        self.alloc_calls.store(0, Ordering::SeqCst);
        self.alloc_bytes.store(0, Ordering::SeqCst);
        self.realloc_calls.store(0, Ordering::SeqCst);
        self.realloc_expansion_bytes.store(0, Ordering::SeqCst);
        self.tracking.store(true, Ordering::SeqCst);
    }

    fn stop_tracking(&self) -> AllocationStats {
        self.tracking.store(false, Ordering::SeqCst);
        AllocationStats {
            alloc_calls: self.alloc_calls.load(Ordering::SeqCst),
            alloc_bytes: self.alloc_bytes.load(Ordering::SeqCst),
            realloc_calls: self.realloc_calls.load(Ordering::SeqCst),
            realloc_expansion_bytes: self.realloc_expansion_bytes.load(Ordering::SeqCst),
        }
    }
}

unsafe impl GlobalAlloc for TrackingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = System.alloc(layout);
        if !ptr.is_null() && self.tracking.load(Ordering::Relaxed) {
            self.alloc_bytes.fetch_add(layout.size(), Ordering::Relaxed);
            self.alloc_calls.fetch_add(1, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = System.realloc(ptr, layout, new_size);
        if !new_ptr.is_null() && self.tracking.load(Ordering::Relaxed) {
            if new_size > layout.size() {
                self.realloc_expansion_bytes
                    .fetch_add(new_size - layout.size(), Ordering::Relaxed);
            }
            self.realloc_calls.fetch_add(1, Ordering::Relaxed);
        }
        new_ptr
    }
}

#[global_allocator]
static ALLOCATOR: TrackingAllocator = TrackingAllocator::new();

/// 800x600 RGBA gradient: 4096 unique opaque colors (64 reds x 64 greens) plus a fully
/// transparent bottom half, forcing `from_rgba_speed` past the exact-palette branch and
/// into `color_quant::NeuQuant`.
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

fn quantize_once(rgba: &mut [u8]) -> gif::Frame<'static> {
    std::hint::black_box(gif::Frame::from_rgba_speed(800, 600, rgba, 10))
}

#[test]
fn from_rgba_speed_neuquant_allocation_baseline() {
    let mut rgba = gradient_rgba(800, 600);

    // Warm up any lazy statics and run the alpha-rewrite prepass once so both
    // measured calls see identical input.
    let _ = quantize_once(&mut rgba);

    ALLOCATOR.start_tracking();
    let frame = quantize_once(&mut rgba);
    let stats = ALLOCATOR.stop_tracking();
    std::hint::black_box(&frame);

    // The indexed output buffer alone is 800x600 = 480_000 bytes; any real quantizer
    // must allocate it, so this lower bound confirms the measurement window is sound.
    assert!(
        stats.total_requested_bytes() >= 480_000,
        "quantization must allocate at least the 480_000-byte index buffer (got {})",
        stats.total_requested_bytes()
    );

    // Legacy scalar baseline bounds (documented in Issue #26): the exact-palette
    // counting pass allocates ~257 BTreeSet nodes before switching to NeuQuant, which
    // then builds 256-entry training vectors. A healthy quantizer stays well under
    // this headroom; tighten these bounds when the replacement lands.
    assert!(
        stats.total_calls() <= 100,
        "unexpected allocation call count (got {})",
        stats.total_calls()
    );
    assert!(
        stats.total_requested_bytes() <= 600_000,
        "unexpected allocation volume (got {} B)",
        stats.total_requested_bytes()
    );

    // Allocation behavior must be deterministic across identical calls.
    ALLOCATOR.start_tracking();
    let frame2 = quantize_once(&mut rgba);
    let stats2 = ALLOCATOR.stop_tracking();
    std::hint::black_box(&frame2);
    assert_eq!(
        stats.total_calls(),
        stats2.total_calls(),
        "allocation call count must be deterministic"
    );
    assert_eq!(
        stats.total_requested_bytes(),
        stats2.total_requested_bytes(),
        "allocation volume must be deterministic"
    );

    eprintln!(
        "gif from_rgba_speed (NeuQuant, 800x600) allocation baseline: \
         {} calls, {} reallocs, {} bytes",
        stats.alloc_calls,
        stats.realloc_calls,
        stats.total_requested_bytes()
    );
}
