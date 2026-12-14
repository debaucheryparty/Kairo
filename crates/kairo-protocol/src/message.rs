use bytes::{Buf, BufMut, Bytes, BytesMut};

use crate::ProtocolError;

pub const MAGIC: [u8; 2] = [0x4B, 0x52];
pub const PROTOCOL_VERSION: u16 = 1;
pub const HEADER_SIZE: usize = 20;
pub const MAX_PAYLOAD_SIZE: usize = 16 * 1024 * 1024;
pub const MAX_MESSAGE_LEN: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum MessageKind {
    HandshakeInit = 1,
    HandshakeAck = 2,
    Request = 3,
    Response = 4,
    Event = 5,
    Error = 6,
}

impl MessageKind {
    #[must_use]
    pub fn from_u16(v: u16) -> Option<Self> {
        match v {
            1 => Some(Self::HandshakeInit),
            2 => Some(Self::HandshakeAck),
            3 => Some(Self::Request),
            4 => Some(Self::Response),
            5 => Some(Self::Event),
            6 => Some(Self::Error),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_u16(self) -> u16 {
        self as u16
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u16)]
pub enum Opcode {
    None = 0,
    FsListDirectory = 10,
    FsReadFile = 11,
    FsWriteFile = 12,
    FsWatch = 13,
    FsDelete = 14,
    TerminalCreatePty = 20,
    TerminalInput = 21,
    TerminalOutput = 22,
    TerminalResize = 23,
    TerminalClose = 24,
    TerminalAttach = 25,
    TerminalList = 26,
    ProcessList = 30,
    ProcessSpawn = 31,
    ProcessKill = 32,
    MetricsGet = 40,
    DockerListContainers = 50,
    DockerManageContainer = 51,
    DockerContainerLogs = 52,
    SystemListServices = 60,
    SystemManageService = 61,
    PackageList = 62,
    PackageInstall = 63,
    PackageRemove = 64,
    AppList = 70,
    AppLaunch = 71,
    SurfaceInput = 72,
    SurfaceClose = 73,
    SurfaceFrame = 74,
    SurfaceConfigure = 75,
    SurfaceFocus = 76,
    SurfaceLifecycle = 77,
    SurfaceList = 78,
    SurfaceRequestKeyframe = 79,
    GpuGetInfo = 80,
    GpuStartStream = 81,
    GpuStopStream = 82,
    GpuStreamStats = 83,
    // One-off window still for switcher cards; see engineering/SURFACE_PREVIEWS.md.
    SurfaceSnapshot = 84,
    // Reconcile the active OS image's declared host apps; see APP_PROVISIONING.md.
    EnsureApps = 85,
    TunnelRegister = 90,
    TunnelFrame = 91,
    TunnelHeartbeat = 92,
    MediaGetPlayers = 100,
    MediaControl = 101,
    MediaStateEvent = 102,
    NotificationList = 110,
    NotificationEvent = 111,
    NotificationClose = 112,
    NotificationAction = 113,
    AiGenerate = 120,
    CoreStatus = 130,
    CoreConfigApply = 131,
    CoreConfigDrift = 132,
    CoreManagedPackages = 133,
    CoreManagedServices = 134,
    CoreManagedServiceAction = 135,
    CoreAuditList = 136,
    AuthIssueToken = 140,
    AuthRevokeToken = 141,
    GetOsImage = 150,
    CheckOsImageUpdate = 151,
    ApplyOsImageUpdate = 152,
    OsImageChanged = 153,
}

impl Opcode {
    #[must_use]
    pub fn from_u16(v: u16) -> Option<Self> {
        match v {
            0 => Some(Self::None),
            10 => Some(Self::FsListDirectory),
            11 => Some(Self::FsReadFile),
            12 => Some(Self::FsWriteFile),
            13 => Some(Self::FsWatch),
            14 => Some(Self::FsDelete),
            20 => Some(Self::TerminalCreatePty),
            21 => Some(Self::TerminalInput),
            22 => Some(Self::TerminalOutput),
            23 => Some(Self::TerminalResize),
            24 => Some(Self::TerminalClose),
            25 => Some(Self::TerminalAttach),
            26 => Some(Self::TerminalList),
            30 => Some(Self::ProcessList),
            31 => Some(Self::ProcessSpawn),
            32 => Some(Self::ProcessKill),
            40 => Some(Self::MetricsGet),
            50 => Some(Self::DockerListContainers),
            51 => Some(Self::DockerManageContainer),
            52 => Some(Self::DockerContainerLogs),
            60 => Some(Self::SystemListServices),
            61 => Some(Self::SystemManageService),
            62 => Some(Self::PackageList),
            63 => Some(Self::PackageInstall),
            64 => Some(Self::PackageRemove),
            70 => Some(Self::AppList),
            71 => Some(Self::AppLaunch),
            72 => Some(Self::SurfaceInput),
            73 => Some(Self::SurfaceClose),
            74 => Some(Self::SurfaceFrame),
            75 => Some(Self::SurfaceConfigure),
            76 => Some(Self::SurfaceFocus),
            77 => Some(Self::SurfaceLifecycle),
            78 => Some(Self::SurfaceList),
            79 => Some(Self::SurfaceRequestKeyframe),
            80 => Some(Self::GpuGetInfo),
            81 => Some(Self::GpuStartStream),
            82 => Some(Self::GpuStopStream),
            83 => Some(Self::GpuStreamStats),
            84 => Some(Self::SurfaceSnapshot),
            85 => Some(Self::EnsureApps),
            90 => Some(Self::TunnelRegister),
            91 => Some(Self::TunnelFrame),
            92 => Some(Self::TunnelHeartbeat),
            100 => Some(Self::MediaGetPlayers),
            101 => Some(Self::MediaControl),
            102 => Some(Self::MediaStateEvent),
            110 => Some(Self::NotificationList),
            111 => Some(Self::NotificationEvent),
            112 => Some(Self::NotificationClose),
            113 => Some(Self::NotificationAction),
            120 => Some(Self::AiGenerate),
            130 => Some(Self::CoreStatus),
            131 => Some(Self::CoreConfigApply),
            132 => Some(Self::CoreConfigDrift),
            133 => Some(Self::CoreManagedPackages),
            134 => Some(Self::CoreManagedServices),
            135 => Some(Self::CoreManagedServiceAction),
            136 => Some(Self::CoreAuditList),
            140 => Some(Self::AuthIssueToken),
            141 => Some(Self::AuthRevokeToken),
            150 => Some(Self::GetOsImage),
            151 => Some(Self::CheckOsImageUpdate),
            152 => Some(Self::ApplyOsImageUpdate),
            153 => Some(Self::OsImageChanged),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_u16(self) -> u16 {
        self as u16
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KairoMessage {
    pub version: u16,
    pub kind: MessageKind,
    pub flags: u16,
    pub request_id: u64,
    pub payload: Bytes,
}

impl KairoMessage {
    #[must_use]
    pub fn new(kind: MessageKind, request_id: u64, payload: Bytes) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            kind,
            flags: 0,
            request_id,
            payload,
        }
    }

    #[must_use]
    pub fn with_opcode(kind: MessageKind, opcode: Opcode, request_id: u64, payload: Bytes) -> Self {
        Self {
            version: PROTOCOL_VERSION,
            kind,
            flags: opcode.as_u16(),
            request_id,
            payload,
        }
    }

    #[must_use]
    pub fn opcode(&self) -> Opcode {
        Opcode::from_u16(self.flags).unwrap_or(Opcode::None)
    }

    pub fn encode(&self) -> Result<Bytes, ProtocolError> {
        let payload_len = self.payload.len();
        if payload_len > MAX_PAYLOAD_SIZE {
            return Err(ProtocolError::PayloadTooLarge {
                size: payload_len,
                limit: MAX_PAYLOAD_SIZE,
            });
        }

        let mut buf = BytesMut::with_capacity(HEADER_SIZE + payload_len);
        buf.put_slice(&MAGIC);
        buf.put_u16(self.version);
        buf.put_u16(self.kind.as_u16());
        buf.put_u16(self.flags);
        buf.put_u64(self.request_id);
        buf.put_u32(payload_len as u32);
        buf.put_slice(&self.payload);

        Ok(buf.freeze())
    }

    pub fn decode(mut data: Bytes) -> Result<Self, ProtocolError> {
        if data.len() > MAX_MESSAGE_LEN {
            return Err(ProtocolError::FrameTooLarge {
                len: data.len(),
                limit: MAX_MESSAGE_LEN,
            });
        }

        if data.len() < HEADER_SIZE {
            return Err(ProtocolError::FrameTooShort {
                expected: HEADER_SIZE,
                actual: data.len(),
            });
        }

        let magic = [data.get_u8(), data.get_u8()];
        if magic != MAGIC {
            return Err(ProtocolError::InvalidMagic(magic));
        }

        let version = data.get_u16();
        if version != PROTOCOL_VERSION {
            return Err(ProtocolError::VersionMismatch {
                local: PROTOCOL_VERSION,
                remote: version,
            });
        }

        let kind_raw = data.get_u16();
        let kind =
            MessageKind::from_u16(kind_raw).ok_or(ProtocolError::UnknownMessageKind(kind_raw))?;

        let flags = data.get_u16();
        let request_id = data.get_u64();
        let payload_len = data.get_u32() as usize;

        if payload_len > MAX_PAYLOAD_SIZE {
            return Err(ProtocolError::PayloadTooLarge {
                size: payload_len,
                limit: MAX_PAYLOAD_SIZE,
            });
        }

        if data.len() != payload_len {
            return Err(ProtocolError::PayloadLengthMismatch {
                expected: payload_len,
                actual: data.len(),
            });
        }

        Ok(Self {
            version,
            kind,
            flags,
            request_id,
            payload: data,
        })
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn os_image_opcodes_roundtrip() {
        for (opcode, value) in [
            (Opcode::GetOsImage, 150),
            (Opcode::CheckOsImageUpdate, 151),
            (Opcode::ApplyOsImageUpdate, 152),
            (Opcode::OsImageChanged, 153),
        ] {
            assert_eq!(opcode.as_u16(), value);
            assert_eq!(Opcode::from_u16(value), Some(opcode));
        }
    }

    #[test]
    fn surface_opcodes_roundtrip() {
        // 84 sits in the gap between the GPU block (80..=83) and tunnels (90).
        // A silent collision here would route someone's frames to the snapshot
        // handler, so every surface opcode is pinned.
        for (opcode, value) in [
            (Opcode::SurfaceInput, 72),
            (Opcode::SurfaceClose, 73),
            (Opcode::SurfaceFrame, 74),
            (Opcode::SurfaceConfigure, 75),
            (Opcode::SurfaceFocus, 76),
            (Opcode::SurfaceLifecycle, 77),
            (Opcode::SurfaceList, 78),
            (Opcode::SurfaceRequestKeyframe, 79),
            (Opcode::SurfaceSnapshot, 84),
            (Opcode::EnsureApps, 85),
        ] {
            assert_eq!(opcode.as_u16(), value);
            assert_eq!(Opcode::from_u16(value), Some(opcode));
        }
    }

    #[test]
    fn test_encode_decode_roundtrip() {
        let payload = Bytes::from_static(b"hello kairo");
        let msg = KairoMessage::new(MessageKind::HandshakeInit, 42, payload.clone());

        let encoded = msg.encode().expect("encode should succeed");
        assert_eq!(encoded.len(), HEADER_SIZE + payload.len());

        let decoded = KairoMessage::decode(encoded).expect("decode should succeed");
        assert_eq!(decoded.version, PROTOCOL_VERSION);
        assert_eq!(decoded.kind, MessageKind::HandshakeInit);
        assert_eq!(decoded.flags, 0);
        assert_eq!(decoded.request_id, 42);
        assert_eq!(decoded.payload, payload);
    }

    #[test]
    fn test_invalid_magic() {
        let mut buf = BytesMut::with_capacity(HEADER_SIZE);
        buf.put_slice(b"XX");
        buf.put_u16(1);
        buf.put_u16(1);
        buf.put_u16(0);
        buf.put_u64(1);
        buf.put_u32(0);

        let err = KairoMessage::decode(buf.freeze()).unwrap_err();
        assert_eq!(err, ProtocolError::InvalidMagic(*b"XX"));
    }

    #[test]
    fn test_frame_too_short() {
        let err = KairoMessage::decode(Bytes::from_static(b"short")).unwrap_err();
        assert_eq!(
            err,
            ProtocolError::FrameTooShort {
                expected: HEADER_SIZE,
                actual: 5
            }
        );
    }

    #[test]
    fn test_version_mismatch() {
        let mut buf = BytesMut::with_capacity(HEADER_SIZE);
        buf.put_slice(&MAGIC);
        buf.put_u16(99);
        buf.put_u16(1);
        buf.put_u16(0);
        buf.put_u64(1);
        buf.put_u32(0);

        let err = KairoMessage::decode(buf.freeze()).unwrap_err();
        assert_eq!(
            err,
            ProtocolError::VersionMismatch {
                local: PROTOCOL_VERSION,
                remote: 99
            }
        );
    }

    #[test]
    fn test_unknown_kind() {
        let mut buf = BytesMut::with_capacity(HEADER_SIZE);
        buf.put_slice(&MAGIC);
        buf.put_u16(PROTOCOL_VERSION);
        buf.put_u16(999);
        buf.put_u16(0);
        buf.put_u64(1);
        buf.put_u32(0);

        let err = KairoMessage::decode(buf.freeze()).unwrap_err();
        assert_eq!(err, ProtocolError::UnknownMessageKind(999));
    }

    #[test]
    fn test_frame_too_large() {
        let frame = vec![0u8; MAX_MESSAGE_LEN + 1];

        let err = KairoMessage::decode(Bytes::from(frame)).unwrap_err();
        assert_eq!(
            err,
            ProtocolError::FrameTooLarge {
                len: MAX_MESSAGE_LEN + 1,
                limit: MAX_MESSAGE_LEN,
            }
        );
    }

    #[test]
    fn test_payload_length_over_cap() {
        let mut buf = BytesMut::with_capacity(HEADER_SIZE);
        buf.put_slice(&MAGIC);
        buf.put_u16(PROTOCOL_VERSION);
        buf.put_u16(1);
        buf.put_u16(0);
        buf.put_u64(1);
        buf.put_u32(u32::MAX);

        let err = KairoMessage::decode(buf.freeze()).unwrap_err();
        assert_eq!(
            err,
            ProtocolError::PayloadTooLarge {
                size: u32::MAX as usize,
                limit: MAX_PAYLOAD_SIZE,
            }
        );
    }
}
