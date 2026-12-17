# Roadmap: ytm-rs para Alexa

Última actualización: 16 de diciembre de 2026

## Visión y objetivos

Construir un addon de código abierto para controlar [ytm-rs](https://github.com/grapedjuice/ytm-rs) con Alexa y, más adelante, usar un Echo como bocina. Es un proyecto experimental y educativo: cada persona lo monta con sus propias cuentas, sin publicarlo en la tienda de Alexa.

- **Portafolio:** un proyecto terminado y bien documentado que muestre Rust, servicios en la nube, interfaces de voz e integración con un proyecto real.
- **Comunidad:** aportar a ytm-rs con un addon y, cuando tenga sentido, con PRs al proyecto principal.
- **Educación:** una guía paso a paso que enseñe skills de Alexa, WebSockets, Cloudflare Workers y streaming de audio.

No es un producto publicado en Amazon ni un servicio que transmita música de YouTube a terceros. El roadmap llega hasta ideas experimentales; no todo tiene que salir, y las fases 0 a 2 ya forman un proyecto completo.

## Qué podrá hacer Alexa

Cada fase suma comandos. Los ejemplos usan “ytm” como nombre de invocación provisional.

| Fase | Ejemplos de lo que dices | Dónde suena |
| --- | --- | --- |
| 1 | “Alexa, pídele a ytm que ponga Bad Bunny” · “dile a ytm que pause”, “que siga”, “siguiente” · “que suba el volumen” · “que me gusta esta canción” · “que active aleatorio” · “pregúntale a ytm qué está sonando” | PC o bocina AirPlay elegida en ytm-rs |
| 3 | “Alexa, pausa” y “Alexa, siguiente” sin nombre de skill · portada y título en Echo Show | Echo |
| 4 | Letras sincronizadas en Echo Show · “Alexa, buenos días” pone tu playlist (si se logra en rutinas) · “pon algo parecido”, “agrégala a mi playlist”, “¿quién canta esto?” | Echo |
| 5 | “Alexa, agrega esta canción a la sala” (Escuchar juntos) · varios Echo o Echo más AirPlay a la vez · música sin la PC encendida | Echo, PC de amigos o varias bocinas |

Lo que no podrá hacer: empezar a sonar en el Echo por iniciativa propia, como un botón “Reproducir en Echo” en la app. Alexa solo reproduce audio de una skill cuando se lo pides por voz.

## Base técnica

ytm-rs ya trae casi todas las piezas: un control remoto local, un modelo de streaming a bocinas y un relay en la nube. Revisado en el commit `abd4c48` (15 de diciembre de 2026).

| Pieza de ytm-rs | Qué hace hoy | Cómo la usamos |
| --- | --- | --- |
| `src/remote.rs` | WebSocket local en `127.0.0.1:26540`, opcional y sin autenticación. Acepta play/pausa, siguiente, anterior, seek, volumen, like, aleatorio, repetir y cola por ID de video. Envía el estado actual. | Fase 1: el puente le manda los comandos de voz. |
| `server/` | Relay de "Escuchar juntos" en Cloudflare Workers con Durable Objects, en el plan gratuito. | Fase 1: patrón para nuestro relay. Fase 5: Alexa como invitado de una sala. |
| `src/chromecast.rs` | Sirve el audio mezclado como un stream HTTP que la bocina descarga. | Fase 3: modelo para servir el stream al Echo. |
| `src/destination.rs` | Menú "Reproducir en": tarjeta de sonido o bocinas de red. | Fase 3: lugar natural para un destino "Echo". |
| `src/mp3.rs` (`rusty_mp3`) | Encoder MP3 en Rust, hoy usado para descargas. | Fase 3: codificar el stream en vivo. |
| `src/proxy.rs` | Documenta que la URL de un stream queda atada a la IP que la pidió. | Fase 5: explica por qué la versión sin PC es difícil. |

Requisitos de Alexa para reproducir audio con AudioPlayer ([documentación](https://developer.amazon.com/es-MX/docs/alexa/custom-skills/use-long-form-audio.html)):

- El audio debe estar en un endpoint HTTPS accesible desde internet, en el puerto 443.
- Formatos aceptados: AAC/MP4, MP3, PLS, M3U/M3U8 y HLS. El WAV que usa Chromecast no sirve.
- Tasa de bits entre 16 y 384 kbps.
- La skill solo inicia audio cuando el usuario se lo pide; no puede empezar a sonar por iniciativa de la PC.
- Mientras suena, "Alexa, pausa" o "siguiente" llegan a la skill sin decir su nombre.
- Una skill en modo desarrollo funciona en los dispositivos de la cuenta de quien la creó, sin certificación.

## Arquitectura

```mermaid
flowchart LR
  subgraph Nube
    S["Skill de Alexa<br/>voz → comando"] -->|comando| R["Relay<br/>Cloudflare Workers"]
  end
  subgraph Casa["Tu casa"]
    E["Echo"]
    P["Puente (Rust)"] --> Y["ytm-rs<br/>remote.rs 127.0.0.1:26540"]
  end
  E -->|voz| S
  R -->|WebSocket saliente| P
  Y -. "Fase 3: stream MP3 por túnel HTTPS (443)" .-> E
```

En la fase 1 el puente se conecta hacia el relay, así que no hay que abrir puertos en casa. En la fase 3 el Echo descarga el audio por un túnel HTTPS, porque Alexa no acepta direcciones locales.

## Roadmap por fases

Seis fases, de lo seguro a lo experimental. Cada una cierra con algo que se puede mostrar; ninguna depende de terminar las siguientes.

```mermaid
flowchart LR
  F0["Fase 0<br/>Base del proyecto"] --> F1["Fase 1 · MVP<br/>Control por voz"]
  F1 -->|v0.1| F2["Fase 2<br/>Contribución a ytm-rs"]
  F2 --> F3["Fase 3<br/>Echo como bocina"]
  F3 -->|v0.2| F4["Fase 4<br/>Experiencia completa"]
  F4 -->|v1.0| F5["Fase 5<br/>Experimentos"]
  style F1 stroke-width:3px
  style F5 stroke-dasharray: 5 5
```

### Fase 0: Base del proyecto

Objetivo: un repo que se vea serio desde el primer día.

- Repo `ytm-rs-alexa` con licencia GPL-3, créditos a ytm-rs y aviso de que no está afiliado a YouTube ni a Amazon.
- README bilingüe (español e inglés) con la visión y el roadmap.
- CI en GitHub Actions: `cargo clippy` y `cargo test`.
- Issues con etiquetas por fase.
- Presentar la idea en el Discord de ytm-rs.

Listo cuando: el repo está público, el CI pasa y el autor de ytm-rs conoce la idea.

### Fase 1: Control por voz (MVP)

Objetivo: controlar ytm-rs hablando. La música suena en la PC o en la bocina AirPlay elegida en ytm-rs.

- Skill de Alexa con modelo de voz en `es-MX` y `en-US`, lista para importar con la ASK CLI.
- Relay en Cloudflare Workers que cada usuario despliega gratis.
- Puente en Rust que corre junto a ytm-rs: recibe comandos del relay, busca canciones y habla con `remote.rs`.
- Comandos: poner canción, artista o playlist; pausa y reanudar; siguiente y anterior; volumen; like; aleatorio; repetir; "qué está sonando".
- Seguridad básica: un token compartido entre skill, relay y puente.
- Guía de instalación paso a paso.

Listo cuando: "Alexa, pídele a ytm que ponga…" funciona de punta a punta, hay video demo y release v0.1.

Esfuerzo estimado: 2 a 4 fines de semana.

Limitación conocida: hay que decir el nombre de la skill en cada comando, porque el Echo no está reproduciendo nada.

### Fase 2: Contribución a ytm-rs

Objetivo: mejorar el proyecto original y quedar como contributor.

- PR con un comando de búsqueda o "reproducir esto" en `remote.rs`, para simplificar el puente.
- Seguir su CONTRIBUTING: un cambio por PR, clippy y tests en verde, y probado en la app.
- Si el autor lo prefiere, otra mejora pequeña que necesite el addon.

Listo cuando: el PR se fusiona o queda acordado un camino con el autor.

### Fase 3: Echo como bocina

Objetivo: que el audio salga del Echo y se controle como cualquier música de Alexa.

- Stream continuo en MP3 servido desde ytm-rs o desde el puente, basado en el modelo de `chromecast.rs`.
- Túnel HTTPS en el puerto 443 (por ejemplo Cloudflare Tunnel con dominio propio).
- AudioPlayer en la skill: "Alexa, pausa" y "siguiente" sin nombre de skill.
- Sincronizar pausa, seek y cambios de canción entre ytm-rs y el Echo.
- Portada y título de la canción en Echo Show.
- Si se puede, un destino "Echo" en el menú "Reproducir en" (posible PR a ytm-rs).

Listo cuando: una playlist completa suena en el Echo sin cortes y responde a pausa y siguiente. Release v0.2.

### Fase 4: Experiencia completa

Objetivo: pulir hasta que se sienta como un servicio de música de verdad.

- Letras sincronizadas en Echo Show, aprovechando que AudioPlayer acepta subtítulos en WEBVTT y que ytm-rs ya tiene letras sincronizadas.
- Investigar que la PC aparezca como dispositivo en la app de Alexa para usarla en rutinas ("Alexa, buenos días" pone tu playlist).
- Comandos más ricos: "pon algo parecido", "agrega esto a mi playlist", "quién canta esto".
- Varios perfiles o PCs por cuenta.
- Instalador o script que automatice la configuración.

Listo cuando: alguien sin experiencia lo instala solo con la guía. Release v1.0.

### Fase 5: Experimentos

Ideas abiertas, sin compromiso de terminarlas. Cada una puede ser un artículo aunque no llegue a producción.

- **Alexa en "Escuchar juntos":** la skill entra como invitado a una sala de Jam y agrega canciones por voz, sin puente en la PC.
- **Versión sin PC:** varias rutas posibles, desde un dongle ESP32 hasta el Echo Show como reproductor. Detalle en la sección Opciones para funcionar sin PC.
- **Varias habitaciones:** sincronizar varios Echo, o un Echo con bocinas AirPlay.
- **Otros asistentes:** reusar relay y puente para Google Assistant o Home Assistant.

Listo cuando: cada experimento termina con un resultado documentado, funcione o no.

## Opciones para funcionar sin PC

Todas son posibles, ninguna está comprometida. La más prometedora es un dongle ESP32 que solo hace de proxy: casi no consume, cuesta poco y el audio nunca pasa por él.

### Por qué no basta con la nube

Reproducir una canción de YouTube tiene dos pasos:

1. **Resolver la URL:** pedirle a YouTube el link del audio y resolver un reto en JavaScript. YouTube ata ese link a la IP que hizo la petición.
2. **Descargar el audio** desde ese link.

El Echo descarga el audio él mismo, desde la IP de tu casa, y YouTube ofrece el audio en AAC/MP4 por HTTPS en el puerto 443, como Alexa exige. Pero el Echo no ejecuta código propio, así que no puede hacer el paso 1. Si la nube resuelve la URL, el link queda atado a la IP de la nube y YouTube rechaza la descarga del Echo. Algo en casa tiene que hacer el paso 1, o al menos prestar su IP.

### Opciones

| Opción | Qué hay en casa | Cómo funciona | Costo y consumo | Riesgo principal |
| --- | --- | --- | --- | --- |
| Dongle ESP32 | Un ESP32-S3 conectado a cualquier USB | Se conecta al relay hacia afuera y hace las peticiones de resolver la URL desde tu IP. La nube resuelve el reto de JavaScript; el Echo descarga el audio. Firmware en Rust con `esp-rs`. | \~100 a 200 MXN, alrededor de 0.5 W | IPv4 contra IPv6; memoria para TLS |
| Router como proxy | El router que ya tienes, con VPN integrada, OpenWrt o Tailscale | La nube sale a internet por tu router y resuelve la URL con tu IP | Sin costo extra | CGNAT del proveedor; no todos los routers lo soportan |
| Aparato que ya tienes | Celular Android viejo, NAS o tele con Android | Corre Tailscale o un proxy y presta tu IP | Sin costo extra | Que se apague, se actualice o se desconecte |
| Raspberry Pi | Pi Zero 2 W como proxy, o Pi 4/5 como servidor completo | Como proxy, igual que el router. Como servidor, corre el puente y sirve el stream al Echo. | Bajo consumo | ytm-rs no tiene descarga para ARM: hay que compilarlo |
| Mini PC o PC vieja | Intel N100, laptop o servidor casero (Proxmox, Unraid, Docker) | Corre ytm-rs tal cual, con su descarga para Linux x86\_64 | Más caro o más consumo | Ninguno técnico; es la opción más fácil |
| Echo Show como reproductor | Solo un Echo Show | Una web app (Alexa Web API for Games) corre en el Echo Show y usa el reproductor oficial de YouTube embebido, desde tu IP. Puede unirse a una sala de Escuchar juntos. | Sin hardware extra | API pensada para juegos; pantalla ocupada; muestra el video |
| Todo en la nube | Nada | Un servidor resuelve y retransmite todo el audio | Ancho de banda por canción | YouTube bloquea IPs de nube; la más frágil |

Descartado: rootear un Echo sin pantalla. Solo se ha logrado en modelos viejos, anula la garantía y no sirve para un proyecto comunitario.

### Riesgos comunes

- **IPv4 contra IPv6:** si quien resuelve la URL sale por IPv4 y el Echo por IPv6, YouTube ve dos IPs distintas y rechaza el link.
- **Tokens anti-bots de YouTube:** YouTube pide cada vez más pruebas de ser un navegador real. Conviene estudiar cómo lo resuelve ytm-rs hoy.
- **CGNAT:** muchos proveedores en México no dan IP pública. La conexión tiene que abrirse desde casa hacia afuera (WebSocket al relay, Tailscale o un túnel).
- **CORS en el Echo Show:** desde el navegador no se puede llamar a la API interna de YouTube como hace ytm-rs; por eso esa opción usa el reproductor embebido.

### Primer experimento

- [ ] Desde una PC en casa, resolver la URL de una canción y pasársela a una skill de prueba. Si el Echo la reproduce, el dongle ESP32 es viable.
- [ ] Revisar si el Echo y la PC salen por IPv4 o IPv6.
- [ ] Probar si la Alexa Web API for Games sigue funcionando en un Echo Show actual.

## Riesgos y decisiones abiertas

El mayor riesgo es la fase 3: Alexa exige HTTPS público y formatos específicos, y la sincronización con ytm-rs es delicada.

| Riesgo | Fase | Qué pasa | Cómo lo mitigamos |
| --- | --- | --- | --- |
| YouTube bloquea o limita búsquedas | 1 | Las búsquedas desde la nube fallan. | Hacer la búsqueda en el puente local, desde la IP de casa. |
| Cambia el protocolo de `remote.rs` | 1–3 | El puente deja de funcionar con una versión nueva. | Fijar versiones compatibles, tests contra el protocolo y hablar con el autor. |
| Configurar Alexa espanta a los usuarios | 1 | Nadie pasa de la instalación. | Guía con capturas, ASK CLI y un script de configuración. |
| El Echo no alcanza la PC | 3 | Sin HTTPS público en 443 no hay audio. | Cloudflare Tunnel con dominio propio, documentado paso a paso. |
| Cortes o desfase en el stream | 3 | Pausas, saltos o audio atrasado. | Partir del buffer de `chromecast.rs` y probar con varios modelos de Echo. |
| Uso fuera de lo permitido por YouTube | Todas | El proyecto se ve como un servicio de música. | Uso personal, sin publicar la skill, sin retransmitir audio a terceros. |
| Perder impulso a mitad del camino | Todas | Queda un repo a medias. | Cerrar cada fase con un release y algo que mostrar. |

Decisiones pendientes:

- [x] Nombre del proyecto y nombre de invocación de la skill: repo `ytm-rs-alexa`, invocación provisional "rust music" ("ytm" se descartó: se pronunciaría como letras sueltas).
- [x] Dónde se hace la búsqueda: puente local.
- [x] Lenguaje de la skill: Rust en Cloudflare Workers, igual que el relay.
- [x] Relay de la fase 1: nuevo, adaptado de `server/` de ytm-rs.
- [ ] Si el stream de la fase 3 vive dentro de ytm-rs (PR) o en el puente.

## Licencia, créditos y colaboración

El addon se publica bajo GPL-3, la misma licencia de ytm-rs. Así se puede reutilizar y adaptar su código sin problemas, siempre que el addon siga siendo abierto.

- **README:** una sección de créditos al inicio que diga que es un addon no oficial de ytm-rs, con link al repo de grapedjuice.
- **Código adaptado:** un comentario en cada archivo con su origen, por ejemplo "adaptado de `src/chromecast.rs` de ytm-rs".
- **Avisos:** sin afiliación con YouTube, Google ni Amazon; YouTube Music y Alexa son marcas de sus dueños.
- **Colaboración:** contar la idea en el Discord de ytm-rs antes de avanzar mucho, proponer cambios por issue antes de abrir un PR y respetar su límite de dos PRs abiertos por persona.

## Difusión y portafolio

El valor para el portafolio está en que se vea terminado y bien presentado, no en el número de estrellas. Cada fase cierra con algo que se puede enseñar.

- [ ] Video demo de 20 a 30 segundos al inicio del README: un comando de voz y la música sonando.
- [ ] Diagrama de arquitectura en el README.
- [ ] Releases con binarios y changelog en cada fase.
- [ ] Artículo al cerrar la fase 1: cómo se conectan Alexa, el relay y ytm-rs.
- [ ] Artículo al cerrar la fase 3: lo que costó poner audio en el Echo (HTTPS, formatos, sincronización).
- [ ] Compartir en el Discord de ytm-rs, r/rust, dev.to y LinkedIn.
- [ ] Fijar el repo en tu perfil de GitHub y enlazarlo desde tu portafolio.

## Fuentes

- [ytm-rs en GitHub](https://github.com/grapedjuice/ytm-rs)
- [Stream Long-Form Audio with AudioPlayer (Alexa)](https://developer.amazon.com/es-MX/docs/alexa/custom-skills/use-long-form-audio.html)
- [AudioPlayer Interface Reference (Alexa)](https://developer.amazon.com/docs/alexa/custom-skills/audioplayer-interface-reference.html)

* [About Alexa Web API for Games](https://developer.amazon.com/en-US/docs/alexa/web-api-for-games/alexa-games-about.html)
