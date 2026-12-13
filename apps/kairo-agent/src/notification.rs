use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use kairo_protocol::v1::{
    Notification, NotificationActionInfo, NotificationEvent, NotificationUrgency,
};
use std::process::Stdio;
use thiserror::Error;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;
use tokio::sync::{RwLock, broadcast};
use tracing::debug;

/// Well-known D-Bus name of the desktop notification service.
pub const NOTIFICATIONS_BUS_NAME: &str = "org.freedesktop.Notifications";
/// Object path of the desktop notification service.
pub const NOTIFICATIONS_OBJECT_PATH: &str = "/org/freedesktop/Notifications";
/// D-Bus interface of the desktop notification service.
pub const NOTIFICATIONS_INTERFACE: &str = "org.freedesktop.Notifications";

const MAX_NOTIFICATIONS: usize = 100;
const DBUS_CALL_TIMEOUT: Duration = Duration::from_secs(3);
const MAX_STDERR_CHARS: usize = 400;

#[derive(Debug, Error)]
pub enum NotificationError {
    #[error("host notification monitor unavailable: {0}")]
    MonitorUnavailable(String),
}

/// Where a tracked notification came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotificationSource {
    /// Created in-process through [`NotificationManager::push_notification`].
    Local,
    /// Observed on the host session bus through the `org.freedesktop.Notifications` monitor.
    HostMonitor,
}

/// Session-scoped routing record for a notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationTarget {
    /// Kairo notification id (`dbus:42` for monitored host notifications).
    pub notification_id: String,
    /// Session that should receive the notification, when it is session-scoped.
    pub session_id: Option<String>,
    /// Host D-Bus notification id, when the notification exists on the real bus.
    pub dbus_id: Option<u32>,
    /// Action keys advertised by the notification. Empty means "unknown", not "none".
    pub actions: BTreeSet<String>,
    /// Origin of the notification.
    pub source: NotificationSource,
}

impl NotificationTarget {
    fn accepts_action(&self, action_key: &str) -> bool {
        self.actions.is_empty() || self.actions.contains(action_key)
    }
}

/// Explicit reason why a host notification operation could not be performed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationUnavailable {
    /// No notification with this id is tracked.
    UnknownNotification(String),
    /// The notification was tracked, but it does not advertise this action key.
    UnknownAction {
        notification_id: String,
        action_key: String,
    },
    /// The notification has no host D-Bus id, so there is nothing to talk to.
    MissingHostNotificationId(String),
    /// `gdbus` (or the configured client) could not be executed.
    DbusClientUnavailable { program: String, error: String },
    /// The D-Bus method was invoked but failed.
    HostCallFailed {
        program: String,
        status: Option<i32>,
        stderr: String,
    },
    /// Host notification daemon has no D-Bus method to trigger an advertised action.
    ActionDispatchUnsupported {
        notification_id: String,
        action_key: String,
        reason: String,
    },
    /// The monitor could not be started.
    MonitorUnavailable(String),
}

impl std::fmt::Display for NotificationUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnknownNotification(id) => write!(f, "unknown notification: {id}"),
            Self::UnknownAction {
                notification_id,
                action_key,
            } => write!(
                f,
                "notification {notification_id} does not advertise action `{action_key}`"
            ),
            Self::MissingHostNotificationId(id) => write!(
                f,
                "notification {id} has no host D-Bus notification id; host action/close is unavailable"
            ),
            Self::DbusClientUnavailable { program, error } => {
                write!(f, "D-Bus client `{program}` is unavailable: {error}")
            }
            Self::HostCallFailed {
                program,
                status,
                stderr,
            } => write!(
                f,
                "D-Bus call through `{program}` failed (status {status:?}): {stderr}"
            ),
            Self::ActionDispatchUnsupported {
                notification_id,
                action_key,
                reason,
            } => write!(
                f,
                "cannot invoke action `{action_key}` on {notification_id}: {reason}"
            ),
            Self::MonitorUnavailable(reason) => {
                write!(f, "notification monitor unavailable: {reason}")
            }
        }
    }
}

