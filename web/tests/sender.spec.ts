import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import { test, expect } from '@playwright/test';
import { echo, receiptTimeoutMs } from '../src/threads/compose.generated.ts';
import { Sender, type Here, type Outcome } from '../src/threads/sender.svelte.ts';
import { Fixture } from './workspace-fixture.ts';

const f = new Fixture(), real = { fetch: globalThis.fetch, timeout: AbortSignal.timeout };
let thread = '';
const slot = (actor: string) => JSON.parse(localStorage.getItem(`ac.pending.actor.${actor}`) ?? 'null');
const say = (body: string) => ({ operation: 'comment' as const, thread, body });

function gate() {
  let open!: () => void;
  const wait = new Promise<void>(done => open = done);
  return { wait, open };
}

/** The class with a page that only reads the board, against the real server. `reply` sees each request once the server has answered it. */
function page() {
  const trace: string[] = [], outcomes: Outcome[] = [];
  const here = { endpoint: `${f.origin}/agent-company/api`, written: '', token: f.token, epoch: 0, up: true, shown: null, board: null, first: false, thread: '' } as { -readonly [K in keyof Here]: Here[K] };
  const at: { reply(name: string): Promise<void>; leaving(name: string): void; act(outcome: Outcome): Promise<void> } = { reply: async () => {}, leaving: () => {}, act: async () => {} };
  globalThis.fetch = async (input, init) => {
    const name = `${init?.method ?? 'GET'} ${String(input).slice(here.endpoint.length + 1).replace(/\/.*/, '')}`;
    trace.push(name); at.leaving(name);
    const response = await real.fetch(input, init);
    await response.clone().arrayBuffer(); await at.reply(name);
    return response;
  };
  const read = async () => {
    const mark = sender.mark(), response = await fetch(`${here.endpoint}/state`, { headers: { Authorization: `Bearer ${here.token}` } });
    return { mark, board: await response.json(), stale: response.headers.get('AC-Stale') === '1' };
  };
  const draw = ({ mark, board, stale }: Awaited<ReturnType<typeof read>>) => {
    if (here.shown?.actor !== board.actor) { ++here.epoch; here.shown = here.board = board; sender.become(board.actor, true); }
    here.shown = here.board = board;
    return sender.take(board, mark, { stale, unchanged: false });
  };
  const refresh = async () => { draw(await read()); trace.push('drawn'); };
  const sender = new Sender(here, async outcome => { outcomes.push(outcome); await at.act(outcome); }, refresh);
  const become = async (actor: string) => { here.token = actor === 'commander' ? f.token : readFileSync(join(f.store, `credentials/${actor}.key`), 'utf8').trim(); await refresh(); };
  return { sender, here, at, trace, outcomes, read, draw, refresh, become, posts: () => trace.filter(name => name === 'POST commands').length };
}
async function recorded(body: string) {
  const watched = globalThis.fetch; globalThis.fetch = real.fetch;
  try { return (await f.state()).comments.filter(c => c.body === body).length; } finally { globalThis.fetch = watched; }
}

test.beforeAll(async () => {
  Object.assign(globalThis, { $state: Object.assign(<T>(value: T) => value, { snapshot: structuredClone }) });
  const kept = new Map<string, string>();
  const storage = { getItem: (key: string) => kept.get(key) ?? null, setItem: (key: string, value: string) => { kept.set(key, value); Object.assign(storage, { [key]: value }); }, removeItem: (key: string) => { kept.delete(key); Reflect.deleteProperty(storage, key); } };
  Object.defineProperty(globalThis, 'localStorage', { configurable: true, value: storage });
  await f.start();
});
test.beforeEach(async () => {
  await f.apply('commander', { operation: 'discuss', target: { kind: 'main' }, body: `Plan ${++f.serial}`, session: 'fixture-codex' });
  thread = (await f.state()).threads.at(-1)!.id;
});
test.afterEach(() => { globalThis.fetch = real.fetch; AbortSignal.timeout = real.timeout; for (const key of Object.keys(localStorage)) if (key.startsWith('ac.')) localStorage.removeItem(key); });
test.afterAll(() => f.close());

test('a request is saved before it leaves and a lost receipt is settled by the same request, recorded once', async () => {
  const { sender, at, outcomes, refresh, posts } = page(), body = 'Receipt lost', left: unknown[] = [];
  await refresh();
  at.leaving = name => { if (name === 'POST commands') left.push(slot('commander')?.input); };
  at.reply = async name => { if (name === 'POST commands' && posts() === 1) throw new TypeError('The connection was lost.'); };
  expect(await sender.send(say(body))).toBe(false);
  expect(await recorded(body)).toBe(1);
  expect(outcomes).toContainEqual({ kind: 'problem', detail: 'The connection was lost.', unconfirmed: true });
  expect(left[0]).toMatchObject({ command: { body } });
  expect(slot('commander').input).toEqual(left[0]);
  expect(await sender.send(say('Another message'))).toBe(false);
  expect(posts()).toBe(1);
  expect(await sender.retry()).toBe(true);
  expect(left).toEqual([left[0], left[0]]);
  expect(await recorded(body)).toBe(1);
  expect([sender.pending, slot('commander')]).toEqual([null, null]);
});

