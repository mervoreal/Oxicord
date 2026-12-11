<script lang="ts">
  import { parseBlocks, parseMarkdown } from "../lib/rich.ts";

  let { text }: { text: string } = $props();
  const blocks = $derived(parseBlocks(text));
</script>

{#each blocks as block}
  {#if block.kind === "code"}
    <text class="code-block">{block.text}</text>
  {:else}
    <div class="rich">
      {#each parseMarkdown(block.text) as segment}
        <text class={segment.kind}>{segment.text}</text>
      {/each}
    </div>
  {/if}
{/each}

<style>
  .rich {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
    align-items: flex-end;
    padding-top: 1px;
    color: var(--ink);
    font-size: 14px;
    line-height: 20px;
  }
  .bold {
    font-weight: 700;
  }
  .italic {
    color: #dcdcdf;
  }
  .strike {
    text-decoration: line-through;
    color: var(--dim);
  }
  .code {
    background-color: var(--raised);
    color: #eb459e;
    font-family: monospace;
  }
  .link {
    color: #00a8fc;
  }
  .code-block {
    margin-top: 4px;
    margin-bottom: 4px;
    padding: 6px 8px;
    background-color: var(--raised);
    color: var(--ink);
    font-family: monospace;
    font-size: 12px;
  }
</style>
