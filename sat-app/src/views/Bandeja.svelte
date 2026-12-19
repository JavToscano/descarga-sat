<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type Tabla } from '$lib/api'
  import { ok, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Badge } from '$lib/components/ui/badge'
  import * as Table from '$lib/components/ui/table'
  import DataTable from '$lib/components/DataTable.svelte'
  import { RefreshCw, Download } from 'lucide-svelte'

  let { tick }: { tick: number } = $props()

  let t = $state<Tabla | null>(null)
  let filtro = $state<'todas' | 'pendientes' | 'listas' | 'expiradas'>('todas')
  let abierta = $state<string | null>(null)
  let paquetes = $state<Tabla | null>(null)
  let cargando = $state(false)

  const col = (n: string) => t?.headers.indexOf(n) ?? -1
  const ESTADO = new Map<string, [string, 'default' | 'secondary' | 'destructive' | 'outline']>([
    ['1', ['Pendiente', 'secondary']], ['2', ['En proceso', 'secondary']], ['3', ['Lista', 'default']], ['6', ['Expirada', 'destructive']],
  ])
  const estadoDe = (r: string[]) => r[col('estado')]
  const visibles = $derived(
    (t?.rows ?? []).filter((r) => {
      const e = estadoDe(r)
      return filtro === 'todas' || (filtro === 'pendientes' && (e === '1' || e === '2')) || (filtro === 'listas' && e === '3') || (filtro === 'expiradas' && e === '6')
    }),
  )

  async function cargar() {
    cargando = true
    try {
      t = await api.solicitudes()
      if (abierta) paquetes = await api.paquetes(Number(abierta))
    } catch (e) { fallo(e) } finally { cargando = false }
  }
  onMount(cargar)
  $effect(() => { tick; cargar() }) // el motor avisa tras cada ciclo

  async function abrir(r: string[]) {
    const id = r[col('id')]
    abierta = abierta === id ? null : id
    paquetes = abierta ? await api.paquetes(Number(id)).catch((e) => (fallo(e), null)) : null
  }

  async function importar(r: string[]) {
    try {
      const x = await api.importarPaquete(Number(r[0]))
      ok(`${x.importados} comprobantes importados${x.errores ? `, ${x.errores} con error` : ''}`)
      await cargar()
    } catch (e) { fallo(e) }
  }
</script>

<div class="space-y-4">
  <div class="flex flex-wrap items-center gap-2">
    {#each [['todas', 'Todas'], ['pendientes', 'Pendientes'], ['listas', 'Listas'], ['expiradas', 'Expiradas']] as [v, n]}
      <Button size="sm" variant={filtro === v ? 'default' : 'outline'} onclick={() => (filtro = v as typeof filtro)}>{n}</Button>
    {/each}
    <Button class="ml-auto" size="sm" variant="outline" onclick={cargar} disabled={cargando}><RefreshCw class={`size-4 ${cargando ? 'animate-spin' : ''}`} /> Actualizar</Button>
  </div>

  {#if visibles.length === 0}
    <p class="text-muted-foreground py-12 text-center text-sm">No hay solicitudes{filtro === 'todas' ? ' todavía. Crea una desde “Nueva solicitud”.' : ' en este estado.'}</p>
  {:else}
    <div class="overflow-auto rounded-lg border">
      <Table.Root>
        <Table.Header>
          <Table.Row>
            {#each ['#', 'RFC', 'Tipo', 'Periodo', 'Estado', 'CFDI', 'Paquetes'] as h}<Table.Head class="text-xs uppercase tracking-wide">{h}</Table.Head>{/each}
          </Table.Row>
        </Table.Header>
        <Table.Body>
          {#each visibles as r (r[0])}
            {@const [txt, v] = ESTADO.get(estadoDe(r)) ?? ['?', 'outline']}
            {@const total = Number(r[col('paquetes')])}
            {@const desc = Number(r[col('descargados')])}
            <Table.Row class="cursor-pointer" onclick={() => abrir(r)} aria-expanded={abierta === r[0]}>
              <Table.Cell class="text-muted-foreground">{r[0]}</Table.Cell>
              <Table.Cell class="font-mono text-sm">{r[col('rfc')]}</Table.Cell>
              <Table.Cell>{r[col('tipo')]}</Table.Cell>
              <Table.Cell class="whitespace-nowrap text-sm">{r[col('fecha_ini')].slice(0, 10)} → {r[col('fecha_fin')].slice(0, 10)}</Table.Cell>
              <Table.Cell>
                <Badge variant={v}>{txt}</Badge>
                {#if r[col('descarga')] === 'Importada'}<Badge class="ml-1" variant="outline">Importada</Badge>{/if}
              </Table.Cell>
              <Table.Cell>{r[col('numero_cfdis')] || '—'}</Table.Cell>
              <Table.Cell>
                {#if total === 0}<span class="text-muted-foreground">—</span>
                {:else}
                  <div class="flex items-center gap-2">
                    <div class="bg-muted h-1.5 w-20 shrink-0 overflow-hidden rounded-full"><div class="bg-primary h-full" style={`width:${(desc / total) * 100}%`}></div></div>
                    <span class="text-xs tabular-nums">{desc}/{total}</span>
                  </div>
                {/if}
              </Table.Cell>
            </Table.Row>
            {#if abierta === r[0]}
              <Table.Row class="bg-muted/30 hover:bg-muted/30">
                <Table.Cell colspan={7} class="p-4">
                  <div class="text-muted-foreground mb-2 text-xs">Solicitud SAT <span class="font-mono">{r[col('id_sat')]}</span></div>
                  <DataTable tabla={paquetes} vacio="Esta solicitud aún no tiene paquetes.">
                    {#snippet fila(p)}
                      {#if p[4] === 'No' && p[2] === 'Descargado'}
                        <Button size="sm" variant="outline" onclick={() => importar(p)}><Download class="size-4" /> Importar</Button>
                      {/if}
                    {/snippet}
                  </DataTable>
                </Table.Cell>
              </Table.Row>
            {/if}
          {/each}
        </Table.Body>
      </Table.Root>
    </div>
  {/if}
</div>
