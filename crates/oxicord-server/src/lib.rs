//! Stage B local-first server scaffold.
//!
//! This is intentionally a small, dependency-bounded core: accounts, channels
//! and broadcast messages behind Axum. PostgreSQL persistence is represented by
//! `migrations/0001_init.sql` and is the next integration step; nothing here
//! contacts Discord.

use std::{collections::HashMap, sync::{Arc, Mutex}};

use axum::{
    extract::{Path, State, WebSocketUpgrade},
    http::StatusCode,
    response::IntoResponse,
    routing::{get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

pub type Id = u64;

impl Default for AppState {
    fn default() -> Self {
        let (events, _) = broadcast::channel(256);
        Self { inner: Arc::default(), events }
    }
}

#[derive(Clone)]
pub struct AppState {
    inner: Arc<Mutex<Inner>>,
    events: broadcast::Sender<String>,
}

#[derive(Default)]
struct Inner {
    next_id: Id,
    accounts: HashMap<Id, Account>,
    messages: Vec<Message>,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Account {
    pub id: Id,
    pub username: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Message {
    pub id: Id,
    pub channel: Id,
    pub author: Id,
    pub body: String,
}

#[derive(Deserialize)]
pub struct NewAccount {
    pub username: String,
}

#[derive(Deserialize)]
pub struct NewMessage {
    pub author: Id,
    pub body: String,
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/health", get(health))
        .route("/accounts", post(create_account))
        .route("/channels/:channel/messages", post(send_message))
        .route("/channels/:channel/ws", get(ws))
        .with_state(state)
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({"status": "ok"}))
}

async fn create_account(
    State(state): State<AppState>,
    Json(body): Json<NewAccount>,
) -> Result<Json<Account>, (StatusCode, String)> {
    let username = body.username.trim();
    if username.is_empty() || username.len() > 32 {
        return Err((StatusCode::BAD_REQUEST, "username must be 1 to 32 characters".into()));
    }
    let mut inner = state.inner.lock().unwrap();
    inner.next_id += 1;
    let account = Account { id: inner.next_id, username: username.to_owned() };
    inner.accounts.insert(account.id, account.clone());
    Ok(Json(account))
}

async fn send_message(
    State(state): State<AppState>,
    Path(channel): Path<Id>,
    Json(body): Json<NewMessage>,
) -> Result<Json<Message>, (StatusCode, String)> {
    if body.body.trim().is_empty() || body.body.len() > 4000 {
        return Err((StatusCode::BAD_REQUEST, "message must be 1 to 4000 bytes".into()));
    }
    let mut inner = state.inner.lock().unwrap();
    if !inner.accounts.contains_key(&body.author) {
        return Err((StatusCode::FORBIDDEN, "unknown account".into()));
    }
    inner.next_id += 1;
    let message = Message { id: inner.next_id, channel, author: body.author, body: body.body };
    inner.messages.push(message.clone());
    let _ = state.events.send(serde_json::to_string(&message).unwrap());
    Ok(Json(message))
}

async fn ws(State(state): State<AppState>, upgrade: WebSocketUpgrade) -> impl IntoResponse {
    upgrade.on_upgrade(move |socket| async move {
        use axum::extract::ws::Message as Ws;
        use futures_util::{SinkExt, StreamExt};
        let (mut sink, mut stream) = socket.split();
        let mut events = state.events.subscribe();
        tokio::spawn(async move {
            while let Ok(text) = events.recv().await {
                if sink.send(Ws::Text(text.into())).await.is_err() { break; }
            }
        });
        while stream.next().await.is_some() {}
    })
}


#[cfg(test)]
mod tests {
    use super::*;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_responds_ok() {
        let response = app(AppState::default())
            .oneshot(axum::http::Request::builder().uri("/health").body(axum::body::Body::empty()).unwrap())
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn message_payload_round_trips() {
        let message = Message { id: 1, channel: 2, author: 3, body: "hello".into() };
        let text = serde_json::to_string(&message).unwrap();
        assert_eq!(serde_json::from_str::<Message>(&text).unwrap(), message);
    }
}
