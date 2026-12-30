mod api;
mod aria2;
mod auth;
mod daemon;
mod error;
mod links;
mod monitor;
mod notify;
mod scheduler;
mod settings;
mod state;

use anyhow::{Context, Result};
use settings::Settings;
use sqlx::postgres::PgPoolOptions;
use std::{env, sync::Arc};
use tokio::sync::{broadcast, watch, Mutex};
use clap_version_flag::colorful_version;

const HELP: &str = "ariadeck - web dashboard for aria2c

USAGE: ariadeck [--help | --version | reset-password]

ENVIRONMENT
  DATABASE_URL        PostgreSQL URL (required)
  ARIADECK_BIND       listen address            [127.0.0.1:8210]
  ADMIN_USERNAME      first-run account name    [admin]
  ADMIN_PASSWORD      first-run password        [random, printed once]
  ARIA2_RPC_URL       first-run RPC endpoint    [http://127.0.0.1:6800/jsonrpc]
  ARIA2_RPC_SECRET    first-run RPC secret
  COOKIE_SECURE       set to 'true' behind HTTPS
  ARIA2_MANAGED       'true': run aria2c ourselves, all options editable
  ARIA2_BIN           aria2c executable         [aria2c]
  ARIADECK_DATA       managed conf and session  [ariadeck-data]
  ARIA2_CONF          existing aria2.conf to import once
  ARIA2_ALLOW_HOOKS   'true' allows on-download-* options
  RUST_LOG            log filter                [info]";

#[tokio::main]
async fn main() -> Result<()> {
    let arg = env::args().nth(1);
    match arg.as_deref() {
        Some("-h" | "--help") => { println!("{HELP}"); return Ok(()); }
        Some("-V" | "--version") => { let version = colorful_version!(); version.print_and_exit(); }
        Some("reset-password") | None => {}
        Some(other) => anyhow::bail!("unknown argument '{other}', try --help"),
    }
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .init();

    let url = env::var("DATABASE_URL").context("DATABASE_URL is not set (see --help)")?;
    let db = PgPoolOptions::new().max_connections(10).connect(&url).await.context("cannot connect to PostgreSQL")?;
    sqlx::migrate!().run(&db).await.context("database migration failed")?;

    let username = env::var("ADMIN_USERNAME").unwrap_or_else(|_| "admin".into());
    if arg.is_some() {
        let password = auth::random_token(20);
        let done = sqlx::query("UPDATE users SET password_hash=$2 WHERE username=$1")
            .bind(&username).bind(auth::hash_password(&password)?).execute(&db).await?;
        anyhow::ensure!(done.rows_affected() == 1, "no user named {username}");
        sqlx::query("DELETE FROM sessions").execute(&db).await?;
        println!("New password for {username}: {password}");
        return Ok(());
    }
    let (users,): (i64,) = sqlx::query_as("SELECT count(*) FROM users").fetch_one(&db).await?;
    if users == 0 {
        let given = env::var("ADMIN_PASSWORD").ok().filter(|p| p.len() >= 8);
        let password = given.clone().unwrap_or_else(|| auth::random_token(20));
        sqlx::query("INSERT INTO users (username, password_hash) VALUES ($1,$2) ON CONFLICT DO NOTHING")
            .bind(&username).bind(auth::hash_password(&password)?).execute(&db).await?;
        if given.is_none() {
            println!("Created account '{username}' with password: {password}");
        }
    }

    let initial = match state::load_settings(&db).await? {
        Some(s) => s,
        None => {
            let mut s = Settings::default();
            if let Ok(v) = env::var("ARIA2_RPC_URL") { s.rpc_url = v; }
            if let Ok(v) = env::var("ARIA2_RPC_SECRET") { s.rpc_secret = v; }
            s
        }
    };
    let app: state::App = Arc::new(state::Inner {
        db,
        aria2: aria2::Aria2::new()?,
        daemon: daemon::Daemon::from_env()?,
        settings: watch::channel(Arc::new(initial.clone())).0,
        events: broadcast::channel(64).0,
        login_failures: Mutex::default(),
        secure_cookie: env::var("COOKIE_SECURE").is_ok_and(|v| v == "true"),
    });
    if state::load_settings(&app.db).await?.is_none() {
        app.save_settings(&initial).await?;
    }

    // One-time import of an existing aria2.conf; the file itself is never modified.
    if let Ok(path) = env::var("ARIA2_CONF") {
        let done = sqlx::query("SELECT 1 FROM app_state WHERE key='conf_imported'").fetch_optional(&app.db).await?;
        if done.is_none() {
            let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read ARIA2_CONF {path}"))?;
            let mut s = (*app.cfg()).clone();
            let hooks = env::var("ARIA2_ALLOW_HOOKS").is_ok_and(|v| v == "true");
            s.aria2_options.extend(daemon::parse_conf(&text, hooks));
            app.save_settings(&s).await?;
            sqlx::query("INSERT INTO app_state (key, value) VALUES ('conf_imported', 'true')").execute(&app.db).await?;
        }
    }
    tokio::spawn(daemon::supervise(app.clone()));
    tokio::spawn(state::watch_settings(app.clone()));
    tokio::spawn(monitor::run_all(app.clone()));
    tokio::spawn(scheduler::run(app.clone()));

    let bind = env::var("ARIADECK_BIND").unwrap_or_else(|_| "127.0.0.1:8210".into());
    let listener = tokio::net::TcpListener::bind(&bind).await.with_context(|| format!("cannot listen on {bind}"))?;
    tracing::info!("listening on http://{bind}");
    // SSE streams never finish on their own, so stop as soon as a signal arrives.
    tokio::select! {
        r = axum::serve(listener, api::router(app.clone())) => r?,
        _ = shutdown() => tracing::info!("shutting down"),
    }
    app.daemon.stop(&app).await;
    Ok(())
}

async fn shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
