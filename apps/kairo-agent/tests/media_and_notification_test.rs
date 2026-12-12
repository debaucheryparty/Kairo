#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::time::Duration;

use kairo_agent::gpu::{GpuError, GpuManager};
use kairo_agent::media::{
    AudioCaptureBackend, AudioCaptureCapability, AudioCaptureConfig, AudioFrame,
    AudioFrameRingBuffer, MediaError, MediaManager, PcmFramer, detect_audio_capture_with_path,
};
use kairo_agent::notification::{
    DbusNotificationMonitor, NotificationDispatch, NotificationManager, NotificationSource,
    NotificationUnavailable, ObservedNotification, close_notification_argv,
    parse_dbus_notification_id,
};
use kairo_protocol::v1::{
    MediaControlAction, MediaControlRequest, Notification, NotificationActionInfo,
    NotificationUrgency, StartGpuStreamRequest,
};

fn notification(id: &str) -> Notification {
    Notification {
        id: id.to_string(),
        app_name: "Spotify".to_string(),
        title: "Song Playing".to_string(),
        body: "Artist - Title".to_string(),
        icon: "music_note".to_string(),
        image: String::new(),
        timestamp: 1_700_000_000_000,
        urgency: NotificationUrgency::Normal as i32,
        actions: Vec::new(),
        category: "media".to_string(),
    }
}

fn notification_with_actions(id: &str) -> Notification {
    Notification {
        actions: vec![
            NotificationActionInfo {
                key: "default".to_string(),
                label: "Open".to_string(),
            },
            NotificationActionInfo {
                key: "dismiss".to_string(),
                label: "Dismiss".to_string(),
            },
        ],
        ..notification(id)
    }
}

fn host_notification(dbus_id: u32) -> ObservedNotification {
    ObservedNotification {
        notification: notification_with_actions(&format!("dbus:{dbus_id}")),
        dbus_id: Some(dbus_id),
        replaces_id: 0,
    }
}

// ---------------------------------------------------------------------------
// Notification session routing
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_session_scoped_notification_routing_is_isolated() {
    let manager = NotificationManager::new();

    manager
        .push_notification_for_session("session-a", notification("notif-a"))
        .await;
    manager
        .push_notification_for_session("session-b", notification("notif-b"))
        .await;
    manager
        .push_notification(notification("notif-global"))
        .await;

    let a = manager.list_for_session("session-a").await;
    let b = manager.list_for_session("session-b").await;
    assert_eq!(a.len(), 1);
    assert_eq!(a[0].id, "notif-a");
    assert_eq!(b.len(), 1);
    assert_eq!(b[0].id, "notif-b");
    assert!(manager.list_for_session("unknown").await.is_empty());

    let targets = manager.targets_for_session("session-a").await;
    assert_eq!(targets.len(), 1);
    assert_eq!(targets[0].notification_id, "notif-a");
    assert_eq!(targets[0].session_id.as_deref(), Some("session-a"));
    assert_eq!(targets[0].source, NotificationSource::Local);
    assert!(targets[0].dbus_id.is_none());

    // A session cannot close a notification it does not own.
    assert!(!manager.close_for_session("session-a", "notif-b").await);
    assert!(
        !manager
            .invoke_action_for_session("session-a", "notif-b", "default")
            .await
    );
    assert!(!manager.close_for_session("session-a", "notif-global").await);

    // Re-routing moves the notification between sessions.
    assert!(manager.route_to_session("notif-a", "session-b").await);
    assert!(manager.list_for_session("session-a").await.is_empty());
    let b = manager.list_for_session("session-b").await;
    assert_eq!(b.len(), 2);

    // Session teardown drops only that session's notifications.
    assert_eq!(manager.clear_session("session-b").await, 2);
    assert!(manager.list_for_session("session-b").await.is_empty());
    let remaining = manager.list().await;
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].id, "notif-global");
}

