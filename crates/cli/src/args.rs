use std::fmt::Display;
use std::path::PathBuf;
use std::str::FromStr;

use clap::builder::TypedValueParser;
use clap::{Parser, Subcommand};
use eidolon_core::animation::AnimationPreset;
use eidolon_core::background::BackgroundFit;
use eidolon_core::camera::ViewPreset;
use eidolon_core::check::{CheckKind, Severity};
use eidolon_core::error::EidolonError;
use eidolon_core::limits::{FPS_RANGE, MAX_ANIMATION_DIMENSION, SPEED_RANGE};
use eidolon_core::visibility::BodyPartId;

/// The canonical `&'static str` name of a core enum, matching its `as_str`.
trait CanonicalName: Copy {
    fn canonical_name(self) -> &'static str;
}

impl CanonicalName for AnimationPreset {
    fn canonical_name(self) -> &'static str {
        self.as_str()
    }
}

impl CanonicalName for BodyPartId {
    fn canonical_name(self) -> &'static str {
        self.as_str()
    }
}

impl CanonicalName for ViewPreset {
    fn canonical_name(self) -> &'static str {
        self.as_str()
    }
}

impl CanonicalName for BackgroundFit {
    fn canonical_name(self) -> &'static str {
        self.as_str()
    }
}

impl CanonicalName for CheckKind {
    fn canonical_name(self) -> &'static str {
        self.as_str()
    }
}

impl CanonicalName for Severity {
    fn canonical_name(self) -> &'static str {
        self.as_str()
    }
}

/// A [`TypedValueParser`] that offers a core enum's canonical names as possible
/// values (for `--help`) and parses them through the enum's case-insensitive
/// [`FromStr`]. The name list comes from core's `ALL`, so the CLI no longer
/// maintains its own per-enum vocabulary.
fn enum_parser<T>(all: &'static [T]) -> impl TypedValueParser<Value = T>
where
    T: FromStr + CanonicalName + Clone + Send + Sync + 'static,
    T::Err: Display,
{
    let names: Vec<&'static str> = all.iter().map(|v| v.canonical_name()).collect();
    clap::builder::PossibleValuesParser::new(names)
        .try_map(|s| s.parse::<T>().map_err(|e| e.to_string()))
}

/// Minecraft skin renderer and skin-atlas utilities.
#[derive(Parser, Debug)]
#[command(
    author, version, about, long_about = None,
    after_help = "EXAMPLES:\n  \
                  eidolon render skin.png\n  \
                  eidolon render skin.png out.webp --slim --posture wave\n  \
                  eidolon render skin.png walk.gif --animate --posture walk\n  \
                  eidolon preview skin.png --cam-zoom 2.0\n  \
                  eidolon convert old_skin.png new_skin.png\n  \
                  eidolon check skin.png --kind classic --strict\n  \
                  eidolon check cape.png --kind cape --json"
)]
pub struct Args {
    #[command(subcommand)]
    pub command: Command,
}

pub fn parse_animation_speed(s: &str) -> Result<f32, String> {
    let value: f32 = s
        .parse()
        .map_err(|_| format!("'{s}' is not a valid number"))?;
    if value.is_finite() && SPEED_RANGE.contains(&value) {
        Ok(value)
    } else {
        Err(format!(
            "speed must be between {} and {}, got {value}",
            SPEED_RANGE.start(),
            SPEED_RANGE.end()
        ))
    }
}

#[derive(Parser, Debug)]
pub struct ViewportArgs {
    /// Output image or window width in pixels.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub width: Option<u32>,
    /// Output image or window height in pixels.
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..))]
    pub height: Option<u32>,
}

impl ViewportArgs {
    /// The effective output size, falling back to the 800×600 default when a side is unset.
    pub fn size(&self) -> (u32, u32) {
        (self.width.unwrap_or(800), self.height.unwrap_or(600))
    }

    /// The sides the caller named, or `None` when neither `--width` nor `--height` was given.
    ///
    /// A side is `None` when its flag is absent, so a caller can override only the named side of a
    /// scene-config viewport and leave the other untouched.
    pub fn explicit(&self) -> Option<(Option<u32>, Option<u32>)> {
        if self.width.is_none() && self.height.is_none() {
            None
        } else {
            Some((self.width, self.height))
        }
    }
}

#[derive(Parser, Debug)]
pub struct RenderAnimationArgs {
    /// Render a complete animation cycle instead of a static frame. With several characters, the
    /// cycle lasts until all of them are back at their starting pose.
    #[arg(long)]
    pub animate: bool,

    /// Animation frames per second.
    #[arg(long, default_value_t = 30, value_parser = clap::value_parser!(u32).range((*FPS_RANGE.start() as i64)..=(*FPS_RANGE.end() as i64)), requires = "animate")]
    pub fps: u32,

    /// Animation playback speed multiplier.
    #[arg(long, default_value_t = 1.0, value_parser = parse_animation_speed, requires = "animate")]
    pub speed: f32,

    /// Animation repetitions in the output metadata; 0 loops forever.
    #[arg(long, default_value_t = 0, requires = "animate")]
    pub loop_count: u16,
}

