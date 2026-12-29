import { test, expect, type Locator } from '@playwright/test';
import { Fixture } from './workspace-fixture.ts';
import { pane } from './comment-fixture.ts';

const phone = { viewport: { width: 390, height: 844 }, hasTouch: true, isMobile: true, colorScheme: 'light' as const };
test.use(phone);
const rect = (box: Locator) => box.evaluate(el => { const r = el.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height, bottom: r.bottom }; });

async function goalWithOneSameTitleTask(f: Fixture, title: string, workTitle: string, repository = 'ac') {
  const thread = (await f.apply('commander', { operation: 'discuss', target: { kind: 'main' }, body: 'Make the phone home fit.', session: 'fixture-codex' })).result.thread as string;
  await f.enroll();
  await f.apply('commander', { operation: 'repository', slug: 'overlord', remote: null, reason: 'Second checkout' });
  const source = (await f.state()).comments[0].source;
  const mission = (await f.apply('fixture-codex', { operation: 'interpret', thread, basis: (await f.thread(thread)).basis, mission: null, mission_revision: null, title, intent: 'Own phone layout failures.', source, reason: 'Interpret the request.' })).result.object as string;
  const task = (await f.apply('fixture-codex', { operation: 'work', thread, basis: (await f.thread(thread)).basis, mission, mission_revision: 1, repository, title: workTitle, requirements: '1. It fits.', consumer: 'fixture-claude', session: 'fixture-codex' })).result.object as string;
  await f.apply('commander', { operation: 'place_goal', mission, area: 'board', previous: null, reason: 'Board layout.', mission_revision: 1, display_title: title });
  await f.apply('fixture-codex', { operation: 'hold', thread: task, seconds: 60, reason: 'Wait for the gate' });
  return { thread, mission, task };
}

async function openHome(page: import('@playwright/test').Page, f: Fixture) {
  await f.openAuthenticated(page, '/agent-company/');
  await f.whole(page);
}

test('phone rail keeps Capacity and Home together; wider and desktop layouts keep their boundary', async ({ browser }) => {
  test.setTimeout(90000);
  const f = new Fixture();
  try {
    await f.start();
    await goalWithOneSameTitleTask(f, 'Phone layout fits', 'Phone layout fits');
    const check = async (width: number, height: number, touch: boolean, homeBottom: boolean) => {
      const context = await browser.newContext({ viewport: { width, height }, hasTouch: touch, isMobile: width < 500 && touch });
      const page = await context.newPage();
      try {
        await openHome(page, f);
        const bar = page.getByRole('toolbar', { name: 'Views', exact: true });
        const capacity = bar.getByRole('button', { name: 'Capacity', exact: true });
        const home = bar.getByRole('button', { name: 'Home', exact: true });
        await expect(capacity).toBeVisible();
        await expect(home).toBeVisible();
        const cap = await rect(capacity), hom = await rect(home);
        if (homeBottom) expect(hom.y - (cap.y + cap.height), `${width}px desktop keeps Home at the bottom`).toBeGreaterThan(100);
        else expect(hom.y - (cap.y + cap.height), `${width}px narrow rail puts Capacity and Home together`).toBeLessThanOrEqual(4);
        expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
      } finally { await context.close(); }
    };
    await check(390, 844, true, false);
    await check(700, 844, true, false);
    await check(700, 844, false, false);
    await check(1280, 800, false, true);
  } finally { await f.close(); }
});

test('phone composer gives the input a full row, keeps four touch controls, and keeps Write and Send distinct', async ({ page }) => {
  test.setTimeout(90000);
  const f = new Fixture();
  try {
    await f.start();
    const { task } = await goalWithOneSameTitleTask(f, 'Phone layout fits', 'Phone layout fits');
    await openHome(page, f);
    const form = page.getByRole('form', { name: 'New request composer', exact: true });
    const input = form.getByRole('textbox', { name: 'New request', exact: true });
    expect((await rect(input)).width, 'the phone input is no longer squeezed by four buttons').toBeGreaterThanOrEqual(280);
    expect((await rect(form)).height).toBeLessThanOrEqual(112);
    expect((await rect(form)).bottom).toBeLessThanOrEqual(844);
    expect(await page.locator('.stage').evaluate(el => el.getBoundingClientRect().height), 'the composer leaves the board readable').toBeGreaterThanOrEqual(600);
    for (const name of ['Attach an image', 'Dictate', 'Write', 'Send']) {
      const button = form.getByRole('button', { name, exact: true });
      await expect(button).toBeVisible();
      const box = await rect(button);
      expect(Math.min(box.width, box.height), name).toBeGreaterThanOrEqual(44);
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);

    await page.locator(`[data-turn="${task}"] a`).first().click();
    const conversation = pane(page);
    await expect(conversation).toBeVisible();
    const convInput = conversation.getByRole('textbox', { name: 'Message', exact: true });
    expect((await rect(convInput)).width, 'the conversation input also takes a full row').toBeGreaterThanOrEqual(280);
    const convForm = conversation.locator('form.composer');
    expect((await rect(convForm)).height).toBeLessThanOrEqual(112);
    for (const name of ['Attach an image', 'Dictate', 'Write', 'Send']) {
      const button = conversation.getByRole('button', { name, exact: true });
      await expect(button).toBeVisible();
      const box = await rect(button);
      expect(Math.min(box.width, box.height), name).toBeGreaterThanOrEqual(44);
    }
    expect(await conversation.locator('.pane-body').evaluate(el => el.getBoundingClientRect().height), 'the conversation remains readable').toBeGreaterThanOrEqual(300);
    expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);

    const before = (await f.state()).comments.length;
    await convInput.fill('Kept for sending');
    await conversation.getByRole('button', { name: 'Write', exact: true }).tap();
    await expect(conversation.getByRole('group', { name: 'Written message', exact: true })).toContainText('Kept for sending');
    expect((await f.state()).comments.length, 'Write does not post').toBe(before);
    await conversation.getByRole('button', { name: 'Send', exact: true }).tap();
    await expect.poll(async () => (await f.state()).comments.some(c => c.body === 'Kept for sending')).toBe(true);
  } finally { await f.close(); }
});