#[tokio::test]
async fn test_notification_push_broadcasts_and_deduplicates() {
    let manager = NotificationManager::new();
    let mut rx = manager.subscribe();

    manager.push_notification(notification("notif-1")).await;
    let first = rx.recv().await.expect("notification event");
    assert_eq!(first.notification.expect("payload").id, "notif-1");

    manager.push_notification(notification("notif-1")).await;
    let second = rx.recv().await.expect("notification event");
    assert_eq!(second.notification.expect("payload").id, "notif-1");

    let list = manager.list().await;
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, "notif-1");
}

#[tokio::test]
async fn test_notification_eviction_drops_stale_targets() {
    let manager = NotificationManager::new();
    for index in 0..101 {
        manager
            .push_notification(notification(&format!("notif-{index}")))
            .await;
    }

    let list = manager.list().await;
    assert_eq!(list.len(), 100);
    assert!(manager.target("notif-0").await.is_none());
    assert!(manager.target("notif-1").await.is_some());
    assert!(manager.target("notif-100").await.is_some());
}

// ---------------------------------------------------------------------------
// Notification host D-Bus honesty
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_local_notification_invoke_never_claims_success() {
    let manager = NotificationManager::with_dbus_client("/bin/true");
    manager.push_notification(notification("local-only")).await;

    let dispatch = manager
        .invoke_action_with_status("local-only", "default")
        .await;
    assert_eq!(
        dispatch,
        NotificationDispatch::Unavailable(NotificationUnavailable::MissingHostNotificationId(
            "local-only".to_string()
        ))
    );
    assert!(!manager.invoke_action("local-only", "default").await);
}

#[tokio::test]
async fn test_close_local_notification_reports_local_close() {
    let manager = NotificationManager::new();
    manager.push_notification(notification("local-only")).await;

    assert_eq!(
        manager.close_with_status("local-only").await,
        NotificationDispatch::ClosedLocally
    );
    assert!(manager.list().await.is_empty());
    assert!(manager.target("local-only").await.is_none());

    // Closing twice is an explicit unknown notification, not a silent success.
    assert_eq!(
        manager.close_with_status("local-only").await,
        NotificationDispatch::Unavailable(NotificationUnavailable::UnknownNotification(
            "local-only".to_string()
        ))
    );
    assert!(!manager.close("local-only").await);
}

#[tokio::test]
async fn test_unknown_notification_operations_are_explicit() {
    let manager = NotificationManager::new();
    assert_eq!(
        manager
            .invoke_action_with_status("missing", "default")
            .await,
        NotificationDispatch::Unavailable(NotificationUnavailable::UnknownNotification(
            "missing".to_string()
        ))
    );
    assert!(!manager.invoke_action("missing", "default").await);
    assert!(!manager.close("missing").await);
}

#[tokio::test]
async fn test_host_close_invokes_real_dbus_method() {
    use std::os::unix::fs::PermissionsExt;

    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("mock-gdbus.sh");
    std::fs::write(
        &script,
        r#"#!/bin/sh
if [ "$1" = "call" ] && [ "$2" = "--session" ] && [ "$3" = "--dest" ] && [ "$4" = "org.freedesktop.Notifications" ] && [ "$5" = "--object-path" ] && [ "$6" = "/org/freedesktop/Notifications" ] && [ "$7" = "--method" ] && [ "$8" = "org.freedesktop.Notifications.CloseNotification" ] && [ "$9" = "7" ]; then
    exit 0
fi
echo "UnknownMethod: $8" >&2
exit 1
"#,
    )
    .expect("write mock gdbus");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o700)).expect("chmod");

    let manager = NotificationManager::with_dbus_client(script.to_string_lossy().into_owned());
    manager.push_host_notification(host_notification(7)).await;

    assert_eq!(
        manager.close_with_status("dbus:7").await,
        NotificationDispatch::Dispatched { dbus_id: 7 }
    );
    assert!(manager.list().await.is_empty());
    assert!(manager.target("dbus:7").await.is_none());
}

