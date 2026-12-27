import { keepsTag, readsAgain, received, receiptTimeoutMs, takesDrafts } from './compose.generated.ts';
import { forgetHeld, spend } from './drafts.svelte.ts';
import { outgoingComments, type Departing, type Outbox, type SavedSubmission, type Sent, type Submission } from './outbox.ts';
import type { Draft, ThreadsListing, ThreadsState } from './threads.ts';

export interface Here {
  readonly endpoint: string; readonly written: string;
  readonly token: string; readonly epoch: number; readonly up: boolean;
  readonly shown: ThreadsListing | null; readonly board: ThreadsState | null; readonly first: boolean; readonly thread: string;
}
export type Outcome =
  | { kind: 'writing' } | { kind: 'gathering' } | { kind: 'leaving'; alone: boolean }
  | { kind: 'accepted'; command: Record<string, unknown>; thread?: string; current: boolean; observed: boolean }
  | { kind: 'problem'; detail: string; unconfirmed?: boolean }
  | { kind: 'settled'; saved: boolean };
export type Mark = { drafts: number; commits: number };

export const isSetting = (command?: Record<string, unknown>) => ['wip', 'seat_loop'].includes(String(command?.operation));
const slot = (actor: string) => `ac.pending.actor.${actor}`;

/** Draft requests and receipt storage are scoped to the identity that started them. */
export class Sender implements Outbox {
  pending = $state<SavedSubmission | null>(null);
  drafts = $state<Draft[]>([]);
  failures = $state<Record<string, string>>({});
  busy = $state(false);
  sending = $state(false);
  proven = $state(true);
  active = $state('');
  reason = '';
  readonly writes = new Map<string, Promise<boolean>>();
  private departing = $state<Departing[]>([]);
  private saved = $state<Submission[]>([]);
  private holds = new Set<() => Promise<boolean>>();
  private settling = new Set<Promise<boolean>>();
  private draftEpoch = 0;
  private commitEpoch = 0;
  private refused = false;

  constructor(private here: Here, private act: (outcome: Outcome) => Promise<void>, private refresh: () => Promise<void>) {}

  get written() { return this.here.written; }
  get actor() { return this.here.shown!.actor; }
  get connection() { return this.here.epoch; }
  get outgoing() { return this.here.board ? outgoingComments(this.here.board, this.saved, this.departing, this.pending, this.active) : []; }
  get items() { const { outgoing } = this; return this.drafts.filter(item => !outgoing.some(row => row.id === item.id)); }
  get unsettled() { return this.pending && !this.pending.committed ? this.pending : null; }
  get locked() { return this.unsettled?.input.key ?? null; }
  get blocked() { return this.busy || !!this.unsettled || !this.here.up; }
  get online() { return !this.blocked; }
  get writing() { return this.busy || this.sending || !!this.settling.size || !!this.holds.size; }
  posted = (id: string) => !!this.here.board?.comments.some(c => c.id === id);
  held = (key: string) => this.unconfirmed()?.draft?.key === key;
  hold = (save: () => Promise<boolean>) => { this.holds.add(save); return () => { this.holds.delete(save); }; };

  write = (command: Draft['command'], id: string = crypto.randomUUID(), posting?: boolean) => this.settle(async () => {
    void this.act({ kind: 'writing' });
    if (posting) this.departing = [{ key: id, command, saving: true }];
    const kept = await this.draft(id, 0, command);
    if (kept) { this.drafts = [...this.drafts.filter(w => w.id !== id), kept]; forgetHeld(id); }
    return !!kept;
  });
  revise = (id: string, body: string) => this.settle(async () => {
    const item = this.drafts.find(w => w.id === id);
    if (!item || this.locked === id) return false;
    const kept = item.command.body === body ? item : await this.draft(id, item.revision, { ...$state.snapshot(item.command), body });
    if (kept) delete this.failures[id];
    if (kept) this.drafts = this.drafts.map(w => w.id === id ? kept : w);
    return !!kept;
  });
  remove = (id: string) => this.settle(async () => {
    const item = this.drafts.find(w => w.id === id);
    if (!item || this.locked === id || !await this.draft(id, item.revision)) return false;
    delete this.failures[id];
    this.drafts = this.drafts.filter(w => w.id !== id); return true;
  });

