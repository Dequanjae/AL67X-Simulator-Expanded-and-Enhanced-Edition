#import bevy_pbr::{
    pbr_types,
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{VertexOutput, FragmentOutput},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    mesh_functions,
}

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

fn hash22(p: vec2<f32>) -> vec2<f32> {
    return vec2<f32>(hash21(p), hash21(p + vec2<f32>(37.7, 91.3)));
}

fn value_noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash21(i);
    let b = hash21(i + vec2<f32>(1.0, 0.0));
    let c = hash21(i + vec2<f32>(0.0, 1.0));
    let d = hash21(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p_in: vec2<f32>) -> f32 {
    var p = p_in;
    var sum = 0.0;
    var amp = 0.5;
    for (var i = 0; i < 5; i++) {
        sum += value_noise(p) * amp;
        p = p * 2.03 + vec2<f32>(17.1, 9.2);
        amp *= 0.5;
    }
    return sum; // ~0..0.97
}

#ifdef OIT_ENABLED
#import bevy_core_pipeline::oit::oit_draw
#endif

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(vertex_output, is_front);

    // Per-splat seed from the splat's world position (same for every pixel of one splat).
    let world = mesh_functions::get_world_from_local(vertex_output.instance_index);
    let center = world[3].xz;
    let s1 = hash21(center * 13.7);
    let s2 = hash21(center * 7.3 + vec2<f32>(19.1, 3.9));
    let s3 = hash21(center * 3.1 + vec2<f32>(41.0, 11.0));
    let offset = vec2<f32>(s1, s2) * 61.0;

    let uv = vertex_output.uv * 2.0 - vec2<f32>(1.0);

    // Random rotation + stretch so pools aren't all the same proportions.
    let rot = s3 * 6.2831853;
    let cr = cos(rot);
    let sr = sin(rot);
    var p = vec2<f32>(uv.x * cr - uv.y * sr, uv.x * sr + uv.y * cr);
    let stretch = mix(0.75, 1.35, s1);
    p = vec2<f32>(p.x * stretch, p.y / stretch);

    // Domain warp -> organic, blobby outline.
    let warp = vec2<f32>(
        fbm(p * 2.0 + offset),
        fbm(p * 2.0 + offset + vec2<f32>(5.2, 1.3)),
    ) - vec2<f32>(0.5);
    let q = p + warp * mix(0.45, 0.8, s2);

    // Main pool: radius threshold wobbled by noise.
    let n = fbm(q * 2.6 + offset);
    let threshold = mix(0.5, 0.66, s3) + (n - 0.5) * 0.75;
    let body = 1.0 - smoothstep(threshold - 0.03, threshold + 0.03, length(q));

    // Fine edge/streak detail reaching outward from the pool.
    let streak_n = fbm(q * 5.5 + offset * 1.7);
    let radius = length(p);
    let streaks = smoothstep(0.52, 0.74, streak_n)
        * (1.0 - smoothstep(0.5, 0.95, radius))
        * smoothstep(0.15, 0.5, radius);

    // Satellite droplets scattered on a jittered grid.
    let g = p * 6.0 + offset;
    let cell = floor(g);
    let f = fract(g) - vec2<f32>(0.5);
    let jitter = (hash22(cell) - vec2<f32>(0.5)) * 0.6;
    let present = step(0.78, hash21(cell + vec2<f32>(7.0, 13.0)));
    let drop_size = 0.06 + hash21(cell + vec2<f32>(3.0, 29.0)) * 0.12;
    let drop_dist = length(f - jitter);
    let droplets = (1.0 - smoothstep(drop_size - 0.025, drop_size, drop_dist))
        * present
        * smoothstep(0.4, 0.65, radius)
        * (1.0 - smoothstep(0.82, 0.95, radius));

    // Slightly denser center, same as before.
    let core = exp(-radius * radius * 5.0);
    var mask = max(max(body, streaks * 0.5), droplets * 0.9);
    mask = mask * (0.78 + core * 0.22);

    // Hard fade at the quad edge so nothing gets clipped square.
    mask = clamp(mask * (1.0 - smoothstep(0.88, 1.0, length(uv))), 0.0, 1.0);

    let base = pbr_input.material.base_color;
    pbr_input.material.base_color = vec4<f32>(base.rgb, base.a * mask);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

    var output: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        output.color = apply_pbr_lighting(pbr_input);
    } else {
        output.color = pbr_input.material.base_color;
    }
    output.color = main_pass_post_lighting_processing(pbr_input, output.color);
#ifdef OIT_ENABLED
    // Custom materials must join the same per-pixel resolve as StandardMaterial.
    let alpha_mode = pbr_input.material.flags & pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_RESERVED_BITS;
    if alpha_mode != pbr_types::STANDARD_MATERIAL_FLAGS_ALPHA_MODE_OPAQUE {
        oit_draw(vertex_output.position, output.color);
        discard;
    }
#endif
    return output;
}