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
DESKTOP="1"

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
    --no-desktop)
      DESKTOP="0"
      shift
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
    if ! useradd --system --create-home --home-dir /var/lib/kairo \
      --shell /usr/sbin/nologin "$SERVICE_USER" 2>/dev/null \
      && ! useradd --system -d /var/lib/kairo -s /usr/sbin/nologin "$SERVICE_USER"; then
      echo "Error: useradd failed to create service user '$SERVICE_USER'; aborting before any chown." >&2
      exit 1
    fi
  else
    echo "Error: service user '$SERVICE_USER' does not exist and useradd is unavailable." >&2
    exit 1
  fi
fi

# Never chown to a user that does not exist: verify ownership target up front.
if ! id -u "$SERVICE_USER" >/dev/null 2>&1; then
  echo "Error: service user '$SERVICE_USER' does not exist; refusing to chown." >&2
  echo "       Create it (useradd --system '$SERVICE_USER') or pass --service-user NAME." >&2
  exit 1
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

# --- desktop stack -----------------------------------------------------------
# The remote OS is an X session: Xvfb for the virtual screen, a window manager
# so windows are placed and focused, a terminal and X utilities as the first
# real applications. Without these the agent has no surface to render.
DESKTOP_PKGS="xvfb openbox xterm x11-utils x11-xserver-utils dbus-x11 fonts-dejavu-core"

install_desktop_stack() {
  if command -v apt-get >/dev/null 2>&1; then
    export DEBIAN_FRONTEND=noninteractive
    apt-get update -qq >/dev/null 2>&1 || true
    # shellcheck disable=SC2086
    apt-get install -y --no-install-recommends $DESKTOP_PKGS >/dev/null 2>&1 \
      || apt-get install -y $DESKTOP_PKGS >/dev/null 2>&1 || true
  elif command -v dnf >/dev/null 2>&1; then
    dnf install -y xorg-x11-server-Xvfb openbox xterm xdpyinfo dbus-daemon \
      dejavu-sans-fonts >/dev/null 2>&1 || true
  elif command -v apk >/dev/null 2>&1; then
    apk add --no-cache xvfb openbox xterm xdpyinfo dbus font-dejavu >/dev/null 2>&1 || true
  else
    echo "Warning: no known package manager; install manually: $DESKTOP_PKGS" >&2
    return 1
  fi

  MISSING=""
  for bin in Xvfb openbox xterm xrdb; do
    command -v "$bin" >/dev/null 2>&1 || MISSING="$MISSING $bin"
  done
  if [ -n "$MISSING" ]; then
    echo "Warning: desktop tools still missing:$MISSING" >&2
    echo "         The agent will start but cannot present windows until installed." >&2
    return 1
  fi
  return 0
}

if [ "$DESKTOP" = "1" ]; then
  if install_desktop_stack; then
    echo "Desktop stack ready: Xvfb + openbox + xterm."
  fi
fi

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

if [ "$DESKTOP" = "1" ]; then
  cat <<EOF >> "$CONFIG_FILE"
KAIRO_GUI_BACKEND="x11"
KAIRO_DESKTOP_MODE="1"
EOF
fi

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
  DOWNLOADED="0"
  if command -v curl >/dev/null 2>&1; then
    if curl -fsSL "$RELEASE_URL" -o "$TMP_DIR/kairo-agent.tar.gz"; then
      DOWNLOADED="1"
    fi
  elif command -v wget >/dev/null 2>&1; then
    if wget -qO "$TMP_DIR/kairo-agent.tar.gz" "$RELEASE_URL"; then
      DOWNLOADED="1"
    fi
  else
    echo "Error: neither curl nor wget is installed to fetch kairo-agent." >&2
    rm -rf "$TMP_DIR"
    exit 1
  fi

  if [ "$DOWNLOADED" != "1" ] || ! tar -xzf "$TMP_DIR/kairo-agent.tar.gz" -C "$TMP_DIR"; then
    echo "Error: could not download kairo-agent from $RELEASE_URL" >&2
    echo "       Install the binary to /usr/local/bin/kairo-agent and re-run, or pass a release URL." >&2
    rm -rf "$TMP_DIR"
    exit 1
  fi
  install -m 755 "$TMP_DIR/kairo-agent" /usr/local/bin/kairo-agent
  rm -rf "$TMP_DIR"