/// Outcome of a notification close or action request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationDispatch {
    /// The real host D-Bus method completed successfully.
    Dispatched { dbus_id: u32 },
    /// The notification existed only in-process and was removed locally.
    ClosedLocally,
    /// The operation could not be performed honestly.
    Unavailable(NotificationUnavailable),
}

impl NotificationDispatch {
    #[must_use]
    pub fn is_dispatched(&self) -> bool {
        matches!(self, Self::Dispatched { .. })
    }

    #[must_use]
    pub fn is_local_close(&self) -> bool {
        matches!(self, Self::ClosedLocally)
    }

    #[must_use]
    pub fn unavailable_reason(&self) -> Option<&NotificationUnavailable> {
        match self {
            Self::Unavailable(reason) => Some(reason),
            Self::Dispatched { .. } | Self::ClosedLocally => None,
        }
    }
}

impl std::fmt::Display for NotificationDispatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Dispatched { dbus_id } => write!(f, "dispatched on host D-Bus id {dbus_id}"),
            Self::ClosedLocally => write!(f, "closed locally (no host D-Bus notification)"),
            Self::Unavailable(reason) => write!(f, "unavailable: {reason}"),
        }
    }
}

/// A notification observed on the session bus, paired with its host id.
#[derive(Debug, Clone, PartialEq)]
pub struct ObservedNotification {
    pub notification: Notification,
    pub dbus_id: Option<u32>,
    pub replaces_id: u32,
}

#[derive(Clone)]
pub struct NotificationManager {
    notifications: Arc<RwLock<Vec<Notification>>>,
    targets: Arc<RwLock<HashMap<String, NotificationTarget>>>,
    events_tx: broadcast::Sender<NotificationEvent>,
    dbus_client: Arc<str>,
    monitor_program: Arc<str>,
}

impl Default for NotificationManager {
    fn default() -> Self {
        Self::new()
    }
}

impl NotificationManager {
    #[must_use]
    pub fn new() -> Self {
        Self::with_dbus_client("gdbus")
    }