#[tokio::test]
async fn test_host_action_invocation_path() {
    let manager = NotificationManager::new();
    manager.push_host_notification(host_notification(9)).await;

    match manager.invoke_action_with_status("dbus:9", "default").await {
        NotificationDispatch::Unavailable(NotificationUnavailable::ActionDispatchUnsupported {
            notification_id,
            action_key,
            reason,
        }) => {
            assert_eq!(notification_id, "dbus:9");
            assert_eq!(action_key, "default");
            assert!(reason.contains("ActionInvoked"));
        }
        other => panic!("expected ActionDispatchUnsupported, got {other:?}"),
    }
    assert!(!manager.invoke_action("dbus:9", "dismiss").await);

    // Advertised actions are enforced before reporting action dispatch unsupported.
    assert_eq!(
        manager
            .invoke_action_with_status("dbus:9", "not-advertised")
            .await,
        NotificationDispatch::Unavailable(NotificationUnavailable::UnknownAction {
            notification_id: "dbus:9".to_string(),
            action_key: "not-advertised".to_string(),
        })
    );
    assert!(!manager.invoke_action("dbus:9", "not-advertised").await);
}

#[tokio::test]
async fn test_host_call_failure_is_reported_and_state_is_kept() {
    let manager = NotificationManager::with_dbus_client("/bin/false");
    manager.push_host_notification(host_notification(11)).await;

    match manager.close_with_status("dbus:11").await {
        NotificationDispatch::Unavailable(NotificationUnavailable::HostCallFailed {
            status,
            program,
            ..
        }) => {
            assert_eq!(program, "/bin/false");
            assert_eq!(status, Some(1));
        }
        other => panic!("expected host call failure, got {other:?}"),
    }

    // The notification was not actually closed on the host, so keep tracking it.
    assert_eq!(manager.list().await.len(), 1);
    assert!(!manager.close("dbus:11").await);
}

#[tokio::test]
async fn test_missing_dbus_client_is_reported_as_unavailable() {
    let manager = NotificationManager::with_dbus_client("kairo-no-such-dbus-client");
    manager.push_host_notification(host_notification(12)).await;

    match manager.close_with_status("dbus:12").await {
        NotificationDispatch::Unavailable(NotificationUnavailable::DbusClientUnavailable {
            program,
            ..
        }) => assert_eq!(program, "kairo-no-such-dbus-client"),
        other => panic!("expected unavailable client, got {other:?}"),
    }
    assert!(!manager.close("dbus:12").await);
}

#[tokio::test]
async fn test_dbus_argv_matches_gdbus_notification_contract() {
    assert_eq!(
        close_notification_argv(42),
        vec![
            "call",
            "--session",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.CloseNotification",
            "42",
        ]
    );
}

#[test]
fn test_parse_dbus_notification_id() {
    assert_eq!(parse_dbus_notification_id("42"), Some(42));
    assert_eq!(parse_dbus_notification_id(" dbus:42 "), Some(42));
    assert_eq!(parse_dbus_notification_id("notify/42"), Some(42));
    assert_eq!(parse_dbus_notification_id("0x2a"), Some(42));
    assert_eq!(parse_dbus_notification_id(""), None);
    assert_eq!(parse_dbus_notification_id("   "), None);
    assert_eq!(parse_dbus_notification_id("dbus:"), None);
    assert_eq!(parse_dbus_notification_id("dbus-pending:12"), None);
    assert_eq!(parse_dbus_notification_id("not-a-number"), None);
    assert_eq!(parse_dbus_notification_id("dbus:4294967296"), None);
}

#[tokio::test]
async fn test_host_notification_infers_dbus_id_from_prefixed_id() {
    let manager = NotificationManager::new();
    let observed = ObservedNotification {
        notification: notification("dbus:77"),
        dbus_id: None,
        replaces_id: 0,
    };
    manager.push_host_notification(observed).await;

    let target = manager.target("dbus:77").await.expect("target");
    assert_eq!(target.dbus_id, Some(77));
    assert_eq!(target.source, NotificationSource::HostMonitor);
}

// ---------------------------------------------------------------------------
// dbus-monitor parsing
// ---------------------------------------------------------------------------

