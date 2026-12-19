<script lang="ts">
  import { onMount } from 'svelte'
  import { api, type Contribuyente, type PortalParams } from '$lib/api'
  import { fallo } from '$lib/notify.svelte'
  import { portal, portalArranca, portalFalla } from '$lib/portal.svelte'
  import { Button } from '$lib/components/ui/button'
  import { Input } from '$lib/components/ui/input'
  import { Label } from '$lib/components/ui/label'
  import * as Card from '$lib/components/ui/card'
  import { Globe, Square, Loader2 } from 'lucide-svelte'

  let contribs = $state<Contribuyente[]>([])
  let cid = $state<number | null>(null)
  let ciec = $state('')
  let tipo = $state<PortalParams['tipo']>('ambos')
  const hoy = new Date()
  const iso = (d: Date) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, '0')}-${String(d.getDate()).padStart(2, '0')}`
  let desde = $state(`${hoy.getFullYear()}-01-01`)
  let hasta = $state(iso(hoy))

  const activo = $derived(portal.activo)
  let ahora = $state(Date.now())
  onMount(() => {
    api.contribuyentes().then((c) => { contribs = c; cid = c[0]?.id ?? null }).catch(fallo)
    const t = setInterval(() => (ahora = Date.now()), 1000)
    return () => clearInterval(t)
  })
  const mmss = (ms: number) => { const s = Math.max(0, Math.floor(ms / 1000)); return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}` }

  // El log llega como texto; aquí se ordena en fases y filas (tipo · periodo · resultado) para leerlo de un vistazo.
  type Entrada = { t: 'fase'; texto: string; aviso: boolean } | { t: 'fila'; tipo: string; periodo: string; detalle: string }
  const MESES = ['ene', 'feb', 'mar', 'abr', 'may', 'jun', 'jul', 'ago', 'sep', 'oct', 'nov', 'dic']
  const fecha = (iso: string) => { const [y, m, d] = iso.split('-').map(Number); return `${d} ${MESES[m - 1]} ${y}` }
  function periodo(a: string, ha: string | undefined, b: string, hb: string | undefined) {
    const [y, m, d1] = a.split('-').map(Number)
    const [y2, m2, d2] = b.split('-').map(Number)
    const ultimo = new Date(y2, m2, 0).getDate()
    if (a === b && !ha) return fecha(a)
    if (y === y2 && m === m2 && d1 === 1 && d2 === ultimo && !ha) return `${MESES[m - 1]} ${y}`
    const h = ha ? ` ${ha}` : ''
    const h2 = hb ? ` ${hb}` : ''
    return `${fecha(a)}${h} – ${fecha(b)}${h2}`
  }
  const FILA = /^(Emitidos|Recibidos) (\d{4}-\d{2}-\d{2})(?: (\d{2}:\d{2}))? → (\d{4}-\d{2}-\d{2})(?: (\d{2}:\d{2}))?(?:: (.*))?$/
  const entradas = $derived.by(() => {
    const out: Entrada[] = []
    for (const l of portal.log) {
      const m = FILA.exec(l)
      if (m) {
        const det = (m[6] ?? '').replace(/ con XML$/, '')
        out.push({ t: 'fila', tipo: m[1], periodo: periodo(m[2], m[3], m[4], m[5]), detalle: det })
      } else if (l.startsWith('  ')) {
        // «25 de 80 XML…»: avance dentro de la fila anterior
        const ult = out[out.length - 1]
        if (ult?.t === 'fila') ult.detalle = ult.detalle.replace(/ · .*$/, '') + ' · ' + l.trim().replace(/…$/, '')
      } else {
        out.push({ t: 'fase', texto: l, aviso: /cuota|ya no puedes/i.test(l) })
      }
    }
    return out
  })
  const resumen = $derived(portal.resultado ? portal.resultado.mensaje.split(' · ').filter(Boolean) : [])
  let caja = $state<HTMLElement | null>(null)
  $effect(() => { entradas.length; if (activo && caja) caja.scrollTop = caja.scrollHeight })

  const error = $derived(desde && hasta && desde > hasta ? 'La fecha final es anterior a la inicial.' : null)
  const faltan = $derived(
    [
      cid === null && 'elegir un contribuyente',
      !ciec && 'escribir la contraseña (CIEC)',
      !desde && 'la fecha «Desde»',
      !hasta && 'la fecha «Hasta»',
      error,
    ].filter((x): x is string => !!x),
  )
  const puede = $derived(cid !== null && !!ciec && !!desde && !!hasta && !error && !activo)

  async function iniciar(e: Event) {
    e.preventDefault()
    if (cid === null) return
    portalArranca()
    try {
      await api.portalIniciar({ contribuyente_id: cid, ciec, tipo, desde: `${desde}T00:00:00`, hasta: `${hasta}T23:59:59` })
      ciec = '' // ya la tiene el proceso en memoria; no la dejamos en pantalla
    } catch (err) { portalFalla(); ciec = ''; fallo(err) }
  }
  async function detener() { try { await api.portalCancelar() } catch (err) { fallo(err) } }
</script>

