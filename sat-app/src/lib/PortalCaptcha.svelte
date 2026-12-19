<script lang="ts">
  import { api } from '$lib/api'
  import { fallo } from '$lib/notify.svelte'
  import { portal } from '$lib/portal.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'

  let texto = $state('')
  $effect(() => { if (portal.captcha) texto = '' })

  async function responder(cancelar: boolean) {
    const t = cancelar ? null : texto.trim()
    if (!cancelar && !t) return
    portal.captcha = null
    try { await api.portalCaptcha(t) } catch (err) { fallo(err) }
  }
</script>

{#if portal.captcha}
  <div class="bg-background/70 fixed inset-0 z-40 flex items-center justify-center backdrop-blur-sm" role="dialog" aria-modal="true" aria-labelledby="ct">
    <form class="bg-card w-96 space-y-4 rounded-lg border p-6 shadow-lg" onsubmit={(e) => { e.preventDefault(); responder(false) }}>
      <h2 id="ct" class="font-semibold">Captcha del SAT{portal.captcha.intento > 1 ? ` (intento ${portal.captcha.intento})` : ''}</h2>
      {#if portal.captcha.intento > 1}<p class="text-muted-foreground text-xs">El SAT rechazó el anterior; escribe el nuevo.</p>{/if}
      <img src={portal.captcha.imagen} alt="Captcha del SAT" class="mx-auto h-16 rounded border" />
      <!-- svelte-ignore a11y_autofocus -->
      <Input bind:value={texto} autocomplete="off" aria-label="Texto del captcha" autofocus />
      <div class="flex justify-end gap-2">
        <Button type="button" variant="outline" onclick={() => responder(true)}>Cancelar</Button>
        <Button type="submit" disabled={!texto.trim()}>Continuar</Button>
      </div>
    </form>
  </div>
{/if}
