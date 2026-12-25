//! GPU-backed background rendering tests: solid color, image fit modes, panorama
//! (directional markers, yaw/pitch response, seam wrap, pan invariance), and alpha
//! compositing over characters (including semi-transparent skin pixels).
//!
//! These are deterministic pixel probes (no golden hashes), so they are backend-independent;
//! CI runs them under llvmpipe software rendering.
//!
//! Manual acceptance (not automatable headless): the windowed preview and the offscreen
//! export share `encode_render_pass`, so a windowed-vs-exported PNG pixel/alpha comparison
//! is verified by hand in the studio (semi-transparent skin over a background image).

#![cfg(not(target_arch = "wasm32"))]

mod common;

use common::resource_str;
use eidolon_core::background::{Background, BackgroundFit};
use eidolon_core::camera::{Camera, Projection};
use eidolon_core::character::{Character, SkinType};
use eidolon_core::renderer::Renderer;
use eidolon_core::scene::Scene;
use image::{ImageBuffer, Rgba, RgbaImage};

fn png_bytes(img: &RgbaImage) -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img.clone())
        .write_to(&mut cursor, image::ImageFormat::Png)
        .expect("encode png");
    cursor.into_inner()
}

fn empty_scene(background: Option<Background>) -> Scene {
    Scene {
        characters: Vec::new(),
        camera: Camera::default(),
        background,
    }
}

fn pixel(image: &ImageBuffer<Rgba<u8>, Vec<u8>>, x: u32, y: u32) -> [u8; 4] {
    image.get_pixel(x, y).0
}

#[test]
fn color_background_fills_viewport_with_its_alpha() {
    let renderer = Renderer::new().expect("create renderer");
    let scene = empty_scene(Some(Background::Color([1.0, 0.0, 0.0, 0.5])));
    let image = renderer.render_scene(&scene, 8, 8).expect("render");
    for y in 0..8 {
        for x in 0..8 {
            assert_eq!(pixel(&image, x, y), [255, 0, 0, 128], "pixel {x},{y}");
        }
    }
}

#[test]
fn color_background_alpha_zero_stays_transparent() {
    let renderer = Renderer::new().expect("create renderer");
    let scene = empty_scene(Some(Background::Color([0.0, 1.0, 0.0, 0.0])));
    let image = renderer.render_scene(&scene, 4, 4).expect("render");
    assert_eq!(pixel(&image, 2, 2), [0, 255, 0, 0]);
}

#[test]
fn image_background_fit_modes() {
    let renderer = Renderer::new().expect("create renderer");

    // 2x1 image: left texel red, right texel blue.
    let mut tex = RgbaImage::new(2, 1);
    tex.put_pixel(0, 0, Rgba([255, 0, 0, 255]));
    tex.put_pixel(1, 0, Rgba([0, 0, 255, 255]));
    let background = renderer
        .load_background_image_from_memory(&png_bytes(&tex))
        .expect("upload background");

    // 4x4 square viewport (aspect 1 < image aspect 2).

    // Stretch: full screen, left red, right blue, opaque everywhere.
    let stretch = background.clone().with_fit(BackgroundFit::Stretch);
    let image = renderer
        .render_scene(&empty_scene(Some(stretch)), 4, 4)
        .expect("render stretch");
    let left = pixel(&image, 0, 1);
    let right = pixel(&image, 3, 1);
    assert_eq!(left[3], 255);
    assert!(left[0] > 200 && left[2] < 60, "left pixel {left:?}");
    assert!(right[2] > 200 && right[0] < 60, "right pixel {right:?}");

    // Cover: image fills the viewport, cropped horizontally — opaque everywhere.
    let cover = background.clone().with_fit(BackgroundFit::Cover);
    let image = renderer
        .render_scene(&empty_scene(Some(cover)), 4, 4)
        .expect("render cover");
    for y in 0..4 {
        for x in 0..4 {
            assert_eq!(pixel(&image, x, y)[3], 255, "cover alpha at {x},{y}");
        }
    }
    let cover_left = pixel(&image, 0, 1);
    let cover_right = pixel(&image, 3, 1);
    assert!(cover_left[0] > cover_left[2], "cover left {cover_left:?}");
    assert!(
        cover_right[2] > cover_right[0],
        "cover right {cover_right:?}"
    );

    // Contain: image fits by width (x identity), letterboxed top/bottom → backdrop shows.
    let contain = background.clone().with_fit(BackgroundFit::Contain);
    let image = renderer
        .render_scene(&empty_scene(Some(contain)), 4, 4)
        .expect("render contain");
    assert_eq!(
        pixel(&image, 1, 0)[3],
        0,
        "letterbox row must be transparent"
    );
    assert_eq!(pixel(&image, 1, 2)[3], 255, "image row must be opaque");
    let mid_left = pixel(&image, 0, 2);
    let mid_right = pixel(&image, 3, 2);
    assert!(
        mid_left[0] > 200 && mid_left[2] < 60,
        "contain left {mid_left:?}"
    );
    assert!(
        mid_right[2] > 200 && mid_right[0] < 60,
        "contain right {mid_right:?}"
    );
}

