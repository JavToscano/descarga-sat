<script lang="ts">
  import { api, type AppConfig } from '$lib/api'
  import { fallo } from '$lib/notify.svelte'
  import SelectorBase from '$lib/SelectorBase.svelte'
  import { Button } from '$lib/components/ui/button'

  let { cfg: inicial, listo }: { cfg: AppConfig; listo: () => void } = $props()

  // Copia editable: SQLite viene preseleccionada porque no requiere preparar nada.
  // svelte-ignore state_referenced_locally
  let cfg = $state<AppConfig>({ ...inicial, db_tipo: 'sqlite' })
  let guardando = $state(false)

  async function continuar(e: Event) {
    e.preventDefault()
    guardando = true
    try { await api.guardarConfig(cfg); listo() } catch (e) { fallo(e) } finally { guardando = false }
  }
</script>

<main class="h-screen overflow-auto p-4 md:p-8">
  <form class="mx-auto w-full max-w-2xl space-y-6 md:pt-12" onsubmit={continuar}>
    <div class="space-y-1">
      <h1 class="text-xl font-semibold">¿Dónde quieres guardar tus datos?</h1>
      <p class="text-muted-foreground text-sm">
        Elige la base de datos de Descarga SAT. Puedes cambiarla después en Configuración, pero los datos no se copian de una a otra.
      </p>
    </div>
    <SelectorBase bind:cfg />
    <Button type="submit" disabled={guardando}>{guardando ? 'Preparando…' : 'Continuar'}</Button>
  </form>
</main>