const DBUS_NOTIFY_CAPTURE: &str = r#"method call time=1712345678.123456 sender=:1.42 -> destination=:1.7 serial=12 path=/org/freedesktop/Notifications; interface=org.freedesktop.Notifications; member=Notify
   string "Spotify"
   uint32 0
   string "spotify"
   string "Song Playing"
   string "Artist - Title"
   array [
      string "default"
      string "Open"
      string "dismiss"
      string "Dismiss"
   ]
   array [
      dict entry(
         string "urgency"
         variant             byte 2
      )
      dict entry(
         string "category"
         variant             string "media"
      )
   ]
   int32 -1
method return time=1712345678.123999 sender=:1.7 -> destination=:1.42 serial=5 reply_serial=12
   uint32 42
"#;

#[test]
fn test_dbus_monitor_parses_notify_and_pairs_reply_id() {
    let mut monitor = DbusNotificationMonitor::new();
    let observed = monitor.feed_text(DBUS_NOTIFY_CAPTURE);
    assert_eq!(observed.len(), 1, "expected one paired notification");

    let observed = &observed[0];
    assert_eq!(observed.dbus_id, Some(42));
    assert_eq!(observed.replaces_id, 0);
    let notif = &observed.notification;
    assert_eq!(notif.id, "dbus:42");
    assert_eq!(notif.app_name, "Spotify");
    assert_eq!(notif.icon, "spotify");
    assert_eq!(notif.title, "Song Playing");
    assert_eq!(notif.body, "Artist - Title");
    assert_eq!(notif.urgency, NotificationUrgency::Critical as i32);
    assert_eq!(notif.category, "host");
    assert_eq!(notif.actions.len(), 2);
    assert_eq!(notif.actions[0].key, "default");
    assert_eq!(notif.actions[0].label, "Open");
    assert_eq!(notif.actions[1].key, "dismiss");
    assert_eq!(notif.actions[1].label, "Dismiss");
    assert!(notif.timestamp > 0);
}

#[test]
fn test_dbus_monitor_return_without_notify_is_ignored() {
    let mut monitor = DbusNotificationMonitor::new();
    let observed = monitor.feed_text(
        "method return time=1712345678.1 sender=:1.7 -> destination=:1.42 serial=5 reply_serial=99\n   uint32 1\n",
    );
    assert!(observed.is_empty());
}

#[test]
fn test_dbus_monitor_ignores_other_interfaces() {
    let mut monitor = DbusNotificationMonitor::new();
    let capture = r#"method call time=1712345678.1 sender=:1.1 -> destination=:1.2 serial=3 path=/org/example; interface=org.example.Other; member=Notify
   string "unrelated"
method return time=1712345678.2 sender=:1.2 -> destination=:1.1 serial=4 reply_serial=3
   uint32 5
"#;
    assert!(monitor.feed_text(capture).is_empty());
}

#[test]
fn test_dbus_monitor_normal_urgency_and_replaces_id() {
    let mut monitor = DbusNotificationMonitor::new();
    let capture = r#"method call time=1.1 sender=:1.1 -> destination=:1.2 serial=8 path=/org/freedesktop/Notifications; interface=org.freedesktop.Notifications; member=Notify
   string "App"
   uint32 41
   string ""
   string "Summary"
   string ""
   array [
   ]
   array [
   ]
   int32 -1
method return time=1.2 sender=:1.2 -> destination=:1.1 serial=9 reply_serial=8
   uint32 43
"#;
    let observed = monitor.feed_text(capture);
    assert_eq!(observed.len(), 1);
    let observed = &observed[0];
    assert_eq!(observed.replaces_id, 41);
    assert_eq!(observed.dbus_id, Some(43));
    assert_eq!(
        observed.notification.urgency,
        NotificationUrgency::Normal as i32
    );
    assert!(observed.notification.actions.is_empty());
}

// ---------------------------------------------------------------------------
// Media: audio capability detection
// ---------------------------------------------------------------------------

#[cfg(unix)]
fn write_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    std::fs::write(path, "#!/bin/sh\nexit 0\n").expect("write script");
    let mut permissions = std::fs::metadata(path).expect("metadata").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("chmod");
}

