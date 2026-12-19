<script lang="ts">
  import { onMount } from 'svelte'
  import { api, onProgreso, enTauri, type MotorStatus } from '$lib/api'
  import { avisos, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Badge } from '$lib/components/ui/badge'
  import Contribuyentes from './views/Contribuyentes.svelte'
  import NuevaSolicitud from './views/NuevaSolicitud.svelte'
  import Bandeja from './views/Bandeja.svelte'
  import Reportes from './views/Reportes.svelte'
  import Bitacora from './views/Bitacora.svelte'
  import Configuracion from './views/Configuracion.svelte'
  import Portal from './views/Portal.svelte'
  import PortalCaptcha from '$lib/PortalCaptcha.svelte'
  import { portal, iniciarStorePortal } from '$lib/portal.svelte'
  import { Users, Globe, FilePlus2, Inbox, BarChart3, ScrollText, Settings, Play, Pause } from 'lucide-svelte'

  const VISTAS = [
    { id: 'contribuyentes', titulo: 'Contribuyentes', icono: Users },
    { id: 'nueva', titulo: 'Nueva solicitud', icono: FilePlus2 },
    { id: 'portal', titulo: 'Portal SAT (CIEC)', icono: Globe },
    { id: 'bandeja', titulo: 'Bandeja', icono: Inbox },
    { id: 'reportes', titulo: 'Reportes', icono: BarChart3 },
    { id: 'bitacora', titulo: 'Bitácora', icono: ScrollText },
    { id: 'config', titulo: 'Configuración', icono: Settings },
  ] as const

  let vista = $state<(typeof VISTAS)[number]['id']>('bandeja')
  let motor = $state<MotorStatus>({ running: false, last_tick: null, stats: null, last_error: null })
  let tick = $state(0)

  onMount(() => {
    iniciarStorePortal()
    let quitar = () => {}
    api.motorStatus().then((s) => (motor = s)).catch(fallo)
    onProgreso((s) => { motor = s; tick++ }).then((f) => (quitar = f))
    return () => quitar()
  })

  async function alternar() {
    try {
      if (motor.running) await api.motorStop(); else await api.motorStart()
      motor = await api.motorStatus()
    } catch (e) { fallo(e) }
  }
  const ir = (v: string) => (vista = v as typeof vista)
  const actual = $derived(VISTAS.find((v) => v.id === vista)!)
</script>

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
    <div class="mt-auto space-y-2 rounded-lg border p-1.5 md:p-3">
      <div class="flex items-center justify-between text-xs">
        <span class="text-muted-foreground hidden md:inline">Motor</span>
        <Badge class="hidden md:inline-flex" variant={motor.running ? 'default' : 'secondary'}>{motor.running ? 'Activo' : 'Detenido'}</Badge>
      </div>
      <Button size="sm" variant="outline" class="w-full" onclick={alternar}>
        {#if motor.running}<Pause class="size-4" /><span class="hidden md:inline">Detener</span>{:else}<Play class="size-4" /><span class="hidden md:inline">Iniciar</span>{/if}
      </Button>
      {#if motor.last_tick}<p class="text-muted-foreground text-[11px]">Último ciclo {motor.last_tick}</p>{/if}
      {#if motor.last_error}<p class="text-destructive text-[11px]" role="alert">{motor.last_error}</p>{/if}
    </div>
  </nav>

  <main class="min-w-0 flex-1 overflow-auto">
    <header class="bg-background/80 sticky top-0 z-10 border-b px-4 py-3 backdrop-blur md:px-8 md:py-4">
      <h1 class="text-lg font-semibold">{actual.titulo}</h1>
      {#if !enTauri}<p class="text-muted-foreground text-xs">Vista previa en navegador con datos de ejemplo.</p>{/if}
    </header>
    <div class="p-4 md:p-6 xl:p-8">
      {#if vista === 'contribuyentes'}<Contribuyentes />
      {:else if vista === 'nueva'}<NuevaSolicitud {ir} />
      {:else if vista === 'portal'}<Portal />
      {:else if vista === 'bandeja'}<Bandeja {tick} />
      {:else if vista === 'reportes'}<Reportes />
      {:else if vista === 'bitacora'}<Bitacora />
      {:else}<Configuracion />{/if}
    </div>
  </main>
</div>

<div class="pointer-events-none fixed bottom-4 right-4 z-50 flex w-80 flex-col gap-2" aria-live="polite">
  {#each avisos.lista as a (a.id)}
    <div class={`pointer-events-auto rounded-lg border px-4 py-3 text-sm shadow-md ${a.tipo === 'error' ? 'bg-card border-destructive text-destructive' : 'bg-card'}`} role={a.tipo === 'error' ? 'alert' : 'status'}>{a.texto}</div>
  {/each}
</div>

<PortalCaptcha />
