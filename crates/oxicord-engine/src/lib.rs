//! The application core shared by every frontend.
//!
//! It owns the store and the local selection. This offline build deliberately
//! does not sign in, resume a saved login, open a gateway connection, fetch
//! history or send messages. Those paths have not been made safe to race
//! against logout and a new session yet, so every public command that would
//! touch the network reports that it is unavailable instead.

mod credentials;
pub mod view;

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
};

use oxicord_model::Snowflake;
use oxicord_store::Store;
use serde::Serialize;

pub use view::{Phase, Snapshot};

const LOGIN_UNAVAILABLE: &str = concat!(
    "Live sign-in is not available in this offline build. ",
    "No network request was made and the saved login was left untouched."
);
const SEND_UNAVAILABLE: &str =
    "Sending messages is not available in this offline build. Nothing was sent.";
const HISTORY_UNAVAILABLE: &str =
    "Message history is not available in this offline build.";

#[derive(Clone, Debug, Serialize)]
#[serde(tag = "type", content = "data", rename_all = "camelCase")]
pub enum EngineEvent {
    /// A whole new state, small enough for the first port. Later events can
    /// carry deltas without changing the command surface.
    Snapshot(Box<Snapshot>),
    /// Something a person should see, such as a failed send.
    Notice(String),
}

struct State {
    store: Store,
    phase: view::Phase,
    connection: String,
    error: Option<String>,
    selected: Option<Snowflake>,
    selected_guild: Option<Snowflake>,
    loading: HashSet<Snowflake>,
}

impl Default for State {
    fn default() -> Self {
        Self {
            store: Store::new(),
            phase: view::Phase::LoggedOut,
            connection: "logged_out".into(),
            error: None,
            selected: None,
            selected_guild: None,
            loading: HashSet::new(),
        }
    }
}

pub struct Engine {
    inner: Arc<Inner>,
}

struct Inner {
    state: Mutex<State>,
    events: Box<dyn Fn(EngineEvent) + Send + Sync>,
}

impl Inner {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("engine state lock")
    }

    fn publish(&self) {
        let snapshot = {
            let state = self.lock();
            view::snapshot(
                &state.store,
                state.phase,
                state.connection.clone(),
                state.error.clone(),
                state.selected,
                state.selected_guild,
                &state.loading,
            )
        };
        (self.events)(EngineEvent::Snapshot(Box::new(snapshot)));
    }

    fn notice(&self, message: impl Into<String>) {
        (self.events)(EngineEvent::Notice(message.into()));
    }

    /// Records a visible failure and publishes it. The offline build uses this
    /// for commands that would otherwise start a live session.
    fn refuse(&self, message: &'static str) {
        {
            let mut state = self.lock();
            state.phase = view::Phase::Failed;
            state.connection = "offline".into();
            state.error = Some(message.to_owned());
        }
        self.notice(message);
        self.publish();
    }
}

