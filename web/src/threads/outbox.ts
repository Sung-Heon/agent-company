import { echo, keyAction } from '../compose.generated.ts';
import type { ImageRef } from '../shared/basics.ts';
import { targetKey, type Draft, type ThreadsState } from './threads.ts';

export const attachments = (images: ImageRef[]) => images.length ? {
  images: images.map(i => i.id),
  image_releases: images.map(i => i.client_release ?? null),
} : {};
export interface Submission { key: string; command: Record<string, unknown> }
/** The conversation or board a draft was written in. */
export const contextOf = (command: Draft['command']) => command.thread ? `thread.${command.thread}` : `board.${targetKey(command.target!)}`;
export interface Departing extends Submission { saving?: boolean }
export interface Outgoing { id: string; command: Draft['command']; label: string }
/** Project only outstanding conversation comments. The request key becomes the recorded comment ID. */
export function outgoingComments(data: ThreadsState, saved: Submission[], departing: Departing[], pending: SavedSubmission | null, activeSubmission: string): Outgoing[] {
  const rows = new Map<string, Departing>();
  for (const item of saved) rows.set(item.key, item);
  for (const item of departing) rows.set(item.key, item);
  const local = pending?.actor === data.actor ? pending : null;
  if (local) rows.set(local.input.key, local.input);
  const result: Outgoing[] = [];
  for (const { key, command, saving } of rows.values()) {
    if (command.operation !== 'comment' || command.report || typeof command.body !== 'string') continue;
    const requested = local?.input.key === key;
    const committed = saved.some(item => item.key === key) || (requested && !!local?.committed);
    const label = echo(data.comments.some(c => c.id === key), committed, requested, activeSubmission === `${data.actor}:${key}`, !!saving);
    if (label) result.push({ id: key, command: command as Draft['command'], label });
  }
  return result;
}
/** What a key press in a text input asks for. */
export const pressed = (e: KeyboardEvent) => keyAction(e.key === 'Enter', e.metaKey || e.ctrlKey, e.shiftKey, e.isComposing || e.keyCode === 229);
/** `hold` names an open edit that must be saved before anything is sent; each change answers whether the workspace kept it, and `reason` says why the last one was not. */
export interface Outbox { written: string; actor: string; connection: number; writes: Map<string, Promise<boolean>>; posted(id: string): boolean; items: Draft[]; outgoing: Outgoing[]; failures: Record<string, string>; locked: string | null; held(key: string): boolean; sending: boolean; online: boolean; reason: string; write(command: Draft['command'], id?: string, posting?: boolean): Promise<boolean>; revise(id: string, body: string): Promise<boolean>; remove(id: string): Promise<boolean>; hold(save: () => Promise<boolean>): () => void; sendAll(prepare?: () => Promise<boolean>): Promise<void> }
export interface SavedSubmission { input: Submission; actor: string; committed?: boolean; previousComment?: string | null; draft?: Sent }
/** Draft requests and receipt storage are scoped to the identity that started them. */
export function draftStore(endpoint: string, token: () => string, connection: () => number, changed: () => void,
  warn: (message: string) => void, fail: (message: string, reread: boolean) => void) {
  function forget(item: SavedSubmission) {
    if (loadPending(item.actor)?.input.key === item.input.key) localStorage.removeItem(`ac.pending.actor.${item.actor}`);
  }
  function loadPending(actor: string): SavedSubmission | null {
    try { return JSON.parse(localStorage.getItem(`ac.pending.actor.${actor}`) ?? 'null'); }
    catch { warn('A saved submission could not be decoded. Its original record is retained.'); return null; }
  }
  // Keeps a draft with the workspace, or removes it when no command is given; a refusal leaves its reason for the input that asked and the current drafts are read again.
  async function draft(id: string, revision: number, command?: Draft['command']): Promise<Draft | null> {
    const epoch = connection();
    try {
      const response = await fetch(`${endpoint}/drafts/${id}${command ? '' : `?revision=${revision}`}`, { method: command ? 'PUT' : 'DELETE', headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${token()}` }, body: command && JSON.stringify({ revision, command }), signal: AbortSignal.timeout(15000) });
      const result = await response.json();
      if (epoch !== connection()) return null;
      changed();
      if (response.ok) return result;
      fail(result.error ?? 'The workspace refused it.', true);
    } catch (cause) { if (epoch === connection()) fail(`The workspace could not be reached: ${cause instanceof Error ? cause.message : String(cause)}`, false); }
    return null;
  }
  return { loadPending, forget, draft };
}
export type Sent = { key: string; body: string; images: ImageRef[] };
export type Submit = (command: Record<string, unknown>, key?: string, draft?: Sent) => Promise<boolean>;
