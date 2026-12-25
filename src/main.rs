//! Command-line entry point.

use clap::Parser;
use wav_to_flac_rs::app::config::CliArgs;
use wav_to_flac_rs::run;

fn main() {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    if let Err(err) = run(CliArgs::parse()) {
        eprintln!("程序执行失败: {err}");
        std::process::exit(1);
    }
}
