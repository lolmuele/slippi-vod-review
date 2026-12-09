//! Dev tool: list or extract a Melee NTSC 1.02 disc image's files.
//!
//! `cargo run -p svr-render3d --example extract_iso -- <image.iso> [<out folder>]`

use std::path::Path;
use std::process::ExitCode;
use svr_render3d::iso::Disc;

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(iso) = args.first() else {
        eprintln!("usage: extract_iso <image.iso> [<out folder>]");
        return ExitCode::FAILURE;
    };
    let run = || -> Result<(), Box<dyn std::error::Error>> {
        let mut disc = Disc::open(Path::new(iso))?;
        disc.require_melee_102()?;
        println!(
            "{} revision {}: {} files",
            disc.header.game_id,
            disc.header.revision,
            disc.files.len()
        );
        match args.get(1) {
            Some(out) => println!("extracted {} files", disc.extract_all(Path::new(out))?),
            None => {
                for f in &disc.files {
                    println!("{:>10}  {}", f.size, f.path);
                }
            }
        }
        Ok(())
    };
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
