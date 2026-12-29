#import bevy_pbr::{
    pbr_types,
    pbr_functions::alpha_discard,
    pbr_fragment::pbr_input_from_standard_material,
}

struct WallExtension {
    fade_origin_and_view: vec4<f32>,
};

@group(#{MATERIAL_BIND_GROUP}) @binding(100)
var<uniform> wall_extension: WallExtension;

#ifdef PREPASS_PIPELINE
#import bevy_pbr::{
    prepass_io::{VertexOutput, FragmentOutput},
    pbr_deferred_functions::deferred_output,
}
#else
#import bevy_pbr::{
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    pbr_types::STANDARD_MATERIAL_FLAGS_UNLIT_BIT,
}
#endif

#ifdef OIT_ENABLED
#import bevy_core_pipeline::oit::oit_draw
#endif

@fragment
fn fragment(
    vertex_output: VertexOutput,
    @builtin(front_facing) is_front: bool,
) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(vertex_output, is_front);
    pbr_input.material.base_color = alpha_discard(
        pbr_input.material,
        pbr_input.material.base_color,
    );

    let fade_origin = wall_extension.fade_origin_and_view.xy;
    let toward_camera = normalize(wall_extension.fade_origin_and_view.zw);
    let wall_offset = pbr_input.world_position.xz - fade_origin;
    let wall_distance = length(wall_offset);
    let in_front = smoothstep(0.2, 0.65, dot(normalize(wall_offset), toward_camera));
    let near_player = 1.0 - smoothstep(1.5, 7.0, wall_distance);
    pbr_input.material.base_color.a *= 1.0 - 0.78 * in_front * near_player;

    let row = floor(vertex_output.uv.y * 4.0);
    let stagger = select(0.0, 0.5, fract(row * 0.5) > 0.25);
    let x_coord = fract(vertex_output.uv.x * 2.0 + stagger);
    let y_coord = fract(vertex_output.uv.y * 4.0);
    let x_edge = min(x_coord, 1.0 - x_coord);
    let y_edge = min(y_coord, 1.0 - y_coord);
    let mortar = max(
        1.0 - smoothstep(0.015, 0.035, x_edge),
        1.0 - smoothstep(0.015, 0.035, y_edge),
    );
    let wall_color = pbr_input.material.base_color;
    pbr_input.material.base_color = vec4<f32>(
        wall_color.rgb * (1.0 - mortar * 0.12),
        wall_color.a,
    );

#ifdef PREPASS_PIPELINE
    return deferred_output(vertex_output, pbr_input);
#else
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
#endif
}
