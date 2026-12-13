#!/usr/bin/env sh
# Kairo agent installer.
#
# Writes /etc/kairo/agent.env (0600), installs the agent binary if missing, and
# installs a systemd *system* unit that runs the agent as an explicit,
# unprivileged user. The unit always carries a concrete `User=`/`Group=`: an
# unconfigured root service is never written.
#
# Service user selection (first match wins):
#   1. `--service-user NAME`
#   2. `KAIRO_SERVICE_USER` in the environment
#   3. the invoking user (`SUDO_USER`) when installing via sudo
#   4. a dedicated system user `kairo`
set -e

TOKEN=""
TUNNEL=""
BIND="127.0.0.1:9600"
TLS_CERT=""
TLS_KEY=""
ALLOW_INSECURE_WS="0"
SERVICE_USER="${KAIRO_SERVICE_USER:-}"

while [ $# -gt 0 ]; do
  case "$1" in
    --token)
      TOKEN="$2"
      shift 2
      ;;
    --tunnel)
      TUNNEL="$2"
      shift 2
      ;;
    --bind)
      BIND="$2"
      shift 2
      ;;
    --tls-cert)
      TLS_CERT="$2"
      shift 2
      ;;
    --tls-key)
      TLS_KEY="$2"
      shift 2
      ;;
    --allow-insecure-ws)
      ALLOW_INSECURE_WS="1"
      shift
      ;;
    --service-user)
      SERVICE_USER="${2:-}"
      if [ -z "$SERVICE_USER" ]; then
        echo "Error: --service-user requires a user name." >&2
        exit 1
      fi
      shift 2
      ;;
    *)
      shift
      ;;
  esac
done

if [ -z "$TOKEN" ]; then
  echo "Error: --token is required." >&2
  exit 1
fi

if [ -n "$TLS_CERT" ] && [ -z "$TLS_KEY" ] || [ -z "$TLS_CERT" ] && [ -n "$TLS_KEY" ]; then
  echo "Error: --tls-cert and --tls-key must be provided together." >&2
  exit 1
fi

is_loopback_bind() {
  case "$1" in
    127.0.0.1:*|localhost:*|"[::1]":*) return 0 ;;
    *) return 1 ;;
  esac
}

if ! is_loopback_bind "$BIND" && [ -z "$TLS_CERT" ] && [ "$ALLOW_INSECURE_WS" != "1" ]; then
  echo "Error: non-loopback --bind '$BIND' requires --tls-cert/--tls-key or --allow-insecure-ws." >&2
  exit 1
fi

if [ "$(id -u)" -ne 0 ]; then
  echo "Error: This script must be run as root (use sudo)." >&2
  exit 1
fi

# --- resolve the service user ------------------------------------------------
if [ -z "$SERVICE_USER" ]; then
  if [ -n "${SUDO_USER:-}" ] && [ "$SUDO_USER" != "root" ]; then
    SERVICE_USER="$SUDO_USER"
  else
    SERVICE_USER="kairo"
  fi
fi

if [ "$SERVICE_USER" = "root" ] || [ "$SERVICE_USER" = "0" ]; then
  echo "Error: refusing to install kairo-agent as root; pass --service-user NAME." >&2
  exit 1
fi

# Create the dedicated service user once; re-running the installer is a no-op.
if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
  if command -v useradd >/dev/null 2>&1; then
    useradd --system --create-home --home-dir /var/lib/kairo \
      --shell /usr/sbin/nologin "$SERVICE_USER" 2>/dev/null \
      || useradd --system -d /var/lib/kairo -s /usr/sbin/nologin "$SERVICE_USER"
  else
    echo "Error: service user '$SERVICE_USER' does not exist and useradd is unavailable." >&2
    exit 1
  fi
fi

SERVICE_GROUP="$(id -gn "$SERVICE_USER")"
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64)
    TARGET="x86_64-unknown-linux-gnu"
    ;;
  aarch64|arm64)
    TARGET="aarch64-unknown-linux-gnu"
    ;;
  *)
    echo "Error: Unsupported architecture $ARCH" >&2
    exit 1
    ;;
esac

# --- configuration -----------------------------------------------------------
mkdir -p /etc/kairo
chown "root:$SERVICE_GROUP" /etc/kairo
chmod 750 /etc/kairo

