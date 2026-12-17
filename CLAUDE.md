# ytm-rs-alexa

Addon de código abierto, no oficial, para controlar [ytm-rs](https://github.com/grapedjuice/ytm-rs) con Alexa. Es un proyecto experimental y educativo, pensado también como pieza de portafolio. La skill no se publica en Amazon: cada persona la monta en su propia cuenta de desarrollador, en modo desarrollo.

El plan completo está en `ROADMAP.md`. Léelo antes de proponer trabajo nuevo.

## Fase actual

**Fase 0 (base del proyecto), después la fase 1 (control por voz).** No adelantes trabajo de fases posteriores sin preguntar. Las fases 3 a 5 son experimentales.

## Arquitectura de la fase 1

```
Echo ──voz──> Skill de Alexa ──comando──> Relay (Cloudflare Workers)
                                              │ WebSocket (el puente se conecta hacia afuera)
                                              ▼
                              Puente (Rust, en la PC) ──> ytm-rs (ws://127.0.0.1:26540)
```

- `skill/`: modelo de interacción (`es-MX`, `en-US`) y el backend de la skill.
- `relay/`: Cloudflare Worker en Rust con `workers-rs` y Durable Objects. Toma como referencia `server/` de ytm-rs (el relay de "Escuchar juntos").
- `bridge/`: binario en Rust. Se conecta al relay hacia afuera (sin abrir puertos, funciona con CGNAT), hace las búsquedas desde la IP de casa y habla con ytm-rs.
- Skill, relay y puente comparten un token secreto. Nunca lo subas al repo.

## Protocolo de control remoto de ytm-rs (`src/remote.rs`)

- WebSocket en `ws://127.0.0.1:26540`. Usa `127.0.0.1`, no `localhost`: `localhost` puede resolver a IPv6, que no está escuchando.
- Viene apagado. El usuario lo activa en Ajustes › Connections de ytm-rs.
- No tiene autenticación. Rechaza conexiones con cabecera `Origin` (navegadores): el puente no debe mandarla.
- Mensajes de máximo 4096 bytes.
- Al conectar y en cada cambio, ytm-rs manda un snapshot en JSON: `id`, `index`, `title`, `artist`, `album`, `cover_url`, `playing`, `liked`, `disliked`, `repeat` (`off`/`all`/`one`), `shuffle`, `volume` (0.0–1.0), `position` y `duration` (segundos) y `up_next` (hasta 50 canciones).
- Comandos, como JSON `{"cmd": ..., "value": ...}`:
  - `toggle`, `next`, `prev`, `volume_up`, `volume_down`, `shuffle`
  - `set_volume` (número 0.0–1.0), `seek` (segundos, admite decimales)
  - `like` y `dislike` (`value` booleano opcional; sin él, alterna)
  - `repeat` (`value` opcional: `off`, `all`, `one`)
  - `jump` (`value` = índice en la cola, `id` opcional para confirmar la canción)
  - `enqueue` (`value` = ID de video de YouTube de 11 caracteres; `"next": true` la pone a continuación)
  - `remove` (`value` = índice, `id` opcional), `move` (`value` = desde, `to` = hacia, `id` opcional)
- No existe un comando de búsqueda. Para "pon X": el puente busca y obtiene el ID, manda `enqueue` con `"next": true`, espera a verlo al inicio de `up_next` y manda `jump` a ese índice con su `id`. No usa `next`, porque con aleatorio activo saltaría a otra canción. Un comando de búsqueda nativo es el PR que se propone en la fase 2.

Si el protocolo cambia, la fuente de verdad es `src/remote.rs` en la rama `main` de ytm-rs, incluidos sus tests.

## Requisitos de Alexa a tener presentes

- Una skill solo reproduce audio cuando el usuario se lo pide; no puede empezar a sonar por iniciativa propia.
- En la fase 1 el Echo no reproduce nada, así que cada comando necesita el nombre de invocación ("Alexa, dile a ytm que pause").
- AudioPlayer (fase 3) exige HTTPS público en el puerto 443 y audio en AAC/MP4, MP3, PLS, M3U/M3U8 o HLS. WAV no sirve.

## Convenciones

- Código, nombres, comentarios y mensajes de commit en inglés. Documentación de usuario bilingüe: `README.md` (inglés) y `README.es.md` (español).
- Licencia GPL-3.0, igual que ytm-rs. Todo código adaptado de ytm-rs lleva un comentario con su origen, por ejemplo `// Adapted from ytm-rs src/chromecast.rs (GPL-3.0)`.
- Mantén el aviso de que el proyecto no está afiliado a YouTube, Google, Amazon ni a ytm-rs.
- Rust estable, `cargo fmt`, y `cargo clippy --all-targets -- -D warnings` y `cargo test` en verde antes de dar algo por terminado.
- Commits pequeños, uno por cambio, con mensajes claros: el historial también es parte del portafolio.
- Nada de secretos en el repo: tokens, IDs de skill y cuentas van en variables de entorno o en archivos ignorados por git, con un `.example` documentado.

## Decisiones tomadas (16 de diciembre de 2026)

- Nombre del repo: `ytm-rs-alexa`. Nombre de invocación provisional de la skill: "rust music" (se puede cambiar sin tocar código).
- La búsqueda se hace en el puente local.
- El backend de la skill es Rust en Cloudflare Workers.
- El relay es nuevo, adaptado de `server/` de ytm-rs, no una extensión del de "Escuchar juntos".
- Estructura: workspace de Cargo con `bridge/` y `protocol/`; `relay/` es un crate independiente (wasm32) fuera del workspace.

## Decisiones abiertas

Pregunta antes de decidir (están en `ROADMAP.md`):

- Si el stream de la fase 3 vive dentro de ytm-rs (PR) o en el puente.

## Para contribuir a ytm-rs (fase 2)

Lee su `CONTRIBUTING.md` y su `AGENTS.md` antes. Lo esencial: un cambio por PR, máximo dos PRs abiertos por persona, texto visible en inglés de EE. UU. a través de `tr!` y `locales/en-US/`, `cargo clippy --locked --all-targets -- -D warnings` y `cargo test --locked` en verde, y probar el cambio en la app.
