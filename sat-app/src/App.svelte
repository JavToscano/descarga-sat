<script lang="ts">
  import { onMount } from 'svelte'
  import { api, enTauri, type AppConfig } from '$lib/api'
  import { avisos, fallo } from '$lib/notify.svelte'
  import ElegirBase from './views/ElegirBase.svelte'
  import Contribuyentes from './views/Contribuyentes.svelte'
  import Bandeja from './views/Bandeja.svelte'
  import Reportes from './views/Reportes.svelte'
  import Configuracion from './views/Configuracion.svelte'
  import Portal from './views/Portal.svelte'
  import PortalCaptcha from '$lib/PortalCaptcha.svelte'
  import { portal, iniciarStorePortal } from '$lib/portal.svelte'
  import { Users, Globe, Inbox, BarChart3, Settings } from 'lucide-svelte'

  const VISTAS = [
    { id: 'contribuyentes', titulo: 'Contribuyentes', icono: Users },
    { id: 'portal', titulo: 'Portal SAT (CIEC)', icono: Globe },
    { id: 'bandeja', titulo: 'Historial', icono: Inbox },
    { id: 'reportes', titulo: 'Reportes', icono: BarChart3 },
    { id: 'config', titulo: 'Configuración', icono: Settings },
  ] as const

  let vista = $state<(typeof VISTAS)[number]['id']>('portal')

  // Hasta elegir la base de datos no se muestra ninguna vista (todas la usan).
  let cfg = $state<AppConfig | null>(null)

  onMount(() => {
    iniciarStorePortal()
    api.config().then((c) => (cfg = c)).catch(fallo)
  })

  const actual = $derived(VISTAS.find((v) => v.id === vista)!)
</script>

{#if cfg && !cfg.db_tipo}
<ElegirBase {cfg} listo={() => api.config().then((c) => (cfg = c)).catch(fallo)} />
{:else if cfg}
<div class="flex h-screen">
  <nav class="bg-card flex w-14 shrink-0 flex-col border-r p-2 md:w-56 md:p-3" aria-label="Principal">
    <div class="hidden px-3 pb-4 pt-2 text-sm font-semibold md:block">Descarga SAT</div><div class="h-4 md:hidden"></div>
    {#each VISTAS as v}
      <button
        class={`flex items-center justify-center gap-2.5 rounded-md px-2 py-2 text-left text-sm md:justify-start md:px-3 transition-colors ${vista === v.id ? 'bg-accent text-accent-foreground font-medium' : 'text-muted-foreground hover:bg-muted'}`}
        aria-current={vista === v.id ? 'page' : undefined}
        title={v.titulo}
        onclick={() => (vista = v.id)}
      >
        <v.icono class="size-4 shrink-0" /><span class="hidden md:inline">{v.titulo}</span>
        {#if v.id === 'portal' && portal.activo}<span class="size-2 animate-pulse md:ml-auto rounded-full bg-emerald-500" role="status" aria-label="Descarga en curso"></span>{/if}
      </button>
    {/each}
  </nav>

  <main class="min-w-0 flex-1 overflow-auto">
    <header class="bg-background/80 sticky top-0 z-10 border-b px-4 py-3 backdrop-blur md:px-8 md:py-4">
      <h1 class="text-lg font-semibold">{actual.titulo}</h1>
      {#if !enTauri}<p class="text-muted-foreground text-xs">Vista previa en navegador con datos de ejemplo.</p>{/if}
    </header>
    <div class="p-4 md:p-6 xl:p-8">
      {#if vista === 'contribuyentes'}<Contribuyentes />
      {:else if vista === 'portal'}<Portal />
      {:else if vista === 'bandeja'}<Bandeja />
      {:else if vista === 'reportes'}<Reportes />
      {:else}<Configuracion />{/if}
    </div>
  </main>
</div>
{/if}

<div class="pointer-events-none fixed bottom-4 right-4 z-50 flex w-80 flex-col gap-2" aria-live="polite">
  {#each avisos.lista as a (a.id)}
    <div class={`pointer-events-auto rounded-lg border px-4 py-3 text-sm shadow-md ${a.tipo === 'error' ? 'bg-card border-destructive text-destructive' : 'bg-card'}`} role={a.tipo === 'error' ? 'alert' : 'status'}>{a.texto}</div>
  {/each}
</div>

<PortalCaptcha />