CONFIG_FILE="/etc/kairo/agent.env"
touch "$CONFIG_FILE"
chown "$SERVICE_USER:$SERVICE_GROUP" "$CONFIG_FILE"
chmod 600 "$CONFIG_FILE"

cat <<EOF > "$CONFIG_FILE"
KAIRO_AUTH_TOKEN="$TOKEN"
KAIRO_BIND="$BIND"
EOF

if [ -n "$TUNNEL" ]; then
  echo "KAIRO_TUNNEL_RELAY=\"$TUNNEL\"" >> "$CONFIG_FILE"
fi
if [ -n "$TLS_CERT" ] && [ -n "$TLS_KEY" ]; then
  echo "KAIRO_TLS_CERT=\"$TLS_CERT\"" >> "$CONFIG_FILE"
  echo "KAIRO_TLS_KEY=\"$TLS_KEY\"" >> "$CONFIG_FILE"
fi
if [ "$ALLOW_INSECURE_WS" = "1" ]; then
  echo "KAIRO_ALLOW_INSECURE_WS=\"1\"" >> "$CONFIG_FILE"
fi

# The agent keeps its token and managed userspace under its data dir. Chown
# recursively so an install that previously ran as root is repaired in place.
mkdir -p /var/lib/kairo
chown -R "$SERVICE_USER:$SERVICE_GROUP" /var/lib/kairo
chmod 700 /var/lib/kairo

if ! command -v kairo-agent >/dev/null 2>&1; then
  RELEASE_URL="https://github.com/debaucheryparty/Kairo/releases/latest/download/kairo-agent-$TARGET.tar.gz"
  TMP_DIR="$(mktemp -d)"
  if command -v curl >/dev/null 2>&1; then
    curl -fsSL "$RELEASE_URL" -o "$TMP_DIR/kairo-agent.tar.gz" || true
  elif command -v wget >/dev/null 2>&1; then
    wget -qO "$TMP_DIR/kairo-agent.tar.gz" "$RELEASE_URL" || true
  fi

  if [ -f "$TMP_DIR/kairo-agent.tar.gz" ]; then
    tar -xzf "$TMP_DIR/kairo-agent.tar.gz" -C "$TMP_DIR"
    install -m 755 "$TMP_DIR/kairo-agent" /usr/local/bin/kairo-agent
  fi
  rm -rf "$TMP_DIR"
fi

# --- systemd unit ------------------------------------------------------------
# `User=`/`Group=` are always written explicitly: systemd cannot expand
# variables there, and a unit without them would silently run as root.
if command -v systemctl >/dev/null 2>&1; then
  cat <<EOF > /etc/systemd/system/kairo-agent.service
[Unit]
Description=Kairo Agent Service
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=$SERVICE_USER
Group=$SERVICE_GROUP
EnvironmentFile=-/etc/kairo/agent.env
EOF
  cat <<'EOF' >> /etc/systemd/system/kairo-agent.service
ExecStart=/bin/sh -c 'set -- --bind "$$KAIRO_BIND" --auth-token "$$KAIRO_AUTH_TOKEN"; if [ -n "$${KAIRO_TUNNEL_RELAY:-}" ]; then set -- "$$@" --tunnel-url "$$KAIRO_TUNNEL_RELAY"; fi; if [ -n "$${KAIRO_TLS_CERT:-}" ] && [ -n "$${KAIRO_TLS_KEY:-}" ]; then set -- "$$@" --tls-cert "$$KAIRO_TLS_CERT" --tls-key "$$KAIRO_TLS_KEY"; fi; if [ "$${KAIRO_ALLOW_INSECURE_WS:-0}" = "1" ]; then set -- "$$@" --allow-insecure-ws; fi; exec /usr/local/bin/kairo-agent "$$@"'
WorkingDirectory=/var/lib/kairo
Restart=always
RestartSec=5

[Install]
WantedBy=multi-user.target
EOF

  systemctl daemon-reload
  systemctl enable kairo-agent
  systemctl restart kairo-agent
  echo "Kairo Agent paired and service started as user '$SERVICE_USER' ($SERVICE_GROUP)."
else
  echo "Kairo Agent paired. Configuration saved to $CONFIG_FILE."
  echo "No systemd detected: run kairo-agent as '$SERVICE_USER' yourself."
fi
