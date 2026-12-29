struct Uniforms {
    resolution: vec2<f32>,
    time: f32,
    scene: f32,
    audio: f32,
    pad: vec3<f32>,
};

@group(2) @binding(0) var<uniform> u: Uniforms;

fn hash(p: vec2<f32>) -> f32 {
    return fract(sin(dot(p, vec2<f32>(127.1, 311.7))) * 43758.5453);
}

fn rot(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

fn glow(d: f32, k: f32) -> f32 {
    return exp(-abs(d) * k);
}

@fragment
fn fragment(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let uv = (frag.xy - 0.5 * u.resolution) / u.resolution.y;
    let t = u.time;
    let sc = u.scene;
    var color = vec3<f32>(0.012, 0.008, 0.026);
    let r = length(uv);
    let a = atan2(uv.y, uv.x);
    let star = step(0.9985, hash(floor((uv + vec2<f32>(t * 0.002, 0.0)) * 260.0))) * (0.4 + 0.6 * sin(t * 2.0 + hash(floor(uv * 260.0)) * 9.0));
    color += vec3<f32>(0.25, 0.38, 0.6) * star;
    if (sc < 1.0) {
        color = mix(vec3<f32>(0.085, 0.046, 0.026), vec3<f32>(0.015, 0.009, 0.015), clamp(length(uv) * 1.25, 0.0, 1.0));
        let plank = glow(fract((uv.y + 0.43) * 12.0) - 0.5, 35.0) * 0.09;
        color += vec3<f32>(0.38, 0.19, 0.07) * plank;
        let bench = smoothstep(-0.19, -0.205, uv.y) * smoothstep(-0.44, -0.40, uv.y);
        color = mix(color, vec3<f32>(0.23, 0.105, 0.04), bench);
        let m = uv - vec2<f32>(0.12, -0.08);
        let ring = glow(length(m) - 0.16, 75.0);
        let copper = sin(atan2(m.y, m.x) * 27.0 + t * 1.2);
        color += vec3<f32>(1.0, 0.38, 0.08) * ring * (0.65 + 0.35 * copper);
        color += vec3<f32>(0.9, 0.36, 0.1) * glow(length(m) - 0.105, 95.0);
        color += vec3<f32>(1.0, 0.2, 0.1) * glow(length(m - vec2<f32>(0.13, 0.08)), 22.0) * 0.45;
    } else {
        let spin = a + t * (0.26 + sc * 0.08);
        let spiral = sin(17.0 * a - 11.0 * log(r + 0.04) + t * 3.0);
        let ring = glow(r - (0.28 + 0.045 * sin(a * 7.0 + t * 2.0)), 14.0);
        let swirl = exp(-r * 2.0) * (0.35 + 0.65 * max(0.0, spiral));
        let violet = vec3<f32>(0.42, 0.14, 0.95);
        let teal = vec3<f32>(0.1, 0.94, 0.91);
        let gold = vec3<f32>(1.0, 0.49, 0.13);
        let palette = mix(violet, teal, 0.5 + 0.5 * sin(spin * 3.0));
        color += palette * (ring * 1.4 + swirl * 0.65);
        color += gold * glow(r - 0.4, 48.0) * (0.5 + 0.5 * sin(a * 13.0 - t * 2.0));
        let spark = step(0.995, hash(floor(rot(uv, t * 0.13) * 120.0))) * exp(-r * 1.4);
        color += vec3<f32>(1.0, 0.7, 0.35) * spark * 1.3;
        if (sc > 2.0) {
            let clock = glow(r - 0.35, 110.0) + glow(sin(a * 12.0) * 0.015 + r - 0.34, 100.0);
            color += vec3<f32>(0.95, 0.15, 0.12) * clock;
            let hand = glow(atan2(sin(a - t * 2.0), cos(a - t * 2.0)), 65.0) * smoothstep(0.3, 0.04, r);
            color += vec3<f32>(1.0, 0.65, 0.17) * hand;
        }
        if (sc > 3.0) {
            let shock = glow(r - (0.12 + 0.7 * fract(t * 0.34)), 35.0) * (1.0 - fract(t * 0.34));
            color += vec3<f32>(0.3, 0.8, 1.0) * shock;
        }
    }
    color *= 1.0 - 0.42 * smoothstep(0.35, 0.95, r);
    color += vec3<f32>(0.35, 0.58, 1.0) * u.audio * 0.22;
    color *= 1.0 + u.audio * 0.34;
    color = 1.0 - exp(-color * (1.1 + 0.12 * u.audio));
    return vec4<f32>(pow(color, vec3<f32>(0.88)), 1.0);
}