impl Engine {
    /// Builds the engine. `events` runs on the caller's thread; a GUI must
    /// forward it to its own loop. This build starts no runtime and no
    /// background tasks.
    pub fn new(events: impl Fn(EngineEvent) + Send + Sync + 'static) -> Self {
        Self {
            inner: Arc::new(Inner {
                state: Mutex::new(State::default()),
                events: Box::new(events),
            }),
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let state = self.inner.lock();
        view::snapshot(
            &state.store,
            state.phase,
            state.connection.clone(),
            state.error.clone(),
            state.selected,
            state.selected_guild,
            &state.loading,
        )
    }

    /// Read-only check for an entry the gpui binary saved. The entry is never
    /// read into the session, rewritten or deleted by this build. It only
    /// lets a frontend explain that a saved login exists but cannot be used
    /// until live sign-in is implemented.
    pub fn has_saved_login(&self) -> bool {
        match credentials::load() {
            Some(saved) => {
                tracing::debug!(
                    has_identity = saved.identity.is_some(),
                    "found a saved login; the offline engine leaves it alone"
                );
                !saved.token.trim().is_empty()
            }
            None => false,
        }
    }

    /// Does not resume. Called once at startup, it leaves the engine logged
    /// out and reports why instead of opening a connection.
    pub fn resume(&self) {
        self.inner.refuse(LOGIN_UNAVAILABLE);
    }

    /// Live sign-in is disabled. The token is not stored, logged or used, and
    /// no API client or gateway is created.
    pub fn login(&self, _token: impl Into<String>) {
        self.inner.refuse(LOGIN_UNAVAILABLE);
    }

    /// Clears only the local session. The OS credential entry is deliberately
    /// not read, rewritten or deleted: this build cannot recreate a login it
    /// removes.
    pub fn logout(&self) {
        {
            let mut state = self.inner.lock();
            *state = State::default();
        }
        self.inner.publish();
    }

    /// Opens a server's channel sidebar. `None` returns to the direct
    /// message list. Navigation is local only.
    pub fn select_guild(&self, guild: Option<Snowflake>) {
        {
            let mut state = self.inner.lock();
            state.selected_guild = guild;
            state.selected = None;
        }
        self.inner.publish();
    }

    /// Opens a channel that is already in the local store. No history request
    /// or gateway subscription is started.
    pub fn select_channel(&self, channel: Snowflake) {
        {
            let mut state = self.inner.lock();
            let Some(guild) = state.store.channel(channel).map(|open| open.guild_id) else {
                return;
            };
            state.selected = Some(channel);
            state.selected_guild = guild;
            state.store.open_channel(channel);
        }
        self.inner.publish();
    }

    /// Paging is a network read, so this build refuses it.
    pub fn load_older(&self, _channel: Snowflake) {
        self.inner.notice(HISTORY_UNAVAILABLE);
    }

    /// Sending is an account write, so this build refuses it before it builds
    /// a request or touches the network.
    pub fn send_message(&self, _channel: Snowflake, content: String) {
        if content.trim().is_empty() {
            return;
        }
        if content.chars().count() > 2000 {
            self.inner
                .notice("Discord messages are limited to 2000 characters.");
            return;
        }
        self.inner.notice(SEND_UNAVAILABLE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn engine_with_events() -> (Engine, Arc<Mutex<Vec<EngineEvent>>>) {
        let events = Arc::new(Mutex::new(Vec::new()));
        let sink = events.clone();
        let engine = Engine::new(move |event| sink.lock().expect("engine events").push(event));
        (engine, events)
    }

    fn notices(events: &Arc<Mutex<Vec<EngineEvent>>>) -> Vec<String> {
        events
            .lock()
            .expect("engine events")
            .iter()
            .filter_map(|event| match event {
                EngineEvent::Notice(message) => Some(message.clone()),
                EngineEvent::Snapshot(_) => None,
            })
            .collect()
    }

    #[test]
    fn the_engine_can_be_shared_by_a_frontend() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Engine>();
    }

    #[test]
    fn an_unstarted_engine_is_logged_out() {
        let engine = Engine::new(|_| {});
        let snapshot = engine.snapshot();
        assert_eq!(snapshot.status, "logged_out");
        assert!(snapshot.me.is_none());
        assert!(snapshot.guilds.is_empty());
        assert!(snapshot.selected.is_none());
    }

    #[test]
    fn resume_is_refused_without_a_session() {
        let (engine, events) = engine_with_events();
        engine.resume();

        let snapshot = engine.snapshot();
        assert_eq!(snapshot.status, "failed");
        assert_eq!(snapshot.connection, "offline");
        assert!(snapshot.error.as_deref().unwrap_or_default().contains("offline"));
        assert!(snapshot.me.is_none());
        assert_eq!(notices(&events), vec![LOGIN_UNAVAILABLE.to_owned()]);
    }

    #[test]
    fn login_is_refused_without_storing_the_token() {
        let (engine, events) = engine_with_events();
        engine.login("not-a-real-token");

        let snapshot = engine.snapshot();
        assert_eq!(snapshot.status, "failed");
        assert!(snapshot.error.as_deref().unwrap_or_default().contains("offline"));
        assert!(snapshot.me.is_none());
        assert!(snapshot.guilds.is_empty());
        assert_eq!(notices(&events), vec![LOGIN_UNAVAILABLE.to_owned()]);
    }

    #[test]
    fn logout_leaves_only_local_state_to_clear() {
        let engine = Engine::new(|_| {});
        engine.login("not-a-real-token");
        engine.logout();

        let snapshot = engine.snapshot();
        assert_eq!(snapshot.status, "logged_out");
        assert!(snapshot.error.is_none());
        assert!(snapshot.selected_guild.is_none());
        assert!(snapshot.selected.is_none());
    }

    #[test]
    fn navigation_is_local() {
        let (engine, events) = engine_with_events();
        engine.select_guild(Some(Snowflake(7)));
        assert_eq!(engine.snapshot().selected_guild, Some(Snowflake(7)));

        engine.select_guild(None);
        assert!(engine.snapshot().selected_guild.is_none());
        assert!(notices(&events).is_empty());
    }

    #[test]
    fn selecting_an_unknown_channel_does_nothing() {
        let engine = Engine::new(|_| {});
        engine.select_channel(Snowflake(1));
        assert!(engine.snapshot().selected.is_none());
    }

    #[test]
    fn sending_is_refused_and_leaves_the_view_alone() {
        let (engine, events) = engine_with_events();
        engine.send_message(Snowflake(1), "hello".into());

        assert_eq!(engine.snapshot().status, "logged_out");
        assert_eq!(notices(&events), vec![SEND_UNAVAILABLE.to_owned()]);
    }

    #[test]
    fn empty_or_overlong_messages_keep_their_local_guards() {
        let (engine, events) = engine_with_events();
        engine.send_message(Snowflake(1), "   ".into());
        engine.send_message(Snowflake(1), "x".repeat(2001));

        assert_eq!(
            notices(&events),
            vec!["Discord messages are limited to 2000 characters.".to_owned()]
        );
    }

    #[test]
    fn loading_older_is_refused_offline() {
        let (engine, events) = engine_with_events();
        engine.load_older(Snowflake(1));

        assert_eq!(notices(&events), vec![HISTORY_UNAVAILABLE.to_owned()]);
    }
}
