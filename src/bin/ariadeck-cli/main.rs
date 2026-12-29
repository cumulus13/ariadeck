//! Terminal client for AriaDeck: subcommands for scripts, a full-screen mode for people.
mod client;
mod commands;
mod tui;

use anyhow::Result;
use clap::Parser;
use commands::Command;

#[derive(Parser)]
#[command(name = "ariadeck-cli", version, about = "Control AriaDeck from the terminal", author = "Hadi Cahyadi <cumulus13@gmail.com>")]
struct Args {
    /// AriaDeck server, default http://127.0.0.1:8210 or the one last signed in to
    #[arg(long, env = "ARIADECK_URL", global = true)]
    url: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[tokio::main]
async fn main() {
    if let Err(e) = start().await {
        eprintln!("error: {e:#}");
        std::process::exit(1);
    }
}

async fn start() -> Result<()> {
    let args = Args::parse();
    let client = client::Client::new(args.url)?;
    match args.command {
        None | Some(Command::Tui) => tui::run(client).await,
        Some(command) => commands::run(client, command).await,
    }
}
