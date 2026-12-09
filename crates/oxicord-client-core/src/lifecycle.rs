//! Pure routing decisions for the gateway login lifecycle.

use oxicord_gateway::{ConnectionState, GatewayEvent};
use oxicord_model::gateway::DispatchEvent;

/// What to do with one gateway event while login is waiting for READY.
#[derive(Debug, PartialEq)]
pub struct Routed {
    pub send: Vec<RoutedEvent>,
    pub save_token: bool,
    pub forget_token: bool,
    pub stop: bool,
}

#[derive(Debug, PartialEq)]
pub enum RoutedEvent {
    Authenticated,
    LoginFailed(String),
    Forward,
}

/// `waiting` is true until READY has been seen.
pub fn route(waiting: bool, event: &GatewayEvent) -> Routed {
    let plain = |send| Routed {
        send,
        save_token: false,
        forget_token: false,
        stop: false,
    };

    if !waiting {
        return plain(vec![RoutedEvent::Forward]);
    }

    match event {
        GatewayEvent::Dispatch(DispatchEvent::Ready(_)) => Routed {
            send: vec![RoutedEvent::Authenticated, RoutedEvent::Forward],
            save_token: true,
            ..plain(vec![])
        },
        GatewayEvent::State(ConnectionState::AuthFailed) => Routed {
            send: vec![RoutedEvent::LoginFailed(
                "Discord rejected the token while signing in.".into(),
            )],
            forget_token: true,
            stop: true,
            ..plain(vec![])
        },
        GatewayEvent::State(ConnectionState::Closed(reason)) => Routed {
            send: vec![RoutedEvent::LoginFailed(reason.clone())],
            stop: true,
            ..plain(vec![])
        },
        _ => plain(vec![RoutedEvent::Forward]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ready_saves_only_after_authentication_and_forwards_the_event() {
        let event = DispatchEvent::parse(
            "READY",
            serde_json::json!({"user": {"id": "1", "username": "fixture"}, "session_id": "s"}),
        ).unwrap();
        let result = route(true, &GatewayEvent::Dispatch(event));
        assert_eq!(result.send, [RoutedEvent::Authenticated, RoutedEvent::Forward]);
        assert!(result.save_token);
        assert!(!result.forget_token);
        assert!(!result.stop);
    }

    #[test]
    fn authentication_failure_before_ready_stops_and_forgets() {
        let result = route(true, &GatewayEvent::State(ConnectionState::AuthFailed));
        assert!(matches!(result.send.as_slice(), [RoutedEvent::LoginFailed(_)]));
        assert!(result.forget_token);
        assert!(result.stop);
        assert!(!result.save_token);
    }

    #[test]
    fn after_ready_events_are_only_forwarded() {
        let result = route(false, &GatewayEvent::State(ConnectionState::AuthFailed));
        assert_eq!(result.send, [RoutedEvent::Forward]);
        assert!(!result.save_token && !result.forget_token && !result.stop);
    }
}
