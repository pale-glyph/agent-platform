mod agencies;
mod auth;
mod llms;
mod mcp_servers;
mod roles;

use auth::{ClerkAuth, Identity, require_clerk};
use axum::{
    Extension, Json, Router,
    http::{StatusCode, header},
    middleware,
    response::IntoResponse,
    routing::get,
};
use serde_json::json;
use std::{env, net::SocketAddr};

fn app(auth: ClerkAuth) -> Router {
    Router::new()
        .route("/api/health/live", get(health))
        .route("/api/health/ready", get(health))
        .route("/api/me", get(me))
        .merge(agencies::routes(agencies::AgenciesState::from_env()))
        .merge(roles::routes(roles::RolesState::from_env()))
        .merge(llms::routes(llms::LlmsState::from_env()))
        .merge(mcp_servers::routes(mcp_servers::McpServersState::from_env()))
        .fallback(not_found)
        .layer(middleware::from_fn_with_state(auth, require_clerk))
}
async fn health() -> impl IntoResponse {
    Json(json!({"status": "ok"}))
}
async fn me(Extension(identity): Extension<Identity>) -> impl IntoResponse {
    Json(json!({"userId":identity.user_id}))
}
async fn not_found() -> impl IntoResponse {
    (
        StatusCode::NOT_FOUND,
        [(header::CONTENT_TYPE, "application/problem+json")],
        Json(json!({"type":"about:blank","title":"Not Found","status":404})),
    )
}
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let auth = ClerkAuth::from_env()?;
    let address: SocketAddr = env::var("API_LISTEN_ADDRESS")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    eprintln!("API listening on {}", listener.local_addr()?);
    axum::serve(listener, app(auth))
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}
async fn shutdown() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("install SIGTERM handler");
        tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
