# Guía para formatear e instalar Ubuntu de forma segura

Generada por Admin Tasks junto con tu copia del entorno.

## 1. Antes de formatear (no se puede deshacer)

- [ ] **Copia esta carpeta fuera del disco que vas a formatear** (otro disco, USB o la nube).
- [ ] **Claves SSH y GPG**: guárdalas *cifradas*, por ejemplo como adjuntos en tu base de datos de KeePassXC:
      `~/.ssh/id_*` y `gpg --export-secret-keys --armor > gpg.asc`. Admin Tasks no las copia a propósito.
- [ ] **KeePassXC**: copia tu archivo `.kdbx` (y el archivo de clave, si usas uno) a dos sitios distintos.
- [ ] **Bases de datos de Docker**: los volúmenes no van en esta copia. Usa `pg_dump`, `mysqldump` o `mongodump` (ver `docker.md`).
- [ ] **Archivos `.env` y certificados** de tus proyectos: muchos no están en git. Guárdalos cifrados.
- [ ] **Rota las claves que se hayan filtrado** (las que la auditoría encontró en tu historial). Si no lo haces, siguen siendo válidas.
- [ ] Navegadores: activa la sincronización (Chrome, Brave) o exporta los marcadores.
- [ ] Anota los códigos de licencia de tus programas de pago.

## 2. Instalación segura

1. En la BIOS/UEFI **activa Secure Boot** (restaura las claves de fábrica si está en «Setup Mode»).
2. Arranca el USB de Ubuntu 24.04 LTS (o la LTS más reciente) y elige:
   - **Funciones avanzadas → «Usar LVM y cifrado» (LUKS)**. Pon una frase de paso larga (5 o 6 palabras) y apúntala en KeePassXC.
   - Si te lo ofrece, marca **«Instalar software de terceros»**: así el driver de NVIDIA se firma para Secure Boot (te pedirá una contraseña MOK al reiniciar; acéptala en la pantalla azul).
3. Al crear tu usuario usa una contraseña distinta de la de LUKS.

## 3. Cuentas: separa los usos

| Cuenta | Para qué | Grupos |
|---|---|---|
| Tu usuario | Trabajo y desarrollo | `sudo` (pide contraseña). **No** en `docker`: usa Docker rootless. |
| `juegos` (opcional) | Steam, Roblox, Lunar Client, mods | Ninguno: es una cuenta estándar. Si un mod es malicioso, no llega a tus repos ni a tus claves. |

Crea la cuenta estándar en *Configuración → Sistema → Usuarios* y revisa los grupos en **Admin Tasks → Usuarios**.

## 4. Después de instalar

1. Restaura: `cd <esta carpeta> && ./restaurar.sh` (cada paso pregunta antes de ejecutarse).
2. Instala Admin Tasks (`sudo apt install --no-install-recommends ./Admin*.deb`) y aplica **Seguridad → Nivel «Recomendado»**.
3. Docker **rootless**: `dockerd-rootless-setuptool.sh install`. En compose publica los puertos como `127.0.0.1:5432:5432`.
4. Git sin contraseñas en claro: `gh auth login` (o `git config --global credential.helper libsecret`).
5. Pon passphrase a la clave SSH al restaurarla: `ssh-keygen -p -f ~/.ssh/id_ed25519`.
6. Añade `HISTCONTROL=ignoreboth` a `~/.bashrc`: un comando que empieza por espacio no se guarda en el historial.
7. Acceso remoto: solo **Tailscale**. Evita AnyDesk o TeamViewer siempre activos.
8. Activa Livepatch (`sudo pro attach` y después `sudo pro enable livepatch`) para recibir parches del kernel sin reiniciar.
9. Navegador: un perfil «Dev» con las extensiones de desarrollo y uno «Personal/Banca» casi limpio.
