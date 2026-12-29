struct Uniforms {
    model_view_proj: mat4x4<f32>,
    time: f32,
    progress: f32, // 0.0 = fully visible, 1.0 = fully absorbed/gone
};

@group(0) @binding(0) var<uniform> uniforms: Uniforms;
@group(0) @binding(1) var player_texture: texture_2d<f32>;
@group(0) @binding(2) var texture_sampler: sampler;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) normal: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) view_pos: vec3<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    
    // Center-based coordinates for wormhole pull
    var centered_pos = in.position;
    let p = uniforms.progress;
    
    // Pull vertices toward the center (0,0,0) as progress approaches 1.0
    let pull_factor = smoothstep(0.0, 1.0, p);
    centered_pos = mix(centered_pos, vec3<f32>(0.0, centered_pos.y, 0.0), pull_factor * 0.8);
    
    // Scale down to a single point at the peak of the animation
    let scale = max(0.0, 1.0 - p);
    let scaled_pos = centered_pos * scale;

    out.clip_position = uniforms.model_view_proj * vec4<f32>(scaled_pos, 1.0);
    out.uv = in.uv;
    out.view_pos = scaled_pos;
    
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let p = uniforms.progress;
    
    // Shift UVs toward center for a swirling vortex effect
    let center = vec2<f32>(0.5, 0.5);
    var uv_offset = in.uv - center;
    let dist = length(uv_offset);
    
    // Rotate coordinates based on distance and time for the wormhole swirl
    let angle = uniforms.time * 5.0 + (1.0 / (dist + 0.1)) * p * 2.0;
    let cos_a = cos(angle);
    let sin_a = sin(angle);
    let rotation_matrix = mat2x2<f32>(cos_a, -sin_a, sin_a, cos_a);
    
    let swirl_uv = center + (rotation_matrix * uv_offset) * (1.0 + p * 0.5);
    
    // Sample texture with swirling coordinates
    var tex_color = textureSample(player_texture, texture_sampler, swirl_uv);
    
    // Create an energy glow ring (wormhole rim)
    let ring = smoothstep(0.3, 0.4, dist) - smoothstep(0.4, 0.5, dist);
    let glow_color = vec4<f32>(0.2, 0.8, 2.0, 1.0) * ring * p * 3.0;
    
    // Dissolve / fade out player pixels near the end of the animation
    let alpha_mask = step(dist, 0.5 * (1.0 - p * 0.5));
    
    var final_color = (tex_color * alpha_mask) + glow_color;
    final_color.a = max(tex_color.a * alpha_mask.a, ring * p);
    
    return final_color;
}