pub fn resolve_render_output(
    output: Option<String>,
    viewport: &ViewportArgs,
    animation: &RenderAnimationArgs,
) -> Result<String, EidolonError> {
    let output = output.unwrap_or_else(|| {
        if animation.animate {
            "output.webp".to_owned()
        } else {
            "output.png".to_owned()
        }
    });

    if !animation.animate {
        return Ok(output);
    }
    let (width, height) = viewport.size();
    if width > MAX_ANIMATION_DIMENSION || height > MAX_ANIMATION_DIMENSION {
        return Err(EidolonError::invalid_value(format!(
            "animated output dimensions must not exceed {MAX_ANIMATION_DIMENSION} pixels"
        )));
    }

    Ok(output)
}

/// Shared scene parameters for render and preview.
#[derive(Parser, Debug)]
pub struct SceneArgs {
    /// Use slim arm geometry (Alex-style, 3px arms). Default is classic (Steve, 4px).
    #[arg(long, conflicts_with = "scene_config")]
    pub slim: bool,

    /// Render a Minecraft-style player name above the character.
    #[arg(long, conflicts_with = "scene_config")]
    pub nametag: Option<String>,

    /// Hide nametag pixels completely when they are behind scene geometry.
    #[arg(long, conflicts_with = "scene_config")]
    pub disable_nametag_see_through: bool,

    /// Render a cape using the specified 64x32 PNG texture.
    #[arg(long, conflicts_with_all = ["elytra", "scene_config"])]
    pub cape: Option<String>,

    /// Render elytra using the specified 64x32 PNG texture.
    #[arg(long, conflicts_with_all = ["cape", "scene_config"])]
    pub elytra: Option<String>,

    /// Hide all inner/base body meshes. Cannot be combined with --scene-config.
    #[arg(long, conflicts_with = "scene_config")]
    pub hide_inner: bool,

    /// Hide all outer/overlay body meshes. Cannot be combined with --scene-config.
    #[arg(long, conflicts_with = "scene_config")]
    pub hide_outer: bool,

    /// Hide both layers of one or more body parts. Cannot be combined with --scene-config.
    #[arg(long, value_delimiter = ',', ignore_case = true, value_parser = enum_parser(BodyPartId::ALL), conflicts_with = "scene_config")]
    pub hide_parts: Vec<BodyPartId>,

    /// Override the posture's cape pitch in degrees.
    #[arg(long, conflicts_with = "scene_config")]
    pub cape_pitch: Option<f32>,

    /// Override the posture's elytra pitch in degrees.
    #[arg(long, conflicts_with = "scene_config")]
    pub elytra_pitch: Option<f32>,

    /// Override the posture's elytra opening angle in degrees.
    #[arg(long, conflicts_with = "scene_config")]
    pub elytra_spread: Option<f32>,

    /// Named orthographic camera view: front, back, left, right, top, isometric.
    #[arg(long, ignore_case = true, value_parser = enum_parser(ViewPreset::ALL))]
    pub view: Option<ViewPreset>,

    /// Override camera orbit yaw in degrees (default camera: 180).
    #[arg(long)]
    pub cam_yaw: Option<f32>,

    /// Override camera orbit pitch in degrees (default camera: 90).
    #[arg(long)]
    pub cam_pitch: Option<f32>,

    /// Override camera magnification; higher = larger (default: frame all characters).
    /// The zoom range is validated by core's scene specification.
    #[arg(long)]
    pub cam_zoom: Option<f32>,

    /// Render a 2D background image (PNG/JPEG/WebP/...) behind the scene.
    #[arg(long, conflicts_with = "panorama")]
    pub background_image: Option<String>,

    /// Render an equirectangular panorama/skybox behind the scene.
    #[arg(long, conflicts_with = "background_image")]
    pub panorama: Option<String>,

    /// How the background image fills the viewport: cover, contain, or stretch.
    #[arg(long, ignore_case = true, value_parser = enum_parser(BackgroundFit::ALL), default_value_t = BackgroundFit::Cover, requires = "background_image")]
    pub background_fit: BackgroundFit,

    /// Action posture: idle, walk, run, wave, fly.
    #[arg(long, ignore_case = true, value_parser = enum_parser(&AnimationPreset::ALL), default_value_t = AnimationPreset::Idle, conflicts_with = "scene_config")]
    pub posture: AnimationPreset,

    // ── per-joint overrides (power-user; shown in --help --long) ──
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub head_yaw: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub head_pitch: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub left_arm_roll: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub left_arm_pitch: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub right_arm_roll: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub right_arm_pitch: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub left_leg_pitch: Option<f32>,
    #[arg(long, hide_short_help = true, conflicts_with = "scene_config")]
    pub right_leg_pitch: Option<f32>,

