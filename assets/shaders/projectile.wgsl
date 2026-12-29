#import bevy_pbr::{
    pbr_types,
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    forward_io::{Vertex, VertexOutput, FragmentOutput},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
    mesh_functions,
    view_transformations::position_world_to_clip,
    mesh_view_bindings::{view, globals},
}

const TAU: f32 = 6.2831853;
const TAIL_LEN: f32 = 4.0;   // tail length, in head radii
const WIGGLE: f32 = 0.6;     // sideways sway, in head radii
const GLOW_COLOR: vec3<f32> = vec3<f32>(1.0, 0.25, 0.1);

@vertex
fn vertex(v: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let t = globals.time;

    // The tail points along local +X. b is 0 on the front half and equator,
    // rising to 1 at the back pole, which becomes the tail tip.
    let r = max(length(v.position), 0.0001);
    let b = clamp(v.position.x / r, 0.0, 1.0);

    var p = v.position;
    p.x += b * TAIL_LEN * r;               // pull the back half out into a tail
    let squeeze = pow(1.0 - b, 0.8);       // thick at the head, a point at the tip
    p.y *= squeeze;
    p.z *= squeeze;

    // Wiggle: none at the head, growing toward the tip, travelling backward.
    let phase = b * 9.0 - t * 12.0;
    p.z += sin(phase) * WIGGLE * r * b * b;
    p.y += sin(phase * 0.8 + 1.3) * 0.15 * r * b * b;

    // Tilt the back normals sideways so the tail shades like a cone.
    var n = v.normal;
    n.x *= 1.0 - b;
    n = normalize(n);

    let world_from_local = mesh_functions::get_world_from_local(v.instance_index);
    out.world_position = mesh_functions::mesh_position_local_to_world(world_from_local, vec4<f32>(p, 1.0));
    out.position = position_world_to_clip(out.world_position.xyz);
    out.world_normal = mesh_functions::mesh_normal_local_to_world(n, v.instance_index);
    out.uv = vec2<f32>(v.uv.x, b); // uv.y now means tail position: 0 head, 1 tip
#ifdef VERTEX_OUTPUT_INSTANCE_INDEX
    out.instance_index = v.instance_index;
#endif
    return out;
}

#ifdef OIT_ENABLED
#import bevy_core_pipeline::oit::oit_draw
#endif

@fragment
fn fragment(vertex_output: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    let t = globals.time;
    let angle = vertex_output.uv.x * TAU;
    let tail = vertex_output.uv.y;
    let heat = 1.0 - tail;

    let pulse = 0.75 + 0.25 * sin(angle * 5.0 + tail * 10.0 - t * 3.0);
    let streak = smoothstep(0.72, 0.96, sin(angle * 9.0 + tail * 16.0 - t * 4.0) * 0.5 + 0.5);

    // Rim glow keeps the whole shape visible against dark floors.
    let n_dot_v = clamp(dot(normalize(pbr_input.N), normalize(pbr_input.V)), 0.0, 1.0);
    let rim = pow(1.0 - n_dot_v, 2.5);

    let bands = 0.88 + 0.12 * sin(tail * 40.0 - t * 20.0);
    let flicker = 0.92 + 0.08 * sin(t * 14.0);
    var glow = GLOW_COLOR * (0.5 + rim * 1.6) + vec3<f32>(0.12) * streak;
    glow = mix(glow, vec3<f32>(1.0, 0.85, 0.6), heat * heat * 0.5); // white-hot near the head
    glow *= (1.0 + heat * 0.6) * bands * flicker;
    glow *= 1.0 - smoothstep(0.75, 1.0, tail) * 0.7;                // fade toward the tip

    let base = pbr_input.material.base_color;
    pbr_input.material.base_color = vec4<f32>(base.rgb * (0.72 + pulse * 0.28), base.a);
    pbr_input.material.base_color = alpha_discard(pbr_input.material, pbr_input.material.base_color);

    var output: FragmentOutput;
    if (pbr_input.material.flags & STANDARD_MATERIAL_FLAGS_UNLIT_BIT) == 0u {
        pbr_input.material.emissive = vec4<f32>(
            pbr_input.material.emissive.rgb + glow,
            pbr_input.material.emissive.a,
        );
        output.color = apply_pbr_lighting(pbr_input);
    } else {
        output.color = vec4<f32>(pbr_input.material.base_color.rgb + glow, pbr_input.material.base_color.a);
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