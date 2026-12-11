<script lang="ts">
  import { parseMarkdown } from "../lib/rich.ts";

  let { text }: { text: string } = $props();
  const segments = $derived(parseMarkdown(text));
</script>

<div class="rich">
  {#each segments as segment}
    <text class={segment.kind}>{segment.text}</text>
  {/each}
</div>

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
</style>
