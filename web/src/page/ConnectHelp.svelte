<script lang="ts">
  import { onMount } from 'svelte';
  import Notice from '../shared/Notice.svelte';
  const command = 'ac workspace key ~/.local/share/agent-company';
  let host = $state('');
  let copied = $state(false);
  let copiedRevision = $state(0);
  let copyError = $state('');
  onMount(() => { host = location.hostname; });
  const remote = $derived(!!host && !['localhost', '127.0.0.1', '::1', '[::1]'].includes(host));
  async function copy() {
    try {
      await navigator.clipboard.writeText(command);
      copied = true;
      copiedRevision++;
      copyError = '';
    } catch {
      copied = false;
      copyError = 'Copy failed. Select the command to copy it.';
    }
  }
</script>
<div class="connect-help">
  {#if remote}
    <p class="connect-help-note">Run on <strong>{host}</strong> (the workspace server), not on a client machine:</p>
  {:else}
    <p class="connect-help-note">Run in a terminal on this machine to print the access key:</p>
  {/if}
  <div class="connect-help-cmd">
    <code>{command}</code>
    <button type="button" onclick={copy}>{copied ? 'Copied' : 'Copy'}</button>
    {#if copied}<Notice id="connect-command-copied" tag="span" class="connect-help-status" revision={copiedRevision} onclear={() => copied = false}>Copied</Notice>{/if}
  </div>
  {#if copyError}<Notice id="connect-command-copy-failed" class="connect-help-error">{copyError}</Notice>{/if}
</div>
<style>
  .connect-help { max-width: var(--width-login); margin-top: var(--g7); font-size: var(--fs-ui); color: var(--dim); }
  .connect-help-note { margin: 0 0 var(--g2); line-height: 1.45; overflow-wrap: anywhere; }
  .connect-help-note strong { color: var(--fg); font-weight: 600; }
  .connect-help-cmd { position: relative; display: flex; align-items: center; gap: var(--g2); padding: var(--g2) var(--g3); border: 1px solid var(--line); border-radius: var(--r); background: var(--row); }
  .connect-help-cmd code { flex: 1; min-width: 0; font-family: var(--mono); color: var(--fg); overflow-wrap: anywhere; user-select: text; }
  .connect-help-cmd button { flex-shrink: 0; min-height: var(--ctl-l); padding: 0 var(--g3); border-radius: var(--r-s); background: var(--surface); color: var(--fg); font-size: var(--fs-ui); }
  :global(.connect-help-status) { position: absolute; inset: 0; overflow: hidden; clip-path: inset(50%); white-space: nowrap; pointer-events: none; }
  :global(.connect-help-error) { margin: var(--g2) 0 0; font-size: var(--fs-ui); color: var(--need); overflow-wrap: anywhere; }
  @media (max-width: 650px), (pointer: coarse) {
    .connect-help-cmd button { min-height: var(--tap); }
  }
</style>
