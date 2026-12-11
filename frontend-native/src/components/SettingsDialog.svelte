<script lang="ts">
  import type { SettingsView } from "../lib/types.ts";

  let {
    initial,
    onCancel,
    onSave
  }: {
    initial: SettingsView;
    onCancel: () => void;
    onSave: (settings: SettingsView) => void;
  } = $props();
</script>

<div class="overlay">
  <div class="dialog" testid="settings-dialog">
    <div class="title">Settings</div>
    <div
      class="row"
      hitbox="self"
      testid="settings-show-members"
      onclick={() => onSave({ ...initial, showMembers: !initial.showMembers })}
    >
      <text>Show member list</text>
      <text class="value" testid="settings-show-members-value">{initial.showMembers ? "On" : "Off"}</text>
    </div>
    <div
      class="row"
      hitbox="self"
      testid="settings-desktop-notifications"
      onclick={() => onSave({ ...initial, desktopNotifications: !initial.desktopNotifications })}
    >
      <text>Desktop notifications</text>
      <text class="value">{initial.desktopNotifications ? "On" : "Off"}</text>
    </div>
    <div class="actions">
      <div class="secondary" hitbox="self" testid="settings-cancel" onclick={onCancel}>Cancel</div>
    </div>
  </div>
</div>

<style>
  .overlay { position: absolute; left: 0; top: 0; right: 0; bottom: 0; display: flex; align-items: center; justify-content: center; background-color: #000000aa; }
  .dialog { display: flex; flex-direction: column; width: 360px; padding: 16px; gap: 8px; border-radius: 10px; border-width: 1px; border-style: solid; border-color: #2b2d31; background-color: #17181b; color: #dcdcdf; }
  .title { font-size: 18px; font-weight: 700; padding-bottom: 4px; }
  .row { display: flex; flex-direction: row; align-items: center; justify-content: space-between; height: 36px; padding-left: 8px; padding-right: 8px; border-radius: 6px; background-color: #1e1f22; color: #dcdcdf; cursor: pointer; }
  .row:hover { background-color: #242426; }
  .value { color: #96979e; font-size: 12px; }
  .actions { display: flex; flex-direction: row; justify-content: flex-end; padding-top: 8px; }
  .secondary { height: 32px; padding-left: 14px; padding-right: 14px; border-radius: 6px; background-color: #242426; color: #dcdcdf; font-size: 13px; cursor: pointer; }
</style>
