use crate::{error::{ApiError, ApiResult}, state::App};
use argon2::{password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString}, Argon2};
use axum::{extract::{Request, State}, http::{header, HeaderMap, Method, StatusCode}, middleware::Next, response::{IntoResponse, Response}, Json};
use rand::{distributions::Alphanumeric, Rng};
use serde::Deserialize;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

const COOKIE: &str = "ariadeck_session";

#[derive(Clone, Copy)]
pub struct User(pub i32);

pub fn random_token(n: usize) -> String {
    rand::thread_rng().sample_iter(&Alphanumeric).take(n).map(char::from).collect()
}

pub fn hash_password(pw: &str) -> anyhow::Result<String> {
    Ok(Argon2::default()
        .hash_password(pw.as_bytes(), &SaltString::generate(&mut OsRng))
        .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))?
        .to_string())
}

fn verify(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
}

fn digest(token: &str) -> String { hex::encode(Sha256::digest(token.as_bytes())) }

fn cookie_token(h: &HeaderMap) -> Option<&str> {
    h.get(header::COOKIE)?.to_str().ok()?
        .split(';')
        .find_map(|p| p.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

/// CSRF defence: browsers cannot add this header cross-site without a CORS preflight.
pub fn check_csrf(method: &Method, h: &HeaderMap) -> ApiResult<()> {
    if method != Method::GET && !h.contains_key("x-ariadeck") {
        return Err(ApiError(StatusCode::FORBIDDEN, "missing X-AriaDeck header".into()));
    }
    Ok(())
}

pub async fn require(State(app): State<App>, mut req: Request, next: Next) -> ApiResult<Response> {
    check_csrf(req.method(), req.headers())?;
    let token = cookie_token(req.headers()).ok_or_else(ApiError::unauthorized)?;
    let row: Option<(i32,)> = sqlx::query_as("SELECT user_id FROM sessions WHERE token_hash=$1 AND expires_at > now()")
        .bind(digest(token)).fetch_optional(&app.db).await?;
    req.extensions_mut().insert(User(row.ok_or_else(ApiError::unauthorized)?.0));
    Ok(next.run(req).await)
}

#[derive(Deserialize)]
pub struct Login { username: String, password: String }

fn cookie(app: &App, value: &str, age: u32) -> String {
    let secure = if app.secure_cookie { "; Secure" } else { "" };
    format!("{COOKIE}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={age}{secure}")
}

pub async fn login(State(app): State<App>, headers: HeaderMap, Json(body): Json<Login>) -> ApiResult<Response> {
    check_csrf(&Method::POST, &headers)?;
    let key = body.username.to_lowercase();
    {
        let mut failures = app.login_failures.lock().await;
        failures.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(300));
        if failures.get(&key).is_some_and(|(n, _)| *n >= 5) || failures.len() > 1000 {
            return Err(ApiError(StatusCode::TOO_MANY_REQUESTS, "too many attempts, try again in 5 minutes".into()));
        }
    }
    let user: Option<(i32, String)> = sqlx::query_as("SELECT id, password_hash FROM users WHERE username=$1")
        .bind(&body.username).fetch_optional(&app.db).await?;
    let password = body.password;
    let found = tokio::task::spawn_blocking(move || user.filter(|(_, h)| verify(&password, h)))
        .await.map_err(|e| anyhow::anyhow!(e))?;
    let Some((id, _)) = found else {
        let mut failures = app.login_failures.lock().await;
        let e = failures.entry(key).or_insert((0, Instant::now()));
        *e = (e.0 + 1, Instant::now());
        return Err(ApiError(StatusCode::UNAUTHORIZED, "wrong username or password".into()));
    };
    app.login_failures.lock().await.remove(&key);
    let token = random_token(48);
    sqlx::query("INSERT INTO sessions (token_hash, user_id, expires_at) VALUES ($1,$2, now() + interval '7 days')")
        .bind(digest(&token)).bind(id).execute(&app.db).await?;
    Ok(([(header::SET_COOKIE, cookie(&app, &token, 604_800))], Json(json!({ "ok": true }))).into_response())
}

pub async fn logout(State(app): State<App>, headers: HeaderMap) -> ApiResult<Response> {
    if let Some(t) = cookie_token(&headers) {
        sqlx::query("DELETE FROM sessions WHERE token_hash=$1").bind(digest(t)).execute(&app.db).await?;
    }
    Ok(([(header::SET_COOKIE, cookie(&app, "", 0))], Json(json!({ "ok": true }))).into_response())
}

#[derive(Deserialize)]
pub struct Password { current: String, new: String }

pub async fn change_password(app: &App, user: User, p: Password) -> ApiResult<()> {
    if p.new.len() < 8 { return Err(ApiError::bad("new password needs at least 8 characters")); }
    let (hash,): (String,) = sqlx::query_as("SELECT password_hash FROM users WHERE id=$1")
        .bind(user.0).fetch_one(&app.db).await?;
    if !verify(&p.current, &hash) { return Err(ApiError::bad("current password is wrong")); }
    sqlx::query("UPDATE users SET password_hash=$2 WHERE id=$1")
        .bind(user.0).bind(hash_password(&p.new)?).execute(&app.db).await?;
    sqlx::query("DELETE FROM sessions WHERE user_id=$1").bind(user.0).execute(&app.db).await?;
    Ok(())
}
