//! `waha-mock` binary: serves the mock with the built-in seed until Ctrl-C.
//! `just dev-mock` runs it with the defaults (R10).

mod cli;

use std::net::{Ipv4Addr, SocketAddr};
use std::process::ExitCode;
use std::sync::Arc;

use waha_mock::{MockConfig, MockServer, seed};

#[tokio::main]
async fn main() -> ExitCode {
    let options = match cli::parse(std::env::args().skip(1)) {
        Ok(cli::Command::Run(options)) => options,
        Ok(cli::Command::Help) => {
            println!("{}", cli::USAGE);
            return ExitCode::SUCCESS;
        }
        Err(error) => {
            eprintln!("waha-mock: {error}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };
    let config = MockConfig {
        addr: SocketAddr::from((Ipv4Addr::LOCALHOST, options.port)),
        api_key: options.api_key,
        engine: options.engine,
        version: options.version,
        seed: options.seed,
        log: Some(Arc::new(|line: &str| eprintln!("{line}"))),
        files_lifetime: options.files_lifetime,
        media_url_host: options.media_url_host,
        ..MockConfig::default()
    };
    let (engine, version, seed) = (config.engine, config.version.clone(), config.seed);
    let mock = match MockServer::start(config).await {
        Ok(mock) => mock,
        Err(error) => {
            eprintln!("waha-mock: can't start on port {}: {error}", options.port);
            return ExitCode::FAILURE;
        }
    };
    // Before the URL is out, so whoever reads it finds the scenario running.
    if let Some(scenario) = options.scenario {
        if let Err(error) = mock.start_scenario(seed::SESSION, scenario) {
            eprintln!("waha-mock: {error}");
            return ExitCode::FAILURE;
        }
        eprintln!(
            "scenario {scenario} runs on the session {:?}",
            seed::SESSION
        );
    }
    // The only stdout line: tests and scripts read the URL from it. Request
    // logs go to stderr, so a reader may stop reading stdout after this.
    println!(
        "waha-mock listening on {} (engine {engine}, version {version}, seed {seed}). Ctrl-C stops it.",
        mock.base_url()
    );
    if let Err(error) = tokio::signal::ctrl_c().await {
        eprintln!("waha-mock: can't wait for Ctrl-C: {error}");
    }
    mock.shutdown().await;
    ExitCode::SUCCESS
}
