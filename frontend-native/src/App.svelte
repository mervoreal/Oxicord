<script lang="ts">
  import { onMount } from "svelte";
  import { media_query } from "gpuix-svelte";
  import ChannelSidebar from "./components/ChannelSidebar.svelte";
  import ChatHeader from "./components/ChatHeader.svelte";
  import SettingsDialog from "./components/SettingsDialog.svelte";
  import Composer from "./components/Composer.svelte";
  import GuildRail from "./components/GuildRail.svelte";
  import MemberList from "./components/MemberList.svelte";
  import MessageList from "./components/MessageList.svelte";
  import VoicePanel from "./components/VoicePanel.svelte";
  import type { MessageView, SessionBridge, SettingsView, Snapshot } from "./lib/types.ts";

  let { bridge }: { bridge: SessionBridge } = $props();

  // Read the bridge lazily until the first subscription lands, so the prop is
  // never captured as a non-reactive initial value.
  let live = $state<Snapshot | null>(null);
  let replyTo = $state<MessageView | null>(null);
  let editing = $state<MessageView | null>(null);
  let showSettings = $state(false);
  const drafts = new Map<string, string>();
  let showMembers = $state(true);
  const defaultSettings: SettingsView = {
    showMembers: true,
    desktopNotifications: true,
    inputVolume: 100,
    noiseSuppression: false,
    pushToTalk: false,
    pushToTalkKey: ""
  };
  let settings = $state<SettingsView>(defaultSettings);
  const snapshot = $derived(live ?? bridge.snapshot());
  const wide = media_query("(min-width: 1120px)");
  const channel = $derived(snapshot.selected);
  const voice = $derived(channel?.kind === 2);
  const sourceLabel = $derived(
    bridge.sourceLabel ?? (bridge.kind === "rust-jsonl" ? "RUST FIXTURE" : "LOCAL FIXTURE")
  );
  const composerHint = $derived(
    bridge.capabilities.sendMessages
      ? "Enter sends to the active session."
      : "Read-only offline Rust sidecar. Message writes are not implemented."
  );

  let readyLogged = false;
  $effect(() => {
    if (!readyLogged && snapshot.selected && snapshot.selected.messages.length > 0) {
      readyLogged = true;
      console.log("[oxicord] timeline ready");
    }
  });

  onMount(() => {
    live = bridge.snapshot();
    void bridge.getSettings().then((loaded) => {
      if (loaded) {
        settings = loaded;
        showMembers = loaded.showMembers;
      }
    });
    const stop = bridge.subscribe((next) => {
      live = next;
    });
    return stop;
  });

  function selectGuild(guildId: string | null): void {
    editing = null;
    replyTo = null;
    bridge.selectGuild(guildId);
  }

  function selectChannel(channelId: string): void {
    editing = null;
    replyTo = null;
    bridge.selectChannel(channelId);
  }

  function sendMessage(content: string): void {
    if (!snapshot.selected || !bridge.capabilities.sendMessages) return;
    bridge.sendMessage(snapshot.selected.id, content, replyTo?.id);
    replyTo = null;
  }

  function reply(message: MessageView): void {
    replyTo = message;
  }

  function edit(message: MessageView): void {
    replyTo = null;
    editing = message;
  }

  function remove(message: MessageView): void {
    if (snapshot.selected) bridge.deleteMessage(snapshot.selected.id, message.id);
  }

  function react(message: MessageView): void {
    if (snapshot.selected) bridge.react(snapshot.selected.id, message.id, "👍");
  }

  async function saveSettings(next: SettingsView): Promise<void> {
    if (await bridge.saveSettings(next)) {
      settings = next;
      showMembers = next.showMembers;
      showSettings = false;
    }
  }

  function submitEdit(content: string): void {
    if (!snapshot.selected || !editing) return;
    bridge.editMessage(snapshot.selected.id, editing.id, content);
    editing = null;
  }
</script>

