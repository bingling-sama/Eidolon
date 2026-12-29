mod args;
mod commands;
#[cfg(windows)]
mod dcomp;
mod preview;
mod scene;

use std::process::ExitCode;

use clap::Parser;

use crate::args::{Args, Command};
use crate::commands::{
    exit_code, run_check, run_convert, run_identify, run_preview, run_render,
};

fn main() -> ExitCode {
    env_logger::init();
    let args = Args::parse();

    let result = match args.command {
        Command::Render {
            skin,
            scene_config,
            output,
            output_flag,
            viewport,
            scene,
            animation,
        } => run_render(
            skin,
            scene_config,
            output.or(output_flag),
            viewport,
            scene,
            animation,
        ),
        Command::Preview {
            skin,
            scene_config,
            transparent,
            viewport,
            scene,
        } => run_preview(skin, scene_config, viewport, scene, transparent),
        Command::Convert { input, output } => run_convert(input, output),
        Command::Identify { texture, json } => run_identify(texture, json),
        Command::Check {
            texture,
            kind,
            json,
            strict,
            ignore,
            level,
        } => {
            // The check subcommand keeps its own 0/1/2 convention.
            return ExitCode::from(run_check(texture, kind, json, strict, ignore, level));
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("{error}");
            ExitCode::from(exit_code(&error))
        }
    }
}
