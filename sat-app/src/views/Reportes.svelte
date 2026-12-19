<script lang="ts">
  import { api, elegirDestino, type ReporteTipo, type Tabla } from '$lib/api'
  import { ok, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import DataTable from '$lib/components/DataTable.svelte'
  import { FileDown, RefreshCw } from 'lucide-svelte'

  const TIPOS: [ReporteTipo, string][] = [
    ['solicitudes', 'Solicitudes y paquetes'],
    ['no-importados', 'Paquetes sin importar'],
    ['resumen', 'Resumen por contribuyente'],
    ['listas', 'Emisores en listas del SAT'],
  ]
  let tipo = $state<ReporteTipo>('solicitudes')
  let t = $state<Tabla | null>(null)
  let estado = $state<Tabla | null>(null)
  let actualizando = $state(false)

  async function cargarEstado() { try { estado = await api.listasEstado() } catch (e) { fallo(e) } }
  async function actualizarListas() {
    actualizando = true
    try {
      const r = await api.listasActualizar()
      ok(r.join(' · '))
      await cargarEstado()
      t = await api.reporte('listas')
    } catch (e) { fallo(e) } finally { actualizando = false }
  }

  $effect(() => {
    const actual = tipo
    t = null
    if (actual === 'listas') cargarEstado()
    api.reporte(actual).then((x) => { if (actual === tipo) t = x }).catch(fallo)
  })

  async function exportar() {
    const dest = await elegirDestino(`${tipo}.csv`)
    if (!dest) return
    try { ok(`${await api.exportarReporte(tipo, dest)} filas exportadas`) } catch (e) { fallo(e) }
  }
</script>

<div class="space-y-4">
  <div class="flex flex-wrap items-center gap-2">
    {#each TIPOS as [v, n]}
      <Button size="sm" variant={tipo === v ? 'default' : 'outline'} onclick={() => (tipo = v)}>{n}</Button>
    {/each}
    <Button class="ml-auto" size="sm" variant="outline" disabled={!t?.rows.length} onclick={exportar}><FileDown class="size-4" /> Exportar CSV</Button>
  </div>
  {#if tipo === 'listas'}
    <div class="bg-card space-y-2 rounded-lg border p-4 text-sm">
      <p class="text-muted-foreground">
        Cruza el RFC emisor de tus CFDI con los listados públicos del SAT (69-B, 69-B Bis y no localizados).
        Es una referencia: confirma siempre en el portal del SAT antes de actuar.
      </p>
      {#if estado?.rows.length}
        <ul class="text-muted-foreground text-xs">
          {#each estado.rows as r}<li>{r[0]} — {r[2]} registros · {r[1] || 'sin fecha de corte'} · cargada {r[3]}</li>{/each}
        </ul>
      {:else}<p class="text-xs">Aún no hay listas cargadas.</p>{/if}
      <Button size="sm" variant="outline" disabled={actualizando} onclick={actualizarListas}>
        <RefreshCw class="size-4" /> {actualizando ? 'Descargando…' : 'Actualizar listas del SAT'}
      </Button>
    </div>
  {/if}
  <DataTable tabla={t} vacio="Sin datos para este reporte." />
</div>
