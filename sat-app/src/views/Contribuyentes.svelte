<script lang="ts">
  import { onMount } from 'svelte'
  import { api, elegirArchivo, type Contribuyente } from '$lib/api'
  import { ok, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Label } from '$lib/components/ui/label'
  import { Badge } from '$lib/components/ui/badge'
  import * as Card from '$lib/components/ui/card'
  import { KeyRound, Trash2, UserPlus } from 'lucide-svelte'

  let lista = $state<Contribuyente[]>([])
  let buscar = $state('')
  let rfc = $state('')
  let nombre = $state('')
  let csdDe = $state<number | null>(null)
  let cer = $state<string | null>(null)
  let key = $state<string | null>(null)
  let pass = $state('')
  let ocupado = $state(false)
  let advertencia = $state<string | null>(null)

  const nombreArchivo = (p: string | null) => (p ? p.split(/[\\/]/).pop() : 'Elegir…')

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
    if (!confirm(`¿Eliminar a ${c.rfc}? Se borran sus credenciales; las solicitudes con historial lo impiden.`)) return
    try { await api.borrarContribuyente(c.id); ok('Eliminado'); await cargar() } catch (e) { fallo(e) }
  }

  function abrirCsd(c: Contribuyente) {
    csdDe = csdDe === c.id ? null : c.id
    cer = key = null
    pass = ''
    advertencia = null
  }

  async function importar(c: Contribuyente) {
    if (!cer || !key || !pass) return
    ocupado = true
    try {
      const r = await api.importarCsd(c.id, cer, key, pass)
      if (r.vencido) advertencia = `El certificado de ${r.rfc} está VENCIDO. Se guardó, pero el SAT lo rechazará.`
      else { ok(`CSD de ${r.rfc} cargado`); csdDe = null }
      pass = ''
    } catch (e) { fallo(e) } finally { ocupado = false }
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
            <Button variant="outline" size="sm" onclick={() => abrirCsd(c)}><KeyRound class="size-4" /> Cargar CSD</Button>
            <Button variant="ghost" size="icon" aria-label={`Eliminar ${c.rfc}`} onclick={() => baja(c)}><Trash2 class="size-4" /></Button>
          </div>

          {#if csdDe === c.id}
            <div class="bg-muted/50 space-y-3 rounded-lg p-4">
              <div class="grid gap-3 sm:grid-cols-3">
                <div class="space-y-1.5"><Label>Certificado (.cer)</Label>
                  <Button variant="outline" class="w-full justify-start truncate" onclick={async () => (cer = (await elegirArchivo(['cer'], 'Certificado .cer')) ?? cer)}>{nombreArchivo(cer)}</Button></div>
                <div class="space-y-1.5"><Label>Llave privada (.key)</Label>
                  <Button variant="outline" class="w-full justify-start truncate" onclick={async () => (key = (await elegirArchivo(['key'], 'Llave .key')) ?? key)}>{nombreArchivo(key)}</Button></div>
                <div class="space-y-1.5"><Label for={`p${c.id}`}>Contraseña de la llave</Label><Input id={`p${c.id}`} type="password" autocomplete="off" bind:value={pass} /></div>
              </div>
              <p class="text-muted-foreground text-xs">La contraseña se guarda en el llavero del sistema, nunca en la base de datos.</p>
              {#if advertencia}<p class="text-destructive text-sm font-medium" role="alert">{advertencia}</p>{/if}
              <Button disabled={!cer || !key || !pass || ocupado} onclick={() => importar(c)}>{ocupado ? 'Validando…' : 'Validar y guardar'}</Button>
            </div>
          {/if}
        </Card.Content>
      </Card.Root>
    {/each}
  </div>
</div>
