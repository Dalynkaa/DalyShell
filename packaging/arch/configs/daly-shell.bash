# DalyShell Curated Bash Environment (Flat Dark Minimalism)
# Sourced non-destructively from ~/.bashrc

shopt -s histappend checkwinsize autocd 2>/dev/null || true
HISTCONTROL=ignoreboth:erasedups
HISTSIZE=50000
HISTFILESIZE=50000

if [[ -f "${XDG_CONFIG_HOME:-$HOME/.config}/dalyshell/generated/themes/starship.toml" ]]; then
  export STARSHIP_CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}/dalyshell/generated/themes/starship.toml"
fi
if command -v starship >/dev/null 2>&1; then
  eval "$(starship init bash)"
fi

if command -v zoxide >/dev/null 2>&1; then
  eval "$(zoxide init bash)"
fi

export FZF_DEFAULT_OPTS=" \
  --height=45% --layout=reverse --border=rounded --margin=1 --padding=1 \
  --prompt='❯ ' --pointer='▸' --marker='•' \
  --color=bg+:#1D202A,bg:-1,fg:#ECEEF4,fg+:#FFFFFF,hl:#A78BFA,hl+:#C4B5FD \
  --color=info:#7C8292,prompt:#A78BFA,pointer:#A78BFA,marker:#34D399,border:#2A2E3B,header:#7C8292"

if command -v fzf >/dev/null 2>&1; then
  eval "$(fzf --bash)" 2>/dev/null || {
    [[ -f /usr/share/fzf/key-bindings.bash ]] && source /usr/share/fzf/key-bindings.bash
    [[ -f /usr/share/fzf/completion.bash ]] && source /usr/share/fzf/completion.bash
  }
fi

if command -v eza >/dev/null 2>&1; then
  alias ls='eza --icons=auto --group-directories-first'
  alias ll='eza -la --icons=auto --group-directories-first --git --time-style=relative'
  alias la='eza -a --icons=auto --group-directories-first'
  alias lt='eza --tree --level=2 --icons=auto --group-directories-first'
else
  alias ls='ls --color=auto'
  alias ll='ls -lah --color=auto'
fi

if command -v bat >/dev/null 2>&1; then
  export BAT_THEME="TwoDark"
  alias cat='bat --paging=never --style=plain'
fi

command -v fastfetch >/dev/null 2>&1 && alias fetch='fastfetch'

if command -v yazi >/dev/null 2>&1; then
  y() {
    local tmp cwd
    tmp="$(mktemp -t "yazi-cwd.XXXXXX")"
    yazi "$@" --cwd-file="$tmp"
    if cwd="$(command cat -- "$tmp")" && [[ -n "$cwd" && "$cwd" != "$PWD" ]]; then
      builtin cd -- "$cwd"
    fi
    rm -f -- "$tmp"
  }
fi

daly-update() {
  local repo="${DALYSHELL_REPO:-$HOME/DalyShell}"
  if [[ -d "$repo/.git" ]]; then
    (cd "$repo" && git pull && bash scripts/update-shell.sh "$@")
  else
    echo "Set DALYSHELL_REPO to your DalyShell clone path."
  fi
}
