use clap::Parser;

/// Local asynchronous watch and wakeup daemon for AI agents.
#[derive(Parser)]
#[command(name = "furin", version)]
struct Cli {}

fn main() {
    Cli::parse();
}
