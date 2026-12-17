# Guía de instalación

> **No oficial y experimental.** Sin afiliación con YouTube, Google, Amazon ni el proyecto
> ytm-rs. [Read in English](install.md)
>
> **Estado real:** cada pieza se probó por separado, con simulaciones en lugar de las demás.
> La cadena completa, con un Echo real y un ytm-rs real, todavía no se ha ejecutado. Es
> probable que encuentres detalles por pulir; avísame si pasa.

Vas a montar tres cosas, cada una en tu propia cuenta: un relay en Cloudflare (gratis), un
puente en la computadora donde corre ytm-rs y una skill de Alexa en modo desarrollo. La skill
nunca se publica: solo la pueden usar los Echo con la sesión de tu cuenta de Amazon.

Necesitas: [ytm-rs](https://github.com/grapedjuice/ytm-rs), una cuenta gratuita de
[Cloudflare](https://dash.cloudflare.com/sign-up), una cuenta de
[desarrollador de Amazon](https://developer.amazon.com/) (la misma de tu Echo), Rust estable con
el target `wasm32-unknown-unknown` y Node.js 22 o superior.

```sh
git clone https://github.com/davidxportillo/ytm-rs-alexa   # o tu fork
cd ytm-rs-alexa
```

## 1. Crea un token

Un secreto compartido entre el relay y el puente. No lo subas a git.

```sh
openssl rand -hex 32
```

Sin `openssl` sirven 32 o más caracteres aleatorios (un gestor de contraseñas los genera).

## 2. Activa el control remoto en ytm-rs

En ytm-rs abre Ajustes › Connections y activa el control remoto. Viene apagado y solo escucha
en `127.0.0.1:26540`, dentro de tu computadora.

El "pon X" por voz necesita un ytm-rs reciente: el comando `enqueue`, del que depende, está en
las compilaciones nightly de la 0.4.3 y posteriores. La versión 0.4.2 responde a pausa,
siguiente, volumen y similares, pero ignora `enqueue` en silencio, y "pon X" falla con "Algo
salió mal". Mira la versión de tu instalación (en Windows, las propiedades de ytm-rs.exe).

## 3. Despliega el relay

```sh
cd relay
npx wrangler login
npx wrangler deploy
```

La primera compilación tarda unos minutos (compila `worker-build`). Al terminar imprime la
dirección del Worker, algo como `https://ytm-alexa-relay.TU-SUBDOMINIO.workers.dev`. Guárdala.

Si wrangler dice que no pudo registrar un subdominio `workers.dev`, abre la sección Workers del
panel de Cloudflare, elige un nombre ahí (pasa a formar parte de la dirección de tu relay) y
vuelve a ejecutar `npx wrangler deploy`. Los primeros minutos tras crear un subdominio, la
dirección puede dar un error de TLS hasta que Cloudflare emite su certificado; espera unos minutos.

Dale el token:

```sh
npx wrangler secret put TOKEN
```

Compruébalo. `bridge_connected` es `false` porque todavía no hay puente:

```sh
curl -H "Authorization: Bearer TU_TOKEN" https://ytm-alexa-relay.TU-SUBDOMINIO.workers.dev/status
```

## 4. Ejecuta el puente

```sh
cd ..                                  # de vuelta a la raíz del repo
cp bridge.example.toml bridge.toml     # git ignora bridge.toml
```

Edita `bridge.toml`: pon en `relay_url` la dirección de tu Worker con `wss://` y `/bridge`
(`wss://ytm-alexa-relay.TU-SUBDOMINIO.workers.dev/bridge`) y en `token` tu token. Con ytm-rs
abierto:

```sh
cargo run --release -p ytm-alexa-bridge
```

Repite la petición a `/status`: ahora `bridge_connected` debe ser `true`. El puente se
reconecta solo si se cae la red o se reinicia el relay, y no abre puertos. Con `--debug` muestra
lo que envía y recibe. Para probar solo la búsqueda:
`cargo run --release -p ytm-alexa-bridge -- --search bad bunny`.

En lugar de compilar, puedes bajar el archivo para tu sistema desde la página de Releases del
proyecto, cuando exista una (Windows, macOS y Linux x86_64; macOS también en Apple silicon).
Compáralo con `SHA256SUMS`, descomprímelo, pon tu `bridge.toml` junto al programa y ejecuta
`ytm-alexa-bridge`. `ytm-alexa-bridge --version` dice qué versión es. Los programas no están firmados, así que
SmartScreen de Windows ("Más información" › "Ejecutar de todas formas") o Gatekeeper de macOS
(clic derecho › Abrir, o `xattr -d com.apple.quarantine ytm-alexa-bridge`) pueden detenerlo la
primera vez. Compilarlo tú mismo lo evita.

## 5. Crea la skill

Instala el [ASK CLI](https://developer.amazon.com/es-MX/docs/alexa/smapi/quick-start-alexa-skills-kit-command-line-interface.html)
y vincúlalo a tu cuenta de desarrollador:

```sh
npm install -g ask-cli
ask configure
```

En `skill/skill-package/skill.json` cambia el endpoint de ejemplo
`https://YOUR-RELAY.YOUR-SUBDOMAIN.workers.dev/alexa` por la dirección de tu relay seguida de
`/alexa`. No subas ese cambio a git. Luego:

```sh
cd skill
ask deploy
```

`ask deploy` crea la skill e imprime su ID, que empieza con `amzn1.ask.skill.` (también está
en la consola de desarrollador de Alexa y en `skill/.ask/ask-states.json`, si tu versión del ASK CLI lo escribe). Díselo al relay para
que solo acepte peticiones de tu skill:

```sh
cd ../relay
npx wrangler secret put ALEXA_SKILL_ID
```

Mientras no lo pongas, el relay rechaza todas las peticiones de Alexa.

Si la consola dice que el certificado del endpoint no se acepta, cambia `sslCertificateType` a
`Trusted` en `skill.json` y vuelve a desplegar.

## 6. Pruébala

Di "Alexa, pídele a rust music que ponga Bad Bunny". También puedes escribir la frase en la
pestaña Test de la consola de desarrollador. La música suena en la computadora, no en el Echo.
Las frases disponibles están en
[`skill/`](../skill/skill-package/interactionModels/custom/es-MX.json).

**Alexa+ puede bloquearla.** En nuestras pruebas, con Alexa+ activado, Alexa rechazaba la skill con
"este dispositivo no es compatible" (en inglés, "Sorry, that is not supported on this device"), a
veces sí y a veces no, sin llegar a llamar al relay, mientras la consola de desarrollador
funcionaba. Al salir de Alexa+ ("Alexa, exit Alexa+", o los pasos de Amazon) funcionó siempre. Es lo
que vimos en una cuenta, no algo que Amazon documente, y puede cambiar con Alexa+. Si no puedes
salir, añadir la palabra "skill" al final ("Alexa, abre rust music skill") la hizo funcionar en
nuestras pruebas. Usa "pídele a ..." o "ask ...", y no solo "abre", si Alexa toma el nombre por
una app.

La skill se queda abierta después de un comando, así que puedes seguir con "pausa", "siguiente" o
"sube el volumen" sin repetir el nombre. Se cierra sola tras unos segundos de silencio.

Cada comando empieza con el nombre de la skill, por ejemplo "Alexa, dile a rust music que
pause", porque Alexa solo deja actuar a una skill mientras hablas con ella.

## Cuando algo falla

| Lo que dice Alexa | Qué significa |
| --- | --- |
| "Tu computadora no está conectada." | El puente no está corriendo o no llega al relay. Revisa `/status`, el token y `relay_url`. |
| "No puedo hablar con ytm-rs." | ytm-rs está cerrado o el control remoto está apagado (paso 2). |
| "ytm-rs no respondió a tiempo." | El relay espera 6 segundos; la búsqueda o ytm-rs tardaron demasiado. Inténtalo otra vez. |
| "No encontré eso." | La búsqueda no halló nada. Dilo de otra forma. |
| "Todavía no puedo poner playlists." | El puente aún no soporta playlists. |
| "Hubo un problema con la respuesta de la skill" (palabras de Alexa) | El relay rechazó o falló. Ejecuta `npx wrangler tail` en `relay/` y busca `alexa request refused`; indica qué comprobación falló. Lo habitual es un `ALEXA_SKILL_ID` equivocado o un endpoint que no termina en `/alexa`. |

Para cambiar el nombre de invocación, edita `invocationName` en los dos archivos de
`skill/skill-package/interactionModels/custom/` y vuelve a desplegar. No hay que tocar código.

## Privacidad

El relay ve tus comandos y el título y artista de la canción actual (para responder "qué está
sonando"). No guarda nada en disco. La búsqueda de canciones corre en tu computadora, desde tu
propia IP. El token y `bridge.toml` no salen de tus máquinas.
