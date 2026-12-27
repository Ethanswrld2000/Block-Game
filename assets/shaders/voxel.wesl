// Block terrain shader: Bevy's standard PBR lighting and fog, but the base
// colour comes from the block texture array. Greedy-merged quads span many
// blocks, so the UVs run 0..size and `fract` repeats the tile per block.
// uv_b.x carries the texture layer (tile index in blocks.png) in its whole
// part and corner shading in its fraction (`chunk_mesh::pack_layer`); uv_b.y
// is how strongly the season tints the face (leaves 1, grass tops 0.5).
// The vertex colour is the baked light (`voxel::light`, `chunk_mesh`): red =
// sky light, green = torch light, 0..1. Sunlight and sky light are scaled by
// the sky level, so a sealed cave is dark at noon; torch light is added by the
// torch level. Bevy's point lights (a held torch, the Light spell) still light
// everything near them.

import bevy_pbr::render::{
    mesh_view_bindings::{view, globals},
    pbr_types::PbrInput,
    pbr_lighting as lighting,
    pbr_lighting::LAYER_BASE,
    clustered_forward as clustering,
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing, calculate_diffuse_color, calculate_F0_dielectric},
};

@group(constants::MATERIAL_BIND_GROUP) @binding(100) var block_textures: texture_2d_array<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(101) var block_sampler: sampler;
// rgb: the season's foliage colour; a: how far to lean towards it.
@group(constants::MATERIAL_BIND_GROUP) @binding(102) var<uniform> season: vec4<f32>;
// xy: wind direction (x, z); z: how hard (see voxel_vertex.wesl).
@group(constants::MATERIAL_BIND_GROUP) @binding(103) var<uniform> wind: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(104) var<uniform> atmos: Atmos;
// x: the glowcap's texture layer; y: how bright it glows (0 by day, 1 at night);
// z..=w: the Crystal Grove's glowing layers (crystals, moonpetals), faintly lit by day too.
@group(constants::MATERIAL_BIND_GROUP) @binding(107) var<uniform> plant_glow: vec4<f32>;
const MAGIC_DAY_GLOW: f32 = 0.12;
// Per tile index (four per vector): bits 0-9 first extra version, 10-13 how
// many versions with the base, bit 14 turn (`voxel::tiles::pack_variant`).
@group(constants::MATERIAL_BIND_GROUP) @binding(106) var<uniform> variants: array<vec4<u32>, 64>;

fn cell_hash(c: vec3<i32>) -> u32 {
    var h = (bitcast<u32>(c.x) * 73856093u) ^ (bitcast<u32>(c.y) * 19349663u) ^ (bitcast<u32>(c.z) * 83492791u);
    h = (h ^ (h >> 16u)) * 0x7feb352du;
    h = (h ^ (h >> 15u)) * 0x846ca68bu;
    return h ^ (h >> 16u);
}

// A quarter turn `r` times, around the middle of the tile.
fn turn(v: vec2<f32>, r: u32) -> vec2<f32> {
    switch r {
        case 1u: { return vec2<f32>(-v.y, v.x); }
        case 2u: { return -v; }
        case 3u: { return vec2<f32>(v.y, -v.x); }
        default: { return v; }
    }
}

// The block's tile, in this block's version and turn. Greedy quads span many
// blocks, so the block comes from the world position, and the mip level from
// the unbroken quad UVs (`fract` would jump a level at every block edge).
// A loose block (`fixed`: held or dropped) moves through the world, so it keeps
// the base tile unturned instead of flickering between versions.
fn sample_tile(base: u32, uv: vec2<f32>, world: vec3<f32>, normal: vec3<f32>, fixed: bool) -> vec4<f32> {
    var packed = variants[base / 4u][base % 4u];
    if fixed {
        packed = 0u;
    }
    let count = (packed >> 10u) & 15u;
    // Just inside the face: faces inside a block (a dug layer's top at half
    // height, chipped stone) sit on a half-block line, where `normal * 0.5`
    // would land on the boundary and flicker between two blocks' versions.
    let h = cell_hash(vec3<i32>(floor(world - normal * 0.02)));
    var layer = base;
    if count > 1u {
        let k = h % count;
        if k > 0u {
            layer = (packed & 1023u) + k - 1u;
        }
    }
    // Only tops and bottoms turn: side faces stay upright.
    var r = 0u;
    if ((packed >> 14u) & 1u) == 1u && abs(normal.y) > 0.5 {
        r = (h >> 20u) & 3u;
    }
    let p = turn(fract(uv) - vec2<f32>(0.5), r) + vec2<f32>(0.5);
    return textureSampleGrad(block_textures, block_sampler, p, layer, turn(dpdx(uv), r), turn(dpdy(uv), r));
}

