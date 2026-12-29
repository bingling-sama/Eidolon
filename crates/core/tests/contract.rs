//! Contract test matrix backed by the shared fixtures under `tests/contract/`.
//!
//! Three entry points (CLI, WASM, server) converge on `eidolon-core` as the single
//! source of truth. The fixtures here are the regression baseline for that convergence:
//!
//! - `enums.json` — the canonical name table for every public domain enum.
//! - `errors.json` — the `ErrorKind` machine-code table and its per-entry translation
//!   (CLI exit code, HTTP status code, JS `Error.code`).
//! - `scene-specs/*.json` — `SceneSpec` fixtures (valid and invalid), shared by all entries.
//!
//! The enum/error sections do not require the `serde` feature (they only exercise
//! `FromStr`/`Display`/`ErrorKind`); the `SceneSpec` section is gated behind it.

use std::fmt::Debug;
use std::str::FromStr;

use eidolon_core::animation::{AnimationPreset, LoopMode};
use eidolon_core::back_equipment::BackEquipmentKind;
use eidolon_core::background::BackgroundFit;
use eidolon_core::body::SkinType;
use eidolon_core::camera::{Projection, ViewPreset};
use eidolon_core::check::{CheckKind, Severity};
use eidolon_core::error::ErrorKind;
use eidolon_core::output::{AnimationFormat, StaticFormat};
use eidolon_core::visibility::BodyPartId;

/// `tests/contract/` at the repository root, relative to this crate's manifest.
const CONTRACT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/contract");

fn contract_path(rel: &str) -> String {
    format!("{CONTRACT_DIR}/{rel}")
}

