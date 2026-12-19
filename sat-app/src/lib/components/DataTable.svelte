<script lang="ts">
  import * as Table from '$lib/components/ui/table'
  import type { Tabla } from '$lib/api'
  import type { Snippet } from 'svelte'

  let {
    tabla,
    vacio = 'Sin datos',
    fila,
    onselect,
  }: { tabla: Tabla | null; vacio?: string; fila?: Snippet<[string[], number]>; onselect?: (row: string[]) => void } = $props()
</script>

{#if !tabla || tabla.rows.length === 0}
  <p class="text-muted-foreground py-10 text-center text-sm">{vacio}</p>
{:else}
  <div class="overflow-auto rounded-lg border">
    <Table.Root>
      <Table.Header>
        <Table.Row>
          {#each tabla.headers as h}
            <Table.Head class="text-xs uppercase tracking-wide">{h.replaceAll('_', ' ')}</Table.Head>
          {/each}
          {#if fila}<Table.Head></Table.Head>{/if}
        </Table.Row>
      </Table.Header>
      <Table.Body>
        {#each tabla.rows as r, i}
          <Table.Row class={onselect ? 'cursor-pointer' : ''} onclick={() => onselect?.(r)}>
            {#each r as c}
              <Table.Cell class="max-w-72 truncate whitespace-nowrap text-sm" title={c}>{c}</Table.Cell>
            {/each}
            {#if fila}<Table.Cell class="text-right">{@render fila(r, i)}</Table.Cell>{/if}
          </Table.Row>
        {/each}
      </Table.Body>
    </Table.Root>
  </div>
{/if}
