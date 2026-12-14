# DalyShell Open Extension Protocol v1

External applications (such as **DalyWave**, telemetry widgets, Obsidian/IDE project searchers, KDE Connect bridges, or custom scripts) integrate with DalyShell out-of-process over the `dalyshell-core` Unix domain socket (`$XDG_RUNTIME_DIR/dalyshell/core.sock`).

## Framing
Every message on the Unix stream uses **4-byte big-endian `u32` length prefix** followed by UTF-8 JSON (`IpcRequest` / `IpcResponse` / `IpcEvent`).

## Capabilities
1. **`BarModule`** — Publish declarative status/interactive items into `DalyBar` slots (`Left`, `Center`, `Right`) using text, tabular metrics, progress bars, or `MiniBars` (FFT).
2. **`LauncherProvider`** — Register a search prefix (e.g. `wave `) or global query hook for `DalyLauncher`, returning ranked `LauncherItem` entries with optional `LauncherPreview` and executable action IDs.
3. **`MediaExtended`** — Publish track title, artist, album, duration/position, synced lyric line, queue preview, and optional suggested cover accent color (`DynamicAccent` permission).
4. **`ControlCard`** — Publish compact declarative cards into `DalyControl` (toggles, sliders, metadata, quick action buttons).
5. **`ActionAndOsd`** — Trigger `DalyOSD` pill notifications or `DalyNotify` toasts via `dalyshell-core`.

## Demand-Gated High-Frequency Streams
High-frequency streams such as `PushFftFrame` (audio visualizer bars from DalyWave) are automatically enabled/disabled by `ExtensionRegistry` depending on whether a consuming surface (`DalyBar` / `DalyControl`) is visible and `visual_profile != Minimal`.

## Example Registration Handshake (`DalyWave`)
```json
{
  "type": "RegisterExtension",
  "manifest": {
    "id": "dev.dalynkaa.dalywave",
    "name": "DalyWave",
    "version": "0.1.0",
    "description": "Music player & audio engine integration",
    "capabilities": ["BarModule", "LauncherProvider", "MediaExtended", "ControlCard", "ActionAndOsd"],
    "requested_permissions": ["DynamicAccent", "FftStream", "Notifications"],
    "launcher_prefix": "wave"
  }
}
```
See `apps/ext-demo` (`daly-ext-demo`) for a complete working reference client.
