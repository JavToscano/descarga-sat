<script lang="ts">
  import { api, type Tabla } from '$lib/api'
  import { fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import DataTable from '$lib/components/DataTable.svelte'

  const ENTIDADES = [['', 'Todo'], ['solicitud', 'Solicitudes'], ['paquete', 'Paquetes'], ['importacion', 'Importación'], ['importacion_meta', 'Metadatos']]
  let entidad = $state('')
  let t = $state<Tabla | null>(null)

  $effect(() => {
    const e = entidad
    api.bitacora(e).then((x) => { if (e === entidad) t = x }).catch(fallo)
  })
</script>

<div class="space-y-4">
  <div class="flex flex-wrap gap-2">
    {#each ENTIDADES as [v, n]}<Button size="sm" variant={entidad === v ? 'default' : 'outline'} onclick={() => (entidad = v)}>{n}</Button>{/each}
  </div>
  <DataTable tabla={t} vacio="La bitácora está vacía." />
</div>
