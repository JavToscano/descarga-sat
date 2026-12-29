<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type AppConfig } from '$lib/api'
  import { fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Label } from '$lib/components/ui/label'

  let { cfg = $bindable() }: { cfg: AppConfig } = $props()

  const OPCIONES = [
    { id: 'sqlite', titulo: 'SQLite (portátil)', texto: 'Un solo archivo en este equipo. No hay que instalar nada. Recomendada para uso individual.' },
    { id: 'mysql', titulo: 'MySQL', texto: 'Un servidor MySQL 8 que ya tengas. Útil si otros equipos o programas consultan los datos.' },
  ] as const

  let probando = $state(false)
  let conexion = $state<'ok' | 'error' | null>(null)
  let rutaLocal = $state('')

  onMount(async () => {
    try { rutaLocal = await api.rutaLocal() } catch (e) { fallo(e) }
  })

  async function probar() {
    probando = true
    conexion = null
    try { await api.probarDsn(cfg.mysql_dsn); conexion = 'ok' } catch (e) { conexion = 'error'; fallo(e) } finally { probando = false }
  }
</script>

<div class="space-y-4">
  <fieldset class="grid gap-3 sm:grid-cols-2">
    <legend class="sr-only">Tipo de base de datos</legend>
    {#each OPCIONES as o}
      <label class={`cursor-pointer rounded-lg border p-4 transition-colors ${cfg.db_tipo === o.id ? 'border-primary bg-accent' : 'hover:bg-muted'}`}>
        <span class="flex items-center gap-2 text-sm font-medium">
          <input type="radio" name="db_tipo" value={o.id} bind:group={cfg.db_tipo} class="accent-primary" />
          {o.titulo}
        </span>
        <span class="text-muted-foreground mt-1 block text-sm">{o.texto}</span>
      </label>
    {/each}
  </fieldset>

  {#if cfg.db_tipo === 'sqlite'}
    <div class="space-y-1.5">
      <Label for="sqlite">Archivo de la base <span class="text-muted-foreground font-normal">(vacío = carpeta de la app)</span></Label>
      <Input id="sqlite" class="font-mono text-sm" bind:value={cfg.sqlite_path} placeholder={rutaLocal} />
    </div>
  {:else if cfg.db_tipo === 'mysql'}
    <div class="space-y-1.5">
      <Label for="dsn">Cadena de conexión</Label>
      <Input id="dsn" class="font-mono text-sm" bind:value={cfg.mysql_dsn} oninput={() => (conexion = null)} />
    </div>
    <div class="flex items-center gap-3">
      <Button type="button" variant="outline" size="sm" onclick={probar} disabled={probando}>{probando ? 'Probando…' : 'Probar conexión'}</Button>
      {#if conexion === 'ok'}<span class="text-sm text-green-700">Conexión correcta</span>{/if}
      {#if conexion === 'error'}<span class="text-destructive text-sm">No se pudo conectar</span>{/if}
    </div>
  {/if}
</div>
