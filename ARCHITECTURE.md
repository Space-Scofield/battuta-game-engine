# ARCHITECTURE.md — Diseño Técnico del Motor de Gran Estrategia

Este documento describe la arquitectura técnica de un motor de juegos de gran estrategia (*Grand Strategy*) diseñado en Rust para superar las limitaciones de escala y concurrencia de motores tradicionales como Clausewitz.

---

## 1. Visión General y Objetivos de Escalabilidad

Los juegos de estrategia a gran escala sufren tradicionalmente de degradación de rendimiento en el *late-game* debido a bucles secuenciales y fragmentación de memoria. Esta arquitectura resuelve ese problema mediante cuatro pilares:

1. **Separación estricta entre Simulación y Presentación:** El estado del mundo vive en un entorno *headless* (`engine_sim`) completamente agnóstico al renderizado.
2. **Arquitectura ECS (Entity Component System):** Uso de `bevy_ecs` (de forma independiente) para almacenar datos de forma contigua en memoria (SoA / Archetypes) y ejecutar sistemas en paralelo en todos los núcleos de la CPU.
3. **Agregación de Datos (Data LOD):** Simulación masiva mediante agrupación estadística (estilo *Pops* de Victoria 3) combinada con agentes discretos solo donde es tácticamente necesario.
4. **Arquitectura Data-Driven:** El binario en Rust actúa como un motor de reglas físicas, económicas y espaciales; el contenido del juego se define externamente.

---

## 2. El Bucle Principal (Decoupled Tick Loop)

El motor desacopla la frecuencia de actualización de la lógica del juego de la tasa de refresco de la pantalla:

```text
+-------------------------------------------------------------------+
|                        BUCLE PRINCIPAL (App)                      |
|                                                                   |
|  [Input / UI (egui)] ---> Genera Commands (Cola Determinista)     |
|         |                                                         |
|         v                                                         |
|  [Acumulador de Tiempo] ---> ¿Toca avanzar Tick de Simulación?    |
|         | (Sí: 1x, 2x, 5x, o Pausa)                               |
|         v                                                         |
|  +-------------------------------------------------------------+  |
|  |              SIMULATION STEP (engine_sim - ECS)             |  |
|  |  1. Procesar Comandos de Jugadores / IA                     |  |
|  |  2. Fase Económica y Población (Paralelo)                   |  |
|  |  3. Fase de Movimiento y Pathfinding (Paralelo)             |  |
|  |  4. Fase de Combate y Diplomacia                            |  |
|  |  5. Limpieza de Eventos y Marcado de "Dirty Flags"          |  |
|  +-------------------------------------------------------------+  |
|         |                                                         |
|         v (Estado Inmutable / Snapshot para Render)               |
|  +-------------------------------------------------------------+  |
|  |              RENDER STEP (engine_render - wgpu)             |  |
|  |  - Interpolación visual de unidades entre ticks             |  |
|  |  - Actualización de texturas de mapa (solo si hay cambios)  |  |
|  |  - Renderizado de UI inmediata (egui) a 60-144 FPS          |  |
|  +-------------------------------------------------------------+  |
+-------------------------------------------------------------------+
```

### Granularidad Temporal
- **Tick Base (Hora o Día):** La unidad mínima de simulación.
- **Sistemas Escalonados (Staggered Updates):** No todo ocurre en cada tick.
  - *Cada Tick (Hora):* Movimiento de ejércitos, resolución de batallas.
  - *Cada 24 Ticks (Día):* Producción industrial, flujo comercial, desgaste.
  - *Cada 720 Ticks (Mes):* Crecimiento demográfico, asimilación cultural, evaluación estratégica de la IA.

---

## 3. Modelo de Datos y Memoria (`engine_sim`)

Para manejar cientos de miles de provincias y millones de entidades sin latencia:

### Estructura Espacial: El Mapa Jerárquico
En lugar de depender únicamente de bitmaps estáticos, el mapa se estructura en un grafo multinivel:
1. **Celda / Provincia (Nivel 0):** Unidad mínima de control territorial y despliegue de unidades.
2. **Estado / Región (Nivel 1):** Agrupación de provincias para administración económica, edificios y reclutamiento.
3. **País / Imperio (Nivel 2):** Entidad diplomática y fiscal.
4. **Continente / Teatro (Nivel 3):** Macro-región para cálculos estratégicos de la IA.

### Patrón de "Dirty Flags" y Caché Reactiva
Recalcular modificadores (ej. `+5% producción de acero por tecnología + 10% por gobernador - 15% por bloqueo`) en cada tick es costoso.
- Cada entidad con modificadores posee un componente `ModifierCache` y un marcador `DirtyModifiers`.
- Solo cuando ocurre un evento que altera un modificador (se construye una fábrica, cambia una ley), se añade el componente `DirtyModifiers`.
- Un sistema dedicado recalcula únicamente las entidades marcadas y limpia la bandera.

