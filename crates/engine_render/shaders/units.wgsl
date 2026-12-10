// Marcadores instanciados (ejércitos, puntos de ruta, destinos).
// Debe mantenerse sincronizado con `UnitInstance` y `UnitUniforms` en units.rs.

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
    @location(1) size_px: f32,
    @location(2) color: u32,
    @location(3) kind: u32,
}

struct VsOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) local: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) @interpolate(flat) kind: u32,
    @location(3) size_px: f32,
}

const KIND_ARMY: u32 = 0u;
const KIND_ARMY_SELECTED: u32 = 1u;
const KIND_PATH: u32 = 2u;
const KIND_DESTINATION: u32 = 3u;

fn srgb_to_linear(c: vec3<f32>) -> vec3<f32> {
    let lo = c / 12.92;
    let hi = pow((c + 0.055) / 1.055, vec3<f32>(2.4));
    return select(hi, lo, c <= vec3<f32>(0.04045));
}

@vertex
fn vs_main(@builtin(vertex_index) vi: u32, inst: Instance) -> VsOut {
    // Dos triángulos: (0,1,2) (2,1,3) sobre las esquinas de un cuadrado.
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0),
    );
    let corner = corners[vi];
    // Margen para el anillo de selección.
    let half = inst.size_px * 0.5 + 3.0;
    let screen = (inst.position - u.center) * u.zoom + u.viewport * 0.5 + corner * half;
    let ndc = vec2<f32>(screen.x / u.viewport.x * 2.0 - 1.0, 1.0 - screen.y / u.viewport.y * 2.0);

    var out: VsOut;
    out.clip = vec4<f32>(ndc, 0.0, 1.0);
    out.local = corner * half;
    let c = unpack4x8unorm(inst.color);
    out.color = vec4<f32>(srgb_to_linear(c.rgb), c.a);
    out.kind = inst.kind;
    out.size_px = inst.size_px;
    return out;
}

// Distancia con signo a un rectángulo redondeado centrado en el origen.
fn sd_round_box(p: vec2<f32>, half: vec2<f32>, r: f32) -> f32 {
    let q = abs(p) - half + vec2<f32>(r);
    return length(max(q, vec2<f32>(0.0))) + min(max(q.x, q.y), 0.0) - r;
}

fn coverage(d: f32) -> f32 {
    // Antialiasing de ~1 píxel.
    return clamp(0.5 - d, 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let half = in.size_px * 0.5;
    let ink = vec3<f32>(0.02, 0.02, 0.03);

    if (in.kind == KIND_PATH) {
        let d = length(in.local) - half;
        return vec4<f32>(mix(ink, in.color.rgb, coverage(d + 1.5)), coverage(d) * 0.9);
    }
    if (in.kind == KIND_DESTINATION) {
        let d = abs(length(in.local) - half) - 1.5;
        return vec4<f32>(in.color.rgb, coverage(d));
    }

    // Ejército: rectángulo redondeado con borde oscuro y franja central.
    let box = vec2<f32>(half, half * 0.7);
    let d = sd_round_box(in.local, box, 3.0);
    var color = mix(ink, in.color.rgb, coverage(d + 2.0));
    if (abs(in.local.y) < 1.0 && abs(in.local.x) < half - 4.0) {
        color = mix(color, ink, 0.6);
    }
    var alpha = coverage(d);
    if (in.kind == KIND_ARMY_SELECTED) {
        let ring = abs(d - 2.5) - 1.2;
        let gold = vec3<f32>(1.0, 0.85, 0.2);
        let c = coverage(ring);
        color = mix(color, gold, c);
        alpha = max(alpha, c);
    }
    return vec4<f32>(color, alpha);
}