#[test]
fn test_capability_detection_is_honest_without_recorders() {
    let dir = tempfile::tempdir().expect("tempdir");
    let capability = detect_audio_capture_with_path(Some(dir.path().as_os_str()));

    assert!(!capability.available());
    assert!(capability.backend.is_none());
    assert!(capability.program.is_none());
    assert!(!capability.socket_present);
    let reason = capability.unavailable_message();
    assert!(reason.contains("pw-record"), "message: {reason}");
    assert!(reason.contains("parec"), "message: {reason}");
    assert!(reason.contains("unavailable"), "message: {reason}");
}

#[cfg(unix)]
#[test]
fn test_capability_detection_prefers_pipewire() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_executable(&dir.path().join("pw-record"));
    write_executable(&dir.path().join("parec"));

    let capability = detect_audio_capture_with_path(Some(dir.path().as_os_str()));
    assert!(capability.available());
    assert_eq!(capability.backend, Some(AudioCaptureBackend::PipeWire));
    assert_eq!(
        capability.program.as_deref(),
        Some(dir.path().join("pw-record").as_path())
    );
    assert!(capability.reason.is_none());
    assert_eq!(AudioCaptureBackend::PipeWire.program_name(), "pw-record");
    assert_eq!(AudioCaptureBackend::PipeWire.label(), "PipeWire");
}

#[cfg(unix)]
#[test]
fn test_capability_detection_falls_back_to_pulseaudio() {
    let dir = tempfile::tempdir().expect("tempdir");
    write_executable(&dir.path().join("parec"));

    let capability = detect_audio_capture_with_path(Some(dir.path().as_os_str()));
    assert!(capability.available());
    assert_eq!(capability.backend, Some(AudioCaptureBackend::PulseAudio));
    assert_eq!(AudioCaptureBackend::PulseAudio.program_name(), "parec");
    assert_eq!(AudioCaptureBackend::PulseAudio.label(), "PulseAudio");
}

#[cfg(unix)]
#[test]
fn test_capability_detection_ignores_non_executables() {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("pw-record"), b"not executable").expect("write");

    let capability = detect_audio_capture_with_path(Some(dir.path().as_os_str()));
    assert!(!capability.available());
    assert!(capability.backend.is_none());
}

// ---------------------------------------------------------------------------
// Media: bounded ring buffer + PCM framing
// ---------------------------------------------------------------------------

#[test]
fn test_audio_ring_buffer_is_bounded_and_counts_drops() {
    let mut buffer = AudioFrameRingBuffer::new(3).expect("buffer");
    assert_eq!(buffer.capacity(), 3);
    assert!(buffer.is_empty());

    for index in 0..5i16 {
        buffer.push_samples(vec![index, index], 48_000, 2);
    }

    assert_eq!(buffer.len(), 3);
    assert_eq!(buffer.dropped_frames(), 2);
    let frames = buffer.drain();
    assert_eq!(frames.len(), 3);
    assert_eq!(
        frames
            .iter()
            .map(|frame| frame.sequence)
            .collect::<Vec<_>>(),
        vec![2, 3, 4]
    );
    assert_eq!(frames[0].samples, vec![2, 2]);
    assert_eq!(frames[0].sample_rate_hz, 48_000);
    assert_eq!(frames[0].channels, 2);
    assert_eq!(frames[0].byte_len(), 4);
    assert_eq!(frames[0].duration_us(), 20);
    assert!(buffer.is_empty());
}

#[test]
fn test_audio_ring_buffer_push_frame_reports_eviction() {
    let mut buffer = AudioFrameRingBuffer::new(1).expect("buffer");
    let frame = AudioFrame {
        sequence: 7,
        timestamp_us: 1,
        sample_rate_hz: 48_000,
        channels: 1,
        samples: vec![1, 2, 3],
    };
    assert!(buffer.push_frame(frame.clone()));

    let mut second = frame;
    second.sequence = 8;
    assert!(!buffer.push_frame(second));
    assert_eq!(buffer.len(), 1);
    assert_eq!(buffer.dropped_frames(), 1);
    assert_eq!(buffer.pop().expect("frame").sequence, 8);
    assert!(buffer.pop().is_none());
}

