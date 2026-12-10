# CLAUDE.md — Normas de Desarrollo y Arquitectura del Motor

Este documento define las reglas estrictas, convenciones de código y restricciones arquitectónicas para el desarrollo de este motor de Gran Estrategia en Rust. Todo código generado por humanos o asistentes de IA debe cumplir estas normas.

## 1. Filosofía del Proyecto
- **Data-Oriented Design (DOD) primero:** Priorizamos la localidad de caché y el procesamiento por lotes sobre la abstracción orientada a objetos.
- **Determinismo Absoluto:** La simulación debe producir exactamente el mismo resultado bit a bit en cualquier plataforma dado el mismo estado inicial y las mismas entradas.
- **Ergonomía sobre Complejidad:** El núcleo en Rust debe ser robusto y rápido; la lógica compleja del juego (eventos, diplomacia, árboles tecnológicos) debe delegarse a archivos de datos y scripts externos.

## 2. Reglas Estrictas de Código en Rust (Guardarraíles)

### Prohibiciones en el Núcleo de Simulación (`engine_sim`)
1. **NO usar `f32` o `f64` en lógica de simulación:** El punto flotante rompe el determinismo entre arquitecturas CPU. Usar exclusivamente tipos de punto fijo (`fixed::types::I32F32` o `I48F16`) o enteros (`i64`) para cálculos económicos, militares y de población. Los floats solo están permitidos en la capa de renderizado y cámara.
2. **NO usar `std::collections::HashMap` o `HashSet` en estado simulado:** Su iteración tiene orden aleatorio (`RandomState`). Usar `rustc_hash::FxHashMap` (cuando el orden no importa) o `BTreeMap` / vectores indexados (`SlotMap` / `SecondaryMap`) cuando se requiere iteración determinista.
3. **NO usar `rand::thread_rng()`:** Todo número aleatorio debe provenir de un generador determinista con semilla (`rand_chacha::ChaCha8Rng`) almacenado como recurso dentro del ECS y vinculado al tick actual.
4. **NO bloquear el hilo principal:** Ninguna operación de disco, red o generación procedural pesada debe ejecutarse dentro de un sistema del bucle principal. Usar `rayon` o tareas asíncronas desacopladas.

### Prevención de Fricción con el Borrow Checker
- **Evitar referencias cruzadas entre entidades:** Nunca guardar `&Entity` o punteros directos en componentes. Usar identificadores ligeros (`Entity` de `bevy_ecs` o índices generacionales).
- **Preferir sistemas pequeños y granulares:** Un sistema debe leer pocos componentes y escribir en uno o dos. Esto maximiza el paralelismo automático del planificador (scheduler) del ECS.
- **Desacoplar mediante Eventos:** Si el sistema de combate necesita modificar la economía de una provincia, no debe mutar el componente económico directamente; debe emitir un `BattleEndedEvent` que el sistema económico consuma en su propia fase.

## 3. Estructura del Workspace (Cargo)
El proyecto se organiza como un Cargo Workspace modular para acelerar los tiempos de compilación incremental:

```text
/
├── CLAUDE.md               # Este archivo (normas y flujo de trabajo)
├── ARCHITECTURE.md         # Diseño técnico detallado del motor
├── Cargo.toml              # Definición del workspace
├── crates/
│   ├── engine_core/        # Tipos base, punto fijo, reloj, RNG determinista, utilidades
│   ├── engine_sim/         # Lógica ECS pura (sin dependencias gráficas ni de ventana)
│   ├── engine_map/         # Gestión de topología, grafos de provincias, pathfinding HPA*
│   ├── engine_render/      # Renderizado en wgpu, shaders de mapa, cámara, instancing
│   ├── engine_ui/          # Interfaz de usuario y herramientas de debug en egui
│   ├── engine_audio/       # Música contextual con crossfade y efectos con cooldown (kira)
│   ├── engine_script/      # Integración con Lua/Rhai y cargador de archivos RON/TOML
│   └── battuta_app/        # Binario `battuta`: ventana winit, bucle principal, integración de capas
└── game_data/              # Datos del juego (mapas, eventos, definiciones) - Data-Driven
```

## 4. Convenciones de Nomenclatura y Estilo
- **Componentes ECS:** Sustantivos o adjetivos claros (`Population`, `ArmyUnit`, `ProvinceOwner`, `IsOccupied`). Deben ser structs planos (*Plain Old Data*), sin métodos complejos.
- **Sistemas ECS:** Verbos en infinitivo o tercera persona (`update_economy_system`, `resolve_combat_system`, `sync_map_borders_system`).
- **Recursos (Resources):** Estado global único (`SimulationClock`, `WorldMapGraph`, `GlobalMarket`).
- **Errores:** Usar `thiserror` para errores de librería dentro de los crates y `anyhow` en el binario ejecutable principal. Prohibido usar `.unwrap()` en código de producción; usar `.expect("razón clara")` solo en inicialización crítica.

## 5. Flujo de Trabajo y Testing
- **Tests de Determinismo Obligatorios:** Toda nueva mecánica de simulación debe incluir un test que ejecute 1,000 ticks desde una semilla fija y compare el hash (`blake3`) del estado final del mundo.
- **Headless First:** `engine_sim` debe poder compilarse y ejecutarse sin tarjeta gráfica (`cargo test -p engine_sim`). Esto permite simular siglos de juego en segundos en CI/CD para balanceo y detección de cuellos de botella.
- **Comandos clave:**
  - `cargo check --workspace` — Verificación rápida de tipos.
  - `cargo test -p engine_sim` — Ejecutar pruebas de simulación headless.
  - `cargo clippy --workspace -- -D warnings` — Linter estricto antes de cada commit.