# DalyShell Curated Zsh Environment (Flat Dark Minimalism)
# Sourced non-destructively from ~/.zshrc

# --- History & Ergonomics ---
HISTFILE="${XDG_STATE_HOME:-$HOME/.local/state}/zsh_history"
mkdir -p "$(dirname "$HISTFILE")" 2>/dev/null || true
HISTSIZE=50000
SAVEHIST=50000

setopt AUTO_CD
setopt HIST_IGNORE_ALL_DUPS
setopt HIST_IGNORE_SPACE
setopt HIST_REDUCE_BLANKS
setopt INC_APPEND_HISTORY
setopt SHARE_HISTORY
setopt INTERACTIVE_COMMENTS
setopt NO_BEEP

# --- Smart Case-Insensitive Completion ---
autoload -Uz compinit
compinit -d "${XDG_CACHE_HOME:-$HOME/.cache}/zcompdump" 2>/dev/null || compinit
zstyle ':completion:*' matcher-list 'm:{a-zA-Z}={A-Za-z}' 'r:|[._-]=* r:|=*'
zstyle ':completion:*' menu select
zstyle ':completion:*' list-colors "${(s.:.)LS_COLORS}"
zstyle ':completion:*' special-dirs true

# --- Standard Terminal Keybindings (Word Jump & Prefix History Search) ---
bindkey -e
bindkey '^[[H'    beginning-of-line
bindkey '^[[F'    end-of-line
bindkey '^[[3~'   delete-char
bindkey '^[[1;5C' forward-word
bindkey '^[[1;5D' backward-word
bindkey '^[[1;3C' forward-word
bindkey '^[[1;3D' backward-word
bindkey '^H'      backward-kill-word

autoload -Uz up-line-or-beginning-search down-line-or-beginning-search
zle -N up-line-or-beginning-search
zle -N down-line-or-beginning-search
bindkey '^[[A' up-line-or-beginning-search
bindkey '^[[B' down-line-or-beginning-search

# --- Live Accent-Synced Starship Prompt ---
if [[ -f "${XDG_CONFIG_HOME:-$HOME/.config}/dalyshell/generated/themes/starship.toml" ]]; then
  export STARSHIP_CONFIG="${XDG_CONFIG_HOME:-$HOME/.config}/dalyshell/generated/themes/starship.toml"
fi
if command -v starship >/dev/null 2>&1; then
  eval "$(starship init zsh)"
fi

# --- Zoxide (Smart cd: `z proj`) ---
if command -v zoxide >/dev/null 2>&1; then
  eval "$(zoxide init zsh)"
fi

# --- FZF (Flat Dark Fuzzy History Ctrl+R & Files Ctrl+T) ---
export FZF_DEFAULT_OPTS=" \
  --height=45% --layout=reverse --border=rounded --margin=1 --padding=1 \
  --prompt='❯ ' --pointer='▸' --marker='•' \
  --color=bg+:#1D202A,bg:-1,fg:#ECEEF4,fg+:#FFFFFF,hl:#A78BFA,hl+:#C4B5FD \
  --color=info:#7C8292,prompt:#A78BFA,pointer:#A78BFA,marker:#34D399,border:#2A2E3B,header:#7C8292"

if command -v fd >/dev/null 2>&1; then
  export FZF_DEFAULT_COMMAND='fd --type f --strip-cwd-prefix --hidden --follow --exclude .git'
  export FZF_CTRL_T_COMMAND="$FZF_DEFAULT_COMMAND"
  export FZF_ALT_C_COMMAND='fd --type d --strip-cwd-prefix --hidden --follow --exclude .git'
fi
if command -v bat >/dev/null 2>&1; then
  export FZF_CTRL_T_OPTS="--preview 'bat --color=always --style=numbers --line-range=:120 {} 2>/dev/null'"
fi
if command -v fzf >/dev/null 2>&1; then
  source <(fzf --zsh) 2>/dev/null || {
    [[ -f /usr/share/fzf/key-bindings.zsh ]] && source /usr/share/fzf/key-bindings.zsh
    [[ -f /usr/share/fzf/completion.zsh ]] && source /usr/share/fzf/completion.zsh
  }
fi

# --- Modern CLI Replacements ---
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

# Yazi wrapper: `y` navigates and leaves the terminal in the final directory on exit
if command -v yazi >/dev/null 2>&1; then
  function y() {
    local tmp="$(mktemp -t "yazi-cwd.XXXXXX")" cwd
    yazi "$@" --cwd-file="$tmp"
    if cwd="$(command cat -- "$tmp")" && [[ -n "$cwd" && "$cwd" != "$PWD" ]]; then
      builtin cd -- "$cwd"
    fi
    rm -f -- "$tmp"
  }
fi

# Quick DalyShell live update helper
function daly-update() {
  local repo="${DALYSHELL_REPO:-$HOME/DalyShell}"
  if [[ -d "$repo/.git" ]]; then
    (cd "$repo" && git pull && bash scripts/update-shell.sh "$@")
  else
    echo "Set DALYSHELL_REPO to your DalyShell clone path."
  fi
}

# --- Ghost Inline Autosuggestions & Syntax Highlighting (Arch packages) ---
if [[ -f /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh ]]; then
  ZSH_AUTOSUGGEST_HIGHLIGHT_STYLE='fg=#5C616E'
  ZSH_AUTOSUGGEST_STRATEGY=(history completion)
  source /usr/share/zsh/plugins/zsh-autosuggestions/zsh-autosuggestions.zsh
fi

if [[ -f /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh ]]; then
  source /usr/share/zsh/plugins/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh
  ZSH_HIGHLIGHT_STYLES[command]='fg=#34D399'
  ZSH_HIGHLIGHT_STYLES[builtin]='fg=#34D399'
  ZSH_HIGHLIGHT_STYLES[alias]='fg=#34D399'
  ZSH_HIGHLIGHT_STYLES[function]='fg=#60A5FA'
  ZSH_HIGHLIGHT_STYLES[unknown-token]='fg=#F87171'
  ZSH_HIGHLIGHT_STYLES[path]='fg=#ECEEF4,underline'
  ZSH_HIGHLIGHT_STYLES[single-quoted-argument]='fg=#FBBF24'
  ZSH_HIGHLIGHT_STYLES[double-quoted-argument]='fg=#FBBF24'
  ZSH_HIGHLIGHT_STYLES[comment]='fg=#5C616E'
fi