#[test]
fn test_audio_ring_buffer_rejects_zero_capacity() {
    let error = AudioFrameRingBuffer::new(0);
    assert!(matches!(error, Err(MediaError::InvalidAudioConfig(_))));
}

#[test]
fn test_pcm_framer_emits_only_complete_frames() {
    let mut buffer = AudioFrameRingBuffer::new(8).expect("buffer");
    let mut framer = PcmFramer::new(48_000, 2, 4).expect("framer");
    assert_eq!(framer.frame_bytes(), 8);

    // 10 bytes = 1 complete frame + 2 bytes left over.
    let bytes: Vec<u8> = (0..10u8).collect();
    assert_eq!(framer.push_bytes(&mut buffer, &bytes), 1);
    assert_eq!(framer.pending_bytes(), 2);
    assert_eq!(buffer.len(), 1);
    assert_eq!(framer.frames_emitted(), 1);

    let frames = buffer.drain();
    assert_eq!(frames[0].samples, vec![0x0100, 0x0302, 0x0504, 0x0706]);

    // Completing the partial frame emits exactly one more.
    assert_eq!(
        framer.push_bytes(&mut buffer, &[0x08, 0x09, 0x0a, 0x0b, 0x0c, 0x0d]),
        1
    );
    assert_eq!(framer.pending_bytes(), 0);
    assert_eq!(buffer.len(), 1);
    assert_eq!(
        buffer.drain()[0].samples,
        vec![0x0908, 0x0908, 0x0b0a, 0x0d0c]
    );
}

#[test]
fn test_pcm_framer_rejects_zero_configuration() {
    assert!(matches!(
        PcmFramer::new(0, 2, 4),
        Err(MediaError::InvalidAudioConfig(_))
    ));
    assert!(matches!(
        PcmFramer::new(48_000, 0, 4),
        Err(MediaError::InvalidAudioConfig(_))
    ));
    assert!(matches!(
        PcmFramer::new(48_000, 2, 0),
        Err(MediaError::InvalidAudioConfig(_))
    ));
}

#[test]
fn test_audio_capture_config_validation_and_arguments() {
    let config = AudioCaptureConfig::default();
    assert!(config.validate().is_ok());
    assert_eq!(config.frame_bytes(), 1_920);

    let mut invalid = config;
    invalid.sample_rate_hz = 1_000;
    assert!(matches!(
        invalid.validate(),
        Err(MediaError::InvalidAudioConfig(_))
    ));
    invalid = config;
    invalid.channels = 0;
    assert!(invalid.validate().is_err());
    invalid = config;
    invalid.frame_samples = 0;
    assert!(invalid.validate().is_err());
    invalid = config;
    invalid.buffer_frames = 0;
    assert!(invalid.validate().is_err());

    let pipewire = config.capture_args(AudioCaptureBackend::PipeWire);
    assert_eq!(pipewire[0], "--rate");
    assert_eq!(pipewire[1], "48000");
    assert_eq!(pipewire[2], "--channels");
    assert_eq!(pipewire[3], "2");
    assert_eq!(pipewire[4], "--format");
    assert_eq!(pipewire[5], "s16");
    assert_eq!(pipewire[6], "-");

    let pulse = config.capture_args(AudioCaptureBackend::PulseAudio);
    assert!(pulse.contains(&"--format=s16le".to_string()));
    assert!(pulse.contains(&"--rate=48000".to_string()));
    assert!(pulse.contains(&"--channels=2".to_string()));
    assert!(pulse.contains(&"--raw".to_string()));
}

#[tokio::test]
async fn test_start_capture_without_backend_is_an_explicit_error() {
    let manager = MediaManager::new();
    let unavailable = AudioCaptureCapability {
        backend: None,
        program: None,
        socket_present: false,
        reason: Some("host audio capture unavailable: neither recorder exists".to_string()),
        warning: None,
    };

    let error = manager
        .start_audio_capture_with(unavailable, AudioCaptureConfig::default())
        .await;
    match error {
        Err(MediaError::AudioCaptureUnavailable(message)) => {
            assert!(
                message.contains("neither recorder exists"),
                "message: {message}"
            );
        }
        Err(other) => panic!("unexpected error: {other}"),
        Ok(_) => panic!("capture must not start without a recorder"),
    }
}