fn load_json(rel: &str) -> serde_json::Value {
    let path = contract_path(rel);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("failed to read {path}: {error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("failed to parse {path}: {error}"))
}

/// Assert that one enum's canonical names match `enums.json`, that every value's
/// `Display` output round-trips through `FromStr`, and that parsing is case-insensitive.
fn assert_enum_contract<T>(name: &str, all: &[T], enums: &serde_json::Value)
where
    T: Copy + PartialEq + Debug + std::fmt::Display + FromStr,
    T::Err: Debug,
{
    let expected: Vec<String> = enums
        .get(name)
        .unwrap_or_else(|| panic!("enums.json is missing {name}"))
        .as_array()
        .unwrap_or_else(|| panic!("enums.json.{name} must be an array"))
        .iter()
        .map(|value| {
            value
                .as_str()
                .unwrap_or_else(|| panic!("enums.json.{name} entry must be a string"))
                .to_owned()
        })
        .collect();

    let actual: Vec<String> = all.iter().map(ToString::to_string).collect();
    assert_eq!(actual, expected, "{name}: canonical names drifted");

    for value in all {
        let display = value.to_string();
        assert_eq!(
            display.parse::<T>().unwrap(),
            *value,
            "{name}: {display} does not round-trip through FromStr"
        );
        assert_eq!(
            display.to_ascii_uppercase().parse::<T>().unwrap(),
            *value,
            "{name}: {display} is not case-insensitive"
        );
    }
}

#[test]
fn enums_match_contract_fixture() {
    let enums = load_json("enums.json");

    // Every public domain enum must be present and nothing else.
    const EXPECTED_KEYS: [&str; 12] = [
        "SkinType",
        "AnimationPreset",
        "LoopMode",
        "BackgroundFit",
        "Projection",
        "ViewPreset",
        "StaticFormat",
        "AnimationFormat",
        "BackEquipmentKind",
        "BodyPartId",
        "CheckKind",
        "Severity",
    ];
    let object = enums.as_object().expect("enums.json must be an object");
    assert_eq!(object.len(), EXPECTED_KEYS.len(), "enums.json key count");
    for key in EXPECTED_KEYS {
        assert!(object.contains_key(key), "enums.json is missing {key}");
    }

    assert_enum_contract::<SkinType>("SkinType", SkinType::ALL, &enums);
    assert_enum_contract::<AnimationPreset>("AnimationPreset", &AnimationPreset::ALL, &enums);
    assert_enum_contract::<LoopMode>("LoopMode", LoopMode::ALL, &enums);
    assert_enum_contract::<BackgroundFit>("BackgroundFit", BackgroundFit::ALL, &enums);
    assert_enum_contract::<Projection>("Projection", Projection::ALL, &enums);
    assert_enum_contract::<ViewPreset>("ViewPreset", ViewPreset::ALL, &enums);
    assert_enum_contract::<StaticFormat>("StaticFormat", StaticFormat::ALL, &enums);
    assert_enum_contract::<AnimationFormat>("AnimationFormat", AnimationFormat::ALL, &enums);
    assert_enum_contract::<BackEquipmentKind>("BackEquipmentKind", BackEquipmentKind::ALL, &enums);
    assert_enum_contract::<BodyPartId>("BodyPartId", BodyPartId::ALL, &enums);
    assert_enum_contract::<CheckKind>("CheckKind", CheckKind::ALL, &enums);
    assert_enum_contract::<Severity>("Severity", Severity::ALL, &enums);
}

/// Every [`ErrorKind`], in declaration order. `ErrorKind` has no `ALL` constant, so the
/// contract test enumerates it here and asserts it matches `errors.json` 1:1 — adding a
/// variant without an `errors.json` entry (or vice versa) fails this test.
const ALL_KINDS: [ErrorKind; 12] = [
    ErrorKind::Io,
    ErrorKind::Image,
    ErrorKind::Gpu,
    ErrorKind::Model,
    ErrorKind::Texture,
    ErrorKind::Conversion,
    ErrorKind::InvalidPath,
    ErrorKind::Output,
    ErrorKind::Surface,
    ErrorKind::InvalidValue,
    ErrorKind::NotFound,
    ErrorKind::InvalidState,
];

#[test]
fn error_kinds_match_contract_fixture() {
    let errors = load_json("errors.json");
    let object = errors.as_object().expect("errors.json must be an object");

    assert_eq!(object.len(), ALL_KINDS.len(), "errors.json key count");

    for kind in ALL_KINDS {
        let code = kind.as_str();
        let entry = object
            .get(code)
            .unwrap_or_else(|| panic!("errors.json is missing {code}"));
        assert_eq!(
            entry["js_code"].as_str(),
            Some(code),
            "{code}: js_code must equal the machine code"
        );
    }

    // No orphan keys on the fixture side either.
    for key in object.keys() {
        assert!(
            ALL_KINDS.iter().any(|kind| kind.as_str() == key.as_str()),
            "errors.json has an unknown key {key}"
        );
    }
}

#[test]
fn error_mapping_table_matches_contract_fixture() {
    let errors = load_json("errors.json");

    // The single translation table, mirrored here from the entry points so a change
    // in any of them (or in the fixture) is caught as drift:
    // - CLI exit codes: crates/cli/src/commands.rs `exit_code_kind`.
    // - HTTP status codes: examples/server/src/error.rs `core_status`.
    let cli_exit: &[(&str, u8)] = &[
        ("io", 3),
        ("image", 2),
        ("gpu", 4),
        ("model", 4),
        ("texture", 2),
        ("conversion", 2),
        ("invalid_path", 3),
        ("output", 5),
        ("surface", 4),
        ("invalid_value", 2),
        ("not_found", 2),
        ("invalid_state", 1),
    ];
    let http_status: &[(&str, u16)] = &[
        ("io", 500),
        ("image", 500),
        ("gpu", 503),
        ("model", 500),
        ("texture", 400),
        ("conversion", 400),
        ("invalid_path", 400),
        ("output", 500),
        ("surface", 503),
        ("invalid_value", 400),
        ("not_found", 404),
        ("invalid_state", 409),
    ];

    for (code, exit) in cli_exit {
        assert_eq!(
            errors[code]["cli_exit_code"].as_u64().unwrap() as u8,
            *exit,
            "{code}: cli_exit_code drifted"
        );
    }
    for (code, status) in http_status {
        assert_eq!(
            errors[code]["http_status"].as_u64().unwrap() as u16,
            *status,
            "{code}: http_status drifted"
        );
    }
}

/// `SceneSpec` fixtures need the `serde` feature; the enum/error sections above do not.
#[cfg(feature = "serde")]
mod scene_spec_contract {
    use super::*;
    use eidolon_core::error::EidolonError;
    use eidolon_core::spec::SceneSpec;

    fn parse_spec(rel: &str) -> SceneSpec {
        let path = contract_path(rel);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("failed to read {path}: {error}"));
        serde_json::from_str(&text)
            .unwrap_or_else(|error| panic!("failed to parse {path}: {error}"))
    }

    fn assert_invalid_value_field(result: Result<(), EidolonError>, field: &str) {
        match result {
            Err(EidolonError::InvalidValue {
                field: Some(actual),
                ..
            }) => assert_eq!(actual, field, "expected InvalidValue on {field}"),
            other => panic!("expected InvalidValue on {field}, got {other:?}"),
        }
    }

    #[test]
    fn valid_fixtures_parse_validate_and_roundtrip() {
        for rel in [
            "scene-specs/minimal.json",
            "scene-specs/full.json",
            "scene-specs/golden.json",
        ] {
            let spec = parse_spec(rel);
            spec.validate()
                .unwrap_or_else(|error| panic!("{rel} should validate: {error}"));

            // SceneSpec -> JSON -> SceneSpec is lossless.
            let json = serde_json::to_string(&spec).unwrap();
            let back: SceneSpec = serde_json::from_str(&json).unwrap();
            assert_eq!(back, spec, "{rel} did not round-trip");
        }
    }

    #[test]
    fn invalid_fixtures_return_expected_errors() {
        assert_invalid_value_field(
            parse_spec("scene-specs/invalid/zero-viewport.json").validate(),
            "viewport",
        );
        assert_invalid_value_field(
            parse_spec("scene-specs/invalid/camera-zoom-out-of-range.json").validate(),
            "camera.zoom",
        );
        assert_invalid_value_field(
            parse_spec("scene-specs/invalid/background-conflict.json").validate(),
            "background",
        );
        assert_invalid_value_field(
            parse_spec("scene-specs/invalid/duplicate-character-id.json").validate(),
            "characters.id",
        );
        assert_invalid_value_field(
            parse_spec("scene-specs/invalid/empty-texture-ref.json").validate(),
            "characters.texture",
        );

        // An empty character list is rejected without a field binding.
        assert!(matches!(
            parse_spec("scene-specs/invalid/empty-characters.json").validate(),
            Err(EidolonError::InvalidValue { field: None, .. })
        ));

        // A non-canonical enum name is rejected at deserialization, before validate().
        let path = contract_path("scene-specs/invalid/unknown-skin-type.json");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(
            serde_json::from_str::<SceneSpec>(&text).is_err(),
            "unknown skinType must fail deserialization"
        );
    }
}
