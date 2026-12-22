// A blue flame portal (`game::portal`), drawn on a quad: a ring of blue
// fire whose tongues lick outward, round a dark swirling hole. Snapped to a
// pixel grid so it sits with the block art.
//
// look: x = how far open (0..1, a touch over as it snaps open), y = the clock
// (seconds), z = pixels across the quad, w = a seed (so portals differ).

import bevy_pbr::render::forward_io::{VertexOutput, FragmentOutput};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var<uniform> look: vec4<f32>;

fn hash(p: vec2<f32>) -> f32 {
    let q = fract(p * vec2<f32>(123.34, 456.21));
    let r = q + dot(q, q + 45.32);
    return fract(r.x * r.y);
}

fn noise(p: vec2<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = hash(i);
    let b = hash(i + vec2<f32>(1.0, 0.0));
    let c = hash(i + vec2<f32>(0.0, 1.0));
    let d = hash(i + vec2<f32>(1.0, 1.0));
    return mix(mix(a, b, u.x), mix(c, d, u.x), u.y);
}

fn fbm(p0: vec2<f32>) -> f32 {
    var p = p0;
    var s = 0.0;
    var a = 0.5;
    for (var i = 0; i < 4; i++) {
        s += a * noise(p);
        p = p * 2.03 + vec2<f32>(1.7, 9.2);
        a *= 0.5;
    }
    return s;
}

fn spin(p: vec2<f32>, a: f32) -> vec2<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec2<f32>(c * p.x - s * p.y, s * p.x + c * p.y);
}

@fragment
fn fragment(in: VertexOutput) -> FragmentOutput {
    let open = max(look.x, 0.0);
    let t = look.y;
    let n = max(look.z, 8.0);
    // -1..1 across the quad, snapped to its pixels.
    let p = ((floor(in.uv * n) + 0.5) / n) * 2.0 - 1.0;
    let r = length(p);
    let dir = p / max(r, 0.0001);
    let ring = 0.62 * open;

    // Flame tongues: noise sampled round the circle (no seam), rising outward.
    let flick = fbm(dir * 2.6 + vec2<f32>(look.w, t * 1.7));
    let lick = fbm(dir * 5.0 + vec2<f32>(-t * 2.3, look.w));
    let tall = (0.1 + 0.3 * flick + 0.12 * lick) * open;
    let d = r - ring;
    let outer = clamp(1.0 - d / max(tall, 0.001), 0.0, 1.0);
    let inner = clamp(1.0 + d / (0.09 * max(open, 0.05)), 0.0, 1.0);
    var flame = select(inner, outer, d > 0.0);
    // Ragged edges: bits of flame break off as they climb.
    flame *= smoothstep(0.15, 0.55, fbm(p * 6.0 + vec2<f32>(0.0, -t * 3.0)) + flame * 0.5);
    flame = clamp(flame, 0.0, 1.0);

    // The hole: deep blue, violet and green, swirling in.
    let sw = fbm(spin(p, t * 1.4 + r * 5.0) * 3.2 + vec2<f32>(look.w));
    let hole = select(0.0, 1.0, r < ring) * smoothstep(0.0, 0.25, open);
    var hole_col = mix(vec3<f32>(0.01, 0.02, 0.07), vec3<f32>(0.12, 0.05, 0.32), sw);
    hole_col += vec3<f32>(0.0, 0.25, 0.18) * pow(sw, 4.0) * 2.0;
    hole_col += vec3<f32>(0.2, 0.45, 1.0) * pow(1.0 - r / max(ring, 0.001), 6.0) * 0.6;

    // Fire: deep blue at the tips, cyan, then near white at the hottest.
    var fire = mix(vec3<f32>(0.05, 0.18, 1.0), vec3<f32>(0.25, 0.75, 1.0), smoothstep(0.2, 0.7, flame));
    fire = mix(fire, vec3<f32>(0.85, 0.97, 1.0), smoothstep(0.8, 1.0, flame));
    fire *= 3.2;
    // Stepped, like pixel art.
    let f = floor(flame * 5.0) / 5.0;

    let a = max(select(0.0, 1.0, f > 0.0), hole * 0.88);
    let col = select(hole_col, fire, f > 0.0);
    if (a <= 0.01) {
        discard;
    }
    var out: FragmentOutput;
    out.color = vec4<f32>(col, a);
    return out;
}