fi

if ! command -v kairo-agent >/dev/null 2>&1; then
  echo "Error: kairo-agent is not on PATH after install; refusing to write a service that cannot start." >&2
  exit 1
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
ExecStart=/bin/sh -c 'set -- --bind "$$KAIRO_BIND"; if [ -n "$${KAIRO_TUNNEL_RELAY:-}" ]; then set -- "$$@" --tunnel-url "$$KAIRO_TUNNEL_RELAY"; fi; if [ -n "$${KAIRO_TLS_CERT:-}" ] && [ -n "$${KAIRO_TLS_KEY:-}" ]; then set -- "$$@" --tls-cert "$$KAIRO_TLS_CERT" --tls-key "$$KAIRO_TLS_KEY"; fi; if [ "$${KAIRO_ALLOW_INSECURE_WS:-0}" = "1" ]; then set -- "$$@" --allow-insecure-ws; fi; if [ "$${KAIRO_GUI_BACKEND:-}" = "x11" ]; then set -- "$$@" --gui-backend x11; fi; exec /usr/local/bin/kairo-agent "$$@"'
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
  # --- non-systemd path ------------------------------------------------------
  # No unit is written here unless a real service manager is present. Instead a
  # launcher is installed that reads /etc/kairo/agent.env and drops privileges;
  # if supervisord is detected we register it, otherwise we print the exact
  # manual start command rather than pretending the agent is configured.
  LAUNCHER="/usr/local/lib/kairo/kairo-agent-launch"
  mkdir -p /usr/local/lib/kairo
  cat <<'EOF' > "$LAUNCHER"
#!/bin/sh
# Generated by Kairo's installer. Loads /etc/kairo/agent.env and runs the agent
# as the configured service user. Safe to launch from any init/supervisor.
set -e
. /etc/kairo/agent.env
EOF
  cat <<EOF >> "$LAUNCHER"
set -- --bind "\${KAIRO_BIND:-$BIND}"
if [ -n "\${KAIRO_TUNNEL_RELAY:-}" ]; then set -- "\$@" --tunnel-url "\$KAIRO_TUNNEL_RELAY"; fi
if [ -n "\${KAIRO_TLS_CERT:-}" ] && [ -n "\${KAIRO_TLS_KEY:-}" ]; then set -- "\$@" --tls-cert "\$KAIRO_TLS_CERT" --tls-key "\$KAIRO_TLS_KEY"; fi
if [ "\${KAIRO_ALLOW_INSECURE_WS:-0}" = "1" ]; then set -- "\$@" --allow-insecure-ws; fi
if [ "\${KAIRO_GUI_BACKEND:-}" = "x11" ]; then set -- "\$@" --gui-backend x11; fi
cd /var/lib/kairo
if command -v runuser >/dev/null 2>&1; then
  exec runuser -u "$SERVICE_USER" -- /usr/local/bin/kairo-agent "\$@"
fi
exec su -s /bin/sh -c 'exec /usr/local/bin/kairo-agent "\$@"' "$SERVICE_USER" kairo-agent "\$@"
EOF
  chmod 755 "$LAUNCHER"
  chown root:root "$LAUNCHER"

  if command -v supervisord >/dev/null 2>&1 && [ -d /etc/supervisor/conf.d ]; then
    cat <<EOF > /etc/supervisor/conf.d/kairo-agent.conf
[program:kairo-agent]
command=$LAUNCHER
user=root
autostart=true
autorestart=true
stopsignal=TERM
EOF
    if command -v supervisorctl >/dev/null 2>&1; then
      supervisorctl reread >/dev/null 2>&1 || true
      supervisorctl update >/dev/null 2>&1 || true
    fi
    echo "Kairo Agent paired. supervisord program written to /etc/supervisor/conf.d/kairo-agent.conf (user '$SERVICE_USER')."
    echo "If supervisord is not already running, start it, then run: supervisorctl start kairo-agent"
  else
    echo "Kairo Agent paired. Configuration saved to $CONFIG_FILE."
    echo "No systemd or supervisord detected: the agent is NOT enabled or started."
    echo "Start it manually as root (it drops privileges to '$SERVICE_USER'):"
    echo "  $LAUNCHER"
    echo "To run at boot, add that command to your init system (runit/openrc/etc.)."
  fi
fi