---

## 4. Subsistemas Críticos

### A. Pathfinding a Gran Escala (`engine_map`)
En mapas con >50,000 provincias, el algoritmo A* estándar colapsa la CPU si miles de unidades se mueven simultáneamente.
- **Solución: HPA* (Hierarchical Pathfinding A*).**
- El grafo del mapa se divide en clústeres (Regiones). Se precalculan las distancias entre los puntos de entrada/salida de cada región.
- Cuando una unidad solicita una ruta larga, primero calcula el camino a nivel de Regiones (grafo muy pequeño) y luego resuelve el detalle provincia a provincia solo dentro de la región actual.
- **Flow Fields (Campos de Flujo):** Para frentes de guerra masivos donde cientos de divisiones avanzan hacia un mismo objetivo, se genera un único campo vectorial compartido en lugar de calcular rutas individuales.

### B. Renderizado del Mapa (`engine_render` con `wgpu`)
El renderizado debe soportar zoom continuo desde vista satelital global hasta nivel táctico local en un mínimo de *draw calls*:
- **Mapa de IDs (Lookup Texture):** Una textura en GPU donde el color RGB de cada píxel codifica el `ProvinceId` (hasta 16.7 millones de provincias).
- **Palette / Data Texture:** Un buffer 1D/2D en GPU que contiene el color político, nivel de desarrollo o estado de ocupación de cada `ProvinceId`. Cuando una provincia cambia de dueño, solo se actualizan 4 bytes en este buffer, evitando regenerar mallas geométricas.
- **Shaders de Fronteras y Relieve:** Las fronteras entre países y estados se calculan dinámicamente en el *Fragment Shader* comparando los `ProvinceId` vecinos en la textura de lookup, logrando bordes nítidos a cualquier nivel de zoom.
- **Instanced Rendering:** Todas las unidades militares, ciudades y puertos se renderizan mediante *instancing* en un solo *draw call* por tipo de modelo.

### C. Sistema de Modding y Scripting (`engine_script`)
Para igualar o superar la facilidad de modding de Paradox sin sacrificar rendimiento:
1. **Definiciones Estáticas (RON / TOML):** Países, culturas, religiones, tecnologías y edificios se definen en archivos declarativos tipados, cargados al inicio en paralelo con `rayon`.
2. **Lógica de Eventos y Decisiones (Lua vía `mlua` o `Rhai`):**
   - Los scripts no corren en cada tick; funcionan por **suscripción a eventos** (ej. `on_war_declared`, `on_province_captured`) o mediante **MTTH (Mean Time To Happen)** evaluado en lotes mensualmente.
   - Se expone una API segura y controlada desde Rust hacia el lenguaje de scripting (`world.get_province(id).add_modifier(...)`).
   - **Hot-Reload:** Un observador de archivos (`notify`) detecta cambios en `game_data/` y recarga los scripts y modificadores en tiempo real sin cerrar el juego.

---

## 5. Multijugador y Serialización

Gracias al determinismo estricto impuesto en `CLAUDE.md`:
- **Arquitectura Lockstep Determinista:** Los clientes no envían el estado de millones de unidades por la red. Solo envían los **Comandos** ejecutados por los jugadores (ej. `MoveUnit { unit_id, target_province, tick }`).
- **Sincronización y Desync Detection:** Cada N ticks (ej. mensualmente), los clientes intercambian un hash criptográfico (`blake3`) del estado de la simulación. Si difieren, se dispara una alerta inmediata de *desync* con volcado del componente divergente.
- **Guardado Rápido (Savegames):** Serialización binaria ultrarrápida mediante `bincode` o `rkyv` (zero-copy deserialization) comprimida con `zstd`, permitiendo autoguardados en milisegundos sin congelar la partida.

---

## 6. Hoja de Ruta de Implementación (Fases)

- **Fase 1 (Cimientos Headless):** Configurar workspace, reloj determinista, punto fijo y grafo básico de provincias en `engine_sim`.
- **Fase 2 (Visualización Base):** Implementar ventana con `winit` + `wgpu`, cámara 2D/2.5D con zoom, renderizado de mapa por textura de IDs y UI de debug con `egui`.
- **Fase 3 (Dinámica Espacial):** Añadir unidades, movimiento en el grafo, pathfinding HPA* e interpolación visual.
- **Fase 4 (Sistemas Profundos):** Implementar economía, población agregada (Pops), caché de modificadores (*dirty flags*) y combate.
- **Fase 5 (Capa Data-Driven):** Integrar cargador de archivos RON/TOML, motor de scripting (`mlua`/`Rhai`) con *hot-reload* y serialización de partidas.