    /// Build a manager that talks to the host through `program` instead of `gdbus`.
    ///
    /// This exists so tests (or installations with a different D-Bus CLI) can
    /// exercise the honest success/failure paths without a live session bus.
    #[must_use]
    pub fn with_dbus_client(program: impl Into<String>) -> Self {
        let (events_tx, _) = broadcast::channel(64);
        Self {
            notifications: Arc::new(RwLock::new(Vec::new())),
            targets: Arc::new(RwLock::new(HashMap::new())),
            events_tx,
            dbus_client: Arc::from(program.into()),
            monitor_program: Arc::from("dbus-monitor"),
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<NotificationEvent> {
        self.events_tx.subscribe()
    }

    pub async fn list(&self) -> Vec<Notification> {
        self.notifications.read().await.clone()
    }

    /// Notifications routed to a single session.
    pub async fn list_for_session(&self, session_id: &str) -> Vec<Notification> {
        let ids: BTreeSet<String> = self
            .targets
            .read()
            .await
            .values()
            .filter(|target| target.session_id.as_deref() == Some(session_id))
            .map(|target| target.notification_id.clone())
            .collect();

        self.notifications
            .read()
            .await
            .iter()
            .filter(|notification| ids.contains(&notification.id))
            .cloned()
            .collect()
    }

    /// Routing records for a single session.
    pub async fn targets_for_session(&self, session_id: &str) -> Vec<NotificationTarget> {
        let mut targets: Vec<NotificationTarget> = self
            .targets
            .read()
            .await
            .values()
            .filter(|target| target.session_id.as_deref() == Some(session_id))
            .cloned()
            .collect();
        targets.sort_by(|a, b| a.notification_id.cmp(&b.notification_id));
        targets
    }

    /// Look up the routing record for a notification.
    pub async fn target(&self, id: &str) -> Option<NotificationTarget> {
        self.targets.read().await.get(id).cloned()
    }

    /// Move a tracked notification to another session.
    pub async fn route_to_session(&self, id: &str, session_id: &str) -> bool {
        let mut targets = self.targets.write().await;
        match targets.get_mut(id) {
            Some(target) => {
                target.session_id = Some(session_id.to_string());
                true
            }
            None => false,
        }
    }

    /// Drop every notification routed to a session (session teardown).
    pub async fn clear_session(&self, session_id: &str) -> usize {
        let removed: BTreeSet<String> = {
            let mut targets = self.targets.write().await;
            let removed: BTreeSet<String> = targets
                .values()
                .filter(|target| target.session_id.as_deref() == Some(session_id))
                .map(|target| target.notification_id.clone())
                .collect();
            targets.retain(|_, target| target.session_id.as_deref() != Some(session_id));
            removed
        };

        let mut notifications = self.notifications.write().await;
        notifications.retain(|notification| !removed.contains(&notification.id));
        removed.len()
    }

    /// Close a notification, invoking the real host D-Bus `CloseNotification` when possible.
    ///
    /// Returns `true` only when the host call succeeded, or when the notification
    /// existed only in-process and was removed locally.
    pub async fn close(&self, id: &str) -> bool {
        matches!(
            self.close_with_status(id).await,
            NotificationDispatch::Dispatched { .. } | NotificationDispatch::ClosedLocally
        )
    }

    /// Close a notification and report exactly what happened.
    pub async fn close_with_status(&self, id: &str) -> NotificationDispatch {
        let Some(target) = self.target(id).await else {
            return NotificationDispatch::Unavailable(
                NotificationUnavailable::UnknownNotification(id.to_string()),
            );
        };

        if let Some(dbus_id) = target.dbus_id {
            return match self.call_host(dbus_id, "CloseNotification", &[]).await {
                Ok(()) => {
                    self.remove_local(id).await;
                    NotificationDispatch::Dispatched { dbus_id }
                }
                Err(reason) => NotificationDispatch::Unavailable(reason),
            };
        }

        self.remove_local(id).await;
        NotificationDispatch::ClosedLocally
    }

    /// Close a notification only if it belongs to `session_id`.
    pub async fn close_for_session(&self, session_id: &str, id: &str) -> bool {
        let owns = self
            .target(id)
            .await
            .is_some_and(|target| target.session_id.as_deref() == Some(session_id));
        if !owns {
            return false;
        }
        self.close(id).await
    }

    /// Attempt to invoke a notification action.
    ///
    /// FreeDesktop `org.freedesktop.Notifications` defines `ActionInvoked` as a
    /// daemon-emitted signal rather than an invocable D-Bus method, so host
    /// action dispatch is not supported and returns `false`.
    pub async fn invoke_action(&self, id: &str, action_key: &str) -> bool {
        self.invoke_action_with_status(id, action_key)
            .await
            .is_dispatched()
    }

    /// Inspect and report whether a notification action can be dispatched to the host.
    pub async fn invoke_action_with_status(
        &self,
        id: &str,
        action_key: &str,
    ) -> NotificationDispatch {
        let Some(target) = self.target(id).await else {
            return NotificationDispatch::Unavailable(
                NotificationUnavailable::UnknownNotification(id.to_string()),
            );
        };

        if !target.accepts_action(action_key) {
            return NotificationDispatch::Unavailable(NotificationUnavailable::UnknownAction {
                notification_id: id.to_string(),
                action_key: action_key.to_string(),
            });
        }

        if target.dbus_id.is_none() {
            return NotificationDispatch::Unavailable(
                NotificationUnavailable::MissingHostNotificationId(id.to_string()),
            );
        }

        NotificationDispatch::Unavailable(NotificationUnavailable::ActionDispatchUnsupported {
            notification_id: id.to_string(),
            action_key: action_key.to_string(),
            reason: "org.freedesktop.Notifications exposes ActionInvoked as a signal rather than an invocable method".to_string(),
        })
    }

    /// Invoke an action only if the notification is routed to `session_id`.
    pub async fn invoke_action_for_session(
        &self,
        session_id: &str,
        id: &str,
        action_key: &str,
    ) -> bool {
        let owns = self
            .target(id)
            .await
            .is_some_and(|target| target.session_id.as_deref() == Some(session_id));
        if !owns {
            return false;
        }
        self.invoke_action(id, action_key).await
    }

    pub async fn push_notification(&self, notification: Notification) {
        self.store_notification(notification, None, NotificationSource::Local)
            .await;
    }

    /// Store a notification that should only be surfaced to `session_id`.
    pub async fn push_notification_for_session(
        &self,
        session_id: impl Into<String>,
        notification: Notification,
    ) {
        self.store_notification(
            notification,
            Some(session_id.into()),
            NotificationSource::Local,
        )
        .await;
    }

    /// Store a notification observed on the host session bus.
    pub async fn push_host_notification(&self, observed: ObservedNotification) {
        let dbus_id = observed
            .dbus_id
            .or_else(|| parse_dbus_notification_id(&observed.notification.id));
        let mut notification = observed.notification;
        if let Some(id) = dbus_id {
            if notification.id.is_empty() {
                notification.id = format!("dbus:{id}");
            }
        }
        let target = NotificationTarget {
            notification_id: notification.id.clone(),
            session_id: None,
            dbus_id,
            actions: notification
                .actions
                .iter()
                .map(|action| action.key.clone())
                .collect(),
            source: NotificationSource::HostMonitor,
        };
        self.insert_notification(notification, target).await;
    }

    /// Start a `dbus-monitor` task that turns real `Notify` calls (and their
    /// returned ids) into session-agnostic host notifications.
    pub async fn start_dbus_monitor(
        &self,
    ) -> Result<tokio::task::JoinHandle<()>, NotificationError> {
        let program = self.monitor_program.to_string();
        let mut command = Command::new(&program);
        command
            .arg("--session")
            .arg(format!("interface='{NOTIFICATIONS_INTERFACE}'"))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        let mut child = command.spawn().map_err(|error| {
            NotificationError::MonitorUnavailable(format!("{program}: {error}"))
        })?;

        let Some(stdout) = child.stdout.take() else {
            return Err(NotificationError::MonitorUnavailable(format!(
                "{program}: stdout was not captured"
            )));
        };

        let manager = self.clone();
        Ok(tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            let mut monitor = DbusNotificationMonitor::new();
            loop {
                match lines.next_line().await {
                    Ok(Some(line)) => {
                        if let Some(observed) = monitor.push_line(&line) {
                            manager.push_host_notification(observed).await;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        debug!(error = %error, "dbus-monitor stream failed");
                        break;
                    }
                }
            }
            if let Some(observed) = monitor.finish_block() {
                manager.push_host_notification(observed).await;
            }
            let _ = child.wait().await;
        }))
    }

    async fn store_notification(
        &self,
        notification: Notification,
        session_id: Option<String>,
        source: NotificationSource,
    ) {
        let dbus_id = parse_dbus_notification_id(&notification.id);
        let target = NotificationTarget {
            notification_id: notification.id.clone(),
            session_id,
            dbus_id,
            actions: notification
                .actions
                .iter()
                .map(|action| action.key.clone())
                .collect(),
            source,
        };
        self.insert_notification(notification, target).await;
    }

    async fn insert_notification(&self, notification: Notification, target: NotificationTarget) {
        let evicted: Vec<String> = {
            let mut list = self.notifications.write().await;
            list.retain(|existing| existing.id != notification.id);
            list.insert(0, notification.clone());
            if list.len() > MAX_NOTIFICATIONS {
                list.drain(MAX_NOTIFICATIONS..)
                    .map(|dropped| dropped.id)
                    .collect()
            } else {
                Vec::new()
            }
        };

        {
            let mut targets = self.targets.write().await;
            for id in evicted {
                targets.remove(&id);
            }
            targets.insert(target.notification_id.clone(), target);
        }

        let _ = self.events_tx.send(NotificationEvent {
            notification: Some(notification),
        });
    }

    async fn remove_local(&self, id: &str) {
        self.targets.write().await.remove(id);
        self.notifications
            .write()
            .await
            .retain(|notification| notification.id != id);
    }

    async fn call_host(
        &self,
        dbus_id: u32,
        member: &str,
        extra_args: &[&str],
    ) -> Result<(), NotificationUnavailable> {
        let program = self.dbus_client.to_string();
        let mut args = notification_method_argv(member);
        args.push(dbus_id.to_string());
        for arg in extra_args {
            args.push((*arg).to_string());
        }

        let mut command = Command::new(&program);
        command
            .args(&args)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());

        let output = match tokio::time::timeout(DBUS_CALL_TIMEOUT, command.output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => {
                return Err(NotificationUnavailable::DbusClientUnavailable {
                    program,
                    error: error.to_string(),
                });
            }
            Err(_) => {
                return Err(NotificationUnavailable::HostCallFailed {
                    program,
                    status: None,
                    stderr: format!("timed out after {DBUS_CALL_TIMEOUT:?}"),
                });
            }
        };

        if output.status.success() {
            return Ok(());
        }

        let stderr: String = String::from_utf8_lossy(&output.stderr)
            .trim()
            .chars()
            .take(MAX_STDERR_CHARS)
            .collect();
        Err(NotificationUnavailable::HostCallFailed {
            program,
            status: output.status.code(),
            stderr,
        })
    }
}

/// Build the `gdbus` argv for a notification method (without the id argument).
#[must_use]
pub fn notification_method_argv(member: &str) -> Vec<String> {
    vec![
        "call".to_string(),
        "--session".to_string(),
        "--dest".to_string(),
        NOTIFICATIONS_BUS_NAME.to_string(),
        "--object-path".to_string(),
        NOTIFICATIONS_OBJECT_PATH.to_string(),
        "--method".to_string(),
        format!("{NOTIFICATIONS_INTERFACE}.{member}"),
    ]
}

/// Build the full `gdbus` argv for `org.freedesktop.Notifications.CloseNotification`.
#[must_use]
pub fn close_notification_argv(dbus_id: u32) -> Vec<String> {
    let mut argv = notification_method_argv("CloseNotification");
    argv.push(dbus_id.to_string());
    argv
}

/// Parse a D-Bus notification id out of a Kairo notification id.
///
/// Accepts plain numbers (`42`), hex (`0x2a`), and prefixed forms such as
/// `dbus:42` or `notify/42`.
#[must_use]
pub fn parse_dbus_notification_id(id: &str) -> Option<u32> {
    let trimmed = id.trim();
    if trimmed.is_empty() || trimmed.starts_with("dbus-pending:") {
        return None;
    }
    let candidate = trimmed
        .rsplit([':', '/', '#'])
        .next()
        .filter(|part| !part.is_empty())
        .unwrap_or(trimmed);
    parse_u32(candidate)
}

