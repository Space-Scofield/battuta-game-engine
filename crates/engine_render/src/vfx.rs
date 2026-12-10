//! Efectos visuales del mapa: chispas de combate, humo y estelas.
//!
//! [`VfxLayer`] es un *pool* preasignado de partículas en coordenadas de
//! mundo, actualizado con el `dt` del frame de render (no con el reloj de
//! simulación: son pura presentación y su aleatoriedad no necesita ser
//! determinista). Al llenarse, las partículas nuevas se descartan en lugar
//! de reasignar memoria. [`VfxRenderer`] las dibuja todas en un único draw
//! call instanciado.

use bytemuck::{Pod, Zeroable};

use crate::camera::Camera2D;
use crate::instanced::QuadBatch;

/// Límite por defecto de partículas vivas.
pub const DEFAULT_MAX_PARTICLES: usize = 2_000;

/// Aspecto de una partícula (debe coincidir con `vfx.wgsl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub enum ParticleKind {
    Smoke = 0,
    /// Aditiva: brilla sobre lo que hay debajo.
    Spark = 1,
    Trail = 2,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Particle {
    pub position: [f32; 2],
    pub velocity: [f32; 2],
    /// Aceleración constante (p. ej. el humo sube: y negativa).
    pub acceleration: [f32; 2],
    /// Frenado proporcional a la velocidad (1/s).
    pub drag: f32,
    pub age: f32,
    pub life: f32,
    /// Diámetro en unidades de mundo al nacer y al morir.
    pub size: [f32; 2],
    /// RGBA sRGB al nacer y al morir.
    pub color: [[u8; 4]; 2],
    pub kind: ParticleKind,
}

impl Particle {
    fn t(&self) -> f32 {
        (self.age / self.life).clamp(0.0, 1.0)
    }

    fn instance(&self) -> ParticleInstance {
        let t = self.t();
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        let c = |i: usize| lerp(f32::from(self.color[0][i]), f32::from(self.color[1][i])) as u32;
        ParticleInstance {
            position: self.position,
            size: lerp(self.size[0], self.size[1]),
            color: c(0) | c(1) << 8 | c(2) << 16 | c(3) << 24,
            kind: self.kind as u32,
            _pad: 0,
        }
    }
}

/// Instancia de GPU (24 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Pod, Zeroable)]
pub struct ParticleInstance {
    pub position: [f32; 2],
    pub size: f32,
    pub color: u32,
    pub kind: u32,
    pub _pad: u32,
}

/// Pool de partículas y emisores de alto nivel.
#[derive(Debug, Clone)]
pub struct VfxLayer {
    particles: Vec<Particle>,
    max: usize,
    rng: u32,
    dropped: u64,
}

impl Default for VfxLayer {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_PARTICLES)
    }
}

impl VfxLayer {
    /// Reserva de una vez memoria para `max` partículas.
    #[must_use]
    pub fn new(max: usize) -> Self {
        Self {
            particles: Vec::with_capacity(max),
            max,
            rng: 0x2545_F491,
            dropped: 0,
        }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.particles.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.particles.is_empty()
    }

    #[must_use]
    pub fn max(&self) -> usize {
        self.max
    }

    /// Partículas descartadas por pool lleno desde el inicio.
    #[must_use]
    pub fn dropped(&self) -> u64 {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.particles.clear();
    }

    /// Añade una partícula; `false` si el pool está lleno.
    pub fn spawn(&mut self, particle: Particle) -> bool {
        if self.particles.len() >= self.max {
            self.dropped += 1;
            return false;
        }
        self.particles.push(particle);
        true
    }

    /// Integra y elimina las partículas muertas (sin reasignar).
    pub fn update(&mut self, dt: f32) {
        let dt = dt.clamp(0.0, 0.25);
        let mut i = 0;
        while i < self.particles.len() {
            let p = &mut self.particles[i];
            p.age += dt;
            if p.age >= p.life {
                self.particles.swap_remove(i);
                continue;
            }
            let damp = (1.0 - p.drag * dt).max(0.0);
            for k in 0..2 {
                p.velocity[k] = (p.velocity[k] + p.acceleration[k] * dt) * damp;
                p.position[k] += p.velocity[k] * dt;
            }
            i += 1;
        }
    }

    /// Vuelca las instancias de GPU: primero lo opaco (humo, estelas) y
    /// encima las chispas.
    pub fn write_instances(&self, out: &mut Vec<ParticleInstance>) {
        out.clear();
        out.extend(
            self.particles
                .iter()
                .filter(|p| p.kind != ParticleKind::Spark)
                .map(Particle::instance),
        );
        out.extend(
            self.particles
                .iter()
                .filter(|p| p.kind == ParticleKind::Spark)
                .map(Particle::instance),
        );
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 17;
        self.rng ^= self.rng << 5;
        self.rng as f32 / u32::MAX as f32
    }

