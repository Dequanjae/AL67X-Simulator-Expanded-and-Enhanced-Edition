// Visual reference: Bee's 16-sided Wormhole (https://codepen.io/Beevee/pen/gOodOWY).
// Procedural Bevy shader; no reference textures or web dependencies.
#import bevy_ui::ui_vertex_output::UiVertexOutput

struct Tunnel {
    motion: vec4<f32>, // time, aspect, iris coverage, fade
    origin: vec4<f32>, // portal center x/y in UV space
}
@group(1) @binding(0) var<uniform> tunnel: Tunnel;

const PI: f32 = 3.14159265;
const SIDES: f32 = 16.0;

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let t = tunnel.motion.x;
    let p = (in.uv - tunnel.origin.xy) * vec2<f32>(tunnel.motion.y, 1.0);
    let r = length(p);
    let a = atan2(p.y, p.x + 0.000001) + t * 0.76;
    let facet = abs(fract(a / (2.0 * PI) * SIDES + 0.5) - 0.5) * 2.0;
    let polygon = r * cos(facet * PI / SIDES);
    let z = 0.44 / max(polygon, 0.018);
    let travel = z - t * 2.8;
    let rib = pow(0.5 + 0.5 * cos(travel * 7.0), 10.0);
    let seams = smoothstep(0.86, 1.0, facet);
    let gas = 0.5 + 0.5 * sin(a * 7.0 + travel * 8.0 + 2.4 * cos(a * 3.0 - travel * 3.0));
    let bands = pow(0.5 + 0.5 * cos(a * 16.0 + travel * 12.0), 12.0);
    let azure = vec3<f32>(0.07, 0.38, 0.92);
    let violet = vec3<f32>(0.58, 0.10, 0.86);
    let bound_light = mix(violet, azure, 0.5 + 0.5 * cos(a * 2.0 + travel * 1.4));
    let wall = bound_light * (0.33 + 0.25 * gas + 0.4 * rib + 0.23 * seams + 0.12 * bands);
    let core = vec3<f32>(0.026, 0.009, 0.12) + vec3<f32>(0.08, 0.40, 0.84) * exp(-pow(r * 19.0, 2.0)) * 0.6;
    let color = mix(core, wall, smoothstep(0.038, 0.26, r));
    let radius = tunnel.motion.z * (tunnel.motion.y + 1.0);
    let alpha = (1.0 - smoothstep(radius * 0.92, radius, polygon)) * tunnel.motion.w;
    return vec4<f32>(color, alpha);
}
