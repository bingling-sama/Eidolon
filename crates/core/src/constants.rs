//! Embedded WGSL for the Minecraft skin mesh, and the constants that go with it.

/// The tint of a [highlighted](crate::character::Character::highlighted) character: a gold color
/// in RGB, and in the last component how much of it is mixed in, from 0 to 1.
pub(crate) const HIGHLIGHT: [f32; 4] = [1.0, 0.8, 0.2, 0.35];

/// Skin mesh shader (vertex + fragment).
///
/// Vertex stage: applies `uniforms.perspective`, `view`, `model`, and displaces vertices along
/// the normal by `uniforms.offset` (small positive values push the overlay layer outward).
///
/// Fragment stage: nearest-neighbor sampling via `s_skin`, discards near-transparent texels,
/// then pure ambient lighting (1.0), with `uniforms.highlight.rgb` mixed in by
/// `uniforms.highlight.a`.
///
/// # Bind groups
///
/// - Group 0, binding 0: uniform buffer (`Uniforms`: projection, view, model, offset, highlight).
/// - Group 1, binding 0: skin `texture_2d`.
/// - Group 1, binding 1: sampler (configured as nearest in the render pipeline).
pub const SHADER: &str = r#"
struct Uniforms {
    perspective: mat4x4<f32>,
    view: mat4x4<f32>,
    model: mat4x4<f32>,
    offset: f32,
    highlight: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

@group(1) @binding(0)
var t_skin: texture_2d<f32>;
@group(1) @binding(1)
var s_skin: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tex_coords: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) tex_coords: vec2<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let modelview = uniforms.view * uniforms.model;
    out.tex_coords = in.tex_coords;
    let normal_matrix = mat3x3<f32>(
        uniforms.model[0].xyz,
        uniforms.model[1].xyz,
        uniforms.model[2].xyz,
    );
    out.normal = normal_matrix * in.normal;
    let offset_position = in.position + in.normal * uniforms.offset;
    out.clip_position = uniforms.perspective * modelview * vec4<f32>(offset_position, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let tex_color = textureSample(t_skin, s_skin, in.tex_coords);

    if (tex_color.a < 0.01) {
        discard;
    }

    let ambient = 1.0;
    let color = mix(tex_color.rgb * ambient, uniforms.highlight.rgb, uniforms.highlight.a);
    return vec4<f32>(color, tex_color.a);
}
"#;

/// Unlit textured billboard shader used for player nametags.
pub const NAMETAG_SHADER: &str = r#"
struct Uniforms {
    perspective: mat4x4<f32>,
    view: mat4x4<f32>,
    model: mat4x4<f32>,
    offset: f32,
}

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

@group(1) @binding(0)
var t_nametag: texture_2d<f32>;
@group(1) @binding(1)
var s_nametag: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) tex_coords: vec2<f32>,
}

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) tex_coords: vec2<f32>,
}

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.tex_coords = in.tex_coords;
    out.clip_position = uniforms.perspective * uniforms.view * uniforms.model
        * vec4<f32>(in.position, 1.0);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return textureSample(t_nametag, s_nametag, in.tex_coords);
}

@fragment
fn fs_see_through(in: VertexOutput) -> @location(0) vec4<f32> {
    let tex_color = textureSample(t_nametag, s_nametag, in.tex_coords);
    return vec4<f32>(tex_color.rgb, tex_color.a * 0.25);
}
"#;

/// Background shader: fullscreen 2D image (fit modes) and equirectangular panorama.
///
/// A single vertex entry point emits a fullscreen triangle (no vertex buffer). The image
/// fragment applies the requested fit (`cover`/`contain`/`stretch`); out-of-range `contain`
/// texels are discarded, revealing the backdrop. The panorama fragment unprojects each pixel
/// with the rotation-only inverse view-projection (translation removed) and samples the
/// equirectangular texture with `u = atan2(z, x)/(2π)+0.5`, `v = asin(y)/π+0.5`.
///
/// Under a perspective lens the reconstructed rays spread across the field of view. Under an
/// orthographic lens the rays fan out from the eye with the (tiny) angular extent of the
/// ortho frustum, so the panorama reads as a long-focal-length view that still follows
/// yaw/pitch — not a flat solid color.
///
/// # Bind groups
///
/// - Group 0, binding 0: uniform buffer (`BackgroundUniforms`: viewport, fit, inv view-proj).
/// - Group 1, binding 0: background `texture_2d`.
/// - Group 1, binding 1: sampler (image: linear + transparent border; panorama: linear, u-repeat).
pub const BACKGROUND_SHADER: &str = r#"
const PI: f32 = 3.141592653589793;

struct BackgroundUniforms {
    viewport: vec2<f32>,
    fit: u32,
    inv_view_proj: mat4x4<f32>,
}

@group(0) @binding(0)
var<uniform> u_bg: BackgroundUniforms;

@group(1) @binding(0)
var t_bg: texture_2d<f32>;
@group(1) @binding(1)
var s_bg: sampler;

struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) ndc: vec2<f32>,
}

@vertex
fn vs_background(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var p = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    var out: VertexOutput;
    out.position = vec4<f32>(p[vertex_index], 0.0, 1.0);
    out.ndc = p[vertex_index];
    // Flip y so the image renders upright (texture row 0 is the top).
    out.uv = vec2<f32>(p[vertex_index].x * 0.5 + 0.5, 0.5 - p[vertex_index].y * 0.5);
    return out;
}

@fragment
fn fs_image(in: VertexOutput) -> @location(0) vec4<f32> {
    let image_dims = textureDimensions(t_bg);
    let image_aspect = f32(image_dims.x) / f32(image_dims.y);
    let screen_aspect = u_bg.viewport.x / u_bg.viewport.y;

    var image_uv: vec2<f32>;
    if (u_bg.fit == 2u) {
        // Stretch: identity mapping.
        image_uv = in.uv;
    } else if (u_bg.fit == 0u) {
        // Cover: fill the viewport, crop the longer image axis.
        if (screen_aspect > image_aspect) {
            image_uv = vec2<f32>(in.uv.x, (in.uv.y - 0.5) * (image_aspect / screen_aspect) + 0.5);
        } else {
            image_uv = vec2<f32>((in.uv.x - 0.5) * (screen_aspect / image_aspect) + 0.5, in.uv.y);
        }
    } else {
        // Contain: fit entirely; discard the letterbox/pillarbox area so the backdrop shows.
        if (screen_aspect > image_aspect) {
            image_uv = vec2<f32>((in.uv.x - 0.5) * (screen_aspect / image_aspect) + 0.5, in.uv.y);
        } else {
            image_uv = vec2<f32>(in.uv.x, (in.uv.y - 0.5) * (image_aspect / screen_aspect) + 0.5);
        }
    }
    if (image_uv.x < 0.0 || image_uv.x > 1.0 || image_uv.y < 0.0 || image_uv.y > 1.0) {
        discard;
    }
    return textureSample(t_bg, s_bg, image_uv);
}

@fragment
fn fs_panorama(in: VertexOutput) -> @location(0) vec4<f32> {
    let clip = vec4<f32>(in.ndc, 0.5, 1.0);
    let world = u_bg.inv_view_proj * clip;
    let direction = normalize(world.xyz / world.w);
    let u = atan2(direction.z, direction.x) / (2.0 * PI) + 0.5;
    let v = asin(clamp(direction.y, -1.0, 1.0)) / PI + 0.5;
    return textureSample(t_bg, s_bg, vec2<f32>(u, v));
}
"#;