test('a single same-title task shows its title once, keeps the waiting reason, and opens goal and task', async ({ page }) => {
  test.setTimeout(90000);
  const f = new Fixture();
  try {
    await f.start();
    const { mission, task } = await goalWithOneSameTitleTask(f, 'Phone layout   fits', 'Phone layout fits', 'overlord');
    await openHome(page, f);
    const card = page.locator(`main [data-goal="${mission}"]`);
    await expect(card).toBeVisible();
    const title = card.locator('.title');
    await expect(title).toHaveCount(1);
    await expect(title).toHaveText('Phone layout   fits');
    const row = card.locator(`[data-turn="${task}"]`);
    await expect(row).toHaveAttribute('data-state', 'waiting');
    await expect(row.locator('.why')).toContainText('Wait for the gate');
    await expect(row).not.toContainText('Phone layout fits');
    const openTask = row.getByRole('link', { name: 'Open task: Phone layout fits in overlord', exact: true });
    await expect(openTask).toBeVisible();
    await expect(openTask).toContainText('Open task in overlord');
    await expect(title).toHaveAttribute('href', new RegExp(`mission(:|%3A)${mission}$`));
    await expect(openTask).toHaveAttribute('href', new RegExp(`/${task}$`));

    await openTask.click();
    await expect(page).toHaveURL(new RegExp(`/${task}$`));
    await expect(pane(page)).toBeVisible();
    await page.goto(`${f.origin}/agent-company/`);
    await f.whole(page);
    await page.locator(`main [data-goal="${mission}"] .title`).click();
    await expect(page).toHaveURL(new RegExp(`mission(:|%3A)${mission}$`));
  } finally { await f.close(); }
});

test('a goal with two tasks and a same-title row without a task thread keep their task titles', async ({ page }) => {
  test.setTimeout(90000);
  const f = new Fixture();
  try {
    await f.start();
    const { thread, mission } = await goalWithOneSameTitleTask(f, 'Many tasks', 'Many tasks');
    await f.apply('fixture-codex', { operation: 'work', thread, basis: (await f.thread(thread)).basis, mission, mission_revision: 1, title: 'Another task', requirements: '1. It also fits.', consumer: 'fixture-claude', session: null });
    await openHome(page, f);
    const card = page.locator(`main [data-goal="${mission}"]`);
    await expect(card.locator('[data-turn]').first()).toContainText('Many tasks');
    await expect(card.getByRole('link', { name: /^Open task/ })).toHaveCount(0);
    await card.locator('button.counts').tap();
    await expect(card.locator('[data-turn]')).toHaveCount(2);
    await expect(card.locator('[data-turn]').nth(1)).toContainText('Another task');
    await expect(card.getByRole('link', { name: /^Open task/ })).toHaveCount(0);
  } finally { await f.close(); }
});

test('a same-title row without a task thread keeps its title instead of a false Open task link', async ({ page }) => {
  test.setTimeout(90000);
  const f = new Fixture();
  try {
    await f.start();
    await page.route('**/api/state*', async route => {
      const response = await route.fetch({ headers: { ...route.request().headers(), 'if-none-match': '' } });
      const state = await response.json();
      if (Array.isArray(state.goals)) state.goals.push({
        mission: 'ws-nothread-mission', repository: 'ac', title: 'Threadless title', closed: false, met: 0, dropped: 0, untouched: false,
        work: [{ task: 'ws-nothread-task', repository: 'overlord', title: 'Threadless title', judge: 'main', phase: 'reported', label: 'Waiting', standing: 'Waiting', undecided: false, conditions: [], since: '2026-12-29T00:00:00Z' }],
      });
      await route.fulfill({ response, json: state, headers: { ...response.headers(), etag: '' } });
    });
    await openHome(page, f);
    const card = page.locator('main [data-goal="ws-nothread-mission"]');
    await expect(card).toBeVisible();
    const row = card.locator('[data-turn="ws-nothread-task"]');
    await expect(row).toContainText('Threadless title in\u00a0overlord');
    await expect(card.getByRole('link', { name: /^Open task/ })).toHaveCount(0);
  } finally { await f.close(); }
});
