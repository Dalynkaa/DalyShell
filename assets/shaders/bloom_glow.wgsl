struct BloomUniforms {
    resolution: vec2<f32>,
    radius: f32,
    intensity: f32,
    accent: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> u: BloomUniforms;

struct VertexOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@vertex
fn vs_main(@builtin(vertex_index) idx: u32) -> VertexOut {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let pos = positions[idx];
    var out: VertexOut;
    out.position = vec4<f32>(pos, 0.0, 1.0);
    out.uv = pos * 0.5 + vec2<f32>(0.5, 0.5);
    return out;
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let centered = in.uv - vec2<f32>(0.5, 0.5);
    let d = length(centered);
    let r = max(u.radius, 0.05);
    let glow = exp(-(d * d) / (2.0 * r * r)) * clamp(u.intensity, 0.0, 0.5);
    return vec4<f32>(u.accent.rgb * glow, glow);
}
