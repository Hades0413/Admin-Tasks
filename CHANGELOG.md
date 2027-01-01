# Cambios

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/); versiones según [SemVer](https://semver.org/lang/es/).

## [1.1.0] - 2026-12-31

### Añadido
- **Actualizaciones → Sistema (apt)**: avisa de los paquetes retenidos (los que `apt-get upgrade` no
  aplica porque exigen instalar o quitar otros), con lo que se instalaría y se quitaría.
  - Botón **Actualización completa** (`full-upgrade`), solo tras confirmar la lista de cambios y con
    punto de restauración previo si está activado. No se ejecuta si quitaría un paquete esencial, ni si
    al actualizar los índices quisiera instalar o quitar algo que no estaba en la lista confirmada.
  - «Actualizar todo» nunca la lanza por su cuenta.

### Rendimiento
- **Muchos menos archivos abiertos**: la lista de procesos ya no recorre cada hilo de cada programa
  ni deja abierto un archivo por proceso. En la bandeja, recién arrancada: de **873 descriptores a
  33**, de 18 hilos a 13 y de 68 a 62 MB de memoria (comparado con la 1.0.6 en el mismo equipo).
  Con la ventana abierta, de ~890 descriptores a ~62.
- La lista de procesos solo se construye al abrir **Procesos** y se suelta al liberar la interfaz.
- **Tema**: los cambios de GNOME llegan por señal del portal de ajustes (ya no se lanza `gsettings`
  cada 30 s). Sin portal, se consulta cada 60 s y solo con la ventana visible.
- El historial y los volúmenes de **Rendimiento** no se refrescan con la pestaña oculta.
- **Red** reutiliza durante 5 s el recorrido de procesos propietarios (antes 2,5 s).
- El registro de depuración solo está activo en compilaciones de desarrollo (o con `RUST_LOG`).

### Corregido
- Ya no dice «Sistema actualizado» cuando quedan paquetes retenidos.
- «Actualizar todo» no repite Snap ni Flatpak después de actualizar el sistema (que ya los incluye):
  vuelve a comprobar y solo lanza lo que siga pendiente.
- La lista de apt ya no se recorta cuando hay muchas actualizaciones pendientes.
- **Procesos → Hilos** contaba uno de menos en los programas con varios hilos.
- El seguimiento de copias, rescates y restauraciones ya no deja temporizadores al cerrar su vista.
- El registro de avisos ya emitidos no crece sin límite.

## [1.0.6] - 2026-12-25

### Añadido
- **Actualizaciones → Apps .deb**: busca nuevas versiones de las apps instaladas con un `.deb`
  suelto (Proton Mail, Proton Pass, Proton Authenticator, Obsidian, Imgo y la propia Admin Tasks).
  Marca las que quieras (o «Actualizar todo»): se descargan de la web oficial de cada app, se
  comprueba su suma (SHA-512 de Proton o SHA-256 de GitHub), que el paquete y la versión sean los
  esperados, se instalan todas con una sola contraseña y los archivos se borran al terminar.
  - Catálogo cerrado: la interfaz solo envía nombres de paquete, nunca URLs; la descarga solo se
    acepta desde los dominios oficiales; sin suma publicada no se instala.
  - Solo versiones estables (en Proton se ignoran las alfa y los accesos anticipados).

## [1.0.5] - 2026-12-24

### Rendimiento
- **Menos trabajo para systemd**: las alertas (cada 30 s con la ventana abierta, 60 s en la bandeja)
  pedían la lista completa de servicios y de archivos de unidad, lo que obligaba a systemd a leerlos
  todos del disco (~0,5 s de CPU de PID 1 cada vez, ~1,6 % constante). Ahora solo piden los fallidos.
- **Servicios de desarrollo** pedía esa misma lista cada 5 s (~11 % de CPU de systemd con la pestaña
  abierta). La lista de archivos de unidad se guarda 60 s y se renueva al habilitar o deshabilitar.
- **Actualizaciones**: una sola comprobación a la vez. Si Inicio, Actualizaciones y las alertas la
  pedían juntas se lanzaban varias tandas de apt, flatpak (~500 MB cada una), snap… en paralelo.
- Las comprobaciones automáticas (al abrir Inicio, en segundo plano) van de una en una y a prioridad
  baja de CPU y disco; el botón «Volver a buscar» sigue igual de rápido.
- Las alertas de puertos expuestos ya no recorren los archivos abiertos de todos los procesos.
- **Modos** se refresca cada 10 s (antes 5 s) y **Red** cada 6 s (antes 4 s); tras cada acción se
  sigue refrescando al instante.

## [1.0.4] - 2026-12-24

Igual que 1.0.3 (cuya publicación no llegó a generarse), más:

### Corregido
- Compila sin avisos con Rust 1.101 (nuevo lint `unnecessary_lazy_evaluations` en el historial).

## [1.0.3] - 2026-12-24

### Corregido
- **Actualizaciones → Rust (rustup)** mostraba siempre «rustup 1.26.0 → 1.29.4» aunque pulsaras
  Actualizar: el rustup de Ubuntu (apt) tiene desactivada la autoactualización y se actualiza con
  el sistema. Si rustup viene de un paquete, ya solo se comprueban las toolchains.
- **Proyectos**: un repositorio git dañado (objetos vacíos tras un apagón) aparecía como «Sin git».
  Ahora sale **«Repositorio dañado»** con el error de git y cómo recuperarlo.

### Añadido
- **Discos**: muestra la velocidad USB de cada disco externo y avisa si está conectado a USB 2.0
  (unos 35 MB/s), con la recomendación de usar un puerto USB 3 sin hub.

### Rendimiento
- Oculta en la bandeja, la interfaz se libera al minuto (antes a los 3): unos 190 MB de WebKit
  vuelven antes al sistema.
- Inicio calcula la memoria por aplicación cada 60 s (antes 30 s).
- El proceso principal limita los «arenas» de memoria de glibc a dos.

## [1.0.2] - 2026-12-09

### Añadido
- **Versiones → Borrar en .NET**: cada SDK tiene su botón de eliminar. Además del SDK se quitan
  sus runtimes, plantillas y paquetes, pero solo si ningún otro SDK instalado los usa (se lee del
  propio SDK). Las bandas de `sdk-manifests` no se tocan.
- **«Quitar antiguas (n)»** en Node, Java, Python, .NET y en la tarjeta mise: borra los parches
  antiguos que deja «Actualizar» (p. ej. Node 22.23.5 cuando ya tienes 22.24.0).

### Cambiado
- Las versiones antiguas salen marcadas como **«Versión anterior»** (ya tienes una más nueva de esa
  serie y mise la borra sola en 24 h), en vez del confuso «Instalada, fuera de la configuración».
  Ya no muestran «Usar».
- **Instalar** explica que la versión se añade a tu configuración global sin cambiar la activa, y
  ofrece sugerencias de un clic con las versiones que aún no tienes.
- Borrar una versión avisa de que también sale de `~/.config/mise/config.toml`.
- **Diseño en columnas**: cada tarjeta ocupa su altura real y ya no quedan huecos junto a tarjetas
  largas. En pantallas estrechas los botones de cada versión bajan a su propia línea.

## [1.0.1] - 2026-12-04

### Corregido
- **Actualizar Snap** fallaba con «access denied (intente con sudo)», tanto en su botón como en
  «Actualizar todo»: snapd rechaza `snap refresh` sin terminal. Ahora va por una tarea cerrada del
  ayudante (`snap-refresh`) que pide la contraseña con polkit.
- **Mantenimiento → Limpieza** mostraba errores con Docker apagado (lo normal: arranca bajo demanda).
  Sus elementos salen desmarcados con una nota, y si se marcan se omiten sin error.

### Añadido
- **Mantenimiento → «Dependencias de tus proyectos»**: borra de una vez node_modules, target, .venv, build,
  .gradle… de todos los proyectos de tus carpetas (los mismos criterios que la pestaña Proyectos: solo si
  corresponden al tipo de proyecto). Se salta los proyectos abiertos en una terminal, editor o servidor de
  desarrollo. Desmarcado por defecto.

### Mejorado: recomendaciones de Seguridad con contexto
- **Secure Boot**: analiza los módulos del kernel de terceros (VirtualBox, DKMS…), dice cuáles dejarían de
  funcionar, si tu clave MOK está inscrita y si el firmware está en modo configuración, y da los pasos en el
  orden correcto (VirtualBox solo firma sus módulos con Secure Boot ya activo).
- **PATH**: indica dónde se añade cada ruta (también en `~/.config/bash/`, `~/.bashrc.d/`, mise,
  `environment.d` y `/etc`), distingue SDK aún sin instalar de restos de programas, lista cada duplicado y
  ofrece «Quitar duplicados».
- **Puertos**: identifica el servicio aunque sea de otro usuario (p. ej. Avahi) y, con el cortafuegos
  bloqueando las entradas, lo marca como informativo.
- **SSH**: solo recomienda desactivar las contraseñas si ya tienes una clave autorizada (si no, te quedarías fuera).

## [1.0.0] - 2026-11-29

Primera versión pública.

### Incluye
- **26 pestañas**: Inicio, Asistente IA, Procesos, Rendimiento (con historial), Red, Modos, Servicios de desarrollo,
  Contenedores, Versiones, Proyectos, Actualizaciones (con puntos de restauración de Timeshift), Espacio en disco,
  Discos (montar al iniciar, salud SMART, cambiar nombre, rescate de datos), Copias de seguridad (restic), Instalar apps,
  Aplicaciones (desinstalación sin restos), Servicios del sistema, Apps al iniciar, Mantenimiento, Seguridad,
  Historial con deshacer, Identidad y claves, Usuarios, Preparar formateo, Guía y Ajustes.
- **Ayudante privilegiado mínimo** (`pkexec`) con lista cerrada de tareas validadas; la interfaz nunca corre como root.
- **Bandeja del sistema y alertas** (CPU, RAM, disco, GPU, servicios, puertos nuevos, errores de disco,
  actualizaciones de seguridad, copias atrasadas).
- **Ayuda contextual** en cada pestaña («¿Cómo funciona?») y guía completa con buscador.
- **Bajo consumo**: ventana bajo demanda (se descarga a los 3 min en la bandeja), muestreo adaptativo,
  pestañas cargadas al abrirlas y WebKit ajustado como visor de una sola página.

### Calidad
- CI en GitHub Actions: typecheck, compilación, `cargo fmt`, Clippy sin avisos, tests (incluida la verificación de
  permisos de Tauri), auditoría de dependencias y escaneo de secretos.
- Release automática del `.deb` con sumas SHA-256 y procedencia firmada (Sigstore).

[1.1.0]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.1.0
[1.0.6]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.6
[1.0.5]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.5
[1.0.4]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.4
[1.0.3]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.3
[1.0.2]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.2
[1.0.1]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.1
[1.0.0]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.0
