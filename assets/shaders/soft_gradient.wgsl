struct GradientUniforms {
    resolution: vec2<f32>,
    time: f32,
    strength: f32,
    accent: vec4<f32>,
    base_color: vec4<f32>,
}

@group(0) @binding(0)
var<uniform> u: GradientUniforms;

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
    let center = vec2<f32>(0.5 + sin(u.time * 0.35) * 0.12, 0.15);
    let dist = distance(in.uv, center);
    let falloff = exp(-dist * 2.8) * clamp(u.strength, 0.0, 0.35);
    let rgb = mix(u.base_color.rgb, u.accent.rgb, falloff);
    return vec4<f32>(rgb, u.base_color.a);
}
