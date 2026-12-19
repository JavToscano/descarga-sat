<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type AppConfig } from '$lib/api'
  import { ok, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Label } from '$lib/components/ui/label'
  import * as Card from '$lib/components/ui/card'

  let cfg = $state<AppConfig | null>(null)
  let probando = $state(false)
  let conexion = $state<'ok' | 'error' | null>(null)

  onMount(async () => { try { cfg = await api.config() } catch (e) { fallo(e) } })

  async function probar() {
    if (!cfg) return
    probando = true
    conexion = null
    try { await api.probarDsn(cfg.mysql_dsn); conexion = 'ok' } catch (e) { conexion = 'error'; fallo(e) } finally { probando = false }
  }

  async function guardar(e: Event) {
    e.preventDefault()
    if (!cfg) return
    try { await api.guardarConfig(cfg); ok('Configuración guardada y base de datos migrada') } catch (e) { fallo(e) }
  }
</script>

{#if cfg}
  <form class="w-full space-y-6 lg:max-w-3xl xl:max-w-5xl" onsubmit={guardar}>
    <Card.Root>
      <Card.Header><Card.Title class="text-base">Base de datos MySQL</Card.Title></Card.Header>
      <Card.Content class="space-y-3">
        <div class="space-y-1.5">
          <Label for="dsn">Cadena de conexión</Label>
          <Input id="dsn" class="font-mono text-sm" bind:value={cfg.mysql_dsn} oninput={() => (conexion = null)} />
        </div>
        <div class="flex items-center gap-3">
          <Button type="button" variant="outline" size="sm" onclick={probar} disabled={probando}>{probando ? 'Probando…' : 'Probar conexión'}</Button>
          {#if conexion === 'ok'}<span class="text-sm text-green-700">Conexión correcta</span>{/if}
          {#if conexion === 'error'}<span class="text-destructive text-sm">No se pudo conectar</span>{/if}
        </div>
      </Card.Content>
    </Card.Root>

    <Card.Root>
      <Card.Header><Card.Title class="text-base">Descargas</Card.Title></Card.Header>
      <Card.Content class="space-y-4">
        <div class="grid gap-4 sm:grid-cols-2">
          <div class="space-y-1.5"><Label for="p">Sondeo al SAT (segundos)</Label><Input id="p" type="number" min="30" bind:value={cfg.poll_interval_secs} /></div>
          <div class="space-y-1.5"><Label for="m">Descargas simultáneas</Label><Input id="m" type="number" min="1" max="10" bind:value={cfg.max_concurrent_downloads} /></div>
        </div>
        <div class="space-y-1.5"><Label for="r">Carpeta de descargas <span class="text-muted-foreground font-normal">(vacío = carpeta de la app)</span></Label>
          <Input id="r" bind:value={cfg.descargas_dir} placeholder="/Users/…/descargas" /></div>
        <label class="flex items-start gap-3 text-sm"><input type="checkbox" class="mt-1" bind:checked={cfg.import_auto} />
          <span><span class="font-medium">Importar automáticamente</span><span class="text-muted-foreground block">Cada paquete se importa a la base al terminar de descargarse.</span></span></label>
        <label class="flex items-start gap-3 text-sm"><input type="checkbox" class="mt-1" bind:checked={cfg.asegurar_met_pet} />
          <span><span class="font-medium">Proteger los zip con contraseña</span><span class="text-muted-foreground block">Re-cifra los paquetes CFDI con una contraseña derivada del RFC. Los de metadatos quedan sin cifrar.</span></span></label>
      </Card.Content>
    </Card.Root>
    <Button type="submit">Guardar</Button>
  </form>
{/if}
