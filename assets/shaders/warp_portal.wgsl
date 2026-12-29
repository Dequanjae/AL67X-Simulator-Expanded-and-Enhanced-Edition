#import bevy_pbr::{forward_io::{VertexOutput, FragmentOutput}, mesh_view_bindings::globals}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let p = in.uv * 2.0 - 1.0;
    let angle = atan2(p.y, p.x + 0.00001);
    let t = globals.time;
    let facets = abs(fract(angle * 2.54648 + t * 0.7) - 0.5) * 2.0;
    let r = length(p) * cos(facets * 0.19635);
    let depth = 0.86 / max(r, 0.10) + t * 2.6;
    let ribs = pow(0.5 + 0.5 * cos(8.0 * depth), 9.0);
    let gas = 0.5 + 0.5 * cos(angle * 7.0 + depth * 3.0 + sin(angle * 3.0 - t));
    let blue = vec3<f32>(0.11, 0.46, 1.0);
    let purple = vec3<f32>(0.56, 0.10, 0.94);
    let tint = mix(blue, purple, 0.5 + 0.5 * cos(angle * 2.0 + depth));
    let rim = exp(-pow((r - 0.76) * 19.0, 2.0));
    let glow = exp(-pow((r - 0.77) * 6.0, 2.0));
    let fade = 1.0 - smoothstep(0.73, 0.98, r);
    let walls = mix(vec3<f32>(0.017, 0.004, 0.06), tint * (0.37 + 0.38 * gas + 0.72 * ribs), smoothstep(0.09, 0.76, r));
    var out: FragmentOutput;
    out.color = vec4<f32>(walls + tint * glow * 0.38 + vec3<f32>(0.52, 0.59, 0.96) * rim, max(fade, rim * 0.85));
    return out;
}
