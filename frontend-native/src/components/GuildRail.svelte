<script lang="ts">
  import type { GuildView } from "../lib/types.ts";

  let {
    guilds,
    selectedGuild,
    onSelect
  }: {
    guilds: GuildView[];
    selectedGuild: string | null;
    onSelect: (guildId: string | null) => void;
  } = $props();

  const ACCENTS = ["#5865f2", "#eb459e", "#23a55a", "#f0b232", "#f23f43"];

  function accent(index: number): string {
    return ACCENTS[index % ACCENTS.length];
  }
</script>

<div class="rail">
  <div class="home-wrap">
    {#if selectedGuild === null}
      <div class="pill active"></div>
    {/if}
    <button
      class="home"
      class:active={selectedGuild === null}
      testid="guild-home"
      aria-label="Direct messages"
      onclick={() => onSelect(null)}
    >
      <text class="home-mark">O</text>
    </button>
  </div>

  <div class="divider"></div>

  {#each guilds as guild, index (guild.id)}
    <div class="guild-wrap">
      {#if guild.unread || selectedGuild === guild.id}
        <div class="pill" class:active={selectedGuild === guild.id}></div>
      {/if}
      <button
        class="guild"
        class:active={selectedGuild === guild.id}
        style:background-color={accent(index)}
        testid={`guild-${guild.id}`}
        aria-label={guild.name}
        hitbox="self"
        onclick={() => onSelect(guild.id)}
      >
        <text class="guild-text">{guild.initials}</text>
        {#if guild.mentions > 0}
          <div class="badge">{guild.mentions}</div>
        {/if}
      </button>
    </div>
  {/each}

  <button class="add" testid="guild-add" aria-label="Add a server" onclick={() => {}}>
    <text class="add-mark">+</text>
  </button>
</div>

<style>
  .rail {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    width: 72px;
    height: 100%;
    padding-top: 12px;
    padding-bottom: 12px;
    background-color: var(--rail);
    flex-shrink: 0;
  }
  .home-wrap,
  .guild-wrap {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 48px;
    height: 48px;
  }
  .pill {
    position: absolute;
    left: -12px;
    width: 4px;
    height: 12px;
    border-radius: 2px;
    background-color: var(--ink);
  }
  .pill.active {
    height: 32px;
  }
  .home,
  .guild,
  .add {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 48px;
    height: 48px;
    padding: 0;
    border-width: 0;
    border-radius: 16px;
    color: var(--ink);
    cursor: pointer;
    user-select: none;
  }
  .home {
    background-color: var(--brand);
    border-radius: 16px;
  }
  .home:hover,
  .home.active {
    border-radius: 14px;
  }
  .home.active {
    background-color: var(--brand-hover);
  }
  .home-mark {
    font-size: 20px;
    font-weight: 700;
    color: var(--ink);
  }
  .guild {
    font-size: 16px;
    font-weight: 700;
  }
  .guild:hover,
  .guild.active {
    border-radius: 14px;
  }
  .guild-text {
    color: #ffffff;
    font-size: 15px;
    font-weight: 700;
  }
  .badge {
    position: absolute;
    right: -4px;
    bottom: -4px;
    display: flex;
    align-items: center;
    justify-content: center;
    min-width: 18px;
    height: 18px;
    padding-left: 4px;
    padding-right: 4px;
    border-radius: 9px;
    border-width: 3px;
    border-style: solid;
    border-color: var(--rail);
    background-color: var(--danger);
    color: #ffffff;
    font-size: 11px;
    font-weight: 700;
  }
  .divider {
    width: 32px;
    height: 1px;
    margin-top: 2px;
    margin-bottom: 2px;
    background-color: var(--edge);
  }
  .add {
    border-width: 1px;
    border-style: dashed;
    border-color: var(--muted);
    border-radius: 16px;
    background-color: transparent;
  }
  .add:hover {
    border-color: var(--green);
    background-color: #23a55a22;
    border-radius: 14px;
  }
  .add-mark {
    color: var(--green);
    font-size: 22px;
    font-weight: 500;
  }
</style>
