// Avisos efímeros (éxito / error) compartidos por todas las vistas.
export type Aviso = { id: number; tipo: 'ok' | 'error'; texto: string }
let n = 0
export const avisos = $state<{ lista: Aviso[] }>({ lista: [] })

export function avisar(tipo: Aviso['tipo'], texto: string) {
  const id = ++n
  avisos.lista.push({ id, tipo, texto })
  setTimeout(() => (avisos.lista = avisos.lista.filter((a) => a.id !== id)), tipo === 'error' ? 8000 : 3500)
}
export const ok = (t: string) => avisar('ok', t)
export const fallo = (e: unknown) => avisar('error', e instanceof Error ? e.message : String(e))
