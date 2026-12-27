import { isSettled, type BoardListing, type BoardState } from '../board/board.ts';
import { calls } from '../threads/boardScope.ts';
import type { Seat } from '../worker/readiness.ts';
import type { PushStatus } from './push.ts';

export const workspaceAccessKey = 'ac.workspace.access';
export interface Workspace extends BoardState {
  schema: 'ac.workspace.v3'; seat?: Seat;
  push_decisions?: number | null; push_delivery?: PushStatus['delivery'] | null;
}
export interface Listing extends BoardListing { seat?: Seat; push_decisions?: Workspace['push_decisions']; push_delivery?: Workspace['push_delivery'] }
/** The first read of a phone: the decisions waiting for the viewer, the boards and only the rows
they name. It is never a Workspace: goals, conversations and messages beyond those rows are not
in it, so nothing may conclude from it that they are absent. `written` counts the viewer's drafts. */
export interface First extends Listing { view: 'first'; written: number }
export const isFirst = (data: First | Workspace): data is First => 'view' in data;

const over = <T extends { id: string }>(rows: T[], before: T[] = []) => { const ids = new Set(rows.map(row => row.id)); return [...rows, ...before.filter(row => !ids.has(row.id))]; };
export function carry(first: First | null, data: Workspace, selected: string): First {
  const own = new Set([selected, ...data.boards.list.find(b => b.key === data.scope)?.threads ?? []]), said = new Set(data.comments.map(c => c.thread));
  const drawn = new Set(first?.goals.filter(g => g.pulse).map(g => g.mission));
  return {
    ...first, view: 'first', written: first?.written ?? 0, actor: data.actor, decisions: data.decisions, boards: data.boards, labels: data.labels, repositories: data.repositories, home: data.home ?? first?.home, recent: data.recent ?? first?.recent, seat: data.seat ?? first?.seat,
    goal_proposals: [...first?.goal_proposals?.filter(row => !own.has(row.thread)) ?? [], ...data.owed_replies?.filter(row => row.goal_proposal && own.has(row.thread)) ?? []],
    questions: over(data.questions, first?.questions), threads: over(data.threads, first?.threads.filter(t => !calls(t))),
    goals: data.goals.map(({ work, ...g }) => (g.closed && !work.length ? drawn.has(g.mission) : !isSettled({ ...g, work })) ? g : { ...g, pulse: undefined }),
    sessions: over<Listing['sessions'][number]>(data.sessions, first?.sessions), frames: over<Listing['frames'][number]>(data.frames, first?.frames),
    comments: [...data.comments, ...first?.comments.filter(c => !said.has(c.thread)) ?? []],
    journal: { tasks: over<Listing['journal']['tasks'][number]>(data.journal.tasks, first?.journal.tasks), missions: over(data.journal.missions, first?.journal.missions) },
    wiki: { publications: over<Listing['wiki']['publications'][number]>(data.wiki.publications, first?.wiki.publications) },
  };
}
export async function stillBuilding(response: Response): Promise<number | null> {
  if (response.status !== 503 || (await response.clone().json().catch(() => null))?.building !== true) return null;
  return 1000 * Math.min(5, Math.max(1, Number(response.headers.get('Retry-After')) || 1));
}

type Change = { i?: number } & ({ v: unknown } | { o: Record<string, Change>; d?: string[] } | { a: ([number, number] | Change)[] });
export function applyChange(old: unknown, change: Change): unknown {
  if ('v' in change) return change.v;
  if ('a' in change) return change.a.flatMap(row => Array.isArray(row) ? (old as unknown[]).slice(row[0], row[0] + row[1]) : [applyChange((old as unknown[])[row.i ?? -1], row)]);
  const out = { ...old as Record<string, unknown> };
  for (const key of change.d ?? []) delete out[key];
  for (const [key, value] of Object.entries(change.o)) out[key] = applyChange(out[key], value);
  return out;
}
