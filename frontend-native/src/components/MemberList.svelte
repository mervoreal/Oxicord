<script lang="ts">
  import Scroller from "gpuix-svelte/components/Scroller.svelte";
  import { initials, statusColor } from "../lib/format.ts";
  import type { MemberView } from "../lib/types.ts";

  let { members }: { members: MemberView[] } = $props();

  const active = $derived(members.filter((member) => member.status !== "offline"));
  const offline = $derived(members.filter((member) => member.status === "offline"));
</script>

<div class="members">
  <div class="heading">
    <text class="heading-text">MEMBERS</text>
    <text class="heading-count">{members.length}</text>
  </div>

  <Scroller gap={0} pad="0 8px 12px 8px" scroll={false} testid="member-scroller">
    {#if active.length > 0}
      <div class="section">ONLINE, {active.length}</div>
      {#each active as member (member.id)}
        <div class="member" testid={`member-${member.id}`}>
          <div class="avatar-wrap">
            <div class="avatar" style:background-color={member.color ?? "var(--brand)"}>
              <text class="avatar-text">{initials(member.name)}</text>
            </div>
            <div class="status" style:background-color={statusColor(member.status)}></div>
          </div>
          <text class="name" style:color={member.color ?? "var(--dim)"}>{member.name}</text>
          {#if member.bot}
            <div class="bot">BOT</div>
          {/if}
        </div>
      {/each}
    {/if}

    {#if offline.length > 0}
      <div class="section">OFFLINE, {offline.length}</div>
      {#each offline as member (member.id)}
        <div class="member offline" testid={`member-${member.id}`}>
          <div class="avatar-wrap">
            <div class="avatar muted" style:background-color={member.color ?? "var(--raised)"}>
              <text class="avatar-text">{initials(member.name)}</text>
            </div>
            <div class="status" style:background-color={statusColor(member.status)}></div>
          </div>
          <text class="name muted-name">{member.name}</text>
        </div>
      {/each}
    {/if}
  </Scroller>
</div>

<style>
  .members {
    display: flex;
    flex-direction: column;
    width: 220px;
    height: 100%;
    flex-shrink: 0;
    background-color: var(--sidebar);
  }
  .heading {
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
  .heading-text {
    color: var(--muted);
    font-size: 11px;
    font-weight: 700;
  }
  .heading-count {
    color: var(--muted);
    font-size: 11px;
  }
  .section {
    padding: 16px 8px 4px 8px;
    color: var(--muted);
    font-size: 10px;
    font-weight: 700;
  }
  .member {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    height: 36px;
    padding-left: 8px;
    padding-right: 8px;
    border-radius: 4px;
  }
  .member:hover {
    background-color: var(--hover);
  }
  .member.offline {
    opacity: 0.55;
  }
  .avatar-wrap {
    position: relative;
    width: 28px;
    height: 28px;
    flex-shrink: 0;
  }
  .avatar {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border-radius: 14px;
  }
  .avatar.muted {
    opacity: 0.8;
  }
  .avatar-text {
    color: #ffffff;
    font-size: 9px;
    font-weight: 700;
  }
  .status {
    position: absolute;
    right: -2px;
    bottom: -2px;
    width: 10px;
    height: 10px;
    border-radius: 5px;
    border-width: 2px;
    border-style: solid;
    border-color: var(--sidebar);
  }
  .name {
    font-size: 13px;
    font-weight: 500;
    flex-grow: 1;
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .muted-name {
    color: var(--muted);
  }
  .bot {
    padding: 1px 3px;
    border-radius: 3px;
    background-color: var(--brand);
    color: #ffffff;
    font-size: 8px;
    font-weight: 700;
  }
</style>
