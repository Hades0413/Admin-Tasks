/** Fila vacía que ocupa el alto de las filas no pintadas (tablas virtualizadas). */
export function SpacerRow({ height }: { height: number }) {
  return (
    <tr aria-hidden className="spacer-row" style={{ height }}>
      <td colSpan={99} />
    </tr>
  );
}
