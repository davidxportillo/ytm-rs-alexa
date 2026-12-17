# ytm-rs-alexa

Controla [ytm-rs](https://github.com/grapedjuice/ytm-rs) con tu voz a través de Alexa.

> **No oficial y experimental.** Es un addon de código abierto para ytm-rs. No está afiliado
> a YouTube, Google, Amazon ni al proyecto ytm-rs, ni cuenta con su respaldo o patrocinio.
> YouTube Music y Alexa son marcas de sus respectivos dueños.

[Read in English](README.md)

## Estado

**Fase 1: control por voz, en curso.** El puente, el relay y la skill están escritos y probados
por piezas; la cadena completa todavía no se ha ejecutado con un Echo real. Para montarlo, lee la
[guía de instalación](docs/install.es.md). El plan completo está en [ROADMAP.md](ROADMAP.md).

## Qué podrá hacer

En la fase 1 podrás decir cosas como:

- "Alexa, pídele a rust music que ponga Bad Bunny"
- "Alexa, dile a rust music que pause" / "que siga" / "que suba el volumen"
- "Alexa, pregúntale a rust music qué está sonando"

La música sigue sonando en tu computadora, o en la bocina AirPlay que elijas en ytm-rs.
El Echo solo lleva tu voz. "rust music" es un nombre de invocación provisional.

Las fases posteriores exploran reproducir el audio en el propio Echo. Son experimentales y
puede que no todas lleguen a hacerse.

## Cómo funciona

```mermaid
flowchart LR
  E["Echo"] -->|voz| S["Skill de Alexa"]
  S -->|comando| R["Relay<br/>Cloudflare Workers"]
  R -->|WebSocket, abierto por el puente| B["Puente (Rust)<br/>en tu computadora"]
  B -->|ws://127.0.0.1:26540| Y["ytm-rs"]
```

- **skill/**: el modelo de voz (`es-MX`, `en-US`) y el backend de la skill.
- **relay/**: un Cloudflare Worker escrito en Rust. Reenvía los comandos a tu puente.
- **bridge/**: un programa en Rust que corre junto a ytm-rs. Se conecta hacia afuera al relay
  (sin abrir puertos, funciona con CGNAT), busca canciones desde la IP de tu casa y habla con ytm-rs.
- **protocol/**: los mensajes que comparten el puente y el relay.

Skill, relay y puente comparten un token secreto que generas tú. Nunca va en el repo.

## Requisitos (previstos)

- ytm-rs con el control remoto activado (Ajustes › Connections).
- Una cuenta de desarrollador de Amazon y un dispositivo Alexa. La skill corre en modo
  desarrollo y nunca se publica en la tienda de Alexa.
- Una cuenta gratuita de Cloudflare para el relay.

## Desarrollo

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## Créditos y licencia

Hecho para funcionar con [ytm-rs](https://github.com/grapedjuice/ytm-rs) de grapedjuice. El relay
está adaptado del servidor "Jam" de ytm-rs, y los archivos adaptados lo indican en un comentario.

Licenciado bajo la [GNU GPL v3.0](LICENSE), la misma licencia de ytm-rs.