    fn rand_signed(&mut self) -> f32 {
        self.rand() * 2.0 - 1.0
    }

    /// Número de partículas a emitir con una tasa `rate`/s durante `dt`,
    /// tratando la parte fraccionaria como probabilidad.
    fn count(&mut self, rate: f32, dt: f32) -> u32 {
        let n = (rate * dt).max(0.0);
        n as u32 + u32::from(self.rand() < n.fract())
    }

    /// Destellos de combate y artillería en un punto (`radius` en unidades
    /// de mundo): chispas que salen despedidas y un fogonazo pulsante.
    pub fn emit_battle(&mut self, at: [f32; 2], radius: f32, intensity: f32, dt: f32) {
        for _ in 0..self.count(40.0 * intensity, dt) {
            let center = [
                at[0] + self.rand_signed() * radius,
                at[1] + self.rand_signed() * radius * 0.7,
            ];
            let angle = self.rand() * std::f32::consts::TAU;
            let speed = 10.0 + self.rand() * 30.0;
            let hot = [255, 200 + (self.rand() * 55.0) as u8, 90, 255];
            let particle = Particle {
                position: center,
                velocity: [angle.cos() * speed, angle.sin() * speed - 8.0],
                acceleration: [0.0, 25.0],
                drag: 2.5,
                age: 0.0,
                life: 0.35 + self.rand() * 0.35,
                size: [2.5 + self.rand() * 2.0, 0.6],
                color: [hot, [255, 70, 20, 0]],
                kind: ParticleKind::Spark,
            };
            self.spawn(particle);
        }
        // Fogonazos de artillería, más espaciados.
        for _ in 0..self.count(3.0 * intensity, dt) {
            let p = [
                at[0] + self.rand_signed() * radius,
                at[1] + self.rand_signed() * radius * 0.7,
            ];
            let particle = Particle {
                position: p,
                velocity: [0.0, 0.0],
                acceleration: [0.0, 0.0],
                drag: 0.0,
                age: 0.0,
                life: 0.22,
                size: [6.0, 16.0],
                color: [[255, 240, 190, 255], [255, 120, 40, 0]],
                kind: ParticleKind::Spark,
            };
            self.spawn(particle);
        }
    }

    /// Columna de humo ascendente que se ensancha y se desvanece.
    pub fn emit_smoke(&mut self, at: [f32; 2], intensity: f32, dt: f32) {
        for _ in 0..self.count(10.0 * intensity, dt) {
            let grey = 60 + (self.rand() * 40.0) as u8;
            let particle = Particle {
                position: [
                    at[0] + self.rand_signed() * 3.0,
                    at[1] + self.rand_signed() * 2.0,
                ],
                velocity: [3.0 + self.rand_signed() * 3.0, -8.0 - self.rand() * 6.0],
                acceleration: [2.0, -2.0], // deriva con el viento y sigue subiendo
                drag: 0.3,
                age: 0.0,
                life: 2.5 + self.rand() * 1.5,
                size: [4.0, 18.0 + self.rand() * 8.0],
                color: [
                    [grey, grey, grey, 150],
                    [grey + 40, grey + 40, grey + 40, 0],
                ],
                kind: ParticleKind::Smoke,
            };
            self.spawn(particle);
        }
    }

    /// Estela de movimiento desde `from` (último punto de estela dejado)
    /// hacia `to` (posición actual): deja un punto cada `spacing` unidades de
    /// mundo recorridas y devuelve el nuevo "último punto". Si se ha avanzado
    /// menos de `spacing` no emite nada y devuelve `from`, así que la
    /// densidad de la estela no depende de los FPS.
    pub fn emit_trail(
        &mut self,
        from: [f32; 2],
        to: [f32; 2],
        rgb: [u8; 3],
        spacing: f32,
        width: f32,
    ) -> [f32; 2] {
        let d = [to[0] - from[0], to[1] - from[1]];
        let len = d[0].hypot(d[1]);
        if spacing <= 0.0 || len < spacing {
            return from;
        }
        // Saltos grandes (teletransporte, nueva partida) no dejan estela.
        if len > spacing * 64.0 {
            return to;
        }
        let steps = (len / spacing) as u32;
        let unit = [d[0] / len * spacing, d[1] / len * spacing];
        let mut last = from;
        for _ in 0..steps {
            last = [last[0] + unit[0], last[1] + unit[1]];
            let particle = Particle {
                position: last,
                velocity: [0.0, 0.0],
                acceleration: [0.0, 0.0],
                drag: 0.0,
                age: 0.0,
                life: 1.4,
                size: [width, width * 0.3],
                color: [[rgb[0], rgb[1], rgb[2], 200], [rgb[0], rgb[1], rgb[2], 0]],
                kind: ParticleKind::Trail,
            };
            self.spawn(particle);
        }
        last
    }
}

