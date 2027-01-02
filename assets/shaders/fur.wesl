// Shell fur (`game::fur`). Every furred box is drawn as a stack of shells;
// this runs on each. The box's faces carry UVs in blocks, so `shape.y`
// strands per block make a grid of whole pixels; each strand gets a length
// from a hash (clumped by `shape.z`), and a shell higher than a strand's
// length is cut away there, so the stack reads as hair. Roots are darkened by
// `shade.x`, tips lightened by `shade.y`; the outer shells sway `shade.z`
// pixels with `shade.w` (time), snapped to whole pixels.

import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> shape: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var<uniform> shade: vec4<f32>;

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(0.1031, 0.1030));
    let r = q + dot(q, q.yx + 33.33);
    return fract((r.x + r.y) * r.x);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    let h = shape.x;
    let seed = vec2<f32>(shape.w * 17.0, shape.w * 5.0);
    // Sway: upper shells slide a whole pixel or two, the tips most.
    let t = shade.w;
    let wave = sin(t * 1.7 + in.world_position.x * 0.9 + in.world_position.z * 0.6);
    let slide = floor(wave * shade.z * h * h + 0.5);
    let cell = floor(in.uv * shape.y) + vec2<f32>(slide, 0.0);
    if h > 0.0 {
        let own = hash(cell + seed);
        let clump = hash(floor(cell / 3.0) + seed + 71.0);
        let len = mix(0.3, 1.0, mix(own, clump, shape.z));
        if h > len {
            discard;
        }
    }
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // Darker at the roots, a touch lighter at the tips; a little noise per strand.
    let strand = 0.78 + 0.44 * hash(cell + seed + 13.0);
    let light = mix(1.0 - shade.x, 1.0 + shade.y, h) * strand;
    pbr_input.material.base_color = vec4<f32>(pbr_input.material.base_color.rgb * light, pbr_input.material.base_color.a);
    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}
