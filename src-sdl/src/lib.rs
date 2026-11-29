use crate::{cli::CliOptions, emulator::emulator_main};

mod cli;
mod config;
mod emulator;
mod sdl_audio;
mod sdl_console;

const EXIT_FAILURE: i32 = 1;
const EXIT_USAGE: i32 = 2;

pub fn run() {
    env_logger::init();

    let args: Vec<String> = std::env::args().skip(1).collect();
    if CliOptions::wants_help(&args) {
        println!("{}", CliOptions::usage());
        return;
    }
    let opts = match CliOptions::parse(&args) {
        Ok(opts) => opts,
        Err(e) => {
            eprintln!("Error: {:#?}", e);
            std::process::exit(EXIT_USAGE);
        }
    };

    if let Err(e) = emulator_main(&opts) {
        eprintln!("Error: {:#?}", e);
        std::process::exit(EXIT_FAILURE);
    }
}
