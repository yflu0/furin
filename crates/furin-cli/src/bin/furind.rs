use clap::Parser;

#[derive(Parser)]
#[command(
    name = "furind",
    version,
    about = "Run the Furin per-user daemon in the foreground"
)]
struct Args {
    // Also accept the service argument used by the standalone CLI.
    #[arg(hide=true, value_parser=["daemon"])]
    command: Option<String>,
}
#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    Args::parse();
    furin_cli::daemon::serve(&furin_sense_client::root()?).await
}
