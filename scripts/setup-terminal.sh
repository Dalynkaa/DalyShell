#!/usr/bin/env bash
set -euo pipefail

# DalyShell Terminal Setup for Arch Linux
# Installs and configures Kitty + Zsh + Starship (live accent-synced) +
# autosuggestions, syntax highlighting, fzf, zoxide, eza, bat, yazi wrapper & fastfetch.
#
# Usage:
#   bash scripts/setup-terminal.sh                # full install + switch shell to zsh
#   bash scripts/setup-terminal.sh --keep-shell   # configure zsh & bash without calling chsh
#   bash scripts/setup-terminal.sh --no-pacman    # skip pacman package installation

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
CFG_HOME="${XDG_CONFIG_HOME:-$HOME/.config}"
GEN_THEMES="$CFG_HOME/dalyshell/generated/themes"
SHELL_DIR="$CFG_HOME/dalyshell/shell"

KEEP_SHELL=0
NO_PACMAN=0
for arg in "$@"; do
  case "$arg" in
    --keep-shell) KEEP_SHELL=1 ;;
    --no-pacman)  NO_PACMAN=1 ;;
    *) echo "Unknown flag: $arg" >&2; exit 1 ;;
  esac
done

backup_if_regular() {
  local target="$1"
  if [[ -f "$target" && ! -L "$target" ]]; then
    cp -a "$target" "${target}.bak-$(date +%Y%m%d-%H%M%S)"
  fi
}

if [[ "$NO_PACMAN" -eq 0 ]] && command -v pacman >/dev/null 2>&1; then
  echo "==> Installing curated terminal & CLI packages..."
  PKGS=(
    kitty
    zsh
    zsh-autosuggestions
    zsh-syntax-highlighting
    zsh-completions
    starship
    eza
    bat
    zoxide
    fzf
    ripgrep
    fd
    fastfetch
    ttf-jetbrains-mono-nerd
  )
  sudo pacman -S --needed --noconfirm "${PKGS[@]}"
  command -v fc-cache >/dev/null 2>&1 && fc-cache -f >/dev/null 2>&1 || true
fi

echo "==> Installing DalyShell Zsh, Bash, Starship & Fastfetch configs..."
mkdir -p "$SHELL_DIR" "$CFG_HOME/kitty" "$CFG_HOME/alacritty" "$CFG_HOME/fastfetch" "$GEN_THEMES"

install -Dm644 "$ROOT/packaging/arch/configs/daly-shell.zsh"  "$SHELL_DIR/daly-shell.zsh"
install -Dm644 "$ROOT/packaging/arch/configs/daly-shell.bash" "$SHELL_DIR/daly-shell.bash"

# Seed initial starship.toml before dalyshell-core regenerates it with active accent
if [[ ! -f "$GEN_THEMES/starship.toml" ]]; then
  install -Dm644 "$ROOT/packaging/arch/configs/starship.toml" "$GEN_THEMES/starship.toml"
fi
backup_if_regular "$CFG_HOME/starship.toml"
ln -sfn "$GEN_THEMES/starship.toml" "$CFG_HOME/starship.toml"

# Fastfetch minimal Flat Dark config
if [[ ! -f "$CFG_HOME/fastfetch/config.jsonc" ]]; then
  install -Dm644 "$ROOT/packaging/arch/configs/fastfetch.jsonc" "$CFG_HOME/fastfetch/config.jsonc"
else
  backup_if_regular "$CFG_HOME/fastfetch/config.jsonc"
  install -Dm644 "$ROOT/packaging/arch/configs/fastfetch.jsonc" "$CFG_HOME/fastfetch/config.jsonc"
fi

# Ensure Kitty includes DalyShell live theme (non-destructive)
KITTY_CFG="$CFG_HOME/kitty/kitty.conf"
touch "$KITTY_CFG"
if ! grep -q "dalyshell/generated/themes/kitty.conf" "$KITTY_CFG"; then
  backup_if_regular "$KITTY_CFG"
  printf '\n# DalyShell unified Flat Dark terminal theme (live hot-reload)\ninclude ~/.config/dalyshell/generated/themes/kitty.conf\n' >> "$KITTY_CFG"
fi

# Ensure Alacritty imports DalyShell live theme if not yet configured
ALAC_CFG="$CFG_HOME/alacritty/alacritty.toml"
if [[ ! -f "$ALAC_CFG" ]]; then
  cat > "$ALAC_CFG" <<'EOF'
[general]
import = ["~/.config/dalyshell/generated/themes/alacritty.toml"]
EOF
fi

# Wire ~/.zshrc non-destructively
ZSHRC="$HOME/.zshrc"
touch "$ZSHRC"
if ! grep -q "dalyshell/shell/daly-shell.zsh" "$ZSHRC"; then
  backup_if_regular "$ZSHRC"
  printf '\n# DalyShell curated terminal environment\n[[ -f ~/.config/dalyshell/shell/daly-shell.zsh ]] && source ~/.config/dalyshell/shell/daly-shell.zsh\n' >> "$ZSHRC"
fi

# Wire ~/.bashrc non-destructively (so bash sessions also get Starship + tools)
BASHRC="$HOME/.bashrc"
touch "$BASHRC"
if ! grep -q "dalyshell/shell/daly-shell.bash" "$BASHRC"; then
  backup_if_regular "$BASHRC"
  printf '\n# DalyShell curated terminal environment\n[[ -f ~/.config/dalyshell/shell/daly-shell.bash ]] && source ~/.config/dalyshell/shell/daly-shell.bash\n' >> "$BASHRC"
fi

# Switch default login shell to zsh (when installed & requested)
if [[ "$KEEP_SHELL" -eq 0 ]] && command -v zsh >/dev/null 2>&1; then
  ZSH_BIN="$(command -v zsh)"
  CURRENT_SHELL="$(getent passwd "$USER" 2>/dev/null | cut -d: -f7 || echo "${SHELL:-}")"
  if [[ "$CURRENT_SHELL" != "$ZSH_BIN" ]]; then
    echo "==> Setting default shell to $ZSH_BIN..."
    if ! sudo chsh -s "$ZSH_BIN" "$USER" 2>/dev/null; then
      echo "    Note: run 'chsh -s $ZSH_BIN' once to switch your default login shell."
    fi
  fi
fi

# Trigger live reload on any open Kitty windows
pkill -USR1 -x kitty 2>/dev/null || true

echo "==> Terminal setup complete!"
echo "    Open a new Kitty window (Super+Enter) or run: exec zsh"
echo "    Try: ll · lt · z <dir> · Ctrl+R (fzf history) · Ctrl+T (fzf files) · y (yazi) · fetch"