// Torch light: colour and strength at full level (lux-like, before exposure).
const TORCH_RGB: vec3<f32> = vec3<f32>(1.0, 0.62, 0.3);
const TORCH_STRENGTH: f32 = 2200.0;
// What's left of sunlight and sky light with no sky light at all (0 = black).
const CAVE_FLOOR: f32 = 0.0;

// Light level 0..1 to brightness: falls off quickly away from full, so a few
// blocks into a cave mouth is already dim (level 8 is about a fifth).
fn level_brightness(l: f32) -> f32 {
    let x = clamp(l, 0.0, 1.0);
    return x / (4.0 - 3.0 * x);
}

// Light from Bevy's point lights on this fragment, with the exposure applied:
// the part of `apply_pbr_lighting` that isn't sun or sky, so it is kept out
// of the sky scaling. Set up the same way Bevy sets up its own loop.
fn point_lights(in: PbrInput) -> vec3<f32> {
    let base = in.material.base_color.rgb;
    let metallic = in.material.metallic;
    let pr = in.material.perceptual_roughness;
    let NdotV = max(dot(in.N, in.V), 0.0001);
    var li: lighting::LightingInput;
    li.layers[LAYER_BASE].NdotV = NdotV;
    li.layers[LAYER_BASE].N = in.N;
    li.layers[LAYER_BASE].R = reflect(-in.V, in.N);
    li.layers[LAYER_BASE].perceptual_roughness = pr;
    li.layers[LAYER_BASE].roughness = lighting::perceptualRoughnessToRoughness(pr);
    li.P = in.world_position.xyz;
    li.V = in.V;
    li.diffuse_color = calculate_diffuse_color(base, metallic, in.material.specular_transmission, in.material.diffuse_transmission);
    li.metallic = metallic;
    li.F0_dielectric = calculate_F0_dielectric(in.material.reflectance);
    li.F0_metallic = base;
    li.F_ab = lighting::F_AB(pr, NdotV);
    let view_z = dot(vec4<f32>(
        view.view_from_world[0].z,
        view.view_from_world[1].z,
        view.view_from_world[2].z,
        view.view_from_world[3].z
    ), in.world_position);
    let cluster_index = clustering::view_fragment_cluster_index(in.frag_coord.xy, view_z, in.is_orthographic);
    let ranges = clustering::unpack_clusterable_object_index_ranges(cluster_index);
    var sum = vec3<f32>(0.0);
    for (var i: u32 = ranges.first_point_light_index_offset; i < ranges.first_spot_light_index_offset; i = i + 1u) {
        sum += lighting::point_light(clustering::get_clusterable_object_id(i), &li, true, true);
    }
    return sum * view.exposure;
}

// A slow, gentle flicker of torch light, the same over a few blocks.
fn torch_flicker(world: vec3<f32>, t: f32) -> f32 {
    let c = floor(world / 3.0);
    let ph = c.x * 1.7 + c.y * 2.3 + c.z * 1.1;
    return 1.0 + 0.05 * sin(t * 7.0 + ph) + 0.03 * sin(t * 17.0 + ph * 1.9);
}

// --- Sky-matched fog and ground mist. Kept the same in voxel.wesl and
// lod.wesl; the horizon formula matches sky.wesl at the horizon. Fields: see
// `atmosphere::AtmosParams`.
struct Atmos {
    horizon: vec4<f32>,
    glow: vec4<f32>,
    sun: vec4<f32>,
    mist: vec4<f32>,
    light: vec4<f32>,
}

