<script lang="ts">
  import { prompt_for_paths } from "gpuix-svelte";
  import type { ChannelView } from "../lib/types.ts";

  let {
    channel,
    onSend,
    readOnly = false,
    hint = "Enter sends. Fixture only, nothing leaves this process.",
    replyTo = null,
    onCancelReply,
    editing = null,
    onCancelEdit,
    onEditSubmit,
    draftValue = "",
    onDraft
  }: {
    channel: ChannelView;
    onSend: (content: string) => void;
    readOnly?: boolean;
    hint?: string;
    replyTo?: { authorName: string; content: string } | null;
    onCancelReply?: () => void;
    editing?: { content: string } | null;
    onCancelEdit?: () => void;
    onEditSubmit?: (content: string) => void;
    draftValue?: string;
    onDraft?: (value: string) => void;
  } = $props();

  let draft = $state("");
  let files = $state<string[]>([]);
  let attachmentError = $state<string | null>(null);
  let lastChannel = "";
  let savedDraft = "";
  let editingNow = false;
  const enabled = $derived(channel.canSend && !readOnly);

  $effect(() => {
    if (channel.id !== lastChannel) {
      lastChannel = channel.id;
      draft = draftValue;
    }
  });

  $effect(() => {
    if (editing && !editingNow) {
      savedDraft = draft;
      draft = editing.content;
      editingNow = true;
    } else if (!editing && editingNow) {
      draft = savedDraft;
      editingNow = false;
    }
  });

  async function pick(): Promise<void> {
    try {
      const paths = await prompt_for_paths({ files: true, multiple: true, prompt: "Attach files" });
      if (!paths?.length) return;
      if (files.length + paths.length > 5) {
        attachmentError = "Up to 5 files can be attached.";
        return;
      }
      files = [...files, ...paths];
      attachmentError = null;
    } catch (error) {
      attachmentError = `Could not open the file picker: ${String(error)}`;
    }
  }

  function submit(value: string): void {
    const content = value.trim();
    if (!content || !enabled) return;
    if (files.length > 0) {
      attachmentError = "Offline attachment upload is disabled. Remove the files to send text.";
      return;
    }
    if (editing && onEditSubmit) onEditSubmit(content);
    else onSend(content);
    draft = "";
  }
</script>

<div class="composer">
  {#if editing}
    <div class="reply-bar" testid="editing-bar">
      <text class="reply-label">Editing message</text>
      <button class="reply-cancel" onclick={() => onCancelEdit?.()}>Cancel</button>
    </div>
  {:else if replyTo}
    <div class="reply-bar">
      <text class="reply-label">Replying to {replyTo.authorName}</text>
      <button class="reply-cancel" onclick={() => onCancelReply?.()}>Cancel</button>
    </div>
  {/if}
  <div class="field" class:disabled={!enabled}>
    <div class="plus" testid="composer-attach" onclick={pick}>+</div>
    <input
      class="input"
      testid="composer-input"
      value={draft}
      readonly={!enabled}
      placeholder={enabled ? `Message ${channel.guildId === null ? "@" : "#"}${channel.name}` : readOnly ? "Read-only Rust fixture bridge" : "You cannot send messages here"}
      onchange={(event) => { draft = event.value; onDraft?.(event.value); }}
      onsubmit={(event) => submit(event.value)}
    />
    <button
      class="send"
      class:ready={enabled && draft.trim().length > 0}
      class:disabled={!enabled}
      testid="composer-send"
      disabled={!enabled}
      aria-label="Send message"
      onclick={() => submit(draft)}
    >
      <text class="send-mark">SEND</text>
    </button>
  </div>
  {#if files.length > 0}
    <div class="attachments">
      {#each files as file (file)}
        <div class="file-chip">
          <text class="file-name">{file.split("/").pop()}</text>
          <div class="file-remove" onclick={() => (files = files.filter((entry) => entry !== file))}>x</div>
        </div>
      {/each}
    </div>
  {/if}
  {#if attachmentError}
    <text class="attachment-error">{attachmentError}</text>
  {/if}
  <div class="hint">
    <text class="hint-text">{hint}</text>
    <text class="counter">{draft.length}/2000</text>
  </div>
</div>

<style>
  .composer {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 8px 16px 12px 16px;
    background-color: var(--chat);
    flex-shrink: 0;
  }
  .attachments { display: flex; flex-direction: row; flex-wrap: wrap; gap: 4px; padding-left: 8px; padding-right: 8px; }
  .file-chip { display: flex; flex-direction: row; align-items: center; gap: 6px; height: 22px; padding-left: 8px; padding-right: 4px; border-radius: 5px; background-color: var(--raised); }
  .file-name { color: var(--ink); font-size: 11px; }
  .file-remove { color: var(--dim); font-size: 11px; cursor: pointer; }
  .file-remove:hover { color: #f23f43; }
  .attachment-error { color: #ffb4b6; font-size: 11px; padding-left: 8px; }
  .reply-bar {
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    padding-left: 8px;
    padding-right: 8px;
  }
  .reply-label {
    color: var(--dim);
    font-size: 11px;
  }
  .reply-cancel {
    color: var(--dim);
    font-size: 11px;
    cursor: pointer;
  }
  .reply-cancel:hover {
    color: var(--ink);
  }
  .field {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    height: 44px;
    padding-left: 12px;
    padding-right: 6px;
    border-radius: 8px;
    background-color: var(--raised);
  }
  .field.disabled {
    opacity: 0.6;
  }
  .plus {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border-radius: 11px;
    background-color: var(--dim);
    color: var(--chat);
    font-size: 16px;
    font-weight: 700;
    cursor: pointer;
    user-select: none;
    flex-shrink: 0;
  }
  .plus:hover {
    background-color: var(--ink);
  }
  .input {
    flex-grow: 1;
    height: 32px;
    padding-left: 4px;
    border-width: 0;
    background-color: transparent;
    color: var(--ink);
    font-size: 14px;
  }
  .send {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 54px;
    height: 30px;
    border-width: 0;
    border-radius: 5px;
    background-color: var(--brand);
    cursor: pointer;
    user-select: none;
    flex-shrink: 0;
  }
  .send.ready {
    background-color: var(--brand-hover);
  }
  .send.disabled {
    background-color: var(--muted);
  }
  .send-mark {
    color: #ffffff;
    font-size: 10px;
    font-weight: 700;
  }
  .hint {
    display: flex;
    flex-direction: row;
    align-items: center;
    justify-content: space-between;
    padding-left: 4px;
    padding-right: 4px;
  }
  .hint-text,
  .counter {
    color: var(--muted);
    font-size: 10px;
  }
</style>
