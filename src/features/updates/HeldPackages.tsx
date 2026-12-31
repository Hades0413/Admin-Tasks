import { PackagePlus, Loader2 } from "lucide-react";
import { useState } from "react";

import type { FullUpgrade, UpdateSource } from "../../api";
import { ConfirmDialog } from "../../components/ConfirmDialog";

/** A partir de cuántos nombres la lista se pliega. */
const INLINE_MAX = 5;

const count = (n: number, one: string, many: string) => `${n} ${n === 1 ? one : many}`;

function PackageList({ label, names, fold = true }: { label: string; names: string[]; fold?: boolean }) {
  if (names.length === 0) return null;
  const list = (
    <ul className="details package-list mono small">
      {names.map((n) => (
        <li key={n}>{n}</li>
      ))}
    </ul>
  );
  const title = `${label} (${names.length})`;
  return fold && names.length > INLINE_MAX ? (
    <details className="small">
      <summary>{title}</summary>
      {list}
    </details>
  ) : (
    <div className="small">
      <strong>{title}:</strong>
      {list}
    </div>
  );
}

/** «necesitan instalar 2 paquetes nuevos y quitar 1». */
function requirement({ installNew, remove }: FullUpgrade): string {
  const parts = [
    installNew.length ? `instalar ${count(installNew.length, "paquete nuevo", "paquetes nuevos")}` : "",
    remove.length ? `quitar ${count(remove.length, "paquete", "paquetes")}` : "",
  ].filter(Boolean);
  return parts.length ? `necesitan ${parts.join(" y ")}` : "necesitan la actualización completa";
}

interface Props {
  source: UpdateSource;
  disabled: boolean;
  running: boolean;
  /** Recibe lo que se mostró al confirmar: el ayudante no se sale de ahí. */
  onFullUpgrade: (approved: FullUpgrade) => void;
}

/** Aviso de paquetes retenidos y, tras confirmarlo, la actualización completa. */
export function HeldPackages({ source, disabled, running, onFullUpgrade }: Props) {
  const [confirming, setConfirming] = useState(false);
  const { held, fullUpgrade } = source;
  if (held.length === 0) return null;

  return (
    <div className="banner banner-warn held-packages">
      <strong>
        {count(held.length, "paquete retenido", "paquetes retenidos")}: {requirement(fullUpgrade)}.
      </strong>
      <span className="small">«Actualizar» no los toca.</span>
      <PackageList label="Retenidos" names={held} />
      <PackageList label="Se instalarán" names={fullUpgrade.installNew} />
      <PackageList label="Se quitarán" names={fullUpgrade.remove} />
      <button className="btn btn-small" disabled={disabled} onClick={() => setConfirming(true)} title="Pide contraseña">
        {running ? <Loader2 size={13} className="spin" /> : <PackagePlus size={13} />} Actualización completa
      </button>
      <ConfirmDialog
        open={confirming}
        title="¿Hacer la actualización completa?"
        confirmLabel="Actualización completa"
        danger={fullUpgrade.remove.length > 0}
        onCancel={() => setConfirming(false)}
        onConfirm={() => {
          setConfirming(false);
          onFullUpgrade(fullUpgrade);
        }}
      >
        <p>Actualiza todo el sistema (apt), incluidos {count(held.length, "paquete retenido", "paquetes retenidos")}.</p>
        <PackageList label="Se INSTALARÁN" names={fullUpgrade.installNew} fold={false} />
        <PackageList label="Se QUITARÁN" names={fullUpgrade.remove} fold={false} />
        {fullUpgrade.remove.length === 0 && <p>No se quitará ningún paquete.</p>}
        <p className="muted small">
          Si al descargar los índices la actualización quisiera instalar o quitar algo que no está en esta lista, o
          quitar un paquete esencial del sistema, no se ejecuta.
        </p>
      </ConfirmDialog>
    </div>
  );
}