// The sky's colour at the horizon, looking along `dir`.
fn horizon_color(a: Atmos, dir: vec3<f32>) -> vec3<f32> {
    let flat = normalize(vec3<f32>(dir.x, 0.0, dir.z) + vec3<f32>(1e-5, 0.0, 0.0));
    let sun_flat = normalize(vec3<f32>(a.sun.x, 0.0, a.sun.z) + vec3<f32>(1e-5, 0.0, 0.0));
    let ft = max(dot(flat, sun_flat), 0.0);
    let toward = max(dot(flat, a.sun.xyz), 0.0);
    let col = a.horizon.rgb * (1.0 + a.mist.w * pow(toward, 5.0));
    let glow = a.sun.w * (pow(ft, 3.0) * 0.8 + pow(toward, 12.0) * 0.5);
    return mix(col, a.glow.rgb, clamp(glow, 0.0, 0.9));
}

fn mist_density(a: Atmos, y: f32) -> f32 {
    return a.mist.y * exp(-max(y - a.mist.x, 0.0) / a.mist.z);
}

// Fade `color` at `world` into the sky behind it, through haze and mist.
fn apply_atmosphere(a: Atmos, color: vec3<f32>, world: vec3<f32>, cam: vec3<f32>) -> vec3<f32> {
    let d = world - cam;
    let dist = length(d);
    let dir = d / max(dist, 1e-4);
    let haze = clamp((dist - a.horizon.w) / max(a.glow.w - a.horizon.w, 1.0), 0.0, 1.0);
    // Mist along the ray (Simpson's rule over the heights it passes through).
    let depth = dist / 6.0 * (mist_density(a, cam.y) + 4.0 * mist_density(a, 0.5 * (cam.y + world.y)) + mist_density(a, world.y));
    let mist = 1.0 - exp(-depth);
    let amount = 1.0 - (1.0 - haze) * (1.0 - mist);
    return mix(color, horizon_color(a, dir), amount);
}
// --- end of shared fog

// `apply_atmosphere`, with the haze and mist colour dimmed when the sky
// can't reach it: mist in a sealed cave is dark, not sky-coloured. The fog
// lies along the whole ray, so it is dark only if both ends are shut off
// (`lit` = sky light at the surface, `a.light.x` = at the camera); seen from
// outside, a far cave or overhang fades into bright fog like everything else.
fn apply_atmosphere_lit(a: Atmos, color: vec3<f32>, world: vec3<f32>, cam: vec3<f32>, lit: f32) -> vec3<f32> {
    let fogged = apply_atmosphere(a, color, world, cam);
    let clear = apply_atmosphere(a, vec3<f32>(0.0), world, cam);
    let fog_lit = max(lit, a.light.x);
    // `clear` is horizon * amount; take back the part the sky can't reach.
    return fogged - clear * (1.0 - fog_lit);
}

// Water surface. Only the lighting normal moves (greedy quads have too few
// corners to bend), so the sun's glints and the shading roll across the water.
//
// Waves run in fixed world directions; the wind only decides how tall each
// one is (those running with it grow, the rest calm down). Their speed comes
// from their length, as on real water (deep-water waves: speed = sqrt(g / k)),
// never from the wind, so a gale makes the water rough, not fast, and a
// turning wind never sweeps the pattern across the world. Each wave's
// frequency is rounded to repeat exactly over `WRAP` seconds, the length of
// Bevy's wrapped `globals.time`, so nothing jumps when it wraps.
const WAVES: i32 = 10;
const GRAVITY: f32 = 9.81;
const WRAP: f32 = 3600.0;

fn wave_angle(i: i32) -> f32 {
    // Spread round the compass, unevenly so no grid shows.
    return f32(i) * 2.39996 + 0.31;
}

