//! Terminal client for AriaDeck: subcommands for scripts, a full-screen mode for people.
mod client;
mod commands;
#[path = "../../links.rs"]
mod links;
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
    /// aria2 server, by name, when AriaDeck has several
    #[arg(long, env = "ARIADECK_SERVER", global = true)]
    server: Option<String>,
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
    let mut client = client::Client::new(args.url)?;
    let login = matches!(args.command, Some(Command::Login { .. }) | Some(Command::Logout));
    if let Some(name) = args.server.filter(|_| !login) { client.choose(&name).await?; }
    match args.command {
        None | Some(Command::Tui) => tui::run(client).await,
        Some(command) => commands::run(client, command).await,
    }
}