#[tokio::test]
async fn test_start_capture_validates_config_first() {
    let manager = MediaManager::new();
    let unavailable = AudioCaptureCapability {
        backend: None,
        program: None,
        socket_present: false,
        reason: None,
        warning: None,
    };
    let config = AudioCaptureConfig {
        buffer_frames: 0,
        ..AudioCaptureConfig::default()
    };

    assert!(matches!(
        manager.start_audio_capture_with(unavailable, config).await,
        Err(MediaError::InvalidAudioConfig(_))
    ));
}

#[cfg(unix)]
#[tokio::test]
async fn test_capture_helper_streams_into_bounded_buffer() {
    let dir = tempfile::tempdir().expect("tempdir");
    let script = dir.path().join("fake-record");
    // Ignore recorder flags, then emit 64 zero PCM bytes and exit.
    std::fs::write(
        &script,
        "#!/bin/sh\ndd if=/dev/zero bs=64 count=1 2>/dev/null\n",
    )
    .expect("write script");
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(&script).expect("metadata").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&script, permissions).expect("chmod");
    }

    let manager = MediaManager::new();
    let capability = AudioCaptureCapability {
        backend: Some(AudioCaptureBackend::PipeWire),
        program: Some(script.clone()),
        socket_present: false,
        reason: None,
        warning: None,
    };
    let config = AudioCaptureConfig {
        sample_rate_hz: 48_000,
        channels: 1,
        frame_samples: 8,
        buffer_frames: 2,
    };

    let handle = manager
        .start_audio_capture_with(capability, config)
        .await
        .expect("capture starts");
    assert_eq!(handle.backend(), AudioCaptureBackend::PipeWire);
    assert_eq!(handle.program(), script.as_path());

    // 64 bytes = 4 frames of 16 bytes; at most 2 stay buffered.
    let buffer = handle.buffer();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        if buffer.lock().await.dropped_frames() >= 2 {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "capture did not fill the bounded buffer"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }

    let stop = handle.stop().await;
    assert_eq!(stop.buffered_frames, 2);
    assert!(stop.dropped_frames >= 2, "stop: {stop:?}");
}

// ---------------------------------------------------------------------------
// Media: existing player API stays intact + honest availability
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_media_manager_graceful_empty_discovery() {
    let manager = MediaManager::new();
    let resp = manager.get_players().await;
    if resp.players.is_empty() {
        assert_eq!(resp.active_player_id, "");
    }
    // The capability check must never claim a recorder that is not installed.
    let capability = manager.audio_capture_capability();
    if !capability.available() {
        assert!(capability.reason.is_some());
    }
}

#[tokio::test]
async fn test_media_manager_safe_control() {
    let manager = MediaManager::new();
    let req = MediaControlRequest {
        player_id: "nonexistent-player".to_string(),
        action: MediaControlAction::PlayPause as i32,
        seek_offset_us: 0,
        volume: 0.8,
    };
    let res = manager.control(req).await;
    assert!(res.is_ok());
}

// ---------------------------------------------------------------------------
// GPU: honest unsupported streaming + real inventory parsing
// ---------------------------------------------------------------------------

#[tokio::test]
async fn test_gpu_stream_operations_are_honestly_unsupported() {
    let manager = GpuManager::new();
    assert!(!manager.streaming_supported());

    let request = StartGpuStreamRequest {
        gpu_id: "nvidia-0".to_string(),
        width: 1920,
        height: 1080,
        target_fps: 60,
        codec: "h264_nvenc".to_string(),
        bitrate_kbps: 8_000,
    };

    match manager.start_stream(request).await {
        Err(GpuError::Unsupported(message)) => {
            assert!(message.contains("not implemented"), "message: {message}");
            assert!(message.contains("synthetic"), "message: {message}");
        }
        other => panic!("expected unsupported error, got {other:?}"),
    }

    assert!(!manager.stop_stream("any-stream").await);
    assert!(manager.get_stream_stats("any-stream").await.is_none());
    match manager.stream_stats("any-stream").await {
        Err(GpuError::Unsupported(message)) => {
            assert!(message.contains("any-stream"), "message: {message}");
        }
        other => panic!("expected unsupported stats, got {other:?}"),
    }
}