// Returns the slope (d height / dx, d height / dz) at `p` (world x, z) and
// time `t`. `foot` is how far apart neighbouring pixels are on the water
// (blocks): waves shorter than that fade out instead of shimmering.
fn water_slope(p: vec2<f32>, t: f32, foot: f32) -> vec2<f32> {
    let w = normalize(wind.xy + vec2<f32>(1e-4, 0.0));
    // How hard it blows (0.08 calm .. 1.3 in a gusting gale).
    let strength = clamp(wind.z, 0.0, 1.3);
    // Still air leaves a faint, even shiver; wind builds steeper waves.
    let rough = 0.35 + 0.65 * strength;
    let lens = array<f32, 10>(5.3, 3.7, 2.9, 2.1, 1.6, 1.15, 0.85, 0.62, 0.47, 0.36);
    // Steepness (height * k) of each: longer waves are gentler.
    let steep = array<f32, 10>(0.10, 0.10, 0.09, 0.085, 0.075, 0.065, 0.055, 0.045, 0.04, 0.035);
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < WAVES; i++) {
        let a = wave_angle(i);
        let d = vec2<f32>(cos(a), sin(a));
        let k = 6.2831853 / lens[i];
        let omega = round(sqrt(GRAVITY * k) * WRAP / 6.2831853) * 6.2831853 / WRAP;
        // With the wind: full height; across it: a little; against it: almost none.
        // The longer waves need wind to grow; the short ripples are always about.
        let along = max(dot(d, w), 0.0);
        let fine = f32(i) / f32(WAVES - 1);
        let grown = mix(along * along * strength * 1.6, 0.25 + 0.75 * along, fine * 0.6 + 0.2);
        // Too short to see from here: fade out.
        let seen = 1.0 - smoothstep(0.25, 0.6, foot * k / 6.2831853);
        let phase = dot(d, p) * k - t * omega + f32(i) * 1.7;
        // A sharper crest than a sine (a cheap Gerstner look).
        let c = cos(phase);
        slope += d * (c * (1.0 + 0.35 * sin(phase))) * steep[i] * grown * seen;
    }
    let s = slope * rough;
    // Keep the steepest faces believable.
    return s * min(1.0, 0.55 / max(length(s), 1e-4));
}

// Rings spreading from where the player or a creature waded or splashed (`wakes::Wakes`).
// Each ring travels outwards at a ripple's speed, widens and dies away; a line
// of them behind a moving body adds up to a V-shaped wake.
@group(constants::MATERIAL_BIND_GROUP) @binding(108) var<uniform> wakes: array<vec4<f32>, 64>;

fn wake_slope(world: vec3<f32>) -> vec2<f32> {
    var slope = vec2<f32>(0.0);
    for (var i = 0; i < 32; i++) {
        let d = wakes[i * 2];
        if d.w <= 0.0 {
            continue;
        }
        // Only on the surface the player was in.
        let y = wakes[i * 2 + 1].x;
        if world.y < y - 0.8 || world.y > y + 2.4 {
            continue;
        }
        let rel = world.xz - d.xy;
        let r = length(rel);
        let age = d.z;
        let front = 0.25 + age * 1.1;
        if r > front + 0.6 {
            continue;
        }
        // A short train of crests just inside the front, fading with age and spread.
        let width = 0.3 + 0.25 * age;
        let behind = front - r;
        let env = exp(-behind * behind / (width * width)) * exp(-age * 1.1) / (1.0 + 0.6 * r);
        let k = 6.2831853 / (0.45 + 0.2 * age);
        let h = cos(behind * k) * env * d.w * 0.35;
        slope += (rel / max(r, 1e-3)) * h;
    }
    return slope;
}

