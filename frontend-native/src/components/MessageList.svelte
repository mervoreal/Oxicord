<script lang="ts">
  import { onDestroy } from "svelte";
  import Scroller from "./Scroller.svelte";
  import { formatDate } from "../lib/format.ts";
  import { buildTimeline, historyNotice, historyState } from "../lib/timeline.ts";
  import MessageRow from "./MessageRow.svelte";
  import type { ChannelView, MessageView as MessageRowMessage } from "../lib/types.ts";

  let {
    channel,
    meId = null,
    onReply,
    onEdit,
    onDelete,
    onReact,
    onLoadOlder,
    canSend = true
  }: {
    channel: ChannelView;
    meId?: string | null;
    onReply?: (message: MessageRowMessage) => void;
    onEdit?: (message: MessageRowMessage) => void;
    onDelete?: (message: MessageRowMessage) => void;
    onReact?: (message: MessageRowMessage) => void;
    onLoadOlder?: () => void;
    canSend?: boolean;
  } = $props();

  const isDm = $derived(channel.guildId === null);
  const history = $derived(historyState(channel));
  const introSub = $derived(historyNotice(history, isDm));
  const timeline = $derived(buildTimeline(channel.messages));
  let anchoring = $state(false);
  let anchorRequest = $state(0);
  let anchorTimer: ReturnType<typeof setTimeout> | null = null;

  // The click starts a hold before the request goes out. The list reports back
  // only after the page's rows have laid out and the top row is back where it
  // was; the short grace period then catches any remaining reflow (wrapped text,
  // late font metrics) without leaving the hold on for a plain new message.
  function anchor() {
    if (anchorTimer !== null) {
      clearTimeout(anchorTimer);
      anchorTimer = null;
    }
    anchoring = true;
    anchorRequest += 1;
    onLoadOlder?.();
  }

  function anchored() {
    if (!anchoring || anchorTimer !== null) return;
    anchorTimer = setTimeout(() => {
      anchorTimer = null;
      anchoring = false;
    }, 500);
  }

  // The intro and day dividers above the seam do not move when an older page is
  // inserted; holding one of them would let the rows the reader is on jump.
  function isMessageRow(testid: string | null): boolean {
    return testid !== null && /^message-\d+$/.test(testid);
  }

  onDestroy(() => {
    if (anchorTimer !== null) clearTimeout(anchorTimer);
  });
</script>

<div class="pane">
  {#if channel.hasMore && onLoadOlder}
    <button class="older" testid="load-older" onclick={anchor}>
      {channel.loading ? "Loading older messages..." : "Load older messages"}
    </button>
  {/if}
  <Scroller gap={0} pad="0 8px 16px 8px" follow={true} anchorTop={anchoring ? anchorRequest : 0} anchorRow={isMessageRow} onAnchored={anchored} testid="message-scroller">
    <div class="intro">
      <div class="intro-icon">{isDm ? "@" : "#"}</div>
      <text class="intro-title">{isDm ? channel.name : `Welcome to #${channel.name}`}</text>
      <text class="intro-sub">{introSub}</text>
    </div>

    {#each timeline as row (row.key)}
      {#if row.kind === "divider"}
        <div class="date-divider" testid={`day-divider-${row.day}`}>
          <div class="date-line"></div>
          <text class="date-text">{formatDate(row.timestamp)}</text>
          <div class="date-line"></div>
        </div>
      {:else}
        <MessageRow
          message={row.message}
          grouped={row.grouped}
          {meId}
          {onReply}
          {onEdit}
          {onDelete}
          {onReact}
          {canSend}
        />
      {/if}
    {/each}

    {#if channel.messages.length === 0}
      <div class="empty">
        {#if history === "loading"}
          <text class="empty-title">Loading fixture messages</text>
          <text class="empty-sub">
            The page has not arrived yet, so this is not an empty {isDm ? "conversation" : "channel"}.
          </text>
        {:else if history === "partial"}
          <text class="empty-title">No loaded messages</text>
          <text class="empty-sub">Earlier fixture messages exist but are not loaded.</text>
        {:else}
          <text class="empty-title">No messages here yet</text>
          <text class="empty-sub">This fixture {isDm ? "conversation" : "channel"} is empty on purpose.</text>
        {/if}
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
  .older {
    align-self: center;
    margin: 8px;
    padding-left: 10px;
    padding-right: 10px;
    height: 28px;
    border-width: 1px;
    border-radius: 6px;
    border-color: var(--edge);
    background-color: var(--raised);
    color: var(--ink);
    font-size: 11px;
    cursor: pointer;
  }
  .older:hover {
    background-color: var(--selected);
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
