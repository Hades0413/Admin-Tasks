/** Temas de ayuda: los usa la pestaña Guía y la ayuda «¿Cómo funciona?» de cada vista. */
export interface Topic {
  id: string;
  title: string;
  section: string;
  /** Qué es y para qué sirve. */
  what: string;
  /** Cómo se usa, paso a paso. */
  how: string[];
  /** Detalles de seguridad o avisos. */
  note?: string;
}

export const TOPICS: Topic[] = [
  // ── Primeros pasos ──
  {
    id: "start",
    section: "Primeros pasos",
    title: "Cómo moverte por la app",
    what: "Admin Tasks reúne en un solo sitio lo que normalmente harías con la terminal: instalar, actualizar, montar discos, vigilar recursos y revisar la seguridad.",
    how: [
      "Usa el menú de la izquierda o pulsa Ctrl+K y escribe lo que quieres hacer («montar disco», «modo juego», «actualizar»).",
      "Ctrl+1 … Ctrl+0 saltan a las primeras pestañas.",
      "Al pie del menú puedes cambiar entre modo sencillo (lo esencial) y avanzado (todo).",
      "Al cerrar la ventana la app sigue en la bandeja del sistema vigilando y avisando; para salir del todo usa «Salir» en el icono de la bandeja.",
      "Para que se abra sola al encender (minimizada en la bandeja): Ajustes → General → «Abrir Admin Tasks al iniciar el sistema».",
      "Las notificaciones tienen el botón «Ver en Admin Tasks», que abre la pestaña donde se resuelve el aviso.",
    ],
  },
  {
    id: "password",
    section: "Primeros pasos",
    title: "¿Por qué a veces pide contraseña?",
    what: "La app nunca se ejecuta como administrador. Cuando una acción lo necesita (instalar un paquete, montar al iniciar, actualizar el sistema) el sistema te pide la contraseña con su ventana oficial (polkit).",
    how: ["Comprueba qué acción estás aprobando antes de escribir la contraseña.", "Si cancelas, no se hace nada."],
    note: "Solo se pueden ejecutar tareas de una lista cerrada y con datos validados; nunca un comando libre.",
  },
  // ── General ──
  {
    id: "home",
    section: "General",
    title: "Inicio",
    what: "Resumen del equipo: avisos importantes, temperatura, servicios caídos, si hace falta reiniciar y qué apps usan más memoria.",
    how: [
      "Pulsa el botón de un aviso para ir a donde se arregla.",
      "El icono del robot pide al Asistente IA que te explique el aviso en lenguaje sencillo.",
      "Si un aviso no te interesa, «Ignorar» lo oculta con un motivo; puedes volver a mostrarlo.",
    ],
  },
  {
    id: "ai",
    section: "General",
    title: "Asistente IA",
    what: "Describe en lenguaje normal qué quieres instalar o configurar y la IA propone la forma más limpia (apt, Flatpak, mise o Docker).",
    how: [
      "Pulsa «Proveedor» y elige Claude, ChatGPT, Gemini u Ollama (local y gratis).",
      "Pega tu API key y pulsa Guardar: va al llavero cifrado del escritorio.",
      "Pulsa «Ver modelos» y elige uno de la lista.",
      "Escribe tu petición, revisa el plan y aprueba solo los pasos que quieras.",
    ],
    note: "Cada paso se valida (¿existe el paquete?, ¿el Flatpak está verificado?) y solo se ejecutan acciones de una lista cerrada. A la IA solo se envía tu petición y un resumen del equipo, nunca contraseñas ni claves.",
  },
  // ── Monitor ──
  {
    id: "processes",
    section: "Monitor",
    title: "Procesos",
    what: "Lo que se está ejecutando, con CPU, memoria y disco, como el Administrador de tareas.",
    how: ["Busca por nombre y ordena por columna.", "«Finalizar tarea» pide al programa que termine; «Forzar» lo cierra a la fuerza si no responde."],
  },
  {
    id: "performance",
    section: "Monitor",
    title: "Rendimiento",
    what: "Gráficas en tiempo real e historial (hasta 30 días) de CPU, memoria, discos, red y GPU.",
    how: ["Elige un recurso a la izquierda.", "Cambia de «En vivo» a 1 h, 24 h, 7 d o 30 d para ver el historial."],
  },
  {
    id: "network",
    section: "Monitor",
    title: "Red",
    what: "Conexiones activas y puertos abiertos a la red, con el programa que los usa.",
    how: [
      "Revisa los puertos marcados «Red»: si el cortafuegos está desactivado, cualquiera en tu red puede intentar conectarse a ellos.",
      "Para cerrar uno: si es un servicio, «Detener» (vuelve al reiniciar) o «Detener y no arrancar al iniciar»; si es un programa tuyo, «Finalizar proceso»; si es Docker, «Detener contenedor».",
      "Los cambios de servicios quedan en el Historial y se pueden deshacer.",
    ],
  },
  // ── Desarrollo ──
  {
    id: "modes",
    section: "Desarrollo",
    title: "Modos (juego, desarrollo…)",
    what: "Liberan recursos con un clic: cierran apps y paran servicios que no necesitas para lo que vas a hacer, y lo restauran después.",
    how: ["Elige un modo y revisa la vista previa de lo que se cerrará.", "Marca como «siempre activa» lo que nunca deba cerrarse.", "«Salir del modo» devuelve todo como estaba (también desde la bandeja)."],
  },
  {
    id: "devservices",
    section: "Desarrollo",
    title: "Servicios de desarrollo",
    what: "Bases de datos, servidores web, Docker, VPN… instalados en el equipo: arrancar, parar y decidir si se inician al encender.",
    how: ["Para ahorrar recursos, deja desactivado «al iniciar» lo que solo usas a veces y arráncalo cuando lo necesites."],
  },
  {
    id: "containers",
    section: "Desarrollo",
    title: "Contenedores",
    what: "Contenedores de Docker (también Docker sin root): estado, logs, iniciar y detener. El análisis de vulnerabilidades de imágenes (Trivy) está en Seguridad.",
    how: ["Inicia o detén contenedores uno a uno o todos a la vez.", "Abre sus registros para ver qué está pasando."],
  },
  {
    id: "versions",
    section: "Desarrollo",
    title: "Versiones",
    what: "Node, Java, Python, .NET, PHP, Go, Rust… instalados con mise, nvm, SDKMAN o el sistema: qué versión usas y cuáles tienes.",
    how: ["Instala una versión nueva o cambia la activa con un clic.", "Las terminales nuevas usan la versión elegida."],
  },
  {
    id: "projects",
    section: "Desarrollo",
    title: "Proyectos",
    what: "Tus repositorios git: rama, cambios sin guardar, versiones que piden (.nvmrc, .tool-versions…) y carpetas que ocupan espacio (node_modules, target…).",
    how: ["Añade tus carpetas de proyectos en Ajustes.", "«Instalar versiones» prepara lo que el proyecto pide; «Limpiar» borra dependencias que se pueden regenerar."],
  },
  // ── Sistema ──
  {
    id: "updates",
    section: "Sistema",
    title: "Actualizaciones y puntos de restauración",
    what: "Actualiza el sistema, Flatpak, Snap, lenguajes (mise), Rust y firmware desde un solo sitio. Con Timeshift puedes crear un punto de restauración antes de actualizar.",
    how: [
      "Pulsa «Comprobar» y luego «Actualizar» en cada origen o «Actualizar todo».",
      "Si apt retiene paquetes (exigen instalar o quitar otros), «Actualización completa» muestra qué cambiará antes de aplicarlo.",
      "Punto de restauración: instala Timeshift, ábrelo una vez y elige el tipo RSYNC y el disco donde guardar los puntos.",
      "Activa «Crear un punto antes de actualizar»: si el punto falla, no se actualiza.",
      "Para volver atrás pulsa «Restaurar…»: se hace desde Timeshift, que reinicia de forma segura.",
    ],
    note: "Los puntos guardan el sistema, no tus archivos personales. Si el disco de destino no está cifrado, guardan también datos sensibles del sistema: elige un destino cifrado si puedes.",
  },
  {
    id: "space",
    section: "Sistema",
    title: "Espacio en disco",
    what: "Qué ocupa más en tu carpeta personal y en el sistema, con atajos para limpiar.",
    how: ["Revisa las carpetas más grandes.", "Para borrar cachés y restos, usa Mantenimiento."],
  },
  {
    id: "disks",
    section: "Sistema",
    title: "Discos",
    what: "Tus discos y particiones como la app Discos: montar, desmontar, montar al iniciar y salud (SMART).",
    how: [
      "«Montar al iniciar» añade la partición a /etc/fstab con nofail (el equipo arranca aunque falte) y la monta.",
      "Si un disco aparece como «no detectado», «Identificar y montar al iniciar» lo reconoce como administrador y lo monta por su número de serie.",
      "Si un disco usa Btrfs con copias duplicadas (DUP), se repara solo: Admin Tasks te avisa cuando lo hace y si smartd detecta sectores nuevos.",
      "Si ves errores de lectura o la salud es mala, pulsa «Rescatar datos»: copia todo lo legible a otro disco sin escribir en el que falla y deja un informe con los archivos que no se pudieron recuperar.",
    ],
    note: "Admin Tasks no formatea ni particiona: para eso usa la app Discos de GNOME. Las particiones del sistema no ofrecen acciones.",
  },
  {
    id: "backups",
    section: "Sistema",
    title: "Copias de seguridad",
    what: "Copias cifradas y con versiones de tu carpeta personal con restic. Solo se guarda lo que cambia, así que ocupan poco y son rápidas.",
    how: [
      "Instala restic, elige una carpeta en otro disco y pulsa «Crear copias cifradas».",
      "Guarda en KeePassXC la contraseña que aparece: sin ella no podrás recuperar las copias si reinstalas.",
      "Elige «Cada día» o «Cada semana»: se hacen solas en segundo plano con la prioridad más baja.",
      "En Discos activa «Montar al iniciar» para el disco de las copias, o las automáticas fallarán.",
      "Para recuperar algo: «Ver versiones» → «Restaurar…». Se restaura en ~/Restaurado/, nunca encima de tus archivos.",
    ],
    note: "Las copias van cifradas: aunque alguien se lleve el disco, no puede leerlas sin la contraseña.",
  },
  {
    id: "packages",
    section: "Sistema",
    title: "Instalar apps",
    what: "Herramientas recomendadas con un clic e instalación limpia de .deb y AppImage descargados de la web del fabricante.",
    how: [
      "Herramientas recomendadas: solo repositorios de Ubuntu o Flathub verificado.",
      "Para un .deb o AppImage: pon el archivo en Descargas, compara su SHA-256 con el que publica el fabricante e instala.",
      "Los AppImage quedan en ~/Applications con su lanzador en el menú.",
    ],
    note: "Antes de usar un .deb o AppImage, busca si existe en Flathub o en apt: se actualizan solos.",
  },
  {
    id: "applications",
    section: "Sistema",
    title: "Aplicaciones",
    what: "Todo lo instalado (apt, Snap, Flatpak, AppImage, /opt) con desinstalación completa: también sus repositorios, claves y restos.",
    how: ["Busca la app y pulsa «Desinstalar»: verás antes exactamente qué se va a borrar."],
  },
  {
    id: "services",
    section: "Sistema",
    title: "Servicios del sistema",
    what: "Todos los servicios de systemd (del sistema y de tu sesión) con su estado y registros.",
    how: ["Filtra por nombre o estado.", "Arranca, para o desactiva al iniciar; cada cambio queda en el Historial y se puede deshacer."],
  },
  {
    id: "startup",
    section: "Sistema",
    title: "Apps al iniciar",
    what: "Programas que se abren solos al entrar en la sesión.",
    how: ["Desactiva lo que no necesites nada más encender: el escritorio estará listo antes."],
  },
  {
    id: "maintenance",
    section: "Sistema",
    title: "Mantenimiento",
    what: "Limpieza segura (cachés de apt, registros antiguos, volcados, versiones viejas de Snap…), diagnóstico y reparaciones.",
    how: ["Marca lo que quieras limpiar (ya viene calculado lo que ocupa cada cosa) y confirma.", "El diagnóstico propone arreglos con un clic."],
  },
  {
    id: "history",
    section: "Sistema",
    title: "Historial y deshacer",
    what: "Cada cambio que hace Admin Tasks en el equipo: instalaciones, discos, grupos, servicios, apps al iniciar…",
    how: ["Pulsa «Deshacer» para revertir una acción.", "Solo aparece cuando la acción tiene una inversa segura y de verdad cambió algo (por ejemplo, no desinstala un paquete que ya tenías)."],
  },
  // ── Seguridad ──
  {
    id: "security",
    section: "Seguridad",
    title: "Seguridad",
    what: "Auditoría del equipo con puntuación: cortafuegos, actualizaciones pendientes, servicios expuestos, permisos de archivos con secretos, SSH…",
    how: ["Pulsa «Analizar ahora» y empieza por lo marcado en rojo.", "Muchos hallazgos tienen «Arreglar»; los demás muestran los comandos para revisarlos."],
  },
  {
    id: "identity",
    section: "Seguridad",
    title: "Identidad y claves",
    what: "Tus claves SSH y GPG, el agente que las sirve y la firma de commits de git.",
    how: ["Revisa que solo haya un agente SSH y que tus claves tengan contraseña."],
  },
  {
    id: "accounts",
    section: "Seguridad",
    title: "Usuarios",
    what: "Cuentas del equipo y grupos con poder de administrador (sudo, docker…).",
    how: ["Quita grupos que una cuenta no necesite.", "La app impide dejarte sin ningún administrador."],
  },
  {
    id: "migration",
    section: "Seguridad",
    title: "Preparar formateo",
    what: "Exporta tu entorno (paquetes, Flatpaks, versiones, extensiones, ajustes del escritorio…) con un script para restaurarlo tras reinstalar.",
    how: ["Elige un destino fuera del disco del sistema y pulsa «Exportar».", "Las claves y contraseñas nunca se exportan."],
  },
  {
    id: "settings",
    section: "General",
    title: "Ajustes",
    what: "Tema (sistema, claro, oscuro o los colores de tu tema de GNOME), inicio con el sistema, bandeja, alertas, carpetas de proyectos y de auditoría, y copia de la configuración.",
    how: [
      "Apariencia → «Mi tema del escritorio» usa los colores de tu tema GTK, como el resto de apps.",
      "Copia de la configuración: exporta tus ajustes, catálogos y perfiles a un archivo e impórtalos en otro equipo (no incluye claves).",
    ],
  },
];

export const SECTIONS = ["Primeros pasos", "General", "Monitor", "Desarrollo", "Sistema", "Seguridad"];

