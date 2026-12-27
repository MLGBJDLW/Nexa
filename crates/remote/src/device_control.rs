//! Reverse requests share the authenticated device channel. Reconnect never
//! replays input: outstanding requests finish with an uncertain outcome.
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub const PHONE_CONTROL_CAPABILITY: &str = "phone-control-v1";
// The base capability stays compatible with old clients. A gesture
// version belongs to one authenticated socket, never to a paired ID.
pub(crate) const PHONE_CONTROL_VERSION: u32 = 2;
const LOST: &str = "Phone control disconnected or was disabled. The action outcome may be unknown; observe after reconnecting before deciding what to do. Never repeat an uncertain send.";

struct Connection {
    session: String,
    enabled: bool,
    version: u32,
    sender: mpsc::Sender<Value>,
}
struct Pending {
    owner: String,
    session: String,
    result: oneshot::Sender<Result<Value, String>>,
}
#[derive(Default)]
struct State {
    connections: HashMap<String, Connection>,
    pending: HashMap<String, Pending>,
}
#[derive(Default)]
pub(crate) struct DeviceControl {
    state: Mutex<State>,
}
struct RequestGuard {
    broker: Arc<DeviceControl>,
    id: String,
}
impl Drop for RequestGuard {
    fn drop(&mut self) {
        self.broker.cancel(&self.id);
    }
}

impl DeviceControl {
    pub fn attach(&self, owner: &str, session: &str) -> mpsc::Receiver<Value> {
        let (sender, receiver) = mpsc::channel(4);
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        Self::clear_pending(&mut state, owner);
        state.connections.insert(
            owner.into(),
            Connection {
                session: session.into(),
                enabled: false,
                version: 1,
                sender,
            },
        );
        receiver
    }
    fn clear_pending(state: &mut State, owner: &str) {
        let ids = state
            .pending
            .iter()
            .filter(|(_, pending)| pending.owner == owner)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        for id in ids {
            if let Some(pending) = state.pending.remove(&id) {
                if let Some(connection) = state.connections.get(owner) {
                    let _ = connection
                        .sender
                        .try_send(json!({"event":"device:control-cancel","payload":{"id":id}}));
                }
                let _ = pending.result.send(Err(LOST.into()));
            }
        }
    }
    #[cfg(test)]
    fn enable(&self, owner: &str, session: &str, enabled: bool) -> bool {
        self.advertise(owner, session, enabled, 1)
    }
    pub fn advertise(&self, owner: &str, session: &str, enabled: bool, version: u32) -> bool {
        if !(1..=PHONE_CONTROL_VERSION).contains(&version) {
            return false;
        }
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let Some(connection) = state
            .connections
            .get_mut(owner)
            .filter(|connection| connection.session == session)
        else {
            return false;
        };
        let changed = connection.enabled != enabled;
        connection.enabled = enabled;
        connection.version = version;
        if !enabled {
            Self::clear_pending(&mut state, owner);
        }
        changed
    }
    pub fn detach(&self, owner: &str, session: &str) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state
            .connections
            .get(owner)
            .is_some_and(|connection| connection.session == session)
        {
            Self::clear_pending(&mut state, owner);
            state.connections.remove(owner);
        }
    }
    pub fn enabled(&self, owner: &str) -> bool {
        self.version(owner).is_some()
    }
    pub fn version(&self, owner: &str) -> Option<u32> {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .connections
            .get(owner)
            .filter(|connection| connection.enabled)
            .map(|connection| connection.version)
    }
    pub fn complete(
        &self,
        owner: &str,
        session: &str,
        id: &str,
        value: Value,
    ) -> Result<(), String> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if !state
            .pending
            .get(id)
            .is_some_and(|pending| pending.owner == owner && pending.session == session)
        {
            return Err("The phone request is no longer active for this device connection.".into());
        }
        let pending = state.pending.remove(id).expect("validated pending request");
        let _ = pending.result.send(Ok(value));
        Ok(())
    }
    fn cancel(&self, id: &str) {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(pending) = state.pending.remove(id) {
            if let Some(connection) = state
                .connections
                .get(&pending.owner)
                .filter(|connection| connection.session == pending.session)
            {
                let _ = connection
                    .sender
                    .try_send(json!({"event":"device:control-cancel","payload":{"id":id}}));
            }
        }
    }
    pub async fn request(
        self: &Arc<Self>,
        owner: &str,
        mut arguments: Value,
        cancel: CancellationToken,
    ) -> Result<Value, String> {
        if cancel.is_cancelled() {
            return Err("Phone request cancelled before dispatch.".into());
        }
        let id = uuid::Uuid::new_v4().to_string();
        let screenshot = arguments["action"] == "screenshot";
        let (receiver, version) = {
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.pending.values().any(|pending| pending.owner == owner) {
                return Err("This phone is busy with another operation. Wait for its result before continuing.".into());
            }
            let connection = state.connections.get(owner).filter(|connection|connection.enabled)
                .ok_or("Enable this computer's phone control in Nexa Mobile settings while the phone is connected and unlocked.")?;
            // Validate and enqueue under one lock. A reconnect to an old
            // build must never turn a double tap into an ordinary tap.
            let version = connection.version;
            if let Err(code) = adapt_gesture(&mut arguments, version) {
                let message = if code == "phone_gesture_unsupported" {
                    "This phone connection does not support that gesture. Update Nexa Mobile and reconnect. No input was sent."
                } else {
                    "Invalid phone gesture arguments. No input was sent."
                };
                return Ok(
                    json!({"code":code,"actionPerformed":false,"actionAccepted":false,
                    "retryable":false,"phoneControlVersion":version,"message":message}),
                );
            }
            let session = connection.session.clone();
            let sender = connection.sender.clone();
            let (result, receiver) = oneshot::channel();
            state.pending.insert(
                id.clone(),
                Pending {
                    owner: owner.into(),
                    session,
                    result,
                },
            );
            if sender
                .try_send(
                    json!({"event":"device:control","payload":{"id":id,"arguments":arguments}}),
                )
                .is_err()
            {
                state.pending.remove(&id);
                return Err(
                    "The phone connection is busy or closed. No input was dispatched.".into(),
                );
            }
            (receiver, version)
        };
        let _guard = RequestGuard {
            broker: self.clone(),
            id,
        };
        let mut result = tokio::select! {
            result = receiver => result.unwrap_or_else(|_|Err(LOST.into())),
            _ = cancel.cancelled() => Err("Phone request cancelled. Observe before deciding whether another action is needed; never repeat an uncertain send.".into()),
            _ = tokio::time::sleep(Duration::from_secs(30)) => Err("The phone did not return an outcome. Observe before deciding whether another action is needed; never repeat an uncertain send.".into()),
        }?;
        if screenshot && result.is_object() {
            result["phoneControlVersion"] = json!(version);
        }
        Ok(result)
    }
}

