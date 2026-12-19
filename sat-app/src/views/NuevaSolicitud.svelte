<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type Contribuyente, type NuevaSolicitud } from '$lib/api'
  import { ok, fallo } from '$lib/notify.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Label } from '$lib/components/ui/label'
  import * as Card from '$lib/components/ui/card'
  import { Send } from 'lucide-svelte'

  let { ir }: { ir: (v: string) => void } = $props()

  const MAX_DIAS = 92
  let contribs = $state<Contribuyente[]>([])
  let cid = $state<number | null>(null)
  let tipo = $state<NuevaSolicitud['tipo']>('emitidos')
  let desde = $state('')
  let hasta = $state('')
  let meta = $state(false)
  let receptores = $state('')
  let complemento = $state('')
  let enviando = $state(false)

  onMount(async () => {
    try { contribs = await api.contribuyentes(); cid = contribs[0]?.id ?? null } catch (e) { fallo(e) }
  })

  const dias = $derived(desde && hasta ? Math.round((Date.parse(`${hasta}T00:00:00Z`) - Date.parse(`${desde}T00:00:00Z`)) / 86_400_000) + 1 : 0)
  const error = $derived.by(() => {
    if (!desde || !hasta) return null
    if (dias < 1) return 'La fecha final es anterior a la inicial.'
    if (!meta && dias > MAX_DIAS) return `El SAT limita cada solicitud a ${MAX_DIAS} días (elegiste ${dias}). Acorta el rango o usa metadatos, que se segmentan solos.`
    return null
  })
  const tramos = $derived.by(() => {
    if (!meta || !desde || !hasta || dias < 1) return 0
    // Sin `new Date(...)`: 'yyyy-mm-dd' se interpreta como UTC y corre el día según la zona horaria.
    const [[ya, ma], [yb, mb]] = [desde, hasta].map((d) => d.split('-').map(Number))
    return ya !== yb ? yb - ya + 1 : mb - ma + 1
  })
  const puedeEnviar = $derived(cid !== null && !!desde && !!hasta && !error && !enviando)

  async function enviar(e: Event) {
    e.preventDefault()
    if (cid === null) return
    enviando = true
    try {
      const ids = await api.crearSolicitud({
        contribuyente_id: cid,
        tipo,
        desde: `${desde}T00:00:00`,
        hasta: `${hasta}T23:59:59`,
        meta,
        rfc_receptores: receptores.split(/[\s,;]+/).map((r) => r.trim().toUpperCase()).filter(Boolean),
        complemento: complemento.trim() || null,
      })
      ok(ids.length > 1 ? `${ids.length} solicitudes creadas` : 'Solicitud aceptada por el SAT')
      ir('bandeja')
    } catch (e) { fallo(e) } finally { enviando = false }
  }
</script>

<form class="w-full space-y-6 lg:max-w-3xl xl:max-w-5xl" onsubmit={enviar}>
  <Card.Root>
    <Card.Content class="space-y-5 pt-6">
      <div class="space-y-1.5">
        <Label for="c">Contribuyente</Label>
        <select id="c" class="border-input bg-background h-9 w-full rounded-md border px-3 text-sm" bind:value={cid} required>
          {#each contribs as c}<option value={c.id}>{c.rfc} — {c.nombre}</option>{/each}
        </select>
        {#if contribs.length === 0}<p class="text-muted-foreground text-xs">Primero agrega un contribuyente y carga su CSD.</p>{/if}
      </div>

      <fieldset class="space-y-1.5">
        <Label>Qué descargar</Label>
        <div class="flex flex-wrap gap-2">
          {#each [['emitidos', 'CFDI emitidos'], ['recibidos', 'CFDI recibidos'], ['retenciones', 'Retenciones']] as [v, t]}
            <label class="has-[:checked]:border-primary has-[:checked]:bg-accent cursor-pointer rounded-md border px-3 py-1.5 text-sm">
              <input type="radio" class="sr-only" name="tipo" value={v} bind:group={tipo} />{t}
            </label>
          {/each}
        </div>
      </fieldset>

      <div class="grid gap-4 sm:grid-cols-2">
        <div class="space-y-1.5"><Label for="d">Desde</Label><Input id="d" type="date" bind:value={desde} required /></div>
        <div class="space-y-1.5"><Label for="h">Hasta</Label><Input id="h" type="date" bind:value={hasta} required /></div>
      </div>

      <label class="flex items-start gap-3 text-sm">
        <input type="checkbox" class="mt-1" bind:checked={meta} />
        <span><span class="font-medium">Solo metadatos</span>
          <span class="text-muted-foreground block">Incluye el estatus de cancelación. Los rangos largos se dividen en meses o años, una solicitud por tramo.</span></span>
      </label>

      {#if tipo !== 'recibidos'}
        <div class="space-y-1.5">
          <Label for="r">RFC receptores <span class="text-muted-foreground font-normal">(opcional, separados por coma)</span></Label>
          <Input id="r" bind:value={receptores} class="uppercase" placeholder="BBB010101BBB, CCC010101CCC" />
        </div>
      {/if}
      {#if tipo === 'retenciones'}
        <div class="space-y-1.5"><Label for="cm">Complemento <span class="text-muted-foreground font-normal">(opcional)</span></Label><Input id="cm" bind:value={complemento} /></div>
      {/if}

      {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>
      {:else if meta && tramos > 1}<p class="text-muted-foreground text-sm">Se crearán {tramos} solicitudes de metadatos.</p>
      {:else if dias > 0}<p class="text-muted-foreground text-sm">{dias} día{dias === 1 ? '' : 's'}.</p>{/if}
    </Card.Content>
  </Card.Root>
  <Button type="submit" disabled={!puedeEnviar}><Send class="size-4" /> {enviando ? 'Enviando al SAT…' : 'Solicitar al SAT'}</Button>
</form>
