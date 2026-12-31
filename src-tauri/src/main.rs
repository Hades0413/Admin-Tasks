// Evita una consola extra en Windows; no afecta a Linux.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // glibc crea una zona de memoria (arena) por hilo: en una app que casi
    // siempre espera, dos bastan y se ahorran decenas de MB de memoria residual.
    // SAFETY: se llama al principio, antes de crear hilos.
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 2);
    }
    // Modo helper privilegiado (lanzado por pkexec): no inicia la interfaz.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some(admin_tasks_lib::helper::HELPER_FLAG) {
        std::process::exit(admin_tasks_lib::helper::main(&args[2..]));
    }
    // WebKitGTK reserva mucha memoria para sus búferes DMA-BUF (~140 MB menos
    // sin ellos, medido con e2e/measure.mjs) y una interfaz como esta no los
    // necesita. Si el usuario ya fijó la variable, se respeta su valor.
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none() {
        // SAFETY: aún no hay otros hilos; nada lee el entorno a la vez.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
    // Equipos solo con gráfica NVIDIA: sin esto se cargan a la vez Mesa (con
    // LLVM) y el controlador de NVIDIA en cada proceso (~40 MB más, medido).
    // No se toca en equipos híbridos (Intel/AMD + NVIDIA) ni si ya está fijada.
    if std::env::var_os("__EGL_VENDOR_LIBRARY_FILENAMES").is_none()
        && let Some(vendor) = admin_tasks_lib::nvidia_only_egl_vendor()
    {
        // SAFETY: aún no hay otros hilos; nada lee el entorno a la vez.
        unsafe { std::env::set_var("__EGL_VENDOR_LIBRARY_FILENAMES", vendor) };
    }
    // El detalle de depuración solo en compilaciones de desarrollo (o con RUST_LOG).
    let default_log = if cfg!(debug_assertions) {
        "info,admin_tasks_lib=debug"
    } else {
        "info"
    };
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| default_log.into()),
        )
        .init();
    if std::env::args().any(|a| a == "--backup") {
        std::process::exit(admin_tasks_lib::run_cli_backup());
    }
    if std::env::args().any(|a| a == "--audit") {
        std::process::exit(admin_tasks_lib::run_cli_audit());
    }
    admin_tasks_lib::run();
}
