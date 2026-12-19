// Estado de la descarga por portal. Vive mientras la app está abierta (no solo mientras se ve la vista),
// para no perder el avance ni el resultado al cambiar de pestaña.
import { api, onPortal } from '$lib/api'
import { ok, fallo } from '$lib/notify.svelte'

export const portal = $state({
  activo: false,
  log: [] as string[],
  resultado: null as { ok: boolean; mensaje: string } | null,
  captcha: null as { imagen: string; intento: number } | null,
  inicio: 0, // ms epoch del inicio de la corrida
  ultimo: 0, // ms epoch del último evento recibido
})

let iniciado = false

export async function iniciarStorePortal() {
  if (iniciado) return
  iniciado = true
  try { portal.activo = !!(await api.portalActivo()) } catch { /* sin backend */ }
  if (portal.activo && !portal.inicio) portal.inicio = Date.now()
  await onPortal((e) => {
    portal.ultimo = Date.now()
    if (e.tipo === 'captcha') portal.captcha = { imagen: e.imagen, intento: e.intento }
    else if (e.tipo === 'progreso') portal.log = [...portal.log.slice(-199), e.texto]
    else {
      portal.activo = false
      portal.captcha = null
      portal.resultado = { ok: e.ok, mensaje: e.mensaje }
      if (e.ok) ok('Descarga por portal terminada'); else fallo(new Error(e.mensaje))
    }
  })
}

export function portalArranca() {
  portal.log = []
  portal.resultado = null
  portal.activo = true
  portal.inicio = portal.ultimo = Date.now()
}
export function portalFalla() { portal.activo = false }
