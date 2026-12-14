struct Uniforms {
    resolution: vec2<f32>,
    time: f32,
    intensity: f32,
}

@group(0) @binding(0)
var<uniform> uniforms: Uniforms;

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

fn hash12(p: vec2<f32>) -> f32 {
    var p3 = fract(vec3<f32>(p.x, p.y, p.x) * 0.1031);
    p3 = p3 + dot(p3, vec3<f32>(p3.y, p3.z, p3.x) + 33.33);
    return fract((p3.x + p3.y) * p3.z);
}

@fragment
fn fs_main(in: VertexOut) -> @location(0) vec4<f32> {
    let pixel = in.uv * uniforms.resolution;
    let grain = hash12(pixel + vec2<f32>(uniforms.time * 13.0, uniforms.time * 7.0)) - 0.5;
    let alpha = clamp(abs(grain) * uniforms.intensity * 0.08, 0.0, 0.06);
    let lum = select(0.0, 1.0, grain > 0.0);
    return vec4<f32>(lum, lum, lum, alpha);
}
