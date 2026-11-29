import { X } from "lucide-react";
import { useEffect, useRef, type ReactNode } from "react";

interface Props {
  open: boolean;
  title: ReactNode;
  onClose: () => void;
  children: ReactNode;
  footer?: ReactNode;
  size?: "md" | "lg";
}

/** Ventana modal nativa (<dialog>): foco atrapado y cierre con Escape. */
export function Modal({ open, title, onClose, children, footer, size = "md" }: Props) {
  const ref = useRef<HTMLDialogElement>(null);
  useEffect(() => {
    const d = ref.current;
    if (!d) return;
    if (open && !d.open) d.showModal();
    if (!open && d.open) d.close();
  }, [open]);

  return (
    <dialog ref={ref} className={`dialog modal-${size}`} onCancel={onClose} onClose={() => open && onClose()}>
      <div className="modal-head">
        <h2>{title}</h2>
        <button className="icon-btn" onClick={onClose} aria-label="Cerrar">
          <X size={16} />
        </button>
      </div>
      {open && <div className="modal-body">{children}</div>}
      {footer && <div className="dialog-actions">{footer}</div>}
    </dialog>
  );
}