<div class="app">
  <GuildRail guilds={snapshot.guilds} selectedGuild={snapshot.selectedGuild} onSelect={selectGuild} />

  <div class="workspace">
    <ChannelSidebar {snapshot} onSelectChannel={selectChannel} />

    <div class="main">
      {#if channel}
        <ChatHeader
          {channel}
          memberCount={snapshot.members.length}
          {sourceLabel}
          onSettings={() => (showSettings = true)}
        />

        {#if snapshot.connection === "reconnecting"}
          <div class="banner" testid="connection-banner">
            <text class="banner-text">Connection lost. Reconnecting...</text>
          </div>
        {/if}

        {#if snapshot.error}
          <div class="banner" testid="bridge-error">
            <text class="banner-text">{snapshot.error}</text>
          </div>
        {/if}

        {#if voice}
          <VoicePanel {channel} />
        {:else}
          <div class="chat-body">
            <MessageList
              {channel}
              meId={snapshot.me?.id ?? null}
              onReply={reply}
              onEdit={edit}
              onDelete={remove}
              onReact={react}
              onLoadOlder={() => {
                if (channel) bridge.loadOlder(channel.id);
              }}
              canSend={channel.canSend}
            />
            {#if showMembers && wide.current && snapshot.members.length > 0}
              <MemberList members={snapshot.members} />
            {/if}
          </div>
          <Composer
            {channel}
            onSend={sendMessage}
            readOnly={!bridge.capabilities.sendMessages}
            hint={composerHint}
            {replyTo}
            onCancelReply={() => (replyTo = null)}
            {editing}
            onCancelEdit={() => (editing = null)}
            onEditSubmit={submitEdit}
            draftValue={drafts.get(channel.id) ?? ""}
            onDraft={(value) => drafts.set(channel.id, value)}
          />
        {/if}
      {:else}
        <div class="empty">
          <text class="empty-title">
            {snapshot.status === "failed"
              ? "Rust bridge failed"
              : snapshot.status === "connecting"
                ? "Starting Rust fixture bridge"
                : "No channel selected"}
          </text>
          <text class="empty-sub">
            {snapshot.error ?? "Pick a guild in the rail, then a channel in the sidebar."}
          </text>
        </div>
      {/if}
    </div>
  </div>
</div>

{#if showSettings}
  <SettingsDialog
    initial={settings}
    onCancel={() => (showSettings = false)}
    onSave={saveSettings}
  />
{/if}

<style>
  :root {
    --bg: #1e1f22;
    --rail: #1a1b1e;
    --sidebar: #2b2d31;
    --chat: #313338;
    --hover: #35373c;
    --selected: #404249;
    --raised: #383a40;
    --message-hover: #2e3035;
    --ink: #f2f3f5;
    --ink-soft: #dbdee1;
    --dim: #b5bac1;
    --muted: #949ba4;
    --edge: #3f4147;
    --brand: #5865f2;
    --brand-hover: #4752c4;
    --brand-soft: #a5b3ff;
    --green: #23a55a;
    --yellow: #f0b232;
    --danger: #f23f43;
    --scroller-thumb: #1a1b1e;
    --scroller-thumb-hover: #111214;
  }
  .app {
    display: flex;
    flex-direction: row;
    width: 100%;
    height: 100%;
    background-color: var(--bg);
    color: var(--ink);
  }
  .workspace {
    display: flex;
    flex-direction: row;
    flex-grow: 1;
    min-width: 0;
  }
  .main {
    display: flex;
    flex-direction: column;
    flex-grow: 1;
    min-width: 0;
    height: 100%;
  }
  .chat-body {
    display: flex;
    flex-direction: row;
    flex-grow: 1;
    min-height: 0;
    min-width: 0;
  }
  .banner {
    display: flex;
    flex-direction: row;
    align-items: center;
    padding: 6px 16px;
    background-color: #f23f4322;
    border-bottom-width: 1px;
    border-bottom-style: solid;
    border-bottom-color: var(--danger);
    flex-shrink: 0;
  }
  .banner-text {
    color: #ffb4b6;
    font-size: 12px;
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .empty {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    flex-grow: 1;
    background-color: var(--chat);
  }
  .empty-title {
    color: var(--ink);
    font-size: 20px;
    font-weight: 700;
  }
  .empty-sub {
    max-width: 420px;
    color: var(--muted);
    font-size: 13px;
    text-align: center;
  }
</style>