fn parse_u32(value: &str) -> Option<u32> {
    let value = value.trim().trim_end_matches(';');
    match value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))
    {
        Some(hex) => u32::from_str_radix(hex, 16).ok(),
        None => value.parse().ok(),
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArrayKind {
    Unknown,
    Strings,
    Dict,
}

#[derive(Debug, Clone)]
struct MonitorBlock {
    header: String,
    body: String,
}

#[derive(Debug, Clone)]
struct PendingNotification {
    serial: u32,
    replaces_id: u32,
    app_name: String,
    icon: String,
    title: String,
    body: String,
    actions: Vec<NotificationActionInfo>,
    urgency: i32,
}

impl PendingNotification {
    fn into_notification(self, dbus_id: Option<u32>) -> Notification {
        let id = dbus_id.map_or_else(
            || format!("dbus-pending:{}", self.serial),
            |id| format!("dbus:{id}"),
        );
        Notification {
            id,
            app_name: self.app_name,
            title: self.title,
            body: self.body,
            icon: self.icon,
            image: String::new(),
            timestamp: now_millis(),
            urgency: self.urgency,
            actions: self.actions,
            category: "host".to_string(),
        }
    }
}

#[derive(Debug, Clone)]
struct NotifyArgs {
    replaces_id: u32,
    app_name: String,
    icon: String,
    title: String,
    body: String,
    actions: Vec<NotificationActionInfo>,
    urgency: i32,
}

/// Incremental parser for `dbus-monitor` output restricted to
/// `org.freedesktop.Notifications`.
///
/// `Notify` calls are buffered by message serial until the matching
/// `method return` supplies the host notification id, so the resulting
/// [`ObservedNotification`] always carries a real host id when one exists.
#[derive(Debug, Clone, Default)]
pub struct DbusNotificationMonitor {
    pending: HashMap<u32, PendingNotification>,
    current: Option<MonitorBlock>,
}

impl DbusNotificationMonitor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Feed one line of `dbus-monitor` output.
    ///
    /// Returns a notification when the line completes a block that is worth
    /// surfacing (a `method return` matched to a buffered `Notify`).
    pub fn push_line(&mut self, line: &str) -> Option<ObservedNotification> {
        if Self::is_block_header(line) {
            let completed = self.finish_block();
            self.current = Some(MonitorBlock {
                header: line.trim_end().to_string(),
                body: String::new(),
            });
            return completed;
        }

        if let Some(block) = self.current.as_mut() {
            block.body.push_str(line);
            block.body.push('\n');
        }
        None
    }

    /// Finish the block currently being buffered.
    pub fn finish_block(&mut self) -> Option<ObservedNotification> {
        let block = self.current.take()?;
        self.process_block(block)
    }

    /// Convenience wrapper that feeds a whole monitor capture.
    pub fn feed_text(&mut self, text: &str) -> Vec<ObservedNotification> {
        let mut observed = Vec::new();
        for line in text.lines() {
            if let Some(notification) = self.push_line(line) {
                observed.push(notification);
            }
        }
        if let Some(notification) = self.finish_block() {
            observed.push(notification);
        }
        observed
    }

    fn is_block_header(line: &str) -> bool {
        let trimmed = line.trim_start();
        ["method call", "method return", "signal", "error"]
            .iter()
            .any(|prefix| trimmed.starts_with(prefix))
    }

    fn process_block(&mut self, block: MonitorBlock) -> Option<ObservedNotification> {
        let header = &block.header;

        // `method return` headers do not repeat the interface, so correlate on
        // the reply serial of a `Notify` call we buffered earlier instead.
        if header.contains("method return") {
            let reply_serial =
                header_attr(header, "reply_serial").and_then(|value| parse_u32(&value))?;
            let pending = self.pending.remove(&reply_serial)?;
            let dbus_id = first_top_level_u32(&block.body);
            let notification = pending.clone().into_notification(dbus_id);
            return Some(ObservedNotification {
                notification,
                dbus_id,
                replaces_id: pending.replaces_id,
            });
        }

        if !header.contains(NOTIFICATIONS_INTERFACE) {
            return None;
        }

        let member = header_attr(header, "member")?;
        if member != "Notify" {
            return None;
        }

        let serial = header_attr(header, "serial").and_then(|value| parse_u32(&value))?;
        let args = parse_notify_body(&block.body);
        self.pending.insert(
            serial,
            PendingNotification {
                serial,
                replaces_id: args.replaces_id,
                app_name: args.app_name,
                icon: args.icon,
                title: args.title,
                body: args.body,
                actions: args.actions,
                urgency: args.urgency,
            },
        );
        None
    }
}

