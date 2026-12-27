import { unsent } from './publicationReading.ts';
import type { ThreadsListing, ThreadsState } from './threads.ts';

export type Intent = { kind: 'scope'; key: string; thread?: string } | { kind: 'whole' } | null;

export function labelOf(source: Pick<ThreadsListing, 'labels' | 'boards'>, id: string) {
  const thread = source.labels?.threads.find(t => t.id === id);
  if (thread) return { title: thread.title || id, board: thread.board ?? 'other' };
  const task = source.labels?.tasks.find(t => t.open && t.id === id), key = `mission:${task?.mission}`;
  return task && { title: task.title, board: source.boards.list.some(b => b.key === key) ? key : 'other' };
}
export const boardKeyOf = (source: ThreadsListing | ThreadsState, id: string) => source.boards.list.find(b => b.threads.includes(id))?.key ?? ('labels' in source ? labelOf(source, id)?.board : undefined) ?? '';
const isBoard = (part: string) => part === 'other' || part.includes(':');
export const scopeOfPath = (parts: string[]) => parts.find(isBoard) ?? '';
export const threadOfPath = (parts: string[]) => { const at = parts.findIndex(isBoard); return at >= 0 ? parts[at + 1] || undefined : undefined; };

export type Held = Record<string, string>;
const stateOf = (t: ThreadsState['threads'][number]) => `${t.coverage.digest}:${t.latest_sequence}`;
export function heldBy(before: Held, answer: ThreadsState, screen: boolean, selected: string): Held {
  const of = (rows: ThreadsState['threads']) => Object.fromEntries(rows.map(t => [t.id, stateOf(t)]));
  if (!screen) return of(answer.threads);
  return { ...before, ...answer.screen_pending ? { [selected]: '' } : of(answer.threads.filter(t => t.id === selected)) };
}
const lacks = (held: Held, data: ThreadsState) => {
  const cut = new Set([...data.comments.filter(c => c.preview), ...data.wiki.publications.filter(unsent), ...data.wiki.proposals.filter(p => !p.reviews)].map(row => row.thread));
  return (t: ThreadsState['threads'][number]) => held[t.id] !== stateOf(t) || cut.has(t.id);
};
export function nextThread(data: ThreadsState | null, held: Held, selected: string, wants: Iterable<string>, search: URLSearchParams): string {
  const id = search.get('id') ?? '', wiki = search.get('wiki');
  const reading = wiki ? data?.wiki.publications.find(p => p.id === wiki)?.thread : search.get('read') === 'thread' ? id : search.get('read') === 'decision' ? data?.questions.find(q => q.id === id)?.thread : undefined;
  const shown = reading || selected;
  if (!data) return shown;
  const wanted = new Set(wants), lacking = data.threads.filter(lacks(held, data)).filter(t => t.id === shown || wanted.has(t.id));
  return lacking.some(t => t.id === shown) ? shown : lacking[0]?.id ?? shown;
}
export const lacking = (held: Held, data: ThreadsState) => new Set(data.threads.filter(lacks(held, data)).map(t => t.id));
export const covers = (data: ThreadsState, thread?: string) => thread ? !data.lacking?.has(thread) && (!data.scope || data.threads.some(t => t.id === thread)) : !data.scope && !data.lacking?.size;

export const calls = (t: ThreadsState['threads'][number]) => t.status.needs_me || t.status.also_needs_me;
export function asksOf() {
  const asks = new Map<string, boolean>(), open = (id: string) => asks.get(id) !== false;
  const proposals = (data: ThreadsListing) => data.goal_proposals ?? data.owed_replies ?? [];
  return {
    settled: (id: string) => { asks.set(id, false); },
    drawn<T extends ThreadsListing | ThreadsState>(data: T, current: boolean): T {
      if (current) {
        for (const id of asks.keys()) asks.set(id, false);
        for (const id of [...(data.decisions ?? []).map(d => d.question), ...proposals(data).map(p => p.comment), ...data.threads.filter(calls).map(t => t.id)]) asks.set(id, true);
        return data;
      }
      const shut = data.decisions?.some(d => !open(d.question)) || proposals(data).some(p => p.goal_proposal && !open(p.comment)) || data.threads.some(t => calls(t) && !open(t.id));
      if (!shut) return data;
      const kept = <R extends { comment: string; goal_proposal?: unknown }>(rows?: R[]) => rows?.filter(row => !row.goal_proposal || open(row.comment));
      return { ...data, decisions: data.decisions?.filter(d => open(d.question)), goal_proposals: kept((data as ThreadsListing).goal_proposals), owed_replies: kept((data as ThreadsListing).owed_replies),
        threads: data.threads.map(t => calls(t) && !open(t.id) ? { ...t, status: { ...t.status, needs_me: false, also_needs_me: false } } : t) };
    },
  };
}
