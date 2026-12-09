<script lang="ts">
  import Scroller from "gpuix-svelte/components/Scroller.svelte";
  import { formatDate } from "../lib/format.ts";
  import MessageRow from "./MessageRow.svelte";
  import type { ChannelView, MessageView } from "../lib/types.ts";

  let { channel }: { channel: ChannelView } = $props();

  const isDm = $derived(channel.guildId === null);
  const firstTimestamp = $derived(channel.messages[0]?.timestamp ?? new Date().toISOString());

  function grouped(messages: MessageView[], index: number): boolean {
    if (index === 0) return false;
    const previous = messages[index - 1];
    const current = messages[index];
    if (!previous || !current || previous.system || current.system) return false;
    if (previous.author.id !== current.author.id) return false;
    const delta = Date.parse(current.timestamp) - Date.parse(previous.timestamp);
    return Number.isFinite(delta) && delta >= 0 && delta < 5 * 60 * 1000;
  }
</script>

<div class="pane">
  <Scroller gap={0} pad="0 8px 16px 8px" follow={true} testid="message-scroller">
    <div class="intro">
      <div class="intro-icon">{isDm ? "@" : "#"}</div>
      <text class="intro-title">{isDm ? channel.name : `Welcome to #${channel.name}`}</text>
      <text class="intro-sub">
        {isDm
          ? "This is the start of the fixture direct message."
          : "This is the start of the fixture channel. Messages below are local data, not a gateway feed."}
      </text>
    </div>

    {#if channel.messages.length > 0}
      <div class="date-divider">
        <div class="date-line"></div>
        <text class="date-text">{formatDate(firstTimestamp)}</text>
        <div class="date-line"></div>
      </div>
    {/if}

    {#each channel.messages as message, index (message.id)}
      <MessageRow {message} grouped={grouped(channel.messages, index)} />
    {/each}

    {#if channel.messages.length === 0}
      <div class="empty">
        <text class="empty-title">No messages here yet</text>
        <text class="empty-sub">This fixture channel is empty on purpose.</text>
      </div>
    {/if}
  </Scroller>
</div>

<style>
  .pane {
    display: flex;
    flex-direction: column;
    flex-grow: 1;
    min-height: 0;
    min-width: 0;
    background-color: var(--chat);
  }
  .intro {
    display: flex;
    flex-direction: column;
    gap: 6px;
    padding: 24px 8px 16px 8px;
  }
  .intro-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 64px;
    height: 64px;
    border-radius: 32px;
    background-color: var(--selected);
    color: var(--ink);
    font-size: 28px;
    font-weight: 600;
  }
  .intro-title {
    color: var(--ink);
    font-size: 24px;
    font-weight: 800;
  }
  .intro-sub {
    color: var(--muted);
    font-size: 13px;
  }
  .date-divider {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 12px;
    padding: 8px;
  }
  .date-line {
    height: 1px;
    flex-grow: 1;
    background-color: var(--edge);
  }
  .date-text {
    color: var(--muted);
    font-size: 10px;
    font-weight: 700;
  }
  .empty {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 32px 8px;
  }
  .empty-title {
    color: var(--ink);
    font-size: 15px;
    font-weight: 700;
  }
  .empty-sub {
    color: var(--muted);
    font-size: 12px;
  }
</style>
