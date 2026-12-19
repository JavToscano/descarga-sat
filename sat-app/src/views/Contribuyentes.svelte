<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type Contribuyente } from '$lib/api'
  import { ok, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Label } from '$lib/components/ui/label'
  import { Badge } from '$lib/components/ui/badge'
  import * as Card from '$lib/components/ui/card'
  import { Trash2, UserPlus } from 'lucide-svelte'

  let lista = $state<Contribuyente[]>([])
  let buscar = $state('')
  let rfc = $state('')
  let nombre = $state('')
  async function cargar() {
    try { lista = await api.contribuyentes(buscar) } catch (e) { fallo(e) }
  }
  onMount(cargar)

  async function alta(e: Event) {
    e.preventDefault()
    try {
      await api.guardarContribuyente(rfc.trim().toUpperCase(), nombre.trim())
      ok('Contribuyente agregado')
      rfc = nombre = ''
      await cargar()
    } catch (e) { fallo(e) }
  }

  async function baja(c: Contribuyente) {
    if (!confirm(`¿Eliminar a ${c.rfc}? Las descargas con historial lo impiden.`)) return
    try { await api.borrarContribuyente(c.id); ok('Eliminado'); await cargar() } catch (e) { fallo(e) }
  }

</script>

<div class="space-y-6">
  <Card.Root>
    <Card.Header><Card.Title class="text-base">Nuevo contribuyente</Card.Title></Card.Header>
    <Card.Content>
      <form class="flex flex-wrap items-end gap-3" onsubmit={alta}>
        <div class="space-y-1.5"><Label for="rfc">RFC</Label><Input id="rfc" class="w-44 uppercase" bind:value={rfc} minlength={12} maxlength={13} required placeholder="AAA010101AAA" /></div>
        <div class="min-w-64 flex-1 space-y-1.5"><Label for="nom">Nombre o razón social</Label><Input id="nom" bind:value={nombre} required /></div>
        <Button type="submit"><UserPlus class="size-4" /> Agregar</Button>
      </form>
    </Card.Content>
  </Card.Root>

  <div class="flex items-center gap-3">
    <Input class="max-w-xs" placeholder="Buscar por RFC o nombre" bind:value={buscar} oninput={cargar} />
    <span class="text-muted-foreground text-sm">{lista.length} contribuyente{lista.length === 1 ? '' : 's'}</span>
  </div>

  {#if lista.length === 0}
    <p class="text-muted-foreground py-10 text-center text-sm">Aún no hay contribuyentes. Agrega uno para cargar su CSD y pedir descargas.</p>
  {/if}

  <div class="space-y-3">
    {#each lista as c (c.id)}
      <Card.Root>
        <Card.Content class="space-y-4 pt-6">
          <div class="flex flex-wrap items-center gap-3">
            <div class="min-w-0 flex-1">
              <div class="font-mono text-sm font-semibold">{c.rfc}</div>
              <div class="text-muted-foreground truncate text-sm">{c.nombre || 'Sin nombre'}</div>
            </div>
            {#if !c.activo}<Badge variant="secondary">Inactivo</Badge>{/if}
            <Button variant="ghost" size="icon" aria-label={`Eliminar ${c.rfc}`} onclick={() => baja(c)}><Trash2 class="size-4" /></Button>
          </div>

        </Card.Content>
      </Card.Root>
    {/each}
  </div>
</div>
