import { AlertTriangle, CheckCircle2, FolderDown, HardDriveDownload, Loader2, ShieldCheck } from "lucide-react";
import { useEffect, useState } from "react";

import { api, errorMessage, type DestinationCheck, type ExportSummary } from "../../api";
import { PageHeader } from "../../components/Common";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const BEFORE = [
  "Rota las claves de API que la auditoría encontró en tu historial (borrarlas no las invalida).",
  "Guarda cifradas tus claves SSH (~/.ssh/id_*) y GPG, por ejemplo como adjuntos en KeePassXC.",
  "Copia tu base de datos de KeePassXC (.kdbx) a dos sitios distintos.",
  "Respaldo de bases de datos de Docker: pg_dump / mysqldump / mongodump (los volúmenes no van en la copia).",
  "Guarda cifrados los .env y certificados de tus proyectos que no estén en git.",
  "Activa la sincronización del navegador o exporta los marcadores.",
  "Haz push de todas las ramas de tus repositorios.",
];

const INSTALL = [
  ["Activa Secure Boot en la BIOS", "Restaura las claves de fábrica si está en «Setup Mode»."],
  ["Cifrado completo de disco", "En el instalador: Funciones avanzadas → «Usar LVM y cifrado» (LUKS) con una frase de paso larga."],
  ["Software de terceros", "Marca «Instalar software de terceros»: el driver de NVIDIA se firma para Secure Boot (acepta la clave MOK al reiniciar)."],
  ["Cuentas separadas", "Tu usuario para trabajar (sudo, sin el grupo docker) y una cuenta estándar para juegos y mods."],
  ["Restaura y endurece", "Ejecuta restaurar.sh y aplica Seguridad → Nivel «Recomendado» en Admin Tasks."],
] as const;

export function MigrationView() {
  const toast = useToast();
  const { data: suggested } = usePolling(api.migration.suggested, null);
  const [dest, setDest] = useState("");
  const [check, setCheck] = useState<DestinationCheck | null>(null);
  const [exporting, setExporting] = useState(false);
  const [result, setResult] = useState<ExportSummary | null>(null);
  const [done, setDone] = useState<Set<number>>(() => new Set());

  useEffect(() => {
    if (suggested && !dest) setDest(suggested);
  }, [suggested, dest]);

  useEffect(() => {
    if (!dest) return;
    const id = window.setTimeout(() => void api.migration.check(dest).then(setCheck), 300);
    return () => window.clearTimeout(id);
  }, [dest]);

  const doExport = async () => {
    setExporting(true);
    try {
      const r = await api.migration.export(dest);
      setResult(r);
      toast.push("success", "Entorno exportado", r.path);
    } catch (err) {
      toast.push("error", "No se pudo exportar", errorMessage(err));
    } finally {
      setExporting(false);
    }
  };

  return (
    <section className="view">
      <PageHeader title="Preparar formateo" subtitle="Guarda tu entorno para dejarlo igual después de reinstalar Ubuntu" />

      <div className="steps">
        <article className="card step">
          <h2>
            <span className="step-num">1</span> Exporta tu entorno
          </h2>
          <p className="muted">
            Paquetes apt y repositorios, snaps, flatpaks, versiones de Node (con sus paquetes globales), JDKs, extensiones de VS Code y GNOME, ajustes de GNOME, tus servicios de systemd, crontab,
            configuración de Admin Tasks y archivos de configuración. Genera un <code>restaurar.sh</code> que pregunta antes de cada paso. <strong>No copia secretos.</strong>
          </p>
          <div className="inline-form">
            <input className="input mono" value={dest} onChange={(e) => setDest(e.target.value)} spellCheck={false} aria-label="Carpeta de destino" />
            <button className="btn btn-primary" disabled={exporting || !check?.ok} onClick={() => void doExport()}>
              {exporting ? <Loader2 size={15} className="spin" /> : <FolderDown size={15} />} Exportar
            </button>
          </div>
          {check && (
            <p className={check.ok && !check.sameDiskAsSystem ? "ok-text small" : "warn-text small"}>
              {check.ok && !check.sameDiskAsSystem ? <CheckCircle2 size={13} /> : <AlertTriangle size={13} />} {check.message}
            </p>
          )}
          {result && (
            <div className="export-result">
              <p>
                <strong>Guardado en</strong> <code>{result.path}</code>
              </p>
              <ul className="details">
                {result.items.map(([label, n]) => (
                  <li key={label}>
                    {label}: <strong>{n}</strong>
                  </li>
                ))}
              </ul>
              {result.warnings.map((w) => (
                <p key={w} className="warn-text small">
                  {w}
                </p>
              ))}
              <p className="muted small">Abre LEEME.md de esa carpeta: es esta misma guía, para tenerla después del formateo.</p>
            </div>
          )}
        </article>

        <article className="card step">
          <h2>
            <span className="step-num">2</span> Antes de borrar nada
          </h2>
          <ul className="checklist">
            {BEFORE.map((b, i) => (
              <li key={b}>
                <label className="check">
                  <input
                    type="checkbox"
                    checked={done.has(i)}
                    onChange={() =>
                      setDone((d) => {
                        const n = new Set(d);
                        if (n.has(i)) n.delete(i);
                        else n.add(i);
                        return n;
                      })
                    }
                  />
                  <span className={done.has(i) ? "done" : undefined}>{b}</span>
                </label>
              </li>
            ))}
          </ul>
          <p className="muted small">
            {done.size} de {BEFORE.length} hechos
          </p>
        </article>

        <article className="card step">
          <h2>
            <span className="step-num">3</span> Instala Ubuntu de forma segura
          </h2>
          <ol className="install-steps">
            {INSTALL.map(([title, desc]) => (
              <li key={title}>
                <strong>{title}</strong>
                <span className="muted">{desc}</span>
              </li>
            ))}
          </ol>
        </article>

        <article className="card step">
          <h2>
            <span className="step-num">4</span> Después de instalar
          </h2>
          <ul className="details">
            <li>
              <HardDriveDownload size={13} /> <code>cd {result?.path ?? dest} && ./restaurar.sh</code>
            </li>
            <li>
              <ShieldCheck size={13} /> Admin Tasks → Seguridad → <strong>Nivel de seguridad «Recomendado»</strong>
            </li>
            <li>Docker rootless (<code>dockerd-rootless-setuptool.sh install</code>) y puertos de bases de datos en 127.0.0.1</li>
            <li>
              <code>gh auth login</code> en lugar de guardar tokens en ~/.git-credentials, y passphrase en tu clave SSH
            </li>
            <li>Solo Tailscale para el acceso remoto · Livepatch activado · HISTCONTROL=ignoreboth</li>
          </ul>
        </article>
      </div>
    </section>
  );
}