test('a receipt that does not come within its time leaves the request saved', async () => {
  const { sender, refresh } = page(), waits: number[] = [];
  await refresh();
  AbortSignal.timeout = ms => { waits.push(ms); return AbortSignal.abort(new DOMException('The operation timed out.', 'TimeoutError')); };
  expect(await sender.send(say('Never answered'))).toBe(false);
  expect(waits).toEqual([receiptTimeoutMs]);
  expect(slot('commander')).toMatchObject({ input: { command: { body: 'Never answered' } } });
  expect(sender.unsettled?.input.key).toBe(slot('commander').input.key);
});

test('nothing else leaves until the board that shows the message is drawn', async () => {
  const { sender, at, refresh, posts, trace } = page(), read = gate(), reading = gate();
  await refresh();
  at.reply = async name => { if (name === 'GET state' && posts()) { reading.open(); await read.wait; } };
  const sent = sender.send(say('First'));
  await reading.wait;
  expect(sender.busy).toBe(true);
  expect(await sender.send(say('Second'))).toBe(false);
  read.open();
  expect(await sent).toBe(true);
  expect(sender.busy).toBe(false);
  expect(posts()).toBe(1);
  expect(trace.slice(-3)).toEqual(['POST commands', 'GET state', 'drawn']);
});

test('messages with the same words leave one at a time, each after the page has taken the one before', async () => {
  const { sender, at, refresh, trace } = page(), body = 'Same words';
  await refresh();
  for (const id of ['one', 'two']) expect(await sender.write(say(body), `${thread}-${id}`)).toBe(true);
  trace.length = 0;
  const [saved, sending, queued] = [echo(false, true, false, false, false), echo(false, false, true, true, false), echo(false, false, false, false, false)], shown: string[][] = [];
  at.reply = async name => { if (name === 'POST commands') shown.push(sender.outgoing.map(row => row.label)); };
  at.act = async outcome => { if (outcome.kind === 'accepted') { await new Promise(done => setTimeout(done, 20)); trace.push('taken'); shown.push(sender.outgoing.map(row => row.label)); } };
  await sender.sendAll();
  const each = ['POST commands', 'taken', 'GET state', 'drawn'];
  expect(trace).toEqual([...each, ...each]);
  expect(shown).toEqual([[sending, queued], [saved, queued], [sending], [saved]]);
  expect(await recorded(body)).toBe(2);
  expect([sender.drafts, sender.outgoing, sender.pending]).toEqual([[], [], null]);
});

test('a late receipt for one identity changes nothing of the next', async () => {
  const { sender, at, refresh, become, outcomes, here } = page(), late = gate(), arrived = gate();
  await refresh();
  at.reply = async name => { if (name === 'POST commands') { arrived.open(); await late.wait; } };
  const sent = sender.send(say('From the first'));
  await arrived.wait;
  const other = { actor: 'fixture-codex', input: { key: 'other', command: say('From the second') } };
  localStorage.setItem('ac.pending.actor.fixture-codex', JSON.stringify(other));
  await become('fixture-codex');
  const epoch = here.epoch;
  late.open(); await sent;
  expect(outcomes).toContainEqual(expect.objectContaining({ kind: 'accepted', current: false }));
  expect([slot('fixture-codex'), sender.pending, here.epoch]).toEqual([other, other, epoch]);
  expect(await recorded('From the first')).toBe(1);
});

for (const by of ['Write', 'Send']) test(`changing identity while ${by} is keeping a draft sends nothing and loses nothing`, async () => {
  const { sender, at, refresh, become, posts } = page(), held = gate(), arrived = gate();
  await refresh();
  at.reply = async name => { if (name === 'PUT drafts') { arrived.open(); await held.wait; } };
  const write = () => sender.write(say('Only its author may send this'), undefined, by === 'Send');
  const kept = by === 'Write' ? write() : Promise.resolve(false), all = sender.sendAll(by === 'Send' ? write : undefined);
  await arrived.wait; await become('fixture-codex'); held.open();
  expect(await kept).toBe(false); await all;
  expect([posts(), sender.drafts.length, sender.sending]).toEqual([0, 0, false]);
  await become('commander');
  expect(sender.drafts.map(item => item.command.body)).toEqual(['Only its author may send this']);
  expect(await sender.remove(sender.drafts[0]!.id)).toBe(true);
});

test('a board read before a draft was kept or a message was recorded takes neither away', async () => {
  const { sender, read, draw, refresh, at } = page(), body = 'Kept while the board was read';
  await refresh();
  const beforeDraft = await read();
  expect(await sender.write(say(body), `${thread}-kept`)).toBe(true);
  expect(draw(beforeDraft)).toEqual({ again: true, tagged: false });
  expect(sender.drafts.map(item => item.command.body)).toEqual([body]);
  const beforeSend = await read();
  at.act = async outcome => { if (outcome.kind === 'accepted') { draw(beforeSend); expect(slot('commander')).toMatchObject({ committed: true }); expect(sender.outgoing.map(row => row.id)).toEqual([`${thread}-kept`]); } };
  await sender.sendAll();
  expect([sender.pending, slot('commander'), sender.outgoing]).toEqual([null, null, []]);
  expect(await recorded(body)).toBe(1);
});