#[test]
fn panorama_responds_to_pitch() {
    let renderer = Renderer::new().expect("create renderer");

    // 64x32 equirect: white band across the horizon rows, black elsewhere.
    let mut tex = RgbaImage::new(64, 32);
    for y in 0..32 {
        let color = if (14..=17).contains(&y) {
            Rgba([255, 255, 255, 255])
        } else {
            Rgba([0, 0, 0, 255])
        };
        for x in 0..64 {
            tex.put_pixel(x, y, color);
        }
    }
    let panorama = renderer
        .load_panorama_from_memory(&png_bytes(&tex))
        .expect("upload panorama");

    // Default camera (pitch 90): horizon in the middle → white center pixel.
    let scene = empty_scene(Some(panorama.clone()));
    let image = renderer
        .render_scene(&scene, 200, 100)
        .expect("render horizon");
    let center = pixel(&image, 100, 50);
    assert!(
        center[0] > 200 && center[1] > 200,
        "horizon center {center:?}"
    );

    // Pitch 45 (looking up): center samples the upper hemisphere → black.
    let up = Camera {
        pitch: 45.0,
        ..Camera::default()
    };
    let scene = Scene {
        characters: Vec::new(),
        camera: up,
        background: Some(panorama),
    };
    let image = renderer.render_scene(&scene, 200, 100).expect("render up");
    let center = pixel(&image, 100, 50);
    assert!(center[0] < 40, "up center {center:?}");
}

#[test]
fn panorama_seam_wraps_at_u_boundary() {
    let renderer = Renderer::new().expect("create renderer");

    // 64x32 equirect: red stripe spanning the u=0/1 seam, black elsewhere.
    let mut tex = RgbaImage::new(64, 32);
    for y in 0..32 {
        for x in 0..64 {
            let in_stripe = x >= 62 || x <= 2;
            tex.put_pixel(
                x,
                y,
                if in_stripe {
                    Rgba([255, 0, 0, 255])
                } else {
                    Rgba([0, 0, 0, 255])
                },
            );
        }
    }
    let panorama = renderer
        .load_panorama_from_memory(&png_bytes(&tex))
        .expect("upload panorama");

    // yaw 90 → sight direction -x → u = 1.0, sampling the seam with Repeat addressing.
    let camera = Camera {
        yaw: 90.0,
        ..Camera::default()
    };
    let scene = Scene {
        characters: Vec::new(),
        camera,
        background: Some(panorama),
    };
    let image = renderer
        .render_scene(&scene, 200, 100)
        .expect("render seam");
    let center = pixel(&image, 100, 50);
    assert!(center[0] > 200 && center[1] < 60, "seam center {center:?}");
}

#[test]
fn panorama_ignores_camera_translation() {
    let renderer = Renderer::new().expect("create renderer");

    // Quarter stripes so any yaw/pitch response would move visible content.
    let mut tex = RgbaImage::new(64, 32);
    for y in 0..32 {
        for x in 0..64 {
            let color = match (x / 16, y / 16) {
                (0, 0) => Rgba([255, 0, 0, 255]),
                (1, 0) => Rgba([0, 255, 0, 255]),
                (2, 0) => Rgba([0, 0, 255, 255]),
                (3, 0) => Rgba([255, 255, 0, 255]),
                (_, 1) => Rgba([255, 0, 255, 255]),
                _ => Rgba([0, 0, 0, 255]),
            };
            tex.put_pixel(x, y, color);
        }
    }
    let panorama = renderer
        .load_panorama_from_memory(&png_bytes(&tex))
        .expect("upload panorama");

    let render_with_target = |target: [f32; 3]| {
        let scene = Scene {
            characters: Vec::new(),
            camera: Camera {
                yaw: 195.0,
                pitch: 75.0,
                scale: 1.0,
                target,
                projection: Default::default(),
            },
            background: Some(panorama.clone()),
        };
        renderer
            .render_scene(&scene, 120, 80)
            .expect("render panorama")
    };

    let a = render_with_target([0.0, 1.0, 0.0]);
    let b = render_with_target([8.0, -2.0, 3.0]);
    let raw = |img: &ImageBuffer<Rgba<u8>, Vec<u8>>| -> Vec<u8> {
        img.pixels().flat_map(|p| p.0).collect()
    };
    assert_eq!(raw(&a), raw(&b), "panning must not move the panorama");
}