fn header_attr(header: &str, key: &str) -> Option<String> {
    let needle = format!("{key}=");
    for token in header.split_whitespace() {
        if let Some(rest) = token.strip_prefix(&needle) {
            let value = rest.split(';').next().unwrap_or(rest);
            return Some(value.to_string());
        }
    }
    None
}

fn first_top_level_u32(body: &str) -> Option<u32> {
    body.lines()
        .filter(|line| line.len() - line.trim_start().len() <= 3)
        .find_map(|line| line.trim().strip_prefix("uint32 ").and_then(parse_u32))
}

fn parse_notify_body(body: &str) -> NotifyArgs {
    let mut top_strings: Vec<String> = Vec::new();
    let mut top_u32: Vec<u32> = Vec::new();
    let mut action_strings: Vec<String> = Vec::new();
    let mut arrays: Vec<ArrayKind> = Vec::new();
    let mut urgency = NotificationUrgency::Normal as i32;
    let mut last_dict_key: Option<String> = None;

    for line in body.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let indent = line.len() - line.trim_start().len();

        if trimmed.starts_with("array [") {
            arrays.push(ArrayKind::Unknown);
            continue;
        }
        if trimmed == "]" {
            arrays.pop();
            continue;
        }

        if let Some(kind) = arrays.last_mut() {
            if *kind == ArrayKind::Unknown {
                if trimmed.starts_with("dict entry(") {
                    *kind = ArrayKind::Dict;
                } else if trimmed.starts_with("string ") {
                    *kind = ArrayKind::Strings;
                }
            }

            match arrays.last() {
                Some(ArrayKind::Strings) => {
                    if trimmed.starts_with("string ")
                        && let Some(value) = quoted(trimmed)
                    {
                        action_strings.push(value);
                    }
                }
                Some(ArrayKind::Dict) => {
                    if trimmed.starts_with("string ")
                        && let Some(value) = quoted(trimmed)
                    {
                        last_dict_key = Some(value);
                    } else if let Some(value) = trailing_byte(trimmed)
                        && last_dict_key.as_deref() == Some("urgency")
                    {
                        urgency = match value {
                            0 => NotificationUrgency::Low as i32,
                            2 => NotificationUrgency::Critical as i32,
                            _ => NotificationUrgency::Normal as i32,
                        };
                    }
                }
                _ => {}
            }
            continue;
        }

        if indent > 3 {
            continue;
        }

        if trimmed.starts_with("string ")
            && let Some(value) = quoted(trimmed)
        {
            top_strings.push(value);
        } else if trimmed.starts_with("uint32 ")
            && let Some(value) = trimmed.strip_prefix("uint32 ").and_then(parse_u32)
        {
            top_u32.push(value);
        }
    }

    let mut strings = top_strings.into_iter();
    let app_name = strings.next().unwrap_or_default();
    let icon = strings.next().unwrap_or_default();
    let title = strings.next().unwrap_or_default();
    let body = strings.next().unwrap_or_default();

    let mut actions = Vec::new();
    let mut action_iter = action_strings.into_iter();
    while let (Some(key), label) = (action_iter.next(), action_iter.next()) {
        actions.push(NotificationActionInfo {
            key,
            label: label.unwrap_or_default(),
        });
    }

    NotifyArgs {
        replaces_id: top_u32.first().copied().unwrap_or(0),
        app_name,
        icon,
        title,
        body,
        actions,
        urgency,
    }
}

fn quoted(text: &str) -> Option<String> {
    let start = text.find('"')?;
    let rest = &text[start + 1..];
    let end = rest.rfind('"')?;
    Some(rest[..end].replace("\\\"", "\"").replace("\\n", "\n"))
}

/// Extract the numeric value of a `byte` variant value such as
/// `variant             byte 2` as printed by `dbus-monitor`.
fn trailing_byte(text: &str) -> Option<u32> {
    let index = text.find("byte ")?;
    parse_u32(text[index + "byte ".len()..].trim())
}
