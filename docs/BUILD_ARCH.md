# Building & Running DalyShell on Arch Linux

## 1. System Dependencies

Install Rust, Wayland, Hyprland, Vulkan, audio, and font dependencies:

```bash
sudo pacman -S --needed \
  base-devel rustup git pkgconf clang \
  wayland wayland-protocols libxkbcommon \
  hyprland \
  vulkan-icd-loader mesa vulkan-mesa-layers \
  dbus pipewire wireplumber \
  fontconfig freetype2 inter-font ttf-jetbrains-mono
```

*(Install the appropriate Vulkan driver for your GPU: `vulkan-radeon`, `vulkan-intel`, or `nvidia-utils`, or `vulkan-swrast` for headless/VM testing.)*

## 2. Build

```bash
git clone https://github.com/dalynkaa/DalyShell.git
cd DalyShell
cargo build --workspace --release
```

## 3. Non-Destructive Initialization

Initialize `~/.config/dalyshell/config.toml` and generate isolated Hyprland rules in `~/.config/dalyshell/generated/hypr/`:

```bash
./packaging/arch/scripts/dalyshell-init.sh
```

For **Hyprland >= 0.57 (Lua)**, add this single line to `~/.config/hypr/hyprland.lua`:

```lua
dofile(os.getenv("HOME") .. "/.config/dalyshell/generated/hypr/dalyshell.lua")
```

For **Hyprland < 0.57 (`.conf`)**, add this line to `~/.config/hypr/hyprland.conf`:

```ini
source = ~/.config/dalyshell/generated/hypr/dalyshell.conf
```

## 4. Running Manually

```bash
# Start core coordinator first
./target/release/dalyshell-core &

# Start shell surfaces
./target/release/daly-bar &
./target/release/daly-notify &
./target/release/daly-launcher --standby &
./target/release/daly-osd --standby &
```

Verify layer-shell surfaces in Hyprland:

```bash
hyprctl layers
```

You should see `dalyshell-bar` on the `top` layer with `exclusive_zone: 30`.

## 5. Arch Packaging (`makepkg`)

```bash
cd packaging/arch
makepkg -si
systemctl --user enable --now dalyshell.target
```
