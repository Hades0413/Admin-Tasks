# Admin Tasks

[![CI](https://github.com/Hades0413/Admin-Tasks/actions/workflows/ci.yml/badge.svg)](https://github.com/Hades0413/Admin-Tasks/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Hades0413/Admin-Tasks)](https://github.com/Hades0413/Admin-Tasks/releases/latest)

Administrador del equipo para Ubuntu, al estilo del Administrador de tareas de Windows pero pensado también para
desarrolladores: procesos y rendimiento con historial, servicios de desarrollo y contenedores, versiones de lenguajes,
actualizaciones con punto de restauración, discos (montaje, salud SMART y rescate de datos), copias cifradas,
mantenimiento, auditoría de seguridad con arreglos de un clic, un asistente IA que **propone** instalaciones y
**solo ejecuta lo que tú apruebas**, e historial de cambios con deshacer.

Hecho con **Tauri v2** (Rust) y **React**: ~10 MB de RAM propia del backend, la interfaz se descarga sola cuando la app
pasa a la bandeja y nunca se ejecuta como root.

![Modos](docs/screenshots/modos.png)

## Instalación

Descarga el `.deb` de la [última release](https://github.com/Hades0413/Admin-Tasks/releases/latest) y verifícalo antes
de instalar:

```bash
sha256sum -c SHA256SUMS                                        # integridad
gh attestation verify Admin-Tasks_*.deb --repo Hades0413/Admin-Tasks   # compilado por el CI de este repositorio
sudo apt install --no-install-recommends ./Admin-Tasks_*.deb
```

Opcionales que la app aprovecha (sin dependencias recomendadas, así no se instala Postfix):

```bash
sudo apt install --no-install-recommends smartmontools lynis rkhunter
```

Requisitos: Ubuntu 24.04 o derivada con GNOME (X11 o Wayland). La primera vez se abre un asistente que deja elegir
el modo sencillo (8 pestañas esenciales) o el avanzado (todas) y si la app arranca con la sesión.

## Qué hace hoy

| Pestaña | Detalle |
|---|---|
| Inicio | Estado del equipo de un vistazo (seguridad, actualizaciones, espacio, temperatura, modo activo), **avisos con acceso directo** para resolverlos y las apps que más memoria usan (memoria real PSS) con cierre ordenado |
| Asistente IA | Describe qué quieres instalar y la IA (Claude, ChatGPT, Gemini u Ollama local, con tu propia API key) propone la forma más limpia (apt para el sistema, Flatpak para apps, mise para lenguajes, Docker rootless para servicios). Admin Tasks **valida cada paso** y **solo ejecuta acciones de una lista cerrada** que apruebas tú |
| Procesos | Lista ordenable y filtrable (CPU, memoria, disco, hilos) con mapa de calor; finalizar o forzar |
| Rendimiento | CPU total y por núcleo, memoria, cada disco físico con salud SMART, red y GPU (NVIDIA vía NVML, AMD vía sysfs); historial de 1 h a 30 días en SQLite |
| Red | «¿Quién usa el puerto…?» con botón para liberarlo y conexiones activas por proceso |
| Modos | Modo juego, ligero y desarrollo (y los tuyos): cierra apps por categoría, apaga o arranca servicios, ajusta energía, «No molestar» e indexación, con vista previa y **«Salir del modo»** |
| Servicios de desarrollo | MySQL, SQL Server, MongoDB, PostgreSQL, Redis, Docker, Jenkins, Nginx… con detección automática, perfiles de un clic y logs en vivo |
| Contenedores | Docker agrupado por proyecto compose, acciones por contenedor o grupo, logs en vivo y aviso de puertos expuestos |
| Versiones | Detecta todos los gestores (mise, asdf, nvm, SDKMAN, pyenv, rustup…), avisa de conflictos y cambia la versión activa de Node, Java y Python con un clic; también PHP, Rust y Android SDK |
| Proyectos | Rama y cambios sin subir de cada repositorio, versiones que pide cada proyecto (con instalación de las que falten) y limpieza de dependencias regenerables |
| Actualizaciones | apt, Flatpak, Snap, mise, rustup y firmware en un solo sitio, con las de seguridad destacadas y **punto de restauración** de Timeshift antes de actualizar |
| Espacio en disco | Qué ocupa tu carpeta personal, grandes consumidores y archivos de más de 500 MB |
| Discos | Montar, **montar al iniciar** (fstab por UUID con `nofail` y restauración automática si falla), salud SMART legible, errores de lectura, cambiar nombre y **rescatar datos** de un disco que falla |
| Copias de seguridad | Copias **cifradas y con versiones** con restic: asistente de 3 pasos, contraseña en el llavero, programación con systemd de usuario, retención y restauración en `~/Restaurado/` |
| Instalar apps | Herramientas recomendadas de un clic y `.deb`/AppImage descargados de la web oficial, con comprobación SHA-256 y simulación antes de instalar |
| Aplicaciones | Inventario de todo lo instalado (apt, Snap, Flatpak, `/opt`, AppImage) y **desinstalación sin restos** (configuración, caché, lanzadores, repositorio apt y su clave) |
| Servicios del sistema | Todos los servicios systemd (sistema y usuario) con filtro, tipo de inicio y logs |
| Apps al iniciar | Programas que arrancan con la sesión, activables sin tocar archivos del sistema |
| Mantenimiento | **Limpieza** con estimación de espacio, **Diagnóstico** (dpkg, servicios fallidos, inodos, NTP, errores de disco…) y **Optimización** |
| Seguridad | Auditoría de 20 comprobaciones con puntuación, niveles Básico/Recomendado/Estricto, arreglos de un clic y escaneo profundo (Trivy, Lynis, rkhunter) |
| Historial | Todo lo que Admin Tasks cambia, con **Deshacer** cuando existe una inversa segura |
| Identidad y claves | Agente SSH y agentes que compiten, claves y su protección, firma de commits, sesión de GitHub CLI y credenciales en texto plano (nunca muestra secretos) |
| Usuarios | Cuentas y grupos con poder de root, con protección anti-bloqueo |
| Preparar formateo | Exporta tu entorno con un `restaurar.sh` paso a paso y una guía de reinstalación segura |
| Guía | Qué hace cada pestaña y cómo usarla, con buscador; cada pestaña tiene además su ayuda «¿Cómo funciona?» |
| Ajustes | Apariencia (sistema, claro, oscuro o tu tema GTK), bandeja, inicio con la sesión, umbrales de alertas y editores del catálogo |

**Bandeja y alertas**: al cerrar la ventana sigue en la bandeja y avisa si la CPU se mantiene alta, se llena la RAM o
el disco, la GPU se calienta, un servicio falla, se abre un puerto nuevo, un disco tiene errores de lectura, hay
actualizaciones de seguridad o la copia de seguridad falla. Cada aviso abre la pestaña donde se resuelve.

**Atajos**: `Ctrl+K` abre la paleta de comandos («montar disco», «modo juego»…); `Ctrl+1` … `Ctrl+0` cambian de pestaña.

| | |
|---|---|
| ![Mantenimiento](docs/screenshots/mantenimiento.png) | ![Guía](docs/screenshots/guia.png) |

## Arquitectura

Backend en Rust por capas (dominio, infraestructura, casos de uso, comandos) e interfaz React con una carpeta por
pestaña. La interfaz solo habla con el backend a través de una fachada tipada; cada comando Tauri tiene su permiso
explícito.

```
src-tauri/src/
├── domain/       Modelos puros y serializables (contrato con la interfaz)
├── infra/        Adaptadores al SO: systemd por D-Bus, Docker Engine API, /proc, NVML, WebKit
├── app/          Casos de uso (servicios, discos, copias, seguridad, IA, mantenimiento…)
│   └── security/checks/   Una struct por comprobación (trait SecurityCheck)
├── helper/       Ayudante privilegiado: lista cerrada de tareas (pkexec)
├── commands/     Capa fina de comandos Tauri
└── state.rs      Inyección de dependencias
src-tauri/resources/   Catálogos (servicios, apps, perfiles, herramientas recomendadas) y política de polkit
src/
├── api/          Fachada tipada sobre los comandos (única puerta al backend)
├── hooks/        usePolling, usePerformance (eventos push), useWindowedRows…
├── components/   UI reutilizable (gráficas SVG sin dependencias, diálogos, avisos)
├── features/     Una carpeta por pestaña
└── lib/          Navegación, temas, textos de la guía
e2e/              Recorrido de todas las pestañas, medición de consumo y capturas (WebDriver)
```

- **Abierto/cerrado**: una comprobación de seguridad nueva es una struct que implementa `SecurityCheck` más una línea
  en `checks::all()`; un servicio nuevo, una entrada TOML.
- **Rendimiento**: un hilo muestrea y *empuja* los datos por eventos; cada segundo solo con Rendimiento o Procesos a la
  vista, cada 2 s si no, y cada 15 s en la bandeja sin enviar nada a la interfaz.

## Desarrollo

```bash
pnpm install
pnpm app:dev          # desarrollo con recarga en caliente (Rust sin optimizar)
pnpm app:build        # .deb en src-tauri/target/release/bundle/
```

Requisitos: Rust estable (≥ 1.90), Node 24, pnpm y las librerías de Tauri:

```bash
sudo apt install build-essential pkg-config file libwebkit2gtk-4.1-dev libssl-dev \
  libayatana-appindicator3-dev librsvg2-dev libxdo-dev libdbus-1-dev
```

| Comando | Para qué |
|---|---|
| `pnpm typecheck` | Comprobación de tipos de la interfaz |
| `pnpm build` | Compila la interfaz (Vite) |
| `cd src-tauri && cargo test` | Tests unitarios (parsers, validación, comprobaciones, catálogos) |
| `cargo test --test permisos` | Cada comando está registrado, permitido en `capabilities/` y usado por la interfaz |
| `cargo test -- --ignored --nocapture` | Pruebas contra el hardware y systemd reales |
| `cargo clippy --all-targets -- -D warnings` | Lint sin avisos |
| `cargo fmt --check` | Formato |
| `pnpm test:e2e` | Abre la app compilada y recorre las 26 pestañas buscando errores |
| `pnpm test:measure` | CPU y memoria reales (Inicio, Rendimiento y bandeja) contra los límites de `e2e/measure.mjs` |
| `pnpm test:screens` | Capturas de todas las pestañas a varios anchos (`WIDTHS=1280,900`) |

Las pruebas E2E necesitan `webkit2gtk-driver` y `tauri-driver` (`cargo install tauri-driver --locked`) y el binario
compilado con `pnpm tauri build --no-bundle`. `cargo test --release` sobrescribe ese binario con uno sin la interfaz
embebida: recompila antes de las pruebas E2E.

## CI/CD

| Flujo | Cuándo | Qué hace |
|---|---|---|
| [`ci.yml`](.github/workflows/ci.yml) | Cada push a `main` y cada pull request | Interfaz (typecheck, build, `pnpm audit`), Rust (`cargo fmt`, Clippy con `-D warnings`, tests) y escaneo de secretos (gitleaks) |
| [`release.yml`](.github/workflows/release.yml) | Al subir una etiqueta `vX.Y.Z` | Vuelve a pasar todo el CI, comprueba que la etiqueta coincide con la versión, compila el `.deb`, genera `SHA256SUMS`, firma la procedencia (Sigstore) y publica la release con las notas de `CHANGELOG.md` |
| [`dependabot.yml`](.github/dependabot.yml) | Semanal | Actualizaciones de Cargo, npm y de las acciones de GitHub |

Las acciones de terceros van **fijadas por SHA** y cada trabajo tiene los permisos mínimos.

**Publicar una versión**:

```bash
# 1. Subir la versión en package.json, src-tauri/tauri.conf.json y src-tauri/Cargo.toml
# 2. Añadir su sección en CHANGELOG.md
git commit -am "chore: versión X.Y.Z"
git tag -s vX.Y.Z -m "Admin Tasks X.Y.Z"
git push origin main vX.Y.Z
```

## Seguridad

- **La interfaz nunca se ejecuta como root ni guarda contraseñas.** Los servicios van por D-Bus a systemd con el diálogo
  de **polkit**.
- **Ayudante privilegiado mínimo** (`admin-tasks --helper`, lanzado con `pkexec`): solo acepta identificadores de una
  **lista cerrada** de tareas (`src-tauri/src/helper/tasks/`), con datos validados, entorno limpio, `PATH` fijo y tiempo
  máximo. Una contraseña por lote.
- **Asistente IA**: la IA nunca ejecuta comandos libres; solo propone acciones de la lista cerrada que el backend vuelve
  a validar. Las API keys van al llavero cifrado del escritorio y a la IA solo se envía la petición y un resumen del
  equipo, nunca secretos.
- **Nunca se usa una shell**: los programas externos se lanzan con argumentos fijos y entradas validadas.
- **Archivos del sistema**: antes de tocar uno (p. ej. `/etc/fstab`) se hace una copia y se restaura si algo falla;
  cada cambio queda en el Historial.
- **Tauri en mínimo privilegio**: permiso explícito por comando en `capabilities/default.json`, CSP estricta, sin
  plugins de shell ni de sistema de archivos.
- **La auditoría no expone secretos**: solo indica archivo y línea.

Para informar de una vulnerabilidad, abre un aviso privado en
[Security advisories](https://github.com/Hades0413/Admin-Tasks/security/advisories/new) en lugar de un issue público.

## Configuración

En `~/.config/admin-tasks/`:

| Archivo | Para qué |
|---|---|
| `settings.toml` | Ajustes de la app (también desde la pestaña Ajustes) |
| `profiles.toml` | Perfiles de servicios |
| `catalog.toml` | Añade o sustituye servicios del catálogo (se combinan por `id`) |
| `apps.toml` | Apps que reconocen los modos (juegos, desarrollo…) |

Ejemplo de servicio propio (formato completo en [`catalog.toml`](src-tauri/resources/catalog.toml)):

```toml
[[service]]
id = "rabbitmq"
name = "RabbitMQ"
category = "Mensajería"
units = ["rabbitmq-server.service"]
ports = [5672, 15672]
description = "Broker AMQP"
```

Sin interfaz: `admin-tasks --audit` imprime la auditoría de seguridad en JSON (para cron o CI).

## Hoja de ruta

| Fase | Estado |
|---|---|
| 1.0 · 26 pestañas, ayudante con lista cerrada, bandeja y alertas, CI/CD | **Hecho** |
| Actualizaciones automáticas de la app (updater de Tauri con firma) | Pendiente |
| Paquete AppImage y Flatpak | Pendiente |
| Pruebas E2E en el CI (pantalla virtual) | Pendiente |

## Licencia

[GPL-3.0-or-later](LICENSE) © 2026 Hades0413. Puedes usar, estudiar, modificar y redistribuir Admin Tasks;
las versiones modificadas que distribuyas deben publicarse con la misma licencia.
