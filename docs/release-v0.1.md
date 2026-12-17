# Cerrar la fase 1: demo y release v0.1

Esto es lo que falta para cerrar la fase 1 y requiere tu Echo, tu ytm-rs y tus cuentas. El código
y la documentación ya están; lo que nadie ha hecho es correr la cadena completa. No marques la
fase como terminada ni etiquetes `v0.1.0` hasta que el punto 2 salga bien.

## 1. Subir el repo a tu cuenta personal

1. Con `gh auth status`, confirma que la cuenta activa es `davidxportillo`, no la del trabajo
   (`gh auth switch` si hace falta).
2. Crea `davidxportillo/ytm-rs-alexa` y empuja `main`. El historial local ya usa tu correo
   personal; comprueba con `git log --format=%ae | sort -u` antes de empujar.
3. Pon `repository` en `Cargo.toml` y mira que el CI de GitHub salga en verde. Es la primera vez
   que corre fuera de esta máquina.

## 2. Probar la cadena completa

**Hecho el 17 de diciembre de 2026** con un Echo real, un ytm-rs nightly y el relay desplegado en
Cloudflare, con Alexa+ desactivado: abrir la skill, "pon X", pausa, siguiente, volumen y encadenar
comandos funcionan. Con el puente apagado, Alexa avisa que la computadora no está conectada y qué hacer. Sigue
pendiente el mismo flujo en inglés con el Echo.
Alexa a veces se confunde y abre otra cosa en lugar de la skill; es de su reconocimiento del nombre,
no del código, y queda como limitación conocida.

Sigue [`install.es.md`](install.es.md) en tu cuenta y anota cada paso que no funcione, para
corregir la guía. Pruebas mínimas, con ytm-rs abierto y el puente conectado:

- [ ] `/status` del relay dice `bridge_connected: true`.
- [ ] "Alexa, pídele a rust music que ponga Bad Bunny" suena en la computadora.
- [ ] Pausa, siguiente, anterior, subir y bajar volumen, "qué está sonando".
- [ ] Con aleatorio activado en ytm-rs, "ponga X" sigue poniendo X y no otra canción.
- [ ] Con el puente apagado, Alexa dice que la computadora no está conectada.
- [ ] El mismo flujo en inglés (`en-US`), si tu Echo lo permite.
- [ ] `npx wrangler tail` no muestra `alexa request refused` en peticiones reales. Si aparece, la
      verificación de firma o de certificado necesita ajuste: es lo menos probado.
- [ ] La respuesta llega antes de que Alexa se rinda (unos 8 s). Si las búsquedas son lentas,
      sube el tiempo de espera del relay a unos 7 s.

Si algo falla, arréglalo en un commit pequeño antes de seguir.

## 3. Grabar el demo (20 a 30 segundos)

Un solo comando de voz y la música sonando, sin cortes largos:

1. Pantalla con ytm-rs en pausa, y el Echo a la vista o su audio claro.
2. Di "Alexa, pídele a rust music que ponga …" con una canción reconocible.
3. Muestra ytm-rs cambiando de canción y empezando a sonar.
4. Opcional, 5 segundos: "Alexa, dile a rust music que pause".

Guarda un GIF o MP4 corto (mejor menos de 10 MB) y ponlo al inicio de `README.md` y
`README.es.md`, justo debajo del aviso de no afiliación. No muestres tu token, `bridge.toml`, el
ID de tu skill ni el subdominio de tu relay.

## 4. Marcar la fase y publicar

1. En `ROADMAP.md`, marca la fase 1 como terminada, incluida la línea del video demo.
2. En `CHANGELOG.md`, cambia `[Unreleased]` por `[0.1.0] - AAAA-MM-DD` y deja debajo una sección
   `[Unreleased]` vacía. Quita de "Not yet" lo que ya funcione.
3. Sube la versión de `[workspace.package]` en `Cargo.toml` a `0.1.0` (esto actualiza
   `Cargo.lock`) y haz commit.
4. Etiqueta y empuja: `git tag v0.1.0 && git push origin v0.1.0`. El workflow `Release` compila
   los cuatro binarios y deja un release **en borrador**.
5. Revisa el borrador, descarga un binario de tu sistema, comprueba que
   `ytm-alexa-bridge --version` diga `0.1.0` y publícalo.
6. Cuando quieras, presenta la idea en el Discord de ytm-rs. La fase 2 (contribuir un comando de
   búsqueda nativo) empieza después y se decide aparte.