<div class="grid items-start gap-6 xl:grid-cols-[minmax(22rem,30rem)_minmax(0,1fr)]">
  <div class="space-y-4">
    <p class="text-muted-foreground text-sm">
      Descarga del portal del SAT, con RFC y contraseña (CIEC) y sin e.firma, el XML y el PDF de cada comprobante del periodo.
      También guarda en la base de datos el estado de cada uno (vigente o cancelado). El captcha lo escribes tú.
      La contraseña solo se usa durante esta sesión y no se guarda.
    </p>
    <form onsubmit={iniciar}>
      <Card.Root>
        <Card.Content class="space-y-5 pt-6">
          <div class="space-y-1.5">
            <Label for="pc">Contribuyente</Label>
            <select id="pc" class="border-input bg-background h-9 w-full rounded-md border px-3 text-sm" bind:value={cid} disabled={activo}>
              {#each contribs as c}<option value={c.id}>{c.rfc} — {c.nombre}</option>{/each}
            </select>
          </div>
          <div class="space-y-1.5">
            <Label for="ciec">Contraseña del SAT (CIEC)</Label>
            <Input id="ciec" type="password" autocomplete="off" bind:value={ciec} disabled={activo} />
          </div>
          <div class="grid gap-4 sm:grid-cols-[1.3fr_1fr_1fr] xl:grid-cols-1 2xl:grid-cols-[1.3fr_1fr_1fr]">
            <div class="space-y-1.5">
              <Label for="pt">Tipo</Label>
              <select id="pt" class="border-input bg-background h-9 w-full rounded-md border px-3 text-sm" bind:value={tipo} disabled={activo}>
                <option value="ambos">Emitidos y recibidos</option>
                <option value="emitidos">Emitidos</option>
                <option value="recibidos">Recibidos</option>
              </select>
            </div>
            <div class="space-y-1.5"><Label for="pd">Desde</Label><Input id="pd" type="date" bind:value={desde} disabled={activo} /></div>
            <div class="space-y-1.5"><Label for="ph">Hasta</Label><Input id="ph" type="date" bind:value={hasta} disabled={activo} /></div>
          </div>
          {#if error}<p class="text-destructive text-sm" role="alert">{error}</p>{/if}
          <div class="flex flex-wrap items-center gap-2">
            <Button type="submit" disabled={!puede}><Globe class="size-4" /> {activo ? 'En curso…' : 'Descargar'}</Button>
            {#if activo}<Button type="button" variant="outline" onclick={detener}><Square class="size-4" /> Detener</Button>{/if}
            {#if !puede && !activo && faltan.length}<span class="text-muted-foreground text-xs">Falta: {faltan.join(', ')}.</span>{/if}
          </div>
        </Card.Content>
      </Card.Root>
    </form>
  </div>

  <div class="min-w-0 space-y-4">
    {#if activo}
      <p class="text-muted-foreground flex items-center gap-2 text-sm" role="status"><Loader2 class="size-4 shrink-0 animate-spin" /> Trabajando · {mmss(ahora - portal.inicio)} · último avance hace {mmss(ahora - portal.ultimo)}. Puedes cambiar de pestaña; sigue en segundo plano.</p>
    {/if}
    {#if portal.resultado}
      <Card.Root class={portal.resultado.ok ? '' : 'border-destructive'}>
        <Card.Content class="pt-6">
          <h2 class={`mb-2 text-sm font-semibold ${portal.resultado.ok ? '' : 'text-destructive'}`}>{portal.resultado.ok ? 'Resumen' : 'Error'}</h2>
          <ul class="space-y-1 text-sm" role={portal.resultado.ok ? 'status' : 'alert'}>
            {#each resumen as r}<li class="flex gap-2"><span class="text-muted-foreground">•</span><span>{r}</span></li>{/each}
          </ul>
        </Card.Content>
      </Card.Root>
    {/if}
    {#if entradas.length}
      <Card.Root>
        <Card.Content class="pt-6">
          <h2 class="mb-2 text-sm font-semibold">Avance</h2>
          <div bind:this={caja} class="max-h-[55vh] overflow-auto rounded-md border text-sm" aria-label="Avance">
            {#each entradas as e}
              {#if e.t === 'fase'}
                <div class={`bg-muted sticky top-0 z-10 border-b px-3 py-1.5 text-xs font-medium ${e.aviso ? 'text-destructive' : ''}`}>{e.texto}</div>
              {:else}
                <div class="grid grid-cols-[5.5rem_minmax(0,1fr)] gap-x-3 border-b px-3 py-1.5 last:border-b-0 sm:grid-cols-[5.5rem_minmax(0,1fr)_minmax(0,1.2fr)]">
                  <span class={`text-xs font-medium ${e.tipo === 'Emitidos' ? 'text-sky-600' : 'text-emerald-600'}`}>{e.tipo}</span>
                  <span>{e.periodo}</span>
                  <span class="text-muted-foreground col-span-2 sm:col-span-1">{e.detalle}</span>
                </div>
              {/if}
            {/each}
          </div>
        </Card.Content>
      </Card.Root>
    {/if}
  </div>
</div>
