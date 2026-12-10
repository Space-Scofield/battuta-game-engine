// Partículas instanciadas (chispas, humo, estelas) en coordenadas de mundo.
// Debe mantenerse sincronizado con `ParticleInstance` en vfx.rs.
// Mezcla con alfa premultiplicado: las chispas devuelven alfa 0 y se suman
// (aditivo); el humo y las estelas tapan lo de debajo (alfa normal).

struct Uniforms {
    center: vec2<f32>,
    viewport: vec2<f32>,
    zoom: f32,
    _pad0: f32,
    _pad1: f32,
    _pad2: f32,
}

@group(0) @binding(0) var<uniform> u: Uniforms;

struct Instance {
    @location(0) position: vec2<f32>,
    @location(1) size: f32,
    @location(2) color: u32,
    @location(3) kind: u32,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
}

const KIND_SMOKE: u32 = 0u;
const KIND_SPARK: u32 = 1u;
const KIND_TRAIL: u32 = 2u;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vi];
    // Tamaño en unidades de mundo, con un mínimo de 2 px para que no parpadee.
    let half_px = max(inst.size * u.zoom, 2.0) * 0.5;
    let screen = (inst.position - u.center) * u.zoom + u.viewport * 0.5 + corner * half_px;
    let ndc = vec2<f32>(screen.x / u.viewport.x * 2.0 - 1.0, 1.0 - screen.y / u.viewport.y * 2.0);

    var out: VsOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.local = corner;
    let c = unpack4x8unorm(inst.color);
    out.color = vec4<f32>(srgb_to_linear(c.rgb), c.a);
    out.kind = inst.kind;
    return out;
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let r = length(in.local);
    if (r >= 1.0) {
        discard;
    }
    if (in.kind == KIND_SPARK) {
        // Núcleo brillante + halo: aditivo (alfa de salida 0).
        let glow = pow(1.0 - r, 2.2) + 0.6 * smoothstep(0.35, 0.0, r);
        return vec4<f32>(in.color.rgb * glow * in.color.a, 0.0);
    }
    var falloff: f32;
    if (in.kind == KIND_SMOKE) {
        falloff = (1.0 - r * r) * (1.0 - r * r); // borde muy suave
    } else {
        falloff = smoothstep(1.0, 0.6, r); // KIND_TRAIL: punto definido
    }
    let a = in.color.a * falloff;
    return vec4<f32>(in.color.rgb * a, a);
}
