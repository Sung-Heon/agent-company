<script lang="ts">
  import { subjects } from './wikiLinks.ts';
  import type { ThreadsListing, Question } from './threads.ts';
  import Notice from '../shared/Notice.svelte';
  let { root, data, question }: { root: string; data: ThreadsListing; question: Question } = $props();
  const links = $derived(subjects(data, root, question));
</script>
{#each links as link}
  {#if question.about?.kind === 'issue'}
    <a href={link.href} target="_blank" rel="noreferrer">Issue · {link.title} ↗</a>
  {:else}
    <a data-sveltekit-reload data-reader href={link.href}>{question.about?.kind === 'thread' ? 'Conversation' : 'Wiki'} · {link.title} ↗</a>
  {/if}
{:else}
  {#if question.about}<Notice id="decision-subject-unavailable" tag="span" class="muted">Decision subject unavailable</Notice>{/if}
{/each}
<style>
  a { display: block; min-height: var(--tap); padding-block: var(--g3); font-size: var(--fs-read); line-height: 1.6; overflow-wrap: anywhere; }
</style>