  sendAll = async (prepare?: () => Promise<boolean>) => {
    if (this.sending || this.blocked) return;
    const epoch = this.here.epoch; this.sending = true;
    // The draft exists briefly between PUT and POST. A poll spanning that interval cannot tell it from an older draft.
    void this.act({ kind: 'gathering' });
    try {
      if (prepare && !await prepare()) return;
      for (const save of this.holds) if (epoch !== this.here.epoch || !await save()) return;
      await Promise.all(this.settling);
      if (epoch !== this.here.epoch) return;
      const alone = this.drafts.length === 1;
      this.departing = $state.snapshot(this.drafts).map(({ id, command }) => ({ key: id, command }));
      for (const { key, command } of this.departing) {
        if (epoch !== this.here.epoch) break;
        this.refused = false;
        delete this.failures[key];
        if (!await this.send(command, key, undefined, alone) && !this.refused) break;
        this.departing = this.departing.filter(item => item.key !== key);
      }
    } finally {
      this.departing = []; this.sending = false; if (this.here.first) void this.refresh();
      void this.act({ kind: 'settled', saved: !this.drafts.length && !this.unsettled });
    }
  };
  async sendOne(command: Record<string, unknown>) {
    this.sending = true;
    try { return await this.send(command); } finally { this.sending = false; void this.refresh(); }
  }
  send = async (command: Record<string, unknown>, key: string = crypto.randomUUID(), draft?: Sent, alone = false) => {
    const { shown, board } = this.here;
    if (this.blocked || !shown || this.unconfirmed()) return false;
    const submission = { input: { key, command }, draft, actor: shown.actor, previousComment: board && command.operation === 'comment' ? board.comments.filter(c => c.thread === command.thread && c.actor === 'commander').at(-1)?.id ?? null : null };
    try { localStorage.setItem(slot(submission.actor), JSON.stringify(submission)); }
    catch { this.fail(key, 'Not sent. This browser could not save the request for retry.'); return false; }
    this.pending = submission;
    return await this.retry(alone);
  };
  async retry(alone = false) {
    if (this.elsewhere()) { void this.refresh(); return false; }
    if (!this.pending || this.pending.committed || this.busy || this.pending.actor !== this.here.shown?.actor) return false;
    this.busy = true;
    const epoch = this.here.epoch, submission = this.pending, { key, command } = submission.input; this.active = `${submission.actor}:${key}`;
    const current = () => epoch === this.here.epoch && this.here.shown?.actor === submission.actor && this.pending?.actor === submission.actor && this.pending.input.key === key;
    try {
      void this.act({ kind: 'leaving', alone });
      const response = await fetch(`${this.here.endpoint}/commands`, { method: 'POST', headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${this.here.token}` }, body: JSON.stringify(submission.input), signal: AbortSignal.timeout(receiptTimeoutMs) });
      if (response.status >= 500 || response.status === 401) throw new Error(`Workspace unavailable (${response.status}).`);
      const result = await response.json().catch(cause => { if (response.ok) throw cause; return {}; });
      if (!response.ok) {
        this.forget(submission);
        if (current()) {
          this.refused = true;
          this.pending = null; this.wrote();
          this.departing = this.departing.filter(item => item.key !== key);
          this.fail(key, result.error ?? 'The operation was rejected. Read the current conversation before trying again.');
          await this.refresh();
        }
        return false;
      }
      const { first } = this.here, setting = isSetting(command);
      if (first && (result.key !== key || result.actor !== submission.actor || !(result.result?.thread || setting))) throw new Error('Could not confirm the request receipt.');
      const ours = current();
      if (ours) { this.drafts = this.drafts.filter(w => w.id !== key); ++this.draftEpoch; }
      submission.committed = true; this.wrote(); forgetHeld(key); if (submission.draft) spend(submission.draft, submission.actor);
      const observed = received(first, ours, command.operation === 'discuss' || (command.operation === 'answer' && !this.here.thread) || setting);
      if (observed) { this.forget(submission); this.pending = null; }
      else {
        if (this.load(submission.actor)?.input.key === key) localStorage.setItem(slot(submission.actor), JSON.stringify(submission));
        if (ours) {
          if (command.operation === 'comment' && !this.posted(key)) this.saved.push(submission.input);
          this.pending = { ...submission };
        }
      }
      await this.act({ kind: 'accepted', command, thread: result.result?.thread, current: ours, observed });
      if (ours && !observed) await this.refresh();
      return true;
    } catch (cause) {
      this.wrote(); if (current()) await this.act({ kind: 'problem', detail: cause instanceof Error ? cause.message : String(cause), unconfirmed: true });
      return false;
    } finally { this.busy = false; this.active = ''; if (!this.sending) void this.act({ kind: 'settled', saved: !!submission.committed }); }
  }

  mark(): Mark { return { drafts: this.draftEpoch, commits: this.commitEpoch }; }
  latest(mark: Mark, stale: boolean) { return !stale && mark.commits === this.commitEpoch; }
  become(actor: string, changed: boolean) {
    if (changed) { this.drafts = []; this.reason = ''; }
    this.departing = []; this.saved = []; this.failures = {}; this.pending = this.load(actor);
  }
  recall(actor: string) { this.pending ??= this.load(actor); }
  clear() { this.pending = null; this.drafts = []; this.failures = {}; }
  take(board: ThreadsState, mark: Mark, { stale, unchanged }: { stale: boolean; unchanged: boolean }) {
    const current = mark.drafts === this.draftEpoch, draftsCurrent = current && !stale;
    this.saved = this.saved.filter(item => !board.comments.some(c => c.id === item.key));
    if (takesDrafts(draftsCurrent, unchanged)) this.drafts = board.drafts ?? [];
    if (this.pending?.committed && this.pending.actor === board.actor && mark.commits === this.commitEpoch &&
        (this.pending.input.command.operation !== 'comment' || board.comments.some(c => c.id === this.pending!.input.key))) {
      this.forget(this.pending); this.pending = null;
    }
    this.proven ||= this.latest(mark, stale);
    return { again: readsAgain(current), tagged: keepsTag(draftsCurrent) };
  }
  elsewhere() { const saved = this.unsettled; return saved && !this.busy && !this.posted(saved.input.key) && this.load(saved.actor)?.input.key !== saved.input.key ? saved : null; }
  settleElsewhere(gone: SavedSubmission) {
    this.pending = this.posted(gone.input.key) ? { ...gone, committed: true } : null;
    if (this.pending && gone.draft) spend(gone.draft, gone.actor);
  }
  load(actor: string): SavedSubmission | null {
    try { return JSON.parse(localStorage.getItem(slot(actor)) ?? 'null'); }
    catch { void this.act({ kind: 'problem', detail: 'A saved submission could not be decoded. Its original record is retained.' }); return null; }
  }
  unconfirmed() { const other = !this.unsettled ? this.load(this.actor) : null; if (other && !other.committed) this.pending = other; return this.unsettled; }

  private forget(item: SavedSubmission) { if (this.load(item.actor)?.input.key === item.input.key) localStorage.removeItem(slot(item.actor)); }
  private wrote() { ++this.commitEpoch; this.proven = false; }
  private settle(change: () => Promise<boolean>) { this.reason = ''; const work = change(); this.settling.add(work); void work.finally(() => this.settling.delete(work)); return work; }
  private fail(key: string, detail: string) { if (this.drafts.some(w => w.id === key && w.command.thread === this.here.thread)) this.failures[key] = detail; else void this.act({ kind: 'problem', detail }); }
  // Keeps a draft with the workspace, or removes it when no command is given; a refusal leaves its reason for the input that asked and the current drafts are read again.
  private async draft(id: string, revision: number, command?: Draft['command']): Promise<Draft | null> {
    const epoch = this.here.epoch;
    try {
      const response = await fetch(`${this.here.endpoint}/drafts/${id}${command ? '' : `?revision=${revision}`}`, { method: command ? 'PUT' : 'DELETE', headers: { 'Content-Type': 'application/json', Authorization: `Bearer ${this.here.token}` }, body: command && JSON.stringify({ revision, command }), signal: AbortSignal.timeout(15000) });
      const result = await response.json();
      if (epoch !== this.here.epoch) return null;
      ++this.draftEpoch;
      if (response.ok) return result;
      this.reason = result.error ?? 'The workspace refused it.'; void this.refresh();
    } catch (cause) { if (epoch === this.here.epoch) this.reason = `The workspace could not be reached: ${cause instanceof Error ? cause.message : String(cause)}`; }
    return null;
  }
}
