#import bevy_ui::ui_vertex_output::UiVertexOutput

struct Params {
    color_alpha: vec4<f32>,
}

@group(1) @binding(0) var<uniform> params: Params;

fn hash21(p: vec2<f32>) -> f32 {
    var q = fract(p * vec2<f32>(123.34, 456.21));
    q += dot(q, q + 45.32);
    return fract(q.x * q.y);
}

@fragment
fn fragment(in: UiVertexOutput) -> @location(0) vec4<f32> {
    let uv = in.uv * 2.0 - vec2<f32>(1.0);

    // Rounded-square distance: the vignette hugs the screen edges
    // instead of forming a circle that leaves the corners too bright or too dark.
    let a4 = pow(abs(uv), vec2<f32>(4.0));
    let dist = pow(a4.x + a4.y, 0.25);

    // 0 in the center, 1 at the edges.
    let vignette = smoothstep(0.55, 1.05, dist);

    // Faint full-screen tint so the hit still reads when you look at the center.
    let center_tint = 0.08;
    let shape = center_tint + (1.0 - center_tint) * vignette;

    // Tiny dither to prevent banding on the gradient.
    let dither = (hash21(in.position.xy) - 0.5) / 255.0;

    let alpha = clamp(params.color_alpha.a * (shape + dither), 0.0, 1.0);
    return vec4<f32>(params.color_alpha.rgb, alpha);
}