fn adapt_gesture(args: &mut Value, version: u32) -> Result<(), &'static str> {
    let action = args["action"].as_str().unwrap_or_default();
    let scroll = matches!(action, "scroll_forward" | "scroll_backward");
    let point = args.get("x").is_some() || args.get("y").is_some();
    let node = args.get("nodeId").is_some();
    if args
        .get("tapCount")
        .is_some_and(|v| action != "tap" || !matches!(v.as_u64(), Some(1 | 2)))
        || (action == "tap" && (!point || node))
        || (scroll && (point == node || node && !args["nodeId"].as_u64().is_some_and(|n| n < 512)))
        || (point
            && (action != "tap" && !scroll
                || ["x", "y"]
                    .iter()
                    .any(|k| !args[*k].as_f64().is_some_and(|v| v.is_finite() && v >= 0.))))
        || (matches!(action, "home" | "recents")
            && ["nodeId", "observationId", "packageName", "text"]
                .iter()
                .any(|k| args.get(*k).is_some()))
        || (action == "open_app" && args["nexaFastFeedback"] == true)
    {
        return Err("invalid_phone_gesture");
    }
    if version < 2 {
        if action == "recents" || args["tapCount"] == 2 || scroll && point {
            return Err("phone_gesture_unsupported");
        }
        // A v1 peer knows only the original single-tap shape.
        if let Some(fields) = args.as_object_mut() {
            fields.remove("tapCount");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn phone_control_legacy_peers_keep_original_single_tap_and_node_scroll() {
        let mut single = json!({"action":"tap","tapCount":1,"x":44.5,"y":38,"observationId":"o","packageName":"p"});
        adapt_gesture(&mut single, 1).unwrap();
        assert_eq!(
            single,
            json!({"action":"tap","x":44.5,"y":38,"observationId":"o","packageName":"p"})
        );
        for mut gesture in [
            json!({"action":"scroll_forward","nodeId":0}),
            json!({"action":"scroll_backward","nodeId":511}),
            json!({"action":"home"}),
        ] {
            let original = gesture.clone();
            adapt_gesture(&mut gesture, 1).unwrap();
            assert_eq!(gesture, original);
        }
        for mut bad in [
            json!({"action":"scroll_forward","nodeId":1,"x":2,"y":3}),
            json!({"action":"scroll_backward","x":1}),
            json!({"action":"recents","packageName":"p"}),
            json!({"action":"tap","tapCount":3,"x":1,"y":2}),
            json!({"action":"click","tapCount":2,"nodeId":9}),
            json!({"action":"open_app","nexaFastFeedback":true}),
        ] {
            assert_eq!(adapt_gesture(&mut bad, 2), Err("invalid_phone_gesture"));
        }
    }

    #[tokio::test]
    async fn phone_control_extended_gestures_are_never_downgraded_or_replayed() {
        let broker = Arc::new(DeviceControl::default());
        let mut socket = broker.attach("phone", "v2");
        assert!(broker.advertise("phone", "v2", true, 2));
        let extended = [
            json!({"action":"tap","tapCount":2,"x":147.5,"y":120,"observationId":"o","packageName":"p"}),
            json!({"action":"recents"}),
            json!({"action":"scroll_backward","x":10,"y":20}),
            json!({"action":"scroll_forward","x":10,"y":20}),
        ];
        for gesture in &extended {
            let task = tokio::spawn({
                let broker = broker.clone();
                let args = gesture.clone();
                async move {
                    broker
                        .request("phone", args, CancellationToken::new())
                        .await
                }
            });
            let event = tokio::time::timeout(Duration::from_secs(2), socket.recv())
                .await
                .unwrap()
                .unwrap();
            assert_eq!(&event["payload"]["arguments"], gesture);
            broker
                .complete(
                    "phone",
                    "v2",
                    event["payload"]["id"].as_str().unwrap(),
                    json!({"ok":true}),
                )
                .unwrap();
            assert_eq!(task.await.unwrap().unwrap()["ok"], true);
        }
        let mut old_client = broker.attach("phone", "v1");
        assert!(broker.advertise("phone", "v1", true, 1));
        assert!(!broker.advertise("phone", "v2", true, 2));
        assert_eq!(broker.version("phone"), Some(1));
        for gesture in extended {
            let result = tokio::time::timeout(
                Duration::from_secs(2),
                broker.request("phone", gesture, CancellationToken::new()),
            )
            .await
            .unwrap()
            .unwrap();
            assert_eq!(result["code"], "phone_gesture_unsupported");
            assert_eq!(result["actionPerformed"], false);
            assert_eq!(result["retryable"], false);
        }
        assert!(old_client.try_recv().is_err());
        assert!(broker.state.lock().unwrap().pending.is_empty());
    }

    #[tokio::test]
    async fn responses_are_bound_to_device_and_connection() {
        let broker = Arc::new(DeviceControl::default());
        let mut socket = broker.attach("phone", "first");
        assert!(broker.enable("phone", "first", true));
        let task = tokio::spawn({
            let broker = broker.clone();
            async move {
                broker
                    .request(
                        "phone",
                        json!({"action":"observe"}),
                        CancellationToken::new(),
                    )
                    .await
            }
        });
        let event = socket.recv().await.unwrap();
        let id = event["payload"]["id"].as_str().unwrap();
        assert!(broker.complete("other", "first", id, json!({})).is_err());
        assert!(broker.complete("phone", "old", id, json!({})).is_err());
        broker
            .complete("phone", "first", id, json!({"observationId":"new"}))
            .unwrap();
        assert_eq!(task.await.unwrap().unwrap()["observationId"], "new");
        assert!(broker.complete("phone", "first", id, json!({})).is_err());
    }

    #[tokio::test]
    async fn reconnect_cancels_outstanding_input_without_replay() {
        let broker = Arc::new(DeviceControl::default());
        let mut old_socket = broker.attach("phone", "old");
        broker.enable("phone", "old", true);
        let task = tokio::spawn({
            let broker = broker.clone();
            async move {
                broker
                    .request(
                        "phone",
                        json!({"action":"set_text","text":"once"}),
                        CancellationToken::new(),
                    )
                    .await
            }
        });
        let event = old_socket.recv().await.unwrap();
        let mut new_socket = broker.attach("phone", "new");
        assert!(task
            .await
            .unwrap()
            .unwrap_err()
            .contains("outcome may be unknown"));
        assert_eq!(
            old_socket.recv().await.unwrap()["event"],
            "device:control-cancel"
        );
        assert!(new_socket.try_recv().is_err());
        assert!(!broker.enabled("phone"));
        assert!(!broker.enable("phone", "old", true));
        broker.enable("phone", "new", true);
        broker.detach("phone", "old");
        assert!(broker.enabled("phone"));
        assert!(broker
            .complete(
                "phone",
                "old",
                event["payload"]["id"].as_str().unwrap(),
                json!({})
            )
            .is_err());
    }

    #[tokio::test]
    async fn cancellation_releases_the_single_operation_slot() {
        let broker = Arc::new(DeviceControl::default());
        let mut socket = broker.attach("phone", "session");
        broker.enable("phone", "session", true);
        let cancel = CancellationToken::new();
        let task = tokio::spawn({
            let broker = broker.clone();
            let cancel = cancel.clone();
            async move {
                broker
                    .request("phone", json!({"action":"tap","x":1,"y":1}), cancel)
                    .await
            }
        });
        socket.recv().await.unwrap();
        assert!(broker
            .request("phone", json!({"action":"tap"}), CancellationToken::new())
            .await
            .unwrap_err()
            .contains("busy"));
        cancel.cancel();
        assert!(task.await.unwrap().unwrap_err().contains("cancelled"));
        assert_eq!(
            socket.recv().await.unwrap()["event"],
            "device:control-cancel"
        );
        assert!(broker.state.lock().unwrap().pending.is_empty());
        broker.enable("phone", "session", false);
        assert!(broker
            .request("phone", json!({"action":"tap"}), CancellationToken::new())
            .await
            .is_err());
        assert!(socket.try_recv().is_err());
    }
}