// Water tops sit 0.12 below the block (`chunk_mesh`); ice tops don't.
fn is_water_top(world: vec3<f32>, normal: vec3<f32>, alpha: f32) -> bool {
    let f = fract(world.y);
    return alpha < 0.98 && normal.y > 0.9 && f > 0.86 && f < 0.9;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);
    // How many blocks of water one pixel spans (for fading tiny waves far off).
    let foot = length(fwidth(in.world_position.xz));

    let layer = u32(floor(in.uv_b.x));
    // Corner shading: 0 in the open, 1 deep in a crease.
    let crease = clamp((fract(in.uv_b.x) - 0.05) / 0.9, 0.0, 1.0);
    // Chunk meshes keep the fraction at 0.05 or more (`chunk_mesh::pack_layer`);
    // loose blocks (`hands::block_mesh`) keep it at 0.01 (`LOOSE_LAYER`; a bare 0
    // can come through as 0.9999 and pick the wrong tile).
    let fixed = fract(in.uv_b.x) < 0.025;
    let texel = sample_tile(layer, in.uv, in.world_position.xyz, in.world_normal, fixed);
    // Cut-out for leaves and plants (alpha 0); water and ice keep their alpha
    // and are drawn by the blended material.
    if texel.a < 0.1 {
        discard;
    }
    var rgb = texel.rgb;
    // Leaves (uv_b.y = 1) and grass tops (0.5) take the season's colour,
    // keeping their shading.
    if (in.uv_b.y > 0.25) {
        let luma = dot(rgb, vec3<f32>(0.3, 0.55, 0.15));
        rgb = mix(rgb, season.rgb * luma * 2.4, season.a * in.uv_b.y);
    }
    // Creases go darker: a little for direct light (the classic block look),
    // more for sky light, which a crease really does shut out.
    rgb *= 1.0 - 0.35 * crease;
    // (The base colour is white; with light baked in, Bevy has put the vertex colour here.)
    pbr_input.material.base_color = vec4<f32>(rgb, texel.a);
    pbr_input.diffuse_occlusion *= vec3<f32>(1.0 - 0.6 * crease);
    // Baked light: (sky, torch). Meshes without it (a held block) are in the open.
    var baked = vec2<f32>(1.0, 0.0);
@if(VERTEX_COLORS) {
    baked = in.color.rg;
}
    let sky_light = mix(CAVE_FLOOR, 1.0, level_brightness(baked.x));
    // Glowcaps light up at night (bloom picks the glow up), whatever the light.
    var glow = vec3<f32>(0.0);
    if plant_glow.y > 0.0 && plant_glow.x >= 0.0 && layer == u32(plant_glow.x) {
        glow = rgb * 3.0 * plant_glow.y * texel.a;
    }
    // Crystal Grove crystals and moonpetals: a faint glow by day, bright at night.
    if plant_glow.z >= 0.0 && layer >= u32(plant_glow.z) && layer <= u32(plant_glow.w) {
        glow = rgb * 2.4 * max(plant_glow.y, MAGIC_DAY_GLOW) * texel.a;
    }
    let water = is_water_top(in.world_position.xyz, in.world_normal, texel.a);
    var wave_n = vec3<f32>(0.0, 1.0, 0.0);
    if water {
        let slope = water_slope(in.world_position.xz, globals.time, foot) + wake_slope(in.world_position.xyz);
        wave_n = normalize(vec3<f32>(-slope.x, 1.0, -slope.y));
        pbr_input.N = select(-wave_n, wave_n, is_front);
        pbr_input.world_normal = pbr_input.N;
    }

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);
    // Sun and sky by the sky level; point lights as they are; torches by the torch level.
    let points = point_lights(pbr_input);
    let torch = rgb * TORCH_RGB * TORCH_STRENGTH * level_brightness(baked.y) * torch_flicker(in.world_position.xyz, globals.time)
        * (1.0 - 0.5 * crease) * view.exposure * texel.a;
    out.color = vec4<f32>((out.color.rgb - points) * sky_light + points + torch + glow, out.color.a);
    // Tonemapping and the like (Bevy's fog is off for this material).
    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    if water && is_front {
        // The sky mirrored in the moving surface, more at grazing angles, and
        // the sun glinting off the wave faces turned towards it.
        let v = normalize(in.world_position.xyz - view.world_position.xyz);
        let r = reflect(v, wave_n);
        let fresnel = 0.04 + 0.96 * pow(1.0 - max(dot(-v, wave_n), 0.0), 5.0);
        let sky = horizon_color(atmos, vec3<f32>(r.x, 0.0, r.z));
        let glint = pow(max(dot(r, normalize(atmos.sun.xyz)), 0.0), 180.0) * 2.0 * max(atmos.sun.y, 0.0);
        let rgb = mix(out.color.rgb, sky, clamp(fresnel * 0.7, 0.0, 0.6)) + vec3<f32>(glint);
        out.color = vec4<f32>(rgb, max(out.color.a, clamp(fresnel, 0.0, 1.0)));
    }
    out.color = vec4<f32>(apply_atmosphere_lit(atmos, out.color.rgb, in.world_position.xyz, view.world_position.xyz, sky_light), out.color.a);
    return out;
}
