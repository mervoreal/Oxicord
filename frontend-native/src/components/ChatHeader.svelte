<script lang="ts">
  import type { ChannelView } from "../lib/types.ts";

  let {
    channel,
    memberCount,
    sourceLabel = "FIXTURE",
    onSettings
  }: {
    channel: ChannelView;
    memberCount: number;
    sourceLabel?: string;
    onSettings?: () => void;
  } = $props();

  const isDm = $derived(channel.guildId === null);
</script>

<div class="header">
  <div class="title-row">
    <text class="icon">{isDm ? "@" : "#"}</text>
    <text class="title" testid="channel-title">{channel.name}</text>
    {#if channel.topic}
      <div class="divider"></div>
      <text class="topic">{channel.topic}</text>
    {/if}
  </div>

  <div class="meta">
    {#if onSettings}
      <button class="settings" testid="settings-open" aria-label="Settings" onclick={() => onSettings?.()}>⚙</button>
    {/if}
    <div class="chip" testid="bridge-source">{sourceLabel}</div>
    {#if !isDm && memberCount > 0}
      <text class="members">{memberCount} members</text>
    {/if}
  </div>
</div>

<style>
  .header {
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    gap: 16px;
    height: 48px;
    padding-left: 16px;
    padding-right: 16px;
    border-bottom-width: 1px;
    border-bottom-style: solid;
    border-bottom-color: var(--edge);
    background-color: var(--chat);
    flex-shrink: 0;
  }
  .title-row {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    flex-grow: 1;
    min-width: 0;
  }
  .icon {
    color: var(--muted);
    font-size: 18px;
    font-weight: 600;
  }
  .title {
    color: var(--ink);
    font-size: 15px;
    font-weight: 700;
    white-space: nowrap;
  }
  .divider {
    width: 1px;
    height: 20px;
    background-color: var(--edge);
    flex-shrink: 0;
  }
  .topic {
    color: var(--muted);
    font-size: 13px;
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .meta {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 12px;
    flex-shrink: 0;
  }
  .settings {
    height: 24px;
    padding-left: 6px;
    padding-right: 6px;
    border-width: 0;
    border-radius: 4px;
    background-color: transparent;
    color: var(--muted);
    font-size: 14px;
    cursor: pointer;
  }
  .settings:hover { color: var(--ink); }
  .chip {
    padding: 3px 8px;
    border-width: 1px;
    border-style: solid;
    border-color: var(--brand);
    border-radius: 4px;
    color: var(--brand-soft);
    font-size: 10px;
    font-weight: 700;
  }
  .members {
    color: var(--muted);
    font-size: 12px;
  }
</style>
