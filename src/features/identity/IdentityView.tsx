import { AlertTriangle, CheckCircle2, KeyRound, RefreshCw, XCircle } from "lucide-react";

import { api } from "../../api";
import { ErrorBanner, Loading, PageHeader } from "../../components/Common";
import { usePolling } from "../../hooks/usePolling";

const AGENT_LABEL: Record<string, string> = {
  openssh: "OpenSSH (ssh-agent)",
  "gnome-keyring": "GNOME Keyring",
  gcr: "GNOME (gcr)",
  gpg: "GnuPG (gpg-agent)",
  ninguno: "Ninguno",
};

function Check({ ok, children }: { ok: boolean | null; children: React.ReactNode }) {
  const Icon = ok === null ? AlertTriangle : ok ? CheckCircle2 : XCircle;
  return (
    <li className={ok === false ? "warn-text" : undefined}>
      <Icon size={14} /> {children}
    </li>
  );
}

/** Identidad del desarrollador: agente SSH, claves, firma de commits, GitHub CLI y secretos en claro. Solo lectura. */
export function IdentityView({ active }: { active: boolean }) {
  const { data: r, error, loading, refresh } = usePolling(api.identity.get, 15_000, active);

  return (
    <section className="view">
      <PageHeader title="Identidad y claves" subtitle="Tus claves SSH y GPG, la firma de commits y si tus credenciales están protegidas">
        <button className="btn" onClick={() => void refresh()} disabled={loading}>
          <RefreshCw size={15} /> Actualizar
        </button>
      </PageHeader>
      <ErrorBanner error={error} />
      {loading && !r && <Loading label="Revisando identidad…" />}

      {r && (
        <>
          {r.warnings.length > 0 && (
            <div className="banner banner-warn">
              {r.warnings.map((w) => (
                <p key={w}>
                  <AlertTriangle size={14} /> {w}
                </p>
              ))}
            </div>
          )}

          <div className="settings-grid">
            <div className="card">
              <h2>Agente SSH</h2>
              <ul className="checklist">
                <Check ok={r.agent.socket !== null}>En uso: {AGENT_LABEL[r.agent.kind] ?? r.agent.kind}</Check>
                <Check ok={r.agent.reachable}>{r.agent.reachable ? "Responde" : "No responde"}</Check>
                <Check ok={r.agent.loadedKeys.length > 0 ? true : null}>
                  {r.agent.loadedKeys.length > 0 ? `${r.agent.loadedKeys.length} clave(s) cargada(s)` : "Sin claves cargadas (¿KeePassXC bloqueado?)"}
                </Check>
                <Check ok={r.agent.competing.length === 0}>{r.agent.competing.length === 0 ? "Sin agentes que compitan" : `Otros agentes en marcha: ${r.agent.competing.join(", ")}`}</Check>
              </ul>
              {r.agent.socket && <p className="mono small muted">{r.agent.socket}</p>}
            </div>

            <div className="card">
              <h2>Git</h2>
              <ul className="checklist">
                <Check ok={!!r.git.userName && !!r.git.userEmail}>
                  {r.git.userName ?? "sin nombre"} &lt;{r.git.userEmail ?? "sin correo"}&gt;
                </Check>
                <Check ok={r.git.commitsSigned}>{r.git.commitsSigned ? `Commits firmados (${r.git.format ?? "gpg"})` : "Commits sin firmar"}</Check>
                {r.git.commitsSigned && <Check ok={r.git.allowedSigners}>{r.git.allowedSigners ? "Firmas verificables en local (allowed_signers)" : "Sin allowed_signers: git log no puede verificar tus firmas"}</Check>}
              </ul>
              {r.git.signingKey && <p className="mono small muted">{r.git.signingKey}</p>}
            </div>

            <div className="card">
              <h2>GitHub CLI</h2>
              <ul className="checklist">
                <Check ok={r.ghUser !== null ? true : null}>{r.ghUser ? `Sesión: ${r.ghUser}` : "Sin sesión (gh auth login)"}</Check>
                {r.ghStorage && <Check ok={r.ghStorage === "keyring"}>{r.ghStorage === "keyring" ? "Token en el llavero cifrado" : "Token en texto plano"}</Check>}
              </ul>
            </div>
          </div>

          <div className="card">
            <h2>
              <KeyRound size={16} /> Claves en ~/.ssh
            </h2>
            {r.keys.length === 0 ? (
              <p className="muted">No hay claves.</p>
            ) : (
              <ul className="version-list">
                {r.keys.map((k) => (
                  <li key={k.file}>
                    <div className="version-main">
                      <strong>{k.file.split("/").pop()}</strong>
                      <span className="tag">{k.kind}</span>
                      {k.loaded && <span className="pill pill-ok">Cargada</span>}
                      {k.hasPassphrase === true && <span className="pill pill-ok">Con passphrase</span>}
                      {k.hasPassphrase === false && <span className="pill pill-bad">Sin passphrase</span>}
                      {!k.permissionsOk && <span className="pill pill-bad">Permisos abiertos</span>}
                    </div>
                    <div className="mono small muted ellipsis">
                      {k.fingerprint} · {k.comment}
                    </div>
                  </li>
                ))}
              </ul>
            )}
          </div>

          <div className="card">
            <h2>Credenciales en texto plano</h2>
            {r.plaintext.length === 0 ? (
              <p className="ok-text">
                <CheckCircle2 size={15} /> Ninguna encontrada (git, GitHub CLI, Docker, npm, PyPI).
              </p>
            ) : (
              <ul className="version-list">
                {r.plaintext.map((p) => (
                  <li key={p.path}>
                    <div className="version-main">
                      <strong>{p.what}</strong>
                    </div>
                    <div className="mono small">{p.path}</div>
                    <div className="muted small">{p.advice}</div>
                  </li>
                ))}
              </ul>
            )}
          </div>
        </>
      )}
    </section>
  );
}
