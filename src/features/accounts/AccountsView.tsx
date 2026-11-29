import { ExternalLink, Lock, Minus, Plus, ShieldAlert, Unlock, UserRound } from "lucide-react";
import { useState } from "react";

import { api, errorMessage, type Account, type GroupInfo, type TaskReport } from "../../api";
import { ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { ConfirmDialog } from "../../components/ConfirmDialog";
import { Modal } from "../../components/Modal";
import { notifyError } from "../../lib/notify";
import { useToast } from "../../components/Toast";
import { usePolling } from "../../hooks/usePolling";

const RISK_LABEL: Record<GroupInfo["risk"], string> = { admin: "Admin", root: "≈ root", high: "Alto", medium: "Medio", low: "Bajo" };

type Pending = { action: string; user: string; group?: string; title: string; detail: string };

export function AccountsView({ active }: { active: boolean }) {
  const toast = useToast();
  const { data, error, loading, refresh } = usePolling(api.accounts.list, null, active);
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState(false);
  const [sudo, setSudo] = useState<TaskReport | null>(null);

  const run = async (p: Pending) => {
    setPending(null);
    setBusy(true);
    try {
      const r = await api.accounts.action(p.action, p.user, p.group);
      toast.push(r.ok ? "success" : "error", r.message);
      await refresh();
    } catch (err) {
      notifyError(toast, err, "No se pudo aplicar");
    } finally {
      setBusy(false);
    }
  };

  const auditSudo = async () => {
    try {
      setSudo(await api.accounts.sudoAudit());
    } catch (err) {
      toast.push("error", "No se pudo revisar sudo", errorMessage(err));
    }
  };

  return (
    <section className="view">
      <PageHeader title="Usuarios" subtitle="Quién puede administrar el equipo y con qué permisos">
        <button className="btn" onClick={() => void auditSudo()}>
          <ShieldAlert size={15} /> Revisar reglas de sudo
        </button>
        <button className="btn" onClick={() => void api.accounts.openSettings().catch((e) => toast.push("error", "No se pudo abrir", errorMessage(e)))}>
          <ExternalLink size={15} /> Crear usuario / cambiar contraseña
        </button>
      </PageHeader>

      <p className="hint">
        Consejo: usa una cuenta estándar (sin sudo) para juegos y mods, y no metas a tu usuario en «docker» (equivale a root sin contraseña); usa Docker rootless. Los cambios de grupo se aplican al volver
        a iniciar sesión.
      </p>
      <ErrorBanner error={error} />
      {data?.uid0Accounts.length ? <div className="banner banner-error">Cuentas con UID 0 además de root: {data.uid0Accounts.join(", ")}. Si no las creaste tú, el equipo puede estar comprometido.</div> : null}
      {loading && !data && <Loading />}

      <div className="account-list">
        {(data?.accounts ?? []).map((a) => (
          <AccountCard
            key={a.name}
            account={a}
            groups={data?.manageableGroups ?? []}
            lastAdmin={a.isAdmin && (data?.adminCount ?? 0) <= 1}
            busy={busy}
            onAsk={setPending}
          />
        ))}
      </div>

      <ConfirmDialog open={pending !== null} title={pending?.title ?? ""} confirmLabel="Aplicar" onConfirm={() => pending && void run(pending)} onCancel={() => setPending(null)}>
        <p>{pending?.detail}</p>
        <p className="muted small">Pide tu contraseña (polkit).</p>
      </ConfirmDialog>

      <Modal open={sudo !== null} title="Reglas de sudo" onClose={() => setSudo(null)}>
        <p>{sudo?.message}</p>
        {sudo?.output && <pre className="log-box small-box">{sudo.output}</pre>}
        <p className="muted small">Las reglas NOPASSWD permiten ejecutar comandos como root sin contraseña: cualquier programa con tu usuario podría usarlas.</p>
      </Modal>
    </section>
  );
}

function AccountCard({ account: a, groups, lastAdmin, busy, onAsk }: { account: Account; groups: GroupInfo[]; lastAdmin: boolean; busy: boolean; onAsk: (p: Pending) => void }) {
  const has = (g: string) => a.groups.some((x) => x.name === g);
  return (
    <article className="account-card">
      <header>
        <div className="account-id">
          <UserRound size={28} />
          <div>
            <h3>
              {a.fullName || a.name} {a.isCurrent && <span className="tag">tú</span>}
            </h3>
            <span className="muted small mono">
              {a.name} · UID {a.uid} · {a.shell}
            </span>
          </div>
        </div>
        <div className="btn-group">
          {a.isAdmin ? <span className="pill pill-warn">Administrador</span> : <span className="pill pill-ok">Estándar</span>}
          {!a.canLogin && <span className="pill pill-muted">Sin login</span>}
          {!a.isCurrent && (
            <>
              <button
                className="icon-btn"
                title="Bloquear cuenta" aria-label="Bloquear cuenta"
                disabled={busy || lastAdmin}
                onClick={() => onAsk({ action: "lock", user: a.name, title: `¿Bloquear ${a.name}?`, detail: "No podrá iniciar sesión (ni por SSH con clave) hasta que la desbloquees. Sus archivos no se tocan." })}
              >
                <Lock size={15} />
              </button>
              <button className="icon-btn" title="Desbloquear cuenta" aria-label="Desbloquear cuenta" disabled={busy} onClick={() => onAsk({ action: "unlock", user: a.name, title: `¿Desbloquear ${a.name}?`, detail: "Podrá volver a iniciar sesión." })}>
                <Unlock size={15} />
              </button>
            </>
          )}
        </div>
      </header>
      <div className="group-chips">
        {groups.map((g) => {
          const member = has(g.name);
          const locked = member && g.name === "sudo" && lastAdmin;
          return (
            <button
              key={g.name}
              className={`group-chip ${member ? "is-member" : ""} risk-${g.risk}`}
              title={locked ? "Es el único administrador: no se puede quitar" : g.description}
              disabled={busy || locked}
              onClick={() =>
                onAsk({
                  action: member ? "group-remove" : "group-add",
                  user: a.name,
                  group: g.name,
                  title: `${member ? "Quitar" : "Añadir"} «${g.name}» ${member ? "a" : "para"} ${a.name}`,
                  detail: `${g.description}.`,
                })
              }
            >
              {member ? <Minus size={12} /> : <Plus size={12} />} {g.name}
              <span className="group-risk">{RISK_LABEL[g.risk]}</span>
            </button>
          );
        })}
      </div>
      {a.otherGroups.length > 0 && <p className="muted small">Otros grupos: {a.otherGroups.join(", ")}</p>}
    </article>
  );
}