#[test]
fn panorama_directional_markers_follow_yaw() {
    let renderer = Renderer::new().expect("create renderer");

    // 64x32 equirect with four colored vertical stripes marking directions:
    // red ≈ u 0.125, green ≈ 0.375, blue ≈ 0.625, yellow ≈ 0.875 (black elsewhere).
    let mut tex = RgbaImage::new(64, 32);
    let stripes: [(std::ops::Range<u32>, Rgba<u8>); 4] = [
        (6..10, Rgba([255, 0, 0, 255])),
        (22..26, Rgba([0, 255, 0, 255])),
        (38..42, Rgba([0, 0, 255, 255])),
        (54..58, Rgba([255, 255, 0, 255])),
    ];
    for y in 0..32 {
        for x in 0..64 {
            let color = stripes
                .iter()
                .find(|(range, _)| range.contains(&x))
                .map(|(_, color)| *color)
                .unwrap_or(Rgba([0, 0, 0, 255]));
            tex.put_pixel(x, y, color);
        }
    }
    let panorama = renderer
        .load_panorama_from_memory(&png_bytes(&tex))
        .expect("upload panorama");

    // Each yaw points the sight direction at a marker stripe; the screen-center pixel
    // must sample that stripe's color.
    let cases = [
        (45.0, [255, 0, 0]),    // dir (-,-) → u 0.125 → red
        (315.0, [0, 255, 0]),   // dir (+,-) → u 0.375 → green
        (225.0, [0, 0, 255]),   // dir (+,+) → u 0.625 → blue
        (135.0, [255, 255, 0]), // dir (-,+) → u 0.875 → yellow
    ];
    for (yaw, expected) in cases {
        let camera = Camera {
            yaw,
            ..Camera::default()
        };
        let scene = Scene {
            characters: Vec::new(),
            camera,
            background: Some(panorama.clone()),
        };
        let image = renderer
            .render_scene(&scene, 200, 100)
            .expect("render marker");
        let center = pixel(&image, 100, 50);
        for (channel, expected_value) in center.iter().zip(expected) {
            assert!(
                (*channel as i32 - expected_value).abs() < 12,
                "yaw {yaw}: center {center:?}"
            );
        }
    }

    // Orthographic projection: the center ray is still the sight direction, so the marker
    // keeps following yaw. Off-axis rays fan out with the tiny angular extent of the ortho
    // frustum (documented on `BACKGROUND_SHADER`), so only the center is pinned here.
    let camera = Camera {
        yaw: 45.0,
        projection: Projection::Orthographic,
        ..Camera::default()
    };
    let scene = Scene {
        characters: Vec::new(),
        camera,
        background: Some(panorama),
    };
    let image = renderer
        .render_scene(&scene, 200, 100)
        .expect("render ortho marker");
    let center = pixel(&image, 100, 50);
    assert!(
        center[0] > 200 && center[1] < 60 && center[2] < 60,
        "ortho center {center:?}"
    );
}

#[test]
fn semi_transparent_skin_composites_over_background() {
    let renderer = Renderer::new().expect("create renderer");

    // Uniform 50%-alpha red skin: both body layers composite to alpha ≈ 0.75 over the
    // backdrop, so a semi-transparent character must show the background through it.
    let mut tex = RgbaImage::new(64, 64);
    for pixel in tex.pixels_mut() {
        *pixel = Rgba([255, 0, 0, 128]);
    }
    let body = renderer
        .load_body_from_memory(&png_bytes(&tex), SkinType::Classic)
        .expect("upload skin");
    let character = Character::from_body(body);
    let camera = Camera::default();

    // Over a transparent backdrop the skin pixel stays semi-transparent.
    let scene = Scene::with_characters(vec![character.clone()], camera);
    let image = renderer.render_scene(&scene, 200, 200).expect("render");
    let center = pixel(&image, 100, 100);
    assert!(
        center[3] < 255 && center[3] > 150,
        "semi-transparent skin must stay translucent: {center:?}"
    );

    // Over an opaque backdrop the alpha saturates and the backdrop bleeds through.
    let scene = Scene::with_characters_and_background(
        vec![character],
        camera,
        Some(Background::Color([0.0, 1.0, 0.0, 1.0])),
    );
    let image = renderer.render_scene(&scene, 200, 200).expect("render");
    let center = pixel(&image, 100, 100);
    assert_eq!(
        center[3], 255,
        "opaque backdrop must saturate the alpha: {center:?}"
    );
    assert!(
        center[1] > 30,
        "backdrop must bleed through semi-transparent skin: {center:?}"
    );
}

#[test]
fn opaque_background_sits_behind_the_character() {
    let renderer = Renderer::new().expect("create renderer");

    let body = renderer
        .load_body(&resource_str("bingling_sama.png"), SkinType::Classic)
        .expect("load body");
    let character = Character::from_body(body);

    let camera = Camera::default();

    // No background: transparent corners.
    let scene = Scene {
        characters: vec![character.clone()],
        camera,
        background: None,
    };
    let transparent = renderer.render_scene(&scene, 200, 200).expect("render");
    assert_eq!(
        pixel(&transparent, 4, 4)[3],
        0,
        "corner alpha without background"
    );

    // Opaque green background: corners become opaque green.
    let scene = Scene {
        characters: vec![character],
        camera,
        background: Some(Background::Color([0.0, 1.0, 0.0, 1.0])),
    };
    let opaque = renderer.render_scene(&scene, 200, 200).expect("render");
    assert_eq!(
        pixel(&opaque, 4, 4),
        [0, 255, 0, 255],
        "corner pixel with background"
    );
}
