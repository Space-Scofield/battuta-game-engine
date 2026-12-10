// Mapa de provincias: textura de ids + datos por provincia.
// Debe mantenerse sincronizado con `Uniforms` y `ProvinceVisual` en map.rs.

struct Uniforms {
    center: vec2<f32>,
    viewport: vec2<f32>,
    background: vec3<f32>,
    zoom: f32,
    map_size: vec2<u32>,
    hover: u32,
    selected: u32,
    province_border_px: f32,
    group_border_px: f32,
    province_border_min_zoom: f32,
    _pad: f32,
}

struct ProvinceVisual {
    color: u32,
    group: u32,
}

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(0) @binding(1) var ids: texture_2d<u32>;
@group(0) @binding(2) var<storage, read> provinces: array<ProvinceVisual>;

const NONE: u32 = 0xFFFFFFFFu;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    // Triángulo que cubre toda la pantalla.
    let uv = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(uv * 2.0 - 1.0, 0.0, 1.0);
}

fn province_at(world: vec2<f32>) -> u32 {
    let max_texel = vec2<i32>(u.map_size) - vec2<i32>(1, 1);
    let texel = clamp(vec2<i32>(floor(world)), vec2<i32>(0, 0), max_texel);
    return textureLoad(ids, texel, 0).r;
}

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

// `true` si alguna de las 4 muestras a distancia `d` (en mundo) es otra provincia.
fn differs_id(world: vec2<f32>, d: f32, id: u32) -> bool {
    return province_at(world + vec2<f32>(d, 0.0)) != id
        || province_at(world - vec2<f32>(d, 0.0)) != id
        || province_at(world + vec2<f32>(0.0, d)) != id
        || province_at(world - vec2<f32>(0.0, d)) != id;
}

fn differs_group(world: vec2<f32>, d: f32, group: u32) -> bool {
    return provinces[province_at(world + vec2<f32>(d, 0.0))].group != group
        || provinces[province_at(world - vec2<f32>(d, 0.0))].group != group
        || provinces[province_at(world + vec2<f32>(0.0, d))].group != group
        || provinces[province_at(world - vec2<f32>(0.0, d))].group != group;
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let world = u.center + (frag.xy - u.viewport * 0.5) / u.zoom;
    let size = vec2<f32>(u.map_size);
    if (any(world < vec2<f32>(0.0)) || any(world >= size)) {
        return vec4<f32>(u.background, 1.0);
    }

    let id = province_at(world);
    let p = provinces[id];
    var color = srgb_to_linear(unpack4x8unorm(p.color).rgb);

    if (id == u.hover) {
        color = mix(color, vec3<f32>(1.0), 0.25);
    }

    // Fronteras con grosor constante en pantalla: muestreamos a `px / zoom`
    // unidades de mundo, que equivalen a `px` píxeles de pantalla.
    let px = 1.0 / u.zoom;
    let fade = smoothstep(u.province_border_min_zoom, u.province_border_min_zoom * 2.0, u.zoom);
    if (fade > 0.0 && differs_id(world, u.province_border_px * px, id)) {
        color = mix(color, color * 0.55, fade);
    }
    if (u.group_border_px > 0.0) {
        if (differs_group(world, u.group_border_px * px, p.group)) {
            color = vec3<f32>(0.02, 0.02, 0.03);
        }
    }

    if (id == u.selected) {
        if (differs_id(world, 2.0 * px, id)) {
            color = vec3<f32>(1.0, 0.85, 0.2);
        } else {
            color = mix(color, vec3<f32>(1.0, 0.9, 0.4), 0.2);
        }
    }
    return vec4<f32>(color, 1.0);
}
