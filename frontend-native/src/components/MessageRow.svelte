<script lang="ts">
  import RichText from "./RichText.svelte";
  import { fileSize, formatTime, initials } from "../lib/format.ts";
  import type { MessageView } from "../lib/types.ts";

  let {
    message,
    grouped = false,
    meId = null,
    onReply,
    onEdit,
    onDelete,
    onReact,
    canSend = true
  }: {
    message: MessageView;
    grouped?: boolean;
    meId?: string | null;
    onReply?: (message: MessageView) => void;
    onEdit?: (message: MessageView) => void;
    onDelete?: (message: MessageView) => void;
    onReact?: (message: MessageView) => void;
    canSend?: boolean;
  } = $props();

  let confirmingDelete = $state(false);

  const AVATAR_COLORS = ["#5865f2", "#eb459e", "#23a55a", "#f0b232", "#f23f43", "#2ac3de"];

  function avatarColor(id: string): string {
    let total = 0;
    for (const character of id) total += character.charCodeAt(0);
    return AVATAR_COLORS[total % AVATAR_COLORS.length];
  }
</script>

{#if message.system}
  <div class="system" testid={`message-${message.id}`}>
    <text class="system-text">{message.content}</text>
  </div>
{:else}
  <div class="message" class:grouped testid={`message-${message.id}`}>
    <div class="avatar-column">
      {#if !grouped}
        <div class="avatar" style:background-color={message.authorColor ?? avatarColor(message.author.id)}>
          <text class="avatar-text">{initials(message.authorName)}</text>
        </div>
      {/if}
    </div>

    <div class="body">
      {#if message.reply}
        <div class="reply">
          <div class="reply-bar"></div>
          <text class="reply-author">{message.reply.authorName}</text>
          <text class="reply-text">{message.reply.deleted ? "Original message deleted" : message.reply.content}</text>
        </div>
      {/if}

      {#if !grouped}
        <div class="meta">
          <text class="author" style:color={message.authorColor ?? "var(--ink)"}>{message.authorName}</text>
          {#if message.author.bot}
            <div class="bot">BOT</div>
          {/if}
          <text class="time">{formatTime(message.timestamp)}</text>
          {#if message.pinned}
            <div class="pinned">PINNED</div>
          {/if}
        </div>
      {/if}

      <RichText text={message.content} />
      {#if message.edited}
        <text class="edited">(edited)</text>
      {/if}

      {#if canSend && (onReply || onReact || onEdit || onDelete)}
        <div class="actions">
          {#if onReply}
            <button class="reply-action" testid={`reply-${message.id}`} onclick={() => onReply?.(message)}>Reply</button>
          {/if}
          {#if onReact}
            <button class="reply-action" testid={`react-${message.id}`} onclick={() => onReact?.(message)}>React</button>
          {/if}
          {#if meId === message.author.id && onEdit}
            <button class="reply-action" testid={`edit-${message.id}`} onclick={() => onEdit?.(message)}>Edit</button>
          {/if}
          {#if meId === message.author.id && onDelete}
            {#if confirmingDelete}
              <button class="reply-action" testid={`delete-cancel-${message.id}`} onclick={() => (confirmingDelete = false)}>Cancel</button>
              <button class="reply-action danger" testid={`delete-confirm-${message.id}`} onclick={() => { confirmingDelete = false; onDelete?.(message); }}>Confirm delete</button>
            {:else}
              <button class="reply-action" testid={`delete-${message.id}`} onclick={() => (confirmingDelete = true)}>Delete</button>
            {/if}
          {/if}
        </div>
      {/if}

      {#each message.attachments as attachment (attachment.id)}
        {#if attachment.isImage}
          <div class="attachment-image" testid={`attachment-${attachment.id}`}>
            <img
              src={attachment.url}
              alt={attachment.description ?? attachment.filename}
              objectfit="contain"
              style="max-width: 320px; max-height: 240px; border-radius: 6px;"
            />
          </div>
        {:else}
          <div class="attachment" testid={`attachment-${attachment.id}`}>
            <div class="attachment-icon">FILE</div>
            <div class="attachment-meta">
              <text class="attachment-name">{attachment.filename}</text>
              <text class="attachment-size">{fileSize(attachment.size)}</text>
            </div>
          </div>
        {/if}
      {/each}

      {#each message.embeds as embed, embedIndex (`embed-${embedIndex}`)}
        <div class="embed">
          <div class="embed-bar" style:background-color={embed.color ?? "var(--brand)"}></div>
          <div class="embed-body">
            {#if embed.author}
              <text class="embed-author">{embed.author}</text>
            {/if}
            {#if embed.title}
              <text class="embed-title">{embed.title}</text>
            {/if}
            {#if embed.description}
              <text class="embed-description">{embed.description}</text>
            {/if}
            {#each embed.fields as field, fieldIndex (`field-${fieldIndex}`)}
              <div class="embed-field">
                <text class="embed-field-name">{field.name}</text>
                <text class="embed-field-value">{field.value}</text>
              </div>
            {/each}
            {#if embed.footer}
              <text class="embed-footer">{embed.footer}</text>
            {/if}
          </div>
        </div>
      {/each}

      {#if message.reactions.length > 0}
        <div class="reactions">
          {#each message.reactions as reaction, reactionIndex (`reaction-${reactionIndex}`)}
            <div class="reaction" class:mine={reaction.me}>
              <text class="reaction-emoji">{reaction.emoji}</text>
              <text class="reaction-count">{reaction.count}</text>
            </div>
          {/each}
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .message {
    display: flex;
    flex-direction: row;
    gap: 16px;
    padding: 6px 8px;
    border-radius: 4px;
  }
  .message:hover {
    background-color: var(--message-hover);
  }
  .message.grouped {
    padding-top: 2px;
    padding-bottom: 2px;
  }
  .avatar-column {
    width: 40px;
    flex-shrink: 0;
  }
  .avatar {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 40px;
    height: 40px;
    border-radius: 20px;
  }
  .avatar-text {
    color: #ffffff;
    font-size: 13px;
    font-weight: 700;
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 3px;
    flex-grow: 1;
    min-width: 0;
  }
  .meta {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 6px;
  }
  .author {
    font-size: 14px;
    font-weight: 600;
  }
  .bot {
    padding: 1px 4px;
    border-radius: 3px;
    background-color: var(--brand);
    color: #ffffff;
    font-size: 9px;
    font-weight: 700;
  }
  .time {
    color: var(--muted);
    font-size: 11px;
  }
  .actions {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
    gap: 6px;
    padding-top: 2px;
  }
  .danger {
    color: #f23f43;
  }
  .reply-action {
    padding-left: 4px;
    padding-right: 4px;
    color: var(--dim);
    font-size: 11px;
    cursor: pointer;
  }
  .reply-action:hover {
    color: var(--ink);
  }
  .pinned {
    color: var(--yellow);
    font-size: 9px;
    font-weight: 700;
  }
  .edited {
    color: var(--muted);
    font-size: 10px;
  }
  .reply {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 6px;
    padding-bottom: 2px;
    min-width: 0;
  }
  .reply-bar {
    width: 24px;
    height: 8px;
    border-top-width: 1px;
    border-left-width: 1px;
    border-top-style: solid;
    border-left-style: solid;
    border-top-color: var(--edge);
    border-left-color: var(--edge);
    border-top-left-radius: 6px;
    flex-shrink: 0;
  }
  .reply-author {
    color: var(--dim);
    font-size: 12px;
    font-weight: 600;
    flex-shrink: 0;
  }
  .reply-text {
    color: var(--muted);
    font-size: 12px;
    white-space: nowrap;
    text-overflow: ellipsis;
    overflow: hidden;
  }
  .attachment-image {
    display: flex;
    padding-top: 4px;
  }
  .attachment {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 8px;
    width: 320px;
    max-width: 100%;
    padding: 8px;
    border-width: 1px;
    border-style: solid;
    border-color: var(--edge);
    border-radius: 6px;
    background-color: var(--raised);
    margin-top: 2px;
  }
  .attachment-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    border-radius: 4px;
    background-color: var(--brand);
    color: #ffffff;
    font-size: 8px;
    font-weight: 700;
  }
  .attachment-meta {
    display: flex;
    flex-direction: column;
  }
  .attachment-name {
    color: var(--brand-soft);
    font-size: 13px;
    font-weight: 600;
  }
  .attachment-size {
    color: var(--muted);
    font-size: 10px;
  }
  .embed {
    display: flex;
    flex-direction: row;
    width: 460px;
    max-width: 100%;
    margin-top: 4px;
    border-radius: 4px;
    background-color: var(--sidebar);
    overflow: hidden;
  }
  .embed-bar {
    width: 4px;
    flex-shrink: 0;
  }
  .embed-body {
    display: flex;
    flex-direction: column;
    gap: 3px;
    padding: 10px 12px;
    flex-grow: 1;
    min-width: 0;
  }
  .embed-author {
    color: var(--ink);
    font-size: 11px;
    font-weight: 600;
  }
  .embed-title {
    color: var(--brand-soft);
    font-size: 14px;
    font-weight: 700;
  }
  .embed-description {
    color: var(--dim);
    font-size: 13px;
    line-height: 18px;
  }
  .embed-field {
    display: flex;
    flex-direction: column;
    gap: 1px;
    margin-top: 4px;
  }
  .embed-field-name {
    color: var(--ink);
    font-size: 12px;
    font-weight: 600;
  }
  .embed-field-value {
    color: var(--dim);
    font-size: 12px;
  }
  .embed-footer {
    color: var(--muted);
    font-size: 10px;
    margin-top: 2px;
  }
  .reactions {
    display: flex;
    flex-direction: row;
    flex-wrap: wrap;
    gap: 4px;
    margin-top: 2px;
  }
  .reaction {
    display: flex;
    flex-direction: row;
    align-items: center;
    gap: 4px;
    padding: 2px 6px;
    border-width: 1px;
    border-style: solid;
    border-color: var(--edge);
    border-radius: 6px;
    background-color: var(--raised);
  }
  .reaction.mine {
    border-color: var(--brand);
    background-color: #5865f233;
  }
  .reaction-emoji {
    font-size: 12px;
  }
  .reaction-count {
    color: var(--dim);
    font-size: 11px;
    font-weight: 600;
  }
  .system {
    display: flex;
    align-items: center;
    justify-content: center;
    padding: 12px 8px;
  }
  .system-text {
    color: var(--muted);
    font-size: 12px;
    text-align: center;
  }
</style>