    // ── world-space transform (power-user) ──
    #[arg(
        long,
        hide_short_help = true,
        default_value_t = 0.0,
        conflicts_with = "scene_config"
    )]
    pub pos_x: f32,
    #[arg(
        long,
        hide_short_help = true,
        default_value_t = 0.0,
        conflicts_with = "scene_config"
    )]
    pub pos_y: f32,
    #[arg(
        long,
        hide_short_help = true,
        default_value_t = 0.0,
        conflicts_with = "scene_config"
    )]
    pub pos_z: f32,

    #[arg(
        long,
        hide_short_help = true,
        default_value_t = 0.0,
        conflicts_with = "scene_config"
    )]
    pub rot_x: f32,
    #[arg(
        long,
        hide_short_help = true,
        default_value_t = 0.0,
        conflicts_with = "scene_config"
    )]
    pub rot_y: f32,
    #[arg(
        long,
        hide_short_help = true,
        default_value_t = 0.0,
        conflicts_with = "scene_config"
    )]
    pub rot_z: f32,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// Render the skin to a static image or animation file (headless).
    ///
    /// Static output accepts PNG or WebP. With --animate, output accepts
    /// GIF or Animated WebP.
    Render {
        /// Path to the skin PNG file. Required unless --scene-config is specified, and mutually
        /// exclusive with it (the config names its own skins).
        #[arg(
            required_unless_present = "scene_config",
            conflicts_with = "scene_config"
        )]
        skin: Option<String>,

        /// Path to scene configuration file (JSON or TOML).
        #[arg(long)]
        scene_config: Option<PathBuf>,

        /// Output path. Defaults to output.png, or output.webp with --animate.
        output: Option<String>,

        /// Output path, as an alternative to the positional OUTPUT argument.
        #[arg(
            short = 'o',
            long = "output",
            value_name = "PATH",
            conflicts_with = "output"
        )]
        output_flag: Option<String>,

        #[command(flatten)]
        viewport: ViewportArgs,

        #[command(flatten)]
        scene: SceneArgs,

        #[command(flatten)]
        animation: RenderAnimationArgs,
    },
    /// Open a live preview window.
    Preview {
        /// Path to the skin PNG file. Required unless --scene-config is specified.
        #[arg(required_unless_present = "scene_config")]
        skin: Option<String>,

        /// Path to scene configuration file (JSON or TOML).
        #[arg(long)]
        scene_config: Option<PathBuf>,

        /// Use a transparent window background instead of the opaque backdrop.
        #[arg(long)]
        transparent: bool,

        #[command(flatten)]
        viewport: ViewportArgs,

        #[command(flatten)]
        scene: SceneArgs,
    },
    /// Convert a legacy single-layer skin atlas to a square double-layer atlas.
    Convert {
        /// Input PNG (width must be twice the height).
        input: PathBuf,
        /// Output PNG path.
        #[arg(default_value = "output.png")]
        output: PathBuf,
    },
    /// Inspect and classify a Minecraft texture (skin, cape, elytra).
    Identify {
        /// Path to the texture PNG image.
        texture: PathBuf,
        /// Output format in JSON.
        #[arg(long)]
        json: bool,
    },
    /// Validate a texture against the Minecraft asset-specification rule set.
    ///
    /// Judgments use only UV layout and alpha (RGB content is never read);
    /// the image is never rewritten. Exit codes: 1 when errors are found
    /// (with --strict, warnings too), 2 for argument/read/decode failures.
    Check {
        /// Path to the texture PNG image.
        texture: PathBuf,
        /// Texture kind the image must conform to.
        #[arg(long, ignore_case = true, value_parser = enum_parser(CheckKind::ALL))]
        kind: CheckKind,
        /// Output findings as JSON.
        #[arg(long)]
        json: bool,
        /// Treat warnings as failures (exit code 1).
        #[arg(long)]
        strict: bool,
        /// Rule ID to skip entirely (scanning, judgment, and exit code).
        /// Repeatable.
        #[arg(long = "ignore", value_name = "ID")]
        ignore: Vec<String>,
        /// Only show findings at this severity or above; does not change the
        /// judgment or the exit code. Defaults to info (everything).
        #[arg(long, ignore_case = true, value_parser = enum_parser(Severity::ALL))]
        level: Option<Severity>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::{CommandFactory, Parser};
    use eidolon_core::output::OutputIntent;

    // ── view presets ──

    #[test]
    fn view_names_match_core_preset_names() {
        // The CLI parser is built from core's `ALL`, so the accepted names are
        // exactly core's canonical names; verify each one round-trips.
        for &view in ViewPreset::ALL {
            let name = view.to_string();
            assert_eq!(name.parse(), Ok(view), "{name}");
        }
    }

    #[test]
    fn view_help_lists_every_preset() {
        let mut command = Args::command();
        for name in ["render", "preview"] {
            let subcommand = command.find_subcommand_mut(name).unwrap();
            let help = subcommand.render_long_help().to_string();
            let (_, view_help) = help.split_once("--view <VIEW>").unwrap();
            let lines: Vec<_> = view_help.lines().map(str::trim).skip(1).take(3).collect();
            assert_eq!(
                lines,
                [
                    "Named orthographic camera view: front, back, left, right, top, isometric",
                    "",
                    "[possible values: front, back, left, right, top, isometric]",
                ],
                "{name}"
            );
        }
    }

    // ── parse_animation_speed ──

    #[test]
    fn parse_speed_uses_the_shared_limits() {
        assert_eq!(parse_animation_speed("0.25").unwrap(), 0.25);
        assert_eq!(parse_animation_speed("4.0").unwrap(), 4.0);
        assert!(parse_animation_speed("0.24").is_err());
        assert!(parse_animation_speed("4.01").is_err());
        assert!(parse_animation_speed("abc").is_err());
    }

    // ── CLI arg parsing ──

    #[test]
    fn cli_render_scene_config_parses() {
        let args = Args::try_parse_from(["eidolon", "render", "--scene-config", "scene.json"])
            .expect("scene config render parse");
        match args.command {
            Command::Render {
                skin, scene_config, ..
            } => {
                assert_eq!(skin, None);
                assert_eq!(scene_config, Some(PathBuf::from("scene.json")));
            }
            _ => panic!("Expected Render"),
        }

        let preview_args =
            Args::try_parse_from(["eidolon", "preview", "--scene-config", "scene.toml"])
                .expect("scene config preview parse");
        match preview_args.command {
            Command::Preview {
                skin, scene_config, ..
            } => {
                assert_eq!(skin, None);
                assert_eq!(scene_config, Some(PathBuf::from("scene.toml")));
            }
            _ => panic!("Expected Preview"),
        }
    }

    // ── #93: --scene-config must never reuse the positional skin as output ──

    #[test]
    fn cli_scene_config_rejects_positional_skin() {
        // With --scene-config the characters come from the config, so a positional SKIN is
        // rejected up front instead of being silently reused as the output path (which used to
        // overwrite the source skin).
        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "--scene-config",
            "cfg.toml",
            "skin.png",
        ])
        .is_err());
    }

    #[test]
    fn cli_scene_config_conflicts_with_single_skin_flags() {
        for flags in [
            &["--posture", "wave"][..],
            &["--slim"][..],
            &["--nametag", "Steve"][..],
            &["--cape", "cape.png"][..],
            &["--elytra", "cape.png"][..],
            &["--cape-pitch", "25"][..],
            &["--elytra-pitch", "18"][..],
            &["--elytra-spread", "42"][..],
            &["--pos-x", "1"][..],
            &["--pos-y", "1"][..],
            &["--pos-z", "1"][..],
            &["--rot-x", "1"][..],
            &["--rot-y", "1"][..],
            &["--rot-z", "1"][..],
        ] {
            let mut argv = vec!["eidolon", "render", "--scene-config", "cfg.toml"];
            argv.extend_from_slice(flags);
            assert!(
                Args::try_parse_from(argv).is_err(),
                "{flags:?} should conflict with --scene-config"
            );
        }
    }

    #[test]
    fn cli_scene_config_output_only_via_output_flag() {
        // With --scene-config the output is named by -o/--output; the positional OUTPUT is
        // unreachable because SKIN conflicts with --scene-config.
        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "--scene-config",
            "cfg.toml",
            "--output",
            "out.png",
        ])
        .expect("--output should name the output with --scene-config");
        let Command::Render {
            skin,
            scene_config,
            output,
            output_flag,
            ..
        } = args.command
        else {
            panic!("Expected Render");
        };
        assert_eq!(skin, None);
        assert_eq!(scene_config, Some(PathBuf::from("cfg.toml")));
        assert_eq!(output, None);
        assert_eq!(output_flag, Some("out.png".to_owned()));

        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "--scene-config",
            "cfg.toml",
            "-o",
            "out.webp",
        ])
        .expect("-o should name the output with --scene-config");
        let Command::Render {
            output,
            output_flag,
            ..
        } = args.command
        else {
            panic!("Expected Render");
        };
        assert_eq!(output, None);
        assert_eq!(output_flag, Some("out.webp".to_owned()));

        // Without --scene-config the positional OUTPUT still works, but -o and the positional
        // OUTPUT are mutually exclusive.
        let args = Args::try_parse_from(["eidolon", "render", "skin.png", "out.png"])
            .expect("positional output should still parse");
        let Command::Render { output, .. } = args.command else {
            panic!("Expected Render");
        };
        assert_eq!(output, Some("out.png".to_owned()));
    }

    #[test]
    fn cli_output_flag_conflicts_with_positional_output() {
        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "out.png",
            "-o",
            "other.png",
        ])
        .is_err());
    }

    #[test]
    fn cli_render_minimal() {
        let args =
            Args::try_parse_from(["eidolon", "render", "skin.png"]).expect("minimal render parse");
        match args.command {
            Command::Render {
                skin,
                scene_config,
                output,
                output_flag,
                viewport,
                scene,
                animation,
            } => {
                assert_eq!(skin, Some("skin.png".to_owned()));
                assert_eq!(scene_config, None);
                assert_eq!(output, None);
                assert_eq!(output_flag, None);
                assert_eq!(viewport.width, None);
                assert_eq!(viewport.height, None);
                assert_eq!(scene.cam_yaw, None);
                assert!(matches!(scene.posture, AnimationPreset::Idle));
                assert!(!animation.animate);
                assert_eq!(scene.nametag, None);
                assert_eq!(scene.cape, None);
                assert_eq!(scene.elytra, None);
                assert!(!scene.hide_inner);
                assert!(!scene.hide_outer);
                assert!(scene.hide_parts.is_empty());
            }
            _ => panic!("Expected Render"),
        }
    }

    #[test]
    fn cli_visibility_options_parse_and_reject_scene_config_conflicts() {
        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--hide-inner",
            "--hide-outer",
            "--hide-parts",
            "head,right-arm",
        ])
        .expect("visibility options should parse");
        let Command::Render { scene, .. } = args.command else {
            panic!("Expected Render");
        };
        assert!(scene.hide_inner);
        assert!(scene.hide_outer);
        assert_eq!(
            scene.hide_parts,
            vec![BodyPartId::Head, BodyPartId::RightArm]
        );

        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "--scene-config",
            "scene.json",
            "--hide-outer",
        ])
        .is_err());
        assert!(
            Args::try_parse_from(["eidolon", "render", "skin.png", "--hide-parts", "torso",])
                .is_err()
        );
    }

    #[test]
    fn cli_render_animate_uses_documented_defaults() {
        let args = Args::try_parse_from(["eidolon", "render", "skin.png", "--animate"])
            .expect("minimal animated render should parse");
        match args.command {
            Command::Render {
                skin,
                scene_config,
                output,
                output_flag,
                viewport,
                scene,
                animation,
            } => {
                assert_eq!(skin, Some("skin.png".to_owned()));
                assert_eq!(scene_config, None);
                assert_eq!(output, None);
                assert_eq!(output_flag, None);
                assert_eq!(scene.posture, AnimationPreset::Idle);
                assert!(animation.animate);
                assert_eq!(animation.fps, 30);
                assert_eq!(animation.speed, 1.0);
                assert_eq!(animation.loop_count, 0);
                assert_eq!(
                    resolve_render_output(output, &viewport, &animation).unwrap(),
                    "output.webp".to_owned()
                );
            }
            _ => panic!("Expected Render"),
        }
    }

    #[test]
    fn cli_rejects_removed_animate_command_and_animation_option() {
        assert!(Args::try_parse_from(["eidolon", "animate", "skin.png", "out.webp"]).is_err());
        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "out.webp",
            "--animation",
            "run",
        ])
        .is_err());
        assert!(
            Args::try_parse_from(["eidolon", "preview", "skin.png", "--animation", "run",])
                .is_err()
        );
    }

    #[test]
    fn cli_render_animate_selects_its_action_with_posture() {
        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "out.gif",
            "--animate",
            "--posture",
            "wave",
        ])
        .expect("posture should select the exported action");
        let Command::Render {
            scene, animation, ..
        } = args.command
        else {
            panic!("Expected Render");
        };
        assert!(animation.animate);
        assert_eq!(scene.posture, AnimationPreset::Wave);
    }

    #[test]
    fn cli_render_animate_validates_format_and_numeric_bounds() {
        let base = [
            "eidolon",
            "render",
            "skin.png",
            "out.gif",
            "--animate",
            "--posture",
            "walk",
        ];
        for invalid_tail in [
            ["--fps", "0"],
            ["--fps", "61"],
            ["--speed", "0.24"],
            ["--speed", "4.01"],
            ["--width", "0"],
            ["--height", "0"],
        ] {
            assert!(Args::try_parse_from(base.into_iter().chain(invalid_tail)).is_err());
        }

        let invalid_output =
            Args::try_parse_from(["eidolon", "render", "skin.png", "out.png", "--animate"])
                .unwrap();
        let Command::Render {
            output,
            viewport,
            animation,
            ..
        } = invalid_output.command
        else {
            panic!("Expected Render");
        };
        let output = resolve_render_output(output, &viewport, &animation).unwrap();
        assert!(OutputIntent::animation_from_path(
            std::path::Path::new(&output),
            AnimationPreset::Walk.cycle_duration(),
            animation.fps,
            animation.speed,
            animation.loop_count,
            viewport.size(),
        )
        .is_err());

        for valid_ext in ["out.gif", "out.webp", "out.apng", "out.avif"] {
            let valid_output =
                Args::try_parse_from(["eidolon", "render", "skin.png", valid_ext, "--animate"])
                    .unwrap();
            let Command::Render {
                output,
                viewport,
                animation,
                ..
            } = valid_output.command
            else {
                panic!("Expected Render");
            };
            let output = resolve_render_output(output, &viewport, &animation).unwrap();
            assert!(OutputIntent::animation_from_path(
                std::path::Path::new(&output),
                AnimationPreset::Walk.cycle_duration(),
                animation.fps,
                animation.speed,
                animation.loop_count,
                viewport.size(),
            )
            .is_ok());
        }

        let oversized = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "out.webp",
            "--animate",
            "--width",
            "2049",
        ])
        .unwrap();
        let Command::Render {
            output,
            viewport,
            animation,
            ..
        } = oversized.command
        else {
            panic!("Expected Render");
        };
        assert!(resolve_render_output(output, &viewport, &animation).is_err());

        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "out.webp",
            "--animate",
            "--posture",
            "fly",
            "--fps",
            "60",
            "--speed",
            "4",
            "--width",
            "2048",
            "--height",
            "1",
        ])
        .is_ok());

        assert!(Args::try_parse_from(["eidolon", "render", "skin.png", "--fps", "60",]).is_err());
    }

    #[test]
    fn cli_background_flags_parse_and_conflict() {
        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--background-image",
            "bg.png",
            "--background-fit",
            "contain",
        ])
        .expect("background image flags should parse");
        let Command::Render { scene, .. } = args.command else {
            panic!("Expected Render");
        };
        assert_eq!(scene.background_image.as_deref(), Some("bg.png"));
        assert_eq!(scene.background_fit, BackgroundFit::Contain);

        let panorama =
            Args::try_parse_from(["eidolon", "render", "skin.png", "--panorama", "p.jpg"])
                .expect("panorama flag should parse");
        let Command::Render { scene, .. } = panorama.command else {
            panic!("Expected Render");
        };
        assert_eq!(scene.panorama.as_deref(), Some("p.jpg"));

        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--background-image",
            "a.png",
            "--panorama",
            "b.png",
        ])
        .is_err());
        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--background-fit",
            "contain",
        ])
        .is_err());
    }

    #[test]
    fn cli_nametag_is_available_to_render_and_preview() {
        for command in ["render", "preview"] {
            let args = Args::try_parse_from(["eidolon", command, "skin.png", "--nametag", "Steve"])
                .expect("nametag should parse");
            let scene = match args.command {
                Command::Render { scene, .. } | Command::Preview { scene, .. } => scene,
                _ => panic!("Expected render or preview"),
            };

            assert_eq!(scene.nametag.as_deref(), Some("Steve"));
            assert!(!scene.disable_nametag_see_through);
        }

        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--nametag",
            "Steve",
            "--disable-nametag-see-through",
        ])
        .expect("nametag see-through toggle should parse");
        match args.command {
            Command::Render { scene, .. } => assert!(scene.disable_nametag_see_through),
            _ => panic!("Expected Render"),
        }
    }

    #[test]
    fn cli_cape_requires_and_captures_texture_path() {
        assert!(Args::try_parse_from(["eidolon", "render", "skin.png", "--cape"]).is_err());
        assert!(Args::try_parse_from(["eidolon", "preview", "skin.png", "--cape"]).is_err());

        let args = Args::try_parse_from(["eidolon", "render", "skin.png", "--cape", "cape.png"])
            .expect("cape path should parse");
        match args.command {
            Command::Render { scene, .. } => assert_eq!(scene.cape.as_deref(), Some("cape.png")),
            _ => panic!("Expected Render"),
        }

        let args = Args::try_parse_from(["eidolon", "preview", "skin.png", "--cape", "cape.png"])
            .expect("preview cape path should parse");
        match args.command {
            Command::Preview { scene, .. } => assert_eq!(scene.cape.as_deref(), Some("cape.png")),
            _ => panic!("Expected Preview"),
        }
    }

    #[test]
    fn cli_elytra_requires_and_captures_texture_path() {
        assert!(Args::try_parse_from(["eidolon", "render", "skin.png", "--elytra"]).is_err());
        assert!(Args::try_parse_from(["eidolon", "preview", "skin.png", "--elytra"]).is_err());

        for command in ["render", "preview"] {
            let args =
                Args::try_parse_from(["eidolon", command, "skin.png", "--elytra", "elytra.png"])
                    .expect("elytra path should parse");
            let scene = match args.command {
                Command::Render { scene, .. } | Command::Preview { scene, .. } => scene,
                _ => panic!("Expected render or preview"),
            };
            assert_eq!(scene.elytra.as_deref(), Some("elytra.png"));
        }
    }

    #[test]
    fn cli_rejects_cape_and_elytra_together() {
        assert!(Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--cape",
            "cape.png",
            "--elytra",
            "elytra.png",
        ])
        .is_err());
    }

    #[test]
    fn cli_cape_pitch_is_available_to_render_and_preview() {
        for command in ["render", "preview"] {
            let args = Args::try_parse_from([
                "eidolon",
                command,
                "skin.png",
                "--cape",
                "cape.png",
                "--cape-pitch",
                "25",
            ])
            .expect("cape pitch should parse");
            let scene = match args.command {
                Command::Render { scene, .. } | Command::Preview { scene, .. } => scene,
                _ => panic!("Expected render or preview"),
            };
            assert_eq!(scene.cape_pitch, Some(25.0));
        }
    }

    #[test]
    fn cli_elytra_angles_override_the_selected_posture() {
        for command in ["render", "preview"] {
            let args = Args::try_parse_from([
                "eidolon",
                command,
                "skin.png",
                "--posture",
                "fly",
                "--elytra-pitch",
                "18",
                "--elytra-spread",
                "42",
            ])
            .expect("elytra angles should parse");
            let scene = match args.command {
                Command::Render { scene, .. } | Command::Preview { scene, .. } => scene,
                _ => panic!("Expected render or preview"),
            };
            assert_eq!(scene.elytra_pitch, Some(18.0));
            assert_eq!(scene.elytra_spread, Some(42.0));

            let posture = crate::scene::PostureOverrides::from(&scene)
                .apply(AnimationPreset::Fly.sample(std::time::Duration::ZERO));
            assert_eq!(posture.elytra_pitch, 18.0);
            assert_eq!(posture.elytra_roll, 42.0);
        }
    }

    #[test]
    fn cli_render_all_options() {
        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "out.webp",
            "--width",
            "400",
            "--height",
            "300",
            "--slim",
            "--cam-yaw",
            "90",
            "--cam-pitch",
            "45",
            "--cam-zoom",
            "2.0",
            "--posture",
            "wave",
            "--head-yaw",
            "15",
            "--left-arm-pitch",
            "45",
            "--pos-x",
            "1",
            "--rot-y",
            "180",
        ])
        .expect("full render parse");
        match args.command {
            Command::Render {
                skin,
                output,
                viewport,
                scene,
                animation,
                ..
            } => {
                assert_eq!(skin.as_deref(), Some("skin.png"));
                assert_eq!(output.as_deref(), Some("out.webp"));
                assert!(!animation.animate);
                assert_eq!(viewport.width, Some(400));
                assert_eq!(viewport.height, Some(300));
                assert!(scene.slim);
                assert_eq!(scene.cam_yaw, Some(90.0));
                assert_eq!(scene.cam_pitch, Some(45.0));
                assert_eq!(scene.cam_zoom, Some(2.0));
                assert!(matches!(scene.posture, AnimationPreset::Wave));
                assert_eq!(scene.head_yaw, Some(15.0));
                assert_eq!(scene.left_arm_pitch, Some(45.0));
                assert_eq!(scene.pos_x, 1.0);
                assert_eq!(scene.rot_y, 180.0);
            }
            _ => panic!("Expected Render"),
        }
    }

    #[test]
    fn cli_render_invalid_width_rejected() {
        assert!(Args::try_parse_from(["eidolon", "render", "skin.png", "--width", "0"]).is_err());
    }

    #[test]
    fn cli_cam_zoom_parses_as_a_plain_number() {
        // The zoom range is validated by core's SceneSpec (see scene.rs), not at parse time, so
        // out-of-range values like `0` parse here. (Negative values still fail clap's flag
        // parsing because they begin with `-`.)
        for zoom in ["0", "0.5", "42"] {
            assert!(
                Args::try_parse_from(["eidolon", "render", "skin.png", "--cam-zoom", zoom]).is_ok(),
                "{zoom} should parse"
            );
        }
    }

    #[test]
    fn cli_render_invalid_posture_rejected() {
        assert!(
            Args::try_parse_from(["eidolon", "render", "skin.png", "--posture", "unknown"])
                .is_err()
        );
    }

    #[test]
    fn cli_posture_names_exactly_match_animation_presets() {
        for name in ["idle", "walk", "run", "wave", "fly"] {
            assert!(
                Args::try_parse_from(["eidolon", "render", "skin.png", "--posture", name]).is_ok(),
                "{name} should be accepted"
            );
        }
        for legacy_name in ["stand", "walking", "running", "flying"] {
            assert!(
                Args::try_parse_from(["eidolon", "render", "skin.png", "--posture", legacy_name,])
                    .is_err(),
                "{legacy_name} should be rejected"
            );
        }
    }

    #[test]
    fn cli_enum_flags_parse_case_insensitively() {
        let args = Args::try_parse_from([
            "eidolon",
            "render",
            "skin.png",
            "--posture",
            "WAVE",
            "--view",
            "TOP",
            "--background-fit",
            "CONTAIN",
            "--background-image",
            "bg.png",
            "--hide-parts",
            "RIGHT-ARM,left-leg",
        ])
        .unwrap();
        let Command::Render { scene, .. } = args.command else {
            panic!("Expected Render");
        };
        assert_eq!(scene.posture, AnimationPreset::Wave);
        assert_eq!(scene.view, Some(ViewPreset::Top));
        assert_eq!(scene.background_fit, BackgroundFit::Contain);
        assert_eq!(
            scene.hide_parts,
            vec![BodyPartId::RightArm, BodyPartId::LeftLeg]
        );
    }

    #[test]
    fn cli_preview_accepts_transparent_background() {
        let args =
            Args::try_parse_from(["eidolon", "preview", "skin.png", "--transparent"]).unwrap();
        let Command::Preview { transparent, .. } = args.command else {
            panic!("Expected Preview");
        };
        assert!(transparent);

        let args = Args::try_parse_from(["eidolon", "preview", "skin.png"]).unwrap();
        let Command::Preview { transparent, .. } = args.command else {
            panic!("Expected Preview");
        };
        assert!(!transparent);
    }

    #[test]
    fn cli_preview_minimal() {
        let args = Args::try_parse_from(["eidolon", "preview", "skin.png"])
            .expect("minimal preview parse");
        match args.command {
            Command::Preview {
                skin,
                viewport,
                scene,
                ..
            } => {
                assert_eq!(skin.as_deref(), Some("skin.png"));
                assert_eq!(viewport.width, None);
                assert_eq!(viewport.height, None);
                assert!(!scene.slim);
            }
            _ => panic!("Expected Preview"),
        }
    }

    #[test]
    fn cli_preview_with_options() {
        let args = Args::try_parse_from([
            "eidolon",
            "preview",
            "skin.png",
            "--width",
            "1024",
            "--height",
            "768",
            "--slim",
            "--posture",
            "run",
            "--cam-zoom",
            "1.5",
        ])
        .expect("preview with options parse");
        match args.command {
            Command::Preview {
                skin,
                viewport,
                scene,
                ..
            } => {
                assert_eq!(skin.as_deref(), Some("skin.png"));
                assert_eq!(viewport.width, Some(1024));
                assert_eq!(viewport.height, Some(768));
                assert!(scene.slim);
                assert!(matches!(scene.posture, AnimationPreset::Run));
                assert_eq!(scene.cam_zoom, Some(1.5));
            }
            _ => panic!("Expected Preview"),
        }
    }

    #[test]
    fn cli_preview_selects_its_action_with_posture() {
        let args = Args::try_parse_from(["eidolon", "preview", "skin.png", "--posture", "run"])
            .expect("posture should select the preview action");
        let Command::Preview { scene, .. } = args.command else {
            panic!("Expected Preview");
        };
        assert_eq!(scene.posture, AnimationPreset::Run);
    }

    #[test]
    fn cli_convert_minimal() {
        let args = Args::try_parse_from(["eidolon", "convert", "old.png", "new.png"])
            .expect("minimal convert parse");
        match args.command {
            Command::Convert { input, output } => {
                assert_eq!(input, PathBuf::from("old.png"));
                assert_eq!(output, PathBuf::from("new.png"));
            }
            _ => panic!("Expected Convert"),
        }
    }

    #[test]
    fn cli_convert_default_output() {
        let args = Args::try_parse_from(["eidolon", "convert", "old.png"])
            .expect("convert with default output");
        match args.command {
            Command::Convert { input, output } => {
                assert_eq!(input, PathBuf::from("old.png"));
                assert_eq!(output, PathBuf::from("output.png"));
            }
            _ => panic!("Expected Convert"),
        }
    }

    #[test]
    fn cli_missing_subcommand_rejected() {
        assert!(Args::try_parse_from(["eidolon"]).is_err());
    }

    #[test]
    fn cli_render_missing_skin_rejected() {
        assert!(Args::try_parse_from(["eidolon", "render"]).is_err());
    }

    #[test]
    fn cli_render_help_accepted() {
        // --help should print and exit
        let result = Args::try_parse_from(["eidolon", "render", "--help"]);
        assert!(result.is_err()); // clap exits on help by default
    }

    // ── check ──

    #[test]
    fn cli_check_minimal() {
        let args = Args::try_parse_from(["eidolon", "check", "skin.png", "--kind", "classic"])
            .expect("minimal check parse");
        let Command::Check {
            texture,
            kind,
            json,
            strict,
            ignore,
            level,
        } = args.command
        else {
            panic!("Expected Check");
        };
        assert_eq!(texture, PathBuf::from("skin.png"));
        assert_eq!(kind, CheckKind::Classic);
        assert!(!json);
        assert!(!strict);
        assert!(ignore.is_empty());
        assert_eq!(level, None);
    }

    #[test]
    fn cli_check_requires_kind() {
        assert!(Args::try_parse_from(["eidolon", "check", "skin.png"]).is_err());
    }

    #[test]
    fn cli_check_all_options() {
        let args = Args::try_parse_from([
            "eidolon",
            "check",
            "cape.png",
            "--kind",
            "cape",
            "--json",
            "--strict",
            "--ignore",
            "texture.hd_scale",
            "--ignore",
            "cape.region_empty",
            "--level",
            "warn",
        ])
        .expect("full check parse");
        let Command::Check {
            texture,
            kind,
            json,
            strict,
            ignore,
            level,
        } = args.command
        else {
            panic!("Expected Check");
        };
        assert_eq!(texture, PathBuf::from("cape.png"));
        assert_eq!(kind, CheckKind::Cape);
        assert!(json);
        assert!(strict);
        assert_eq!(ignore, vec!["texture.hd_scale", "cape.region_empty"]);
        assert_eq!(level, Some(Severity::Warn));
    }

    #[test]
    fn cli_check_accepts_every_kind_and_level() {
        for kind in ["classic", "slim", "cape"] {
            assert!(
                Args::try_parse_from(["eidolon", "check", "skin.png", "--kind", kind]).is_ok(),
                "{kind} should be accepted"
            );
        }
        for level in ["error", "warn", "info"] {
            assert!(
                Args::try_parse_from([
                    "eidolon", "check", "skin.png", "--kind", "classic", "--level", level,
                ])
                .is_ok(),
                "{level} should be accepted"
            );
        }
    }

    #[test]
    fn cli_check_rejects_unknown_kind_and_level() {
        assert!(
            Args::try_parse_from(["eidolon", "check", "skin.png", "--kind", "elytra"]).is_err()
        );
        assert!(Args::try_parse_from([
            "eidolon", "check", "skin.png", "--kind", "classic", "--level", "fatal",
        ])
        .is_err());
    }
}
