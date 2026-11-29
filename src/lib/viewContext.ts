import { createContext, useContext } from "react";

/** Vista (pestaña) en la que se pinta un componente: la usa la ayuda contextual. */
export const ViewIdContext = createContext<string | null>(null);
export const useViewId = () => useContext(ViewIdContext);

/** Abrir una pestaña desde cualquier componente (la escucha App). */
export const NAVIGATE_UI_EVENT = "admin-tasks:navigate";
export const navigateTo = (view: string) => window.dispatchEvent(new CustomEvent(NAVIGATE_UI_EVENT, { detail: view }));