/// Dibuja las partículas en un único draw call instanciado.
pub struct VfxRenderer {
    batch: QuadBatch,
}

impl VfxRenderer {
    #[must_use]
    pub fn new(device: &wgpu::Device, target_format: wgpu::TextureFormat) -> Self {
        let batch = QuadBatch::new(
            device,
            target_format,
            "vfx",
            VFX_SHADER,
            size_of::<ParticleInstance>(),
            &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32, 2 => Uint32, 3 => Uint32],
            wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING,
        );
        Self { batch }
    }

    pub fn update(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[ParticleInstance],
    ) {
        self.batch.update(device, queue, instances);
    }

    pub fn prepare(&self, queue: &wgpu::Queue, camera: &Camera2D, viewport: [u32; 2]) {
        self.batch.prepare(queue, camera, viewport);
    }

    pub fn render(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.batch.render(pass);
    }
}

/// Código WGSL de las partículas.
pub const VFX_SHADER: &str = include_str!("../shaders/vfx.wgsl");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_and_shader() {
        assert_eq!(size_of::<ParticleInstance>(), 24);
        crate::instanced::validate_wgsl(VFX_SHADER);
    }

    #[test]
    fn pool_is_bounded_and_never_reallocates() {
        let mut vfx = VfxLayer::new(100);
        let cap = vfx.particles.capacity();
        for _ in 0..50 {
            vfx.emit_battle([0.0, 0.0], 10.0, 5.0, 0.1);
            vfx.emit_smoke([0.0, 0.0], 5.0, 0.1);
        }
        assert_eq!(vfx.len(), 100);
        assert!(vfx.dropped() > 0);
        assert_eq!(vfx.particles.capacity(), cap, "sin reasignaciones");
    }

    #[test]
    fn particles_age_move_and_die() {
        let mut vfx = VfxLayer::new(DEFAULT_MAX_PARTICLES);
        vfx.emit_smoke([100.0, 100.0], 10.0, 1.0);
        assert!(!vfx.is_empty());
        let y0 = vfx.particles[0].position[1];
        vfx.update(0.2);
        assert!(vfx.particles[0].position[1] < y0, "el humo sube");
        for _ in 0..40 {
            vfx.update(0.25);
        }
        assert!(vfx.is_empty(), "todas mueren");
    }

    #[test]
    fn trail_spacing_and_teleport_guard() {
        let mut vfx = VfxLayer::new(DEFAULT_MAX_PARTICLES);
        let last = vfx.emit_trail([0.0, 0.0], [11.0, 0.0], [255, 0, 0], 2.0, 3.0);
        assert_eq!(vfx.len(), 5);
        assert_eq!(
            last,
            [10.0, 0.0],
            "el resto (1.0) se conserva para el siguiente frame"
        );
        // Muchos frames con avances diminutos: la densidad no depende de los FPS.
        let mut from = last;
        for k in 1..=1000 {
            from = vfx.emit_trail(from, [10.0 + k as f32 * 0.004, 0.0], [255, 0, 0], 2.0, 3.0);
        }
        assert_eq!(vfx.len(), 5 + 2, "4 unidades recorridas → 2 puntos");
        let far = vfx.emit_trail([0.0, 0.0], [10_000.0, 0.0], [255, 0, 0], 2.0, 3.0);
        assert_eq!(vfx.len(), 7, "un salto enorme no deja estela");
        assert_eq!(far, [10_000.0, 0.0]);
    }

    #[test]
    fn sparks_are_drawn_last_and_fade() {
        let mut vfx = VfxLayer::new(DEFAULT_MAX_PARTICLES);
        vfx.emit_battle([0.0, 0.0], 5.0, 3.0, 0.5);
        vfx.emit_smoke([0.0, 0.0], 3.0, 0.5);
        let mut out = Vec::new();
        vfx.write_instances(&mut out);
        let first_spark = out
            .iter()
            .position(|i| i.kind == ParticleKind::Spark as u32);
        assert!(first_spark.is_some_and(|k| {
            out[k..]
                .iter()
                .all(|i| i.kind == ParticleKind::Spark as u32)
        }));
        let p = Particle {
            age: 0.99,
            ..vfx.particles[0]
        };
        let p = Particle { age: p.life, ..p };
        assert_eq!(p.instance().color >> 24, 0, "alfa final 0");
    }
}
