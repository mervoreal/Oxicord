<script lang="ts">
  import type { ChannelView } from "../lib/types.ts";

  let { channel }: { channel: ChannelView } = $props();
</script>

<div class="voice">
  <div class="voice-icon">VOL</div>
  <text class="voice-title">{channel.name}</text>
  <text class="voice-sub">Voice channel fixture. This prototype has no gateway, audio or voice transport wired in.</text>
  <div class="voice-button">Join voice (not wired)</div>
</div>

<style>
  .voice {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 10px;
    flex-grow: 1;
    padding: 32px;
    background-color: var(--chat);
  }
  .voice-icon {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 64px;
    height: 64px;
    border-radius: 32px;
    background-color: var(--selected);
    color: var(--ink);
    font-size: 16px;
    font-weight: 700;
  }
  .voice-title {
    color: var(--ink);
    font-size: 22px;
    font-weight: 800;
  }
  .voice-sub {
    max-width: 420px;
    color: var(--muted);
    font-size: 13px;
    text-align: center;
  }
  .voice-button {
    margin-top: 8px;
    padding: 8px 16px;
    border-radius: 6px;
    background-color: var(--brand);
    color: #ffffff;
    font-size: 12px;
    font-weight: 700;
  }
</style>
