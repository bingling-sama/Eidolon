//! Regenerate `schemas/scene.json` from [`eidolon_core::spec::SceneSpec`].
//!
//! Run with:
//! ```sh
//! cargo run -p eidolon-core --features serde --example generate_scene_schema
//! ```

fn main() {
    let json = eidolon_core::spec::scene_schema_json();
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/scene.json");
    std::fs::write(path, format!("{json}\n")).expect("write schemas/scene.json");
    println!("wrote {path}");
}
