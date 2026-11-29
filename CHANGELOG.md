# Cambios

Formato basado en [Keep a Changelog](https://keepachangelog.com/es-ES/1.1.0/); versiones según [SemVer](https://semver.org/lang/es/).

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

[1.0.0]: https://github.com/Hades0413/Admin-Tasks/releases/tag/v1.0.0
