# GPUI `gpui_renderer_wgpu 0.3.0` WGSL Custom Shader Seam

Verified in `gpui_renderer_wgpu 0.3.0` (`src/wgpu_renderer.rs`):

- `WgpuRenderer::draw(&mut self, scene: &Scene)` iterates `PrimitiveBatch` variants.
- Line `1562`: `PrimitiveBatch::Surfaces(_surfaces) => {}` is currently an empty stub.
- `WgpuRenderer` owns `wgpu::Device`, `wgpu::Queue`, `DepthTexture`, and `wgpu::RenderPass` submission.

## Phase 4 Integration Plan (Zero Upstream Divergence Until Needed)
1. Upstream `gpui 0.3.0` remains untouched for Phase 1–3, allowing clean cross-platform builds on both macOS Metal and Linux Vulkan/Wayland.
2. When activating native in-pass WGSL effects in `WgpuRenderer`:
   - Vendor or submodule `gpui_renderer_wgpu 0.3.0` under `vendor/gpui_renderer_wgpu` via `[patch.crates-io]`.
   - Expose a lightweight `CustomPassRegistry` callback registered on `WgpuContext` keyed by surface tag / bounds.
   - Inside `PrimitiveBatch::Surfaces(surfaces)`, invoke matching `daly-renderer::CustomRenderPipeline` instances directly inside the active `wgpu::RenderPass` with viewport scissor and depth bounds preserved.
3. All WGSL shaders in `assets/shaders/` are validated continuously at test time using `naga::front::wgsl::parse_str` and `naga::valid::Validator` inside `crates/renderer`.
