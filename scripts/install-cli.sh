#!/usr/bin/env bash
set -euo pipefail

# Standalone headless installer for the `yatd` CLI / TUI / sync daemon.
# Installs only the Rust CLI binary (no GUI, no Herdr, no Xcode required).

PREFIX="${YATD_PREFIX:-${CARGO_HOME:-$HOME/.cargo}}"
FROM_SOURCE=""
WITH_SKILL=0
SKILL_TARGET="agents"
TOKEN=""
NO_SYNC=0
REPO_URL="${YATD_REPO_URL:-https://github.com/shonenada/yatd.git}"

usage() {
  cat <<'EOF'
Install standalone `yatd` CLI + TUI + background daemon (headless-friendly).

Usage:
  install-cli.sh [options]

Options:
  --prefix <DIR>          Install prefix (binary goes to <DIR>/bin/yatd; default: ~/.cargo)
  --from-source <PATH>    Build from an existing local YATD repository checkout
  --repo <URL>            Git repository URL when cloning remotely
  --with-skill            Install the YATD agent SKILL.md after building
  --skill-target <NAME>   Skill target: agents | claude | codex | grok | antigravity | antigravity-cli | antigravity-ide | all (default: agents)
  --token <TOKEN>         Configure Notion integration token via `yatd auth set-token`
  --no-sync               Skip initial `yatd sync` even if `--token` is provided
  -h, --help              Show this help
EOF
}

while [ $# -gt 0 ]; do
  case "$1" in
    --prefix)
      PREFIX="${2:?missing value for --prefix}"
      shift 2
      ;;
    --from-source)
      FROM_SOURCE="${2:?missing value for --from-source}"
      shift 2
      ;;
    --repo)
      REPO_URL="${2:?missing value for --repo}"
      shift 2
      ;;
    --with-skill)
      WITH_SKILL=1
      shift
      ;;
    --skill-target)
      SKILL_TARGET="${2:?missing value for --skill-target}"
      shift 2
      ;;
    --token)
      TOKEN="${2:?missing value for --token}"
      shift 2
      ;;
    --no-sync)
      NO_SYNC=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if ! command -v cargo >/dev/null 2>&1; then
  echo "Error: Rust toolchain (`cargo`) is required to build yatd from source." >&2
  echo "Install Rust via: curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh" >&2
  exit 1
fi

TMP_CLONE=""
cleanup() {
  if [ -n "$TMP_CLONE" ] && [ -d "$TMP_CLONE" ]; then
    rm -rf "$TMP_CLONE"
  fi
}
trap cleanup EXIT

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT_GUESS="$(cd "$SCRIPT_DIR/.." && pwd)"

if [ -n "$FROM_SOURCE" ]; then
  SRC_DIR="$FROM_SOURCE"
elif [ -f "$PWD/cli/yatd-cli/Cargo.toml" ]; then
  SRC_DIR="$PWD"
elif [ -f "$REPO_ROOT_GUESS/cli/yatd-cli/Cargo.toml" ]; then
  SRC_DIR="$REPO_ROOT_GUESS"
else
  if ! command -v git >/dev/null 2>&1; then
    echo "Error: `git` is required to clone $REPO_URL (or pass --from-source <path>)." >&2
    exit 1
  fi
  TMP_CLONE="$(mktemp -d)"
  echo "▸ Cloning $REPO_URL..."
  git clone --depth 1 "$REPO_URL" "$TMP_CLONE"
  SRC_DIR="$TMP_CLONE"
fi

if [ ! -f "$SRC_DIR/cli/Cargo.toml" ]; then
  echo "Error: $SRC_DIR does not contain cli/Cargo.toml" >&2
  exit 1
fi

echo "▸ Building yatd (release)..."
cargo build --release --manifest-path "$SRC_DIR/cli/Cargo.toml"

BIN_SRC="$SRC_DIR/cli/target/release/yatd"
if [ ! -f "$BIN_SRC" ] && [ -f "$SRC_DIR/cli/target/release/yatd.exe" ]; then
  BIN_SRC="$SRC_DIR/cli/target/release/yatd.exe"
fi

if [ ! -f "$BIN_SRC" ]; then
  echo "Error: built binary not found at $BIN_SRC" >&2
  exit 1
fi

BIN_DIR="$PREFIX/bin"
mkdir -p "$BIN_DIR"
BIN_DEST="$BIN_DIR/$(basename "$BIN_SRC")"
install -m 755 "$BIN_SRC" "$BIN_DEST"
echo "✓ Installed $BIN_DEST"

if [ -n "$TOKEN" ]; then
  echo "▸ Configuring Notion token..."
  "$BIN_DEST" auth set-token "$TOKEN"
  if [ "$NO_SYNC" -eq 0 ]; then
    echo "▸ Running initial Notion sync..."
    "$BIN_DEST" sync
  fi
fi

if [ "$WITH_SKILL" -eq 1 ]; then
  echo "▸ Installing YATD agent skill ($SKILL_TARGET)..."
  "$BIN_DEST" skill install --target "$SKILL_TARGET"
fi

case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *)
    echo "Note: $BIN_DIR is not in your PATH. Add: export PATH=\"$BIN_DIR:\$PATH\""
    ;;
esac
