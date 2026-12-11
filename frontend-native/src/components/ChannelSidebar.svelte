<script lang="ts">
  import Scroller from "gpuix-svelte/components/Scroller.svelte";
  import { channelIcon, initials } from "../lib/format.ts";
  import type { Snapshot } from "../lib/types.ts";

  let {
    snapshot,
    onSelectChannel
  }: {
    snapshot: Snapshot;
    onSelectChannel: (channelId: string) => void;
  } = $props();

  const guild = $derived(
    snapshot.selectedGuild
      ? snapshot.guilds.find((entry) => entry.id === snapshot.selectedGuild) ?? null
      : null
  );
  const home = $derived(snapshot.selectedGuild === null);
  let query = $state("");
</script>

<div class="sidebar">
  <div class="header">
    <text class="guild-name" testid="guild-title">{home ? "Direct Messages" : (guild?.name ?? "Oxicord")}</text>
    <text class="chevron">v</text>
  </div>

  <div class="search">
    <input
      class="search-input"
      value={query}
      testid="channel-search"
      placeholder="Search"
      onchange={(event) => (query = event.value)}
    />
  </div>
  <div class="scroll-wrap">
    <Scroller gap={2} pad="2px 8px 12px 8px" testid="channel-scroller">
      {#if home}
        <div class="section">DIRECT MESSAGES</div>
        {#each snapshot.dms.filter((dm) => dm.name.toLowerCase().includes(query.toLowerCase())) as dm (dm.id)}
          <button
            class="channel dm"
            class:selected={snapshot.selected?.id === dm.id}
            class:unread={dm.unread}
            hitbox="self"
            testid={`channel-${dm.id}`}
            onclick={() => onSelectChannel(dm.id)}
          >
            <div class="dm-avatar">{initials(dm.name)}</div>
            <text class="channel-name">{dm.name}</text>
            {#if dm.mentions > 0}
              <div class="badge">{dm.mentions}</div>
            {:else if dm.unread && snapshot.selected?.id !== dm.id}
              <div class="unread-dot"></div>
            {/if}
          </button>
        {/each}
        <div class="empty-hint">Fixture DMs. Home clears the guild selection.</div>
      {:else}
        {#each snapshot.channels as group, groupIndex (`group-${groupIndex}`)}
          <div class="section">{group.category ?? "CHANNELS"}</div>
          {#each group.channels.filter((channel) => channel.name.toLowerCase().includes(query.toLowerCase())) as channel (channel.id)}
            <button
              class="channel"
              class:selected={snapshot.selected?.id === channel.id}
              class:unread={channel.unread}
              hitbox="self"
              testid={`channel-${channel.id}`}
              aria-label={`${channel.name}, ${channel.kind === 2 ? "voice channel" : "text channel"}`}
              onclick={() => onSelectChannel(channel.id)}
            >
              <text class="channel-icon" class:selected={snapshot.selected?.id === channel.id}>{channelIcon(channel.kind)}</text>
              <text class="channel-name" class:selected={snapshot.selected?.id === channel.id} class:unread={channel.unread}>{channel.name}</text>
              {#if channel.mentions > 0}
                <div class="badge">{channel.mentions}</div>
              {:else if channel.unread && snapshot.selected?.id !== channel.id}
                <div class="unread-dot"></div>
              {/if}
            </button>
          {/each}
        {/each}
      {/if}
    </Scroller>
  </div>

  {#if snapshot.me}
    <div class="user-panel">
      <div class="user-avatar-wrap">
        <div class="user-avatar">{initials(snapshot.me.displayName)}</div>
        <div class="status-dot"></div>
      </div>
      <div class="user-meta">
        <text class="user-name">{snapshot.me.displayName}</text>
        <text class="user-tag">@{snapshot.me.username}</text>
      </div>
      <div class="user-action" testid="user-menu">...</div>
    </div>
  {/if}
</div>

<style>
  .sidebar {
    display: flex;
    flex-direction: column;
    width: 240px;
    height: 100%;
    flex-shrink: 0;
    background-color: var(--sidebar);
  }
  .header {
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    height: 48px;
    padding-left: 16px;
    padding-right: 16px;
    border-bottom-width: 1px;
    border-bottom-style: solid;
    border-bottom-color: var(--edge);
    flex-shrink: 0;
  }
  .guild-name {
    font-size: 15px;
    font-weight: 700;
    color: var(--ink);
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
    flex-grow: 1;
  }
  .chevron {
    color: var(--muted);
    font-size: 11px;
    margin-left: 8px;
  }
  .search { padding: 8px 8px 0 8px; flex: none; }
  .search-input { width: 100%; height: 28px; border-radius: 6px; border-width: 1px; border-style: solid; border-color: var(--edge); background-color: var(--rail); color: var(--ink); font-size: 12px; padding-left: 8px; }
  .scroll-wrap {
    display: flex;
    flex-direction: column;
    flex-grow: 1;
    min-height: 0;
  }
  .section {
    padding: 16px 8px 4px 8px;
    color: var(--muted);
    font-size: 11px;
    font-weight: 700;
  }
  .channel {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: 32px;
    padding-left: 8px;
    padding-right: 8px;
    border-width: 0;
    border-radius: 4px;
    background-color: transparent;
    color: var(--dim);
    cursor: pointer;
    user-select: none;
    text-align: left;
  }
  .channel:hover {
    background-color: var(--hover);
    color: var(--ink);
  }
  .channel.selected {
    background-color: var(--selected);
    color: var(--ink);
  }
  .channel-name.unread {
    color: var(--ink);
    font-weight: 600;
  }
  .channel-icon {
    width: 16px;
    color: var(--muted);
    font-size: 14px;
    font-weight: 600;
    text-align: center;
  }
  .channel-icon.selected {
    color: var(--dim);
  }
  .channel-name {
    flex-grow: 1;
    font-size: 14px;
    color: var(--dim);
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .channel-name.selected {
    color: var(--ink);
  }
  .dm {
    height: 40px;
  }
  .dm-avatar {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 12px;
    background-color: var(--raised);
    color: var(--ink);
    font-size: 10px;
    font-weight: 700;
  }
  .unread-dot {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    background-color: var(--ink);
    flex-shrink: 0;
  }
  .badge {
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: 16px;
    height: 16px;
    padding-left: 4px;
    padding-right: 4px;
    border-radius: 8px;
    background-color: var(--danger);
    color: #ffffff;
    font-size: 10px;
    font-weight: 700;
    flex-shrink: 0;
  }
  .empty-hint {
    padding: 16px 8px;
    color: var(--muted);
    font-size: 12px;
  }
  .user-panel {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    height: 54px;
    padding-left: 8px;
    padding-right: 8px;
    background-color: var(--rail);
    flex-shrink: 0;
  }
  .user-avatar-wrap {
    position: relative;
    width: 32px;
    height: 32px;
    flex-shrink: 0;
  }
  .user-avatar {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border-radius: 16px;
    background-color: var(--brand);
    color: var(--ink);
    font-size: 11px;
    font-weight: 700;
  }
  .status-dot {
    position: absolute;
    right: -2px;
    bottom: -2px;
    width: 12px;
    height: 12px;
    border-radius: 6px;
    border-width: 2px;
    border-style: solid;
    border-color: var(--rail);
    background-color: var(--green);
  }
  .user-meta {
    display: flex;
    flex-direction: column;
    flex-grow: 1;
    min-width: 0;
  }
  .user-name {
    font-size: 13px;
    font-weight: 600;
    color: var(--ink);
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .user-tag {
    font-size: 11px;
    color: var(--muted);
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .user-action {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: 4px;
    color: var(--muted);
    font-size: 14px;
    font-weight: 700;
    cursor: pointer;
    user-select: none;
  }
  .user-action:hover {
    background-color: var(--hover);
    color: var(--ink);
  }
</style>