#[tokio::test]
async fn test_gpu_inventory_is_real_or_explicitly_absent() {
    let manager = GpuManager::new();
    let info = manager.get_gpu_info().await;

    if !info.gpu_available {
        assert!(info.devices.is_empty());
        assert_eq!(info.default_encoder, "software_h264");
    } else {
        assert!(!info.devices.is_empty());
        assert!(!info.default_encoder.is_empty());
        let mut ids = std::collections::BTreeSet::new();
        for device in &info.devices {
            assert!(!device.gpu_id.is_empty());
            assert!(!device.name.is_empty());
            assert!(!device.vendor.is_empty());
            assert!(ids.insert(device.gpu_id.clone()), "duplicate gpu id");
            for encoder in &device.supported_encoders {
                assert!(
                    [
                        "nvenc_h264",
                        "nvenc_hevc",
                        "nvenc_av1",
                        "vaapi_h264",
                        "vaapi_hevc",
                        "vaapi_av1",
                        "vaapi_vp9"
                    ]
                    .contains(&encoder.as_str()),
                    "unexpected encoder {encoder}"
                );
            }
        }
    }
}

#[test]
fn test_parse_nvidia_smi_output_is_accurate() {
    let fixture = "\
NVIDIA GeForce RTX 4090, 550.54.14, 24564, 1024, 45, 12
NVIDIA RTX A2000, 550.54.14, 6144, [N/A], [N/A], 250

malformed line
";
    let devices = GpuManager::parse_nvidia_smi_output(fixture);
    assert_eq!(devices.len(), 2);

    let first = &devices[0];
    assert_eq!(first.gpu_id, "nvidia-0");
    assert_eq!(first.name, "NVIDIA GeForce RTX 4090");
    assert_eq!(first.vendor, "NVIDIA");
    assert_eq!(first.driver_version, "550.54.14");
    assert_eq!(first.memory_total_bytes, 24_564 * 1024 * 1024);
    assert_eq!(first.memory_used_bytes, 1024 * 1024 * 1024);
    assert_eq!(first.temperature_celsius, 45);
    assert_eq!(first.utilization_percent, 12);

    let second = &devices[1];
    assert_eq!(second.gpu_id, "nvidia-1");
    assert_eq!(second.memory_used_bytes, 0);
    assert_eq!(second.temperature_celsius, 0);
    assert_eq!(second.utilization_percent, 100);
}

#[test]
fn test_parse_nvidia_smi_output_skips_short_lines() {
    let devices = GpuManager::parse_nvidia_smi_output("GPU, 550.54\n\n");
    assert!(devices.is_empty());
}

#[test]
fn test_parse_vainfo_encoders_requires_encode_entrypoint() {
    let fixture = "\
error: can't connect to X server!
libva info: VA-API version 1.20.0
VAProfileH264High               : VAEntrypointVLD, VAEntrypointEncSlice
VAProfileH264Main               : VAEntrypointEncSlice
VAProfileHEVCMain               : VAEntrypointVLD
VAProfileHEVCMain10             : VAEntrypointEncSlice
VAProfileAV1Profile0            : VAEntrypointEncSlice
VAProfileVP8Version0_3          : VAEntrypointVLD
";
    assert_eq!(
        GpuManager::parse_vainfo_encoders(fixture),
        vec![
            "vaapi_h264".to_string(),
            "vaapi_hevc".to_string(),
            "vaapi_av1".to_string(),
        ]
    );
    assert!(GpuManager::parse_vainfo_encoders("VAProfileH264High : VAEntrypointVLD").is_empty());
}
