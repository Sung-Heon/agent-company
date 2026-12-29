import { expect } from '@playwright/test';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { Fixture, workspaceTest as test } from './workspace-fixture.ts';

test.use({ workspaceSessions: ['fixture-codex'] });

test('a requested terminal command is visible and copyable on a phone', async ({ page, workspace: f }) => {
  const thread = (await f.apply('commander', { operation: 'discuss', target: { kind: 'main' }, body: 'Help with login', session: 'fixture-codex' })).result.thread as string;
  await f.apply('fixture-codex', { operation: 'comment', thread, body: '사령관이 터미널에서 할 일: old command' });
  const command = 'aws sso login --profile example\nprintf "done"';
  await f.apply('fixture-codex', { operation: 'comment', thread, body: `사령관이 터미널에서 할 일:\n\`\`\`sh\n${command}\n\`\`\`\nThen come back.` });
  await f.apply('commander', { operation: 'comment', thread, body: '사령관이 터미널에서 할 일: this is not an agent request' });
  await page.setViewportSize({ width: 390, height: 664 });
  await f.connect(page);
  await f.zoom(page, 'Everything else', thread);
  const pane = page.getByRole('complementary', { name: 'Selected conversation' });
  await expect(pane.locator('.command code').filter({ hasText: command })).toBeVisible();
  await page.evaluate(() => { Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: (value: string) => { (window as unknown as { copied: string }).copied = value; return Promise.resolve(); } } }); });
  await pane.getByRole('button', { name: 'Copy', exact: true }).click();
  await expect(pane.getByRole('button', { name: 'Copied' })).toBeVisible();
  expect(await page.evaluate(() => (window as unknown as { copied: string }).copied)).toBe(command);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  const longCommand = Array.from({ length: 30 }, (_, i) => `echo line-${i}`).join('\n');
  await f.apply('fixture-codex', { operation: 'comment', thread, body: `사령관이 터미널에서 할 일:\n\`\`\`sh\n${longCommand}\n\`\`\`` });
  const preview = pane.locator('.command code').filter({ hasText: 'echo line-29' });
  await expect(preview).toBeVisible();
  expect((await preview.boundingBox())!.height).toBeLessThan(120);
  await expect(pane.getByRole('button', { name: 'Copy', exact: true })).toBeVisible();
  await page.evaluate(() => { Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { writeText: () => Promise.reject(new Error('denied')) } }); });
  await pane.getByRole('button', { name: 'Copy', exact: true }).click();
  await expect(pane.getByRole('alert')).toContainText('Copy failed');
});

test('the commander connects one terminal by hand and disconnects it on a phone', async ({ page }) => {
  const pane = (id: string, agent: string, folder: string, more = {}) => ({ pane: id, agent, state: 'working', state_approx: false, pending_questions: 0, session_id: `session-${id}`, latest_request: 'Compare the two importers and tell me which one is slower.', cwd: `/work/${folder}`, delivery: 'typed', ...more });
  const sessions = [pane('%3', 'claude', 'importer'), pane('%5', 'codex', 'board', { state_approx: true }), pane('%8', 'agy', 'notes', { delivery: 'none', latest_request: null })];
  const daemon = createServer((request, response) => { response.setHeader('content-type', 'application/json'); response.end(JSON.stringify(request.url?.startsWith('/api/peers') ? { self: 'fixture', peers: [] } : { host: 'fixture', now: 0, sessions })); });
  await new Promise<void>(done => daemon.listen(0, '127.0.0.1', done));
  const f = new Fixture();
  f.overlord = { base: `http://127.0.0.1:${(daemon.address() as AddressInfo).port}`, page: 'https://overlord.test' };
  try {
    await f.start(['fixture-codex']);
    const thread = (await f.apply('commander', { operation: 'discuss', target: { kind: 'main' }, body: 'Compare the importers', session: null })).result.thread as string;
    await page.setViewportSize({ width: 390, height: 844 });
    await f.connect(page);
    await f.zoom(page, 'Everything else', thread);
    const selected = page.getByRole('complementary', { name: 'Selected conversation' });
    const fits = async () => expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
    await selected.getByText('Connect a terminal you opened').click();
    await expect(selected.getByText('copied into this conversation')).toBeVisible();
    await expect(selected.getByText('Cannot connect: codex does not say for certain')).toBeVisible();
    await expect(selected.getByRole('button', { name: /^Connect / })).toHaveCount(1);
    await fits();
    expect((await f.thread(thread)).session, 'reading the list connects nothing').toBeNull();
    await selected.getByRole('button', { name: 'Connect claude in importer %3' }).click();
    await expect(selected.getByText('Connected to your terminal: claude in importer')).toBeVisible();
    expect((await f.thread(thread)).connected).toBe(true);
    await fits();
    await selected.getByRole('button', { name: 'Disconnect' }).click();
    const listed = page.waitForResponse(r => r.request().method() === 'GET' && r.url().includes('/api/connect?thread='));
    await selected.getByText('Connect a terminal you opened').click();
    const second = await listed;
    expect(second.status()).toBe(200);
    expect((await second.json()).panes[0].provider_session).toBe('session-%3');
    await expect(selected.getByRole('button', { name: 'Connect claude in importer %3' })).toBeVisible();
    expect((await f.thread(thread)).connected).toBeUndefined();
    sessions[0].session_id = 'another-session';
    const refused = page.waitForResponse(r => r.request().method() === 'POST' && r.url().endsWith('/api/connect') && r.status() === 409);
    await selected.getByRole('button', { name: 'Connect claude in importer %3' }).click();
    expect(await (await refused).json()).toEqual({ error: 'That window no longer runs the session you chose.' });
    await expect(selected.getByRole('alert')).toContainText('no longer runs the session you chose');
    await expect(selected.getByText('Connected to your terminal')).toHaveCount(0);
    expect((await f.thread(thread)).connected).toBeUndefined();
  } finally { await f.close(); daemon.close(); }
});
