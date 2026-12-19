// Capa delgada sobre los comandos Tauri de sat-app. Fuera de Tauri (vite dev en el
// navegador) responde con datos de ejemplo para poder revisar la UI.
import { invoke as tauriInvoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'

export type Contribuyente = { id: number; rfc: string; nombre: string; activo: boolean }
export type Tabla = { headers: string[]; rows: string[][] }
export type TickStats = {
  verificadas: number
  listas: number
  resolicitadas: number
  paquetes_descargados: number
  cfdi_importados: number
  errores: number
}
export type MotorStatus = { running: boolean; last_tick: string | null; stats: TickStats | null; last_error: string | null }
export type AppConfig = {
  mysql_dsn: string
  descargas_dir: string | null
  poll_interval_secs: number
  asegurar_met_pet: boolean
  max_concurrent_downloads: number
  import_auto: boolean
}
export type NuevaSolicitud = {
  contribuyente_id: number
  tipo: 'emitidos' | 'recibidos' | 'retenciones'
  desde: string
  hasta: string
  meta: boolean
  rfc_receptores: string[]
  complemento: string | null
}
export type ReporteTipo = 'solicitudes' | 'no-importados' | 'resumen' | 'bitacora' | 'listas'

export type PortalParams = { contribuyente_id: number; ciec: string; tipo: 'emitidos' | 'recibidos' | 'ambos'; desde: string; hasta: string }
export type PortalEvento =
  | { tipo: 'captcha'; imagen: string; intento: number }
  | { tipo: 'progreso'; texto: string }
  | { tipo: 'fin'; ok: boolean; mensaje: string }

export const enTauri = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window

const mockCfg: AppConfig = {
  mysql_dsn: 'mysql://root@127.0.0.1:3306/descarga_sat',
  descargas_dir: null,
  poll_interval_secs: 300,
  asegurar_met_pet: false,
  max_concurrent_downloads: 3,
  import_auto: true,
}
const mockContrib: Contribuyente[] = [
  { id: 1, rfc: 'AAA010101AAA', nombre: 'Abarrotes del Norte SA de CV', activo: true },
  { id: 2, rfc: 'XAXX010101000', nombre: 'Público en general', activo: true },
]
const mockSolicitudes: Tabla = {
  headers: ['id', 'rfc', 'tipo', 'fecha_ini', 'fecha_fin', 'id_sat', 'estado', 'estatus', 'descarga', 'numero_cfdis', 'paquetes', 'descargados', 'importados'],
  rows: [
    ['3', 'AAA010101AAA', 'Emitidos', '2024-03-01', '2024-03-31', 'a1b2c3d4-0003', '2', 'Solicitada', 'Pendiente', '', '0', '0', '0'],
    ['2', 'AAA010101AAA', 'Recibidos', '2024-02-01', '2024-02-29', 'a1b2c3d4-0002', '3', 'Terminada', 'Pendiente', '412', '2', '1', '0'],
    ['1', 'AAA010101AAA', 'Emitidos', '2024-01-01', '2024-01-31', 'a1b2c3d4-0001', '3', 'Terminada', 'Importada', '230', '1', '1', '1'],
  ],
}

// ── Simulación del canal portal en el navegador (sin Tauri) ──
const bus = new Set<(e: PortalEvento) => void>()
const emitir = (e: PortalEvento) => bus.forEach((f) => f(e))
const CAPTCHA_SVG = `data:image/svg+xml;utf8,${encodeURIComponent('<svg xmlns="http://www.w3.org/2000/svg" width="160" height="50"><rect width="160" height="50" fill="#eee"/><text x="20" y="35" font-size="28" font-family="monospace" fill="#444" transform="rotate(-4 80 25)">k7Qm2</text></svg>')}`
function simularPortal() { setTimeout(() => emitir({ tipo: 'progreso', texto: 'Iniciando sesión en el portal del SAT…' }), 100); setTimeout(() => emitir({ tipo: 'captcha', imagen: CAPTCHA_SVG, intento: 1 }), 400) }
function simularCaptcha(t: string | null) {
  if (!t) return emitir({ tipo: 'fin', ok: false, mensaje: 'el usuario canceló el captcha' })
  const pasos = ['Sesión iniciada. Consultando…', 'Emitidos 2025-01-01 → 2025-01-31 (2678399 s)', 'descargado portal_Emitidos_G-0001.zip']
  pasos.forEach((texto, i) => setTimeout(() => emitir({ tipo: 'progreso', texto }), 300 * (i + 1)))
  setTimeout(() => emitir({ tipo: 'fin', ok: true, mensaje: '230 comprobantes importados · 4 consultas, 2 particiones, 0 sin datos' }), 1300)
}

function mock(cmd: string, args: Record<string, unknown>): unknown {
  switch (cmd) {
    case 'contribuyentes_list': return mockContrib
    case 'contribuyente_save': return 3
    case 'solicitud_crear': return [4]
    case 'solicitudes_list': return mockSolicitudes
    case 'paquetes_list':
      return { headers: ['paquete_id', 'paquete', 'estado', 'registros', 'importado', 'mensaje'], rows: [['5', 'PKG-1', 'Descargado', '120', 'Sí', ''], ['6', 'PKG-2', 'Descargado', '80', 'No', ''], ['7', 'PKG-3', 'Pendiente', '', 'No', '']] }
    case 'reporte':
      if (args.tipo === 'listas') return { headers: ['uuid', 'fecha_emision', 'rfc_emisor', 'emisor', 'lista', 'situacion', 'alerta', 'publicado', 'definitivo', 'emitido_desde_publicacion', 'total', 'episodios'], rows: [['00000000-0000-0000-0000-000000000001', '2026-03-01', 'ZZT160801AR0', 'ZIG ZAG TRANS', '69B', 'Definitivo', 'Alta', '2025-07-14', '2026-03-19', 'Sí', '1160.00', '1']] }
      return mockSolicitudes
    case 'bitacora':
      return { headers: ['ts', 'nivel', 'entidad', 'entidad_id', 'mensaje'], rows: [['2024-04-02 10:03:11', 'INFO', 'paquete', '5', 'descargado PKG-1 (120 archivos)'], ['2024-04-02 10:02:40', 'WARN', 'paquete', '6', 'vencido (5007); la solicitud se re-solicitará']] }
    case 'motor_status': return { running: false, last_tick: null, stats: null, last_error: null }
    case 'motor_start': case 'motor_stop': case 'tick_now': return null
    case 'config_get': return mockCfg
    case 'config_set': case 'contribuyente_delete': return null
    case 'db_probar': return null
    case 'listas_actualizar': return ['69B: 15400 registros', '69B_BIS: 3 registros', 'NO_LOCALIZADOS: 53344 registros']
    case 'listas_estado':
      return { headers: ['lista', 'fecha_corte', 'registros', 'actualizada'], rows: [['69B', 'Información actualizada al 30 de noviembre de 2026', '15400', '2026-12-18 16:30'], ['NO_LOCALIZADOS', '', '53344', '2026-12-18 16:30']] }
    case 'portal_iniciar': simularPortal(); return null
    case 'portal_captcha': simularCaptcha(args.texto as string | null); return null
    case 'portal_cancelar': case 'portal_activo': return null
    case 'csd_importar': return { rfc: 'AAA010101AAA', vencido: false }
    case 'paquete_importar': return { total: 2, importados: 2, errores: 0 }
    case 'reporte_exportar': return 3
    default: throw new Error(`mock: comando desconocido ${cmd} ${JSON.stringify(args)}`)
  }
}

async function call<T>(cmd: string, args: Record<string, unknown> = {}): Promise<T> {
  if (!enTauri) return mock(cmd, args) as T
  try {
    return await tauriInvoke<T>(cmd, args)
  } catch (e) {
    throw new Error(typeof e === 'string' ? e : (e as Error).message ?? String(e))
  }
}

export const api = {
  contribuyentes: (buscar?: string) => call<Contribuyente[]>('contribuyentes_list', { buscar: buscar || null }),
  guardarContribuyente: (rfc: string, nombre: string) => call<number>('contribuyente_save', { rfc, nombre }),
  borrarContribuyente: (id: number) => call<void>('contribuyente_delete', { id }),
  importarCsd: (contribuyenteId: number, cer: string, key: string, password: string) =>
    call<{ rfc: string; vencido: boolean }>('csd_importar', { contribuyenteId, cer, key, password }),
  crearSolicitud: (s: NuevaSolicitud) => call<number[]>('solicitud_crear', { solicitud: s }),
  solicitudes: (estado?: number | null, contribuyenteId?: number | null) =>
    call<Tabla>('solicitudes_list', { estado: estado ?? null, contribuyenteId: contribuyenteId ?? null }),
  paquetes: (solicitudId: number) => call<Tabla>('paquetes_list', { solicitudId }),
  importarPaquete: (paqueteId: number) => call<{ total: number; importados: number; errores: number }>('paquete_importar', { paqueteId }),
  reporte: (tipo: ReporteTipo, contribuyenteId?: number | null) => call<Tabla>('reporte', { tipo, contribuyenteId: contribuyenteId ?? null }),
  exportarReporte: (tipo: ReporteTipo, path: string) => call<number>('reporte_exportar', { tipo, path }),
  bitacora: (entidad?: string, limite = 200) => call<Tabla>('bitacora', { entidad: entidad || null, limite }),
  motorStatus: () => call<MotorStatus>('motor_status'),
  motorStart: () => call<void>('motor_start'),
  motorStop: () => call<void>('motor_stop'),
  tickNow: () => call<void>('tick_now'),
  config: () => call<AppConfig>('config_get'),
  guardarConfig: (cfg: AppConfig) => call<void>('config_set', { cfg }),
  portalIniciar: (p: PortalParams) => call<void>('portal_iniciar', { p }),
  portalCaptcha: (texto: string | null) => call<void>('portal_captcha', { texto }),
  portalCancelar: () => call<void>('portal_cancelar'),
  portalActivo: () => call<boolean>('portal_activo'),
  listasActualizar: () => call<string[]>('listas_actualizar'),
  listasEstado: () => call<Tabla>('listas_estado'),
  probarDsn: (dsn: string) => call<void>('db_probar', { dsn }),
}

/** Progreso del motor (`engine://progress`). Devuelve la función para cancelar. */
export async function onProgreso(cb: (s: MotorStatus) => void): Promise<() => void> {
  if (!enTauri) return () => {}
  return listen<MotorStatus>('engine://progress', (e) => cb(e.payload))
}

export async function elegirArchivo(ext: string[], titulo: string): Promise<string | null> {
  if (!enTauri) return `/ejemplo/archivo.${ext[0]}`
  const { open } = await import('@tauri-apps/plugin-dialog')
  const r = await open({ title: titulo, filters: [{ name: ext.join(', '), extensions: ext }] })
  return typeof r === 'string' ? r : null
}

export async function elegirDestino(nombre: string): Promise<string | null> {
  if (!enTauri) return `/ejemplo/${nombre}`
  const { save } = await import('@tauri-apps/plugin-dialog')
  return (await save({ defaultPath: nombre, filters: [{ name: 'CSV', extensions: ['csv'] }] })) ?? null
}

/** Eventos del canal portal (`portal://captcha|progreso|fin`). Devuelve la función para cancelar. */
export async function onPortal(cb: (e: PortalEvento) => void): Promise<() => void> {
  if (!enTauri) {
    bus.add(cb)
    return () => bus.delete(cb)
  }
  const un = await Promise.all([
    listen<{ imagen: string; intento: number }>('portal://captcha', (e) => cb({ tipo: 'captcha', ...e.payload })),
    listen<{ texto: string }>('portal://progreso', (e) => cb({ tipo: 'progreso', ...e.payload })),
    listen<{ ok: boolean; mensaje: string }>('portal://fin', (e) => cb({ tipo: 'fin', ...e.payload })),
  ])
  return () => un.forEach((f) => f())
}
