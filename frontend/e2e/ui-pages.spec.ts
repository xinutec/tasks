import { expect, test } from '@playwright/test';
// The fleet's harness (`@xinutec/ui-harness`, ~/Code/ui-harness), shipped as compiled JS.
import {
  expectBackGoesUp,
  expectIconFontLoaded,
  expectNoHorizontalOverflow,
  expectCleanLayout,
  expectRecoversFromMissingBundle,
  expectUpInTheBar,
  expectViewportIsPhone,
} from '@xinutec/ui-harness';
import { routesFrom, screens } from '@xinutec/ui-harness/routes';

import type { Refusal } from '../src/app/errors';
import type { Created, Task, Updated } from '../src/app/models';
import { CLOSED, DETAIL, DROPPED, SESSIONS, TASKS, many, mockApi } from './fixtures';

/**
 * Phone-width layout checks: real screens at a Pixel viewport, mocked backend,
 * busy data, asserting collisions and right-edge overflow. Geometry isn't
 * everything; `shots.spec.ts` is the other half.
 */

/** Every screen in the route table (`routes.json`), not only those a test opens. */
for (const { route, url } of screens(routesFrom('e2e/routes.json'), { id: String(TASKS[1].id) })) {
  test(`${route} lays out cleanly @ phone width`, async ({ page }, testInfo) => {
    await mockApi(page);
    await page.goto(url);
    await page.waitForLoadState('networkidle');
    // A task's markdown scrolls its code sideways, as the `/t/92` tests allow.
    await expectCleanLayout(page, testInfo, { allow: route === '/t/:id' ? MD_SCROLLERS : [] });
  });
}
/** Every screen may be the first: back from it goes where its arrow does, not out of the app. */
for (const { route, url } of screens(routesFrom('e2e/routes.json'), { id: String(TASKS[1].id) })) {
  test(`back from ${route} as the first screen goes up`, async ({ page }) => {
    await mockApi(page);
    await expectBackGoesUp(page, url);
  });
}

// Fails if the device preset is lost and the suite runs at desktop width.
test('the suite really runs at phone geometry', async ({ page }) => {
  await mockApi(page);
  await page.goto('/');
  await expectViewportIsPhone(page);
});

// A service worker can serve an index naming a removed bundle; the recovery is
// inline in `src/index.html`, and this checks it works.
test('a bundle a deploy removed reloads into the app, not a blank screen', async ({ page }) => {
  await mockApi(page);
  await expectRecoversFromMissingBundle(page, '/', 'text=Nothing watches the boot disk');
});

test('the list — long subjects beside a holder chip @ phone width', async ({ page }, testInfo) => {
  await mockApi(page);
  await page.goto('/?who=all');
  await page.getByText('Stop walking every transcript').waitFor();
  await expectIconFontLoaded(page);
  await expectCleanLayout(page, testInfo, { allow: FILTER_SCROLLERS });
  // Holder chips ellipsise by design; clipped text elsewhere is a mistake.
});

/** The filter row scrolls sideways by design: wrapping it pushes the list below the fold. */
const FILTER_SCROLLERS = ['.filters .row'];

test('the list — filtered to one holder @ phone width', async ({ page }, testInfo) => {
  await mockApi(page);
  await page.goto('/');
  await page.getByRole('radio', { name: 'with a session' }).click();
  await page.getByText('The console task reader').waitFor();
  await expectCleanLayout(page, testInfo, { allow: FILTER_SCROLLERS });
});

test('the list — the menu link to finished work shows closed tasks, newest first', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.goto('/');
  await page.getByRole('button', { name: 'Menu' }).click();
  await page.getByRole('menuitem', { name: 'Finished work' }).click();
  await expect(page.getByRole('heading', { name: '2 tasks' })).toBeVisible();
  await expect(page.locator('.subject')).toHaveText([CLOSED[1].subject, CLOSED[0].subject]);
  await expectCleanLayout(page, testInfo, { allow: FILTER_SCROLLERS });

  await page.getByRole('radio', { name: 'Open' }).click();
  await expect(page.getByRole('heading', { name: `${TASKS.length} tasks` })).toBeVisible();
});

test('the list — finished work is drawn a page at a time, and searched whole', async ({
  page,
}) => {
  await mockApi(page);
  await page.route('**/api/tasks?done=true', (r) =>
    r.fulfill({ json: many(CLOSED[0], 'Finished') satisfies Task[] }),
  );
  await page.goto('/?done=1&who=all');
  const subjects = page.locator('.subject');
  await expect(subjects).toHaveCount(50);
  // All of them are counted, whatever is drawn.
  await expect(page.getByRole('heading', { name: '120 tasks' })).toBeVisible();
  await expect(subjects.first()).toHaveText('Finished 119');

  await subjects.last().scrollIntoViewIfNeeded();
  await expect(subjects).toHaveCount(100);
  await subjects.last().scrollIntoViewIfNeeded();
  await expect(subjects).toHaveCount(120);

  // The oldest is found without being scrolled to, and a new search starts at its top.
  await page.getByRole('searchbox', { name: 'Search' }).fill('finished');
  await expect(subjects).toHaveCount(50);
  await page.getByRole('searchbox', { name: 'Search' }).fill('#1000');
  await expect(subjects).toHaveText(['Finished 0']);
});

test('back from a task is where the list was left, past its first page too', async ({ page }) => {
  await mockApi(page);
  await page.route('**/api/tasks', (r) =>
    r.fulfill({ json: many(TASKS[3], 'Mine') satisfies Task[] }),
  );
  await page.goto('/');
  const subjects = page.locator('.subject');
  await subjects.last().scrollIntoViewIfNeeded();
  await expect(subjects).toHaveCount(100);
  const row = page.getByText('Mine 80', { exact: true });
  await row.scrollIntoViewIfNeeded();
  const left = await row.boundingBox();

  await row.click();
  await page.waitForURL('**/t/1080');
  // A task opens at its top, wherever the list was.
  await expect(page.getByRole('heading', { name: DETAIL.subject })).toBeInViewport();
  await page.goBack();
  await expect.poll(async () => (await row.boundingBox())?.y).toBeCloseTo(left?.y ?? NaN, 0);
});

test('a P0 is told apart from a P1 at a glance', async ({ page }) => {
  await mockApi(page);
  await page.goto('/');
  // The computed colour: the class can be right where the cascade is not.
  const fill = (rank: string) =>
    page
      .locator('.rank', { hasText: rank })
      .evaluate((chip) => getComputedStyle(chip).backgroundColor);
  expect(await fill('P0')).not.toBe(await fill('P1'));
});

test('who has what — a count for each holder, opening onto their tasks', async ({ page }) => {
  await mockApi(page);
  await page.goto('/who');
  const memview = page.getByRole('link', { name: 'memview' });
  await expect(memview).toHaveText(/12 \/ 34/);
  await memview.click();
  await expect(page.getByLabel('Showing one holder')).toContainText('memview');
  await expect(page.locator('.subject')).toHaveText([TASKS[1].subject]);
});

test('the list — search narrows by words and by #id @ phone width', async ({ page }, testInfo) => {
  await mockApi(page);
  await page.goto('/?who=all');
  const search = page.getByRole('searchbox', { name: 'Search' });
  await search.fill('boot DISK');
  await expect(page.locator('.subject')).toHaveText([TASKS[3].subject]);
  await expect(page.getByRole('heading', { name: '1 task' })).toBeVisible();
  await expectCleanLayout(page, testInfo, { allow: FILTER_SCROLLERS });

  await search.fill('#131');
  await expect(page.locator('.subject')).toHaveText([TASKS[5].subject]);
  // Kept in the URL, so back from a task returns to the same results.
  await page.locator('.task').first().click();
  await page.goBack();
  await expect(search).toHaveValue('#131');

  await page.getByRole('button', { name: 'Clear search' }).click();
  await expect(page.locator('.subject')).toHaveCount(TASKS.length);
});

test('the list opens on what is mine, with everything one tap away', async ({ page }) => {
  await mockApi(page);
  await page.goto('/');
  await expect(page.locator('.subject')).toHaveText([TASKS[3].subject, TASKS[5].subject]);
  await page.getByRole('radio', { name: 'everything' }).click();
  await expect(page.locator('.subject')).toHaveCount(TASKS.length);
});

test('a list that cannot be read again stays, with the reason above it @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  let down = false;
  await page.route('**/api/tasks**', (r) => (down ? r.abort() : r.fallback()));
  await page.goto('/');
  await expect(page.locator('.subject')).toHaveCount(2);

  // Back on screen, with the service out of reach.
  down = true;
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await expect(page.getByRole('alert')).toContainText('may be out of date');
  await expect(page.locator('.subject')).toHaveCount(2);
  await expectCleanLayout(page, testInfo, { allow: FILTER_SCROLLERS });

  down = false;
  await page.getByRole('button', { name: 'Try again' }).click();
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('coming back to the app reads the list again', async ({ page }) => {
  await mockApi(page);
  let later = false;
  await page.route('**/api/tasks**', (r) =>
    later ? r.fulfill({ json: [TASKS[5]] satisfies Task[] }) : r.fallback(),
  );
  await page.goto('/');
  await expect(page.locator('.subject')).toHaveCount(2);

  later = true;
  await page.evaluate(() => document.dispatchEvent(new Event('visibilitychange')));
  await expect(page.locator('.subject')).toHaveText([TASKS[5].subject]);
});

test('the build stamp is under the content, not over it', async ({ page }) => {
  await mockApi(page);
  await page.goto('/t/92');
  const history = await page.locator('.history').boundingBox();
  const stamp = await page.locator('.build').boundingBox();
  expect(stamp?.y).toBeGreaterThanOrEqual((history?.y ?? NaN) + (history?.height ?? NaN));
});

/** Code blocks and tables scroll sideways by design, named since the harness won't infer it. */
const MD_SCROLLERS = ['.md-content pre', '.md-content table'];

test('a task — a 200-character subject, prose, and a raw session id in the history @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.goto('/t/92');
  await page.getByRole('heading', { name: 'Abstractly evaluate', exact: false }).waitFor();
  // By role: an icon's ligature is text too, and can match a common word.
  await page.getByRole('heading', { name: 'History' }).waitFor();
  // `/t/:id` declares up, so the bar leads with the arrow and names the task.
  await expectUpInTheBar(page);
  await expectCleanLayout(page, testInfo, { allow: MD_SCROLLERS });
});

test('a task — its history starts with what happened last, the older a tap away', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.goto('/t/92');
  const entries = page.locator('.history li');
  await expect(entries).toHaveCount(5);
  await expect(entries.first()).toContainText('dev-lint');
  await page.getByRole('button', { name: 'Show 2 older' }).click();
  await expect(entries).toHaveCount(DETAIL.events.length);
  await expect(entries.last()).toContainText('created');
  await expectCleanLayout(page, testInfo, { allow: MD_SCROLLERS });
});

test('a task — the move menu offers the sessions that have a name @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.goto('/t/92');
  await page.locator('.move').click();
  // By name, in name order. A session with only an id is nothing to pick from a list.
  await expect(page.getByRole('menuitem')).toHaveText([/user/, /the pile/, /health/, /memview/]);
  await expect(page.getByRole('menuitem', { name: SESSIONS[1].id })).toHaveCount(0);
  // Scoped to the overlay: an open menu covers the page by design. Asserted: it
  // doesn't collide with itself, and a long id doesn't push it off screen.
  await expectCleanLayout(page, testInfo, { root: '.mat-mdc-menu-panel' });
  await expectNoHorizontalOverflow(page, testInfo, null, MD_SCROLLERS);
});

test('a task — the overflow menu, whose one item is a sentence @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.goto('/t/92');
  await page.getByRole('button', { name: 'More actions' }).click();
  // A phrase, since "drop" alone reads as "delete"; phrases are where width runs out.
  await page.getByRole('menuitem', { name: 'Drop it' }).waitFor();
  await expectCleanLayout(page, testInfo, { root: '.mat-mdc-menu-panel' });
  await expectNoHorizontalOverflow(page, testInfo, null, MD_SCROLLERS);
});

test('a dropped task — closed, and not counted as done @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.route('**/api/tasks/*', (r) => r.fulfill({ json: DROPPED }));
  await page.goto('/t/92');
  await page.getByText('dropped').first().waitFor();
  await expectCleanLayout(page, testInfo, { allow: MD_SCROLLERS });
});

test('filing a task — a hint under a field, and a label under that @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  await page.goto('/new');
  await page.getByRole('heading', { name: 'File a task' }).waitFor();
  // Drilled into from `+`, so the bar leads with the arrow back to the list.
  await expectUpInTheBar(page);
  await page.getByLabel('Title').fill(TASKS[1].subject);
  await expectCleanLayout(page, testInfo);
});

test('filing a task — mine unless said otherwise, with its deadline', async ({ page }) => {
  await mockApi(page);
  const sent: unknown[] = [];
  await page.route('**/api/tasks', (r) => {
    if (r.request().method() !== 'POST') return r.fallback();
    sent.push(r.request().postDataJSON());
    return r.fulfill({ json: TASKS[5] satisfies Created });
  });
  await page.goto('/new');
  await page.getByLabel('Title').fill('Bring a coffee cup');
  await page.getByLabel('Priority').click();
  await page.getByRole('option', { name: /^P0/ }).click();
  await page.getByLabel('Deadline', { exact: true }).fill('2026-12-26');
  await page.getByRole('button', { name: 'File it' }).click();
  await page.waitForURL(`**/t/${TASKS[5].id}`);
  expect(sent).toEqual([
    {
      subject: 'Bring a coffee cup',
      body: '',
      priority: 'P0',
      due: '2026-12-26',
      assignee: { kind: 'person', id: 'user' },
      checked: true,
    },
  ]);
});

test('editing a task — title, deadline and notes in one save @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  const sent: unknown[] = [];
  await page.route('**/api/tasks/92', (r) => {
    if (r.request().method() !== 'PATCH') return r.fallback();
    sent.push(r.request().postDataJSON());
    return r.fulfill({ json: { ...DETAIL, changed: ['edited', 'due'] } satisfies Updated });
  });
  await page.goto('/t/92');
  await page.getByRole('link', { name: 'Edit the title, deadline and notes' }).click();
  // By role: the link just tapped is labelled with the word "title" too.
  const title = page.getByRole('textbox', { name: 'Title' });
  await expect(title).toHaveValue(DETAIL.subject);
  await expect(page.getByLabel('Notes')).toHaveValue(DETAIL.body);
  const save = page.getByRole('button', { name: 'Save' });
  await expect(save).toBeDisabled();

  await title.fill('A shorter title');
  await page.getByLabel('Deadline', { exact: true }).fill('2026-12-26');
  await page.getByLabel('Notes').fill('What it says now.');
  await expectCleanLayout(page, testInfo);
  await save.click();
  await page.waitForURL('**/t/92');
  expect(sent).toEqual([
    {
      subject: 'A shorter title',
      due: '2026-12-26',
      body: 'What it says now.',
      replace_body: true,
      text_version: DETAIL.text_version,
    },
  ]);
});

test('editing a task — a date alone says nothing about the text', async ({ page }) => {
  await mockApi(page);
  const sent: unknown[] = [];
  await page.route('**/api/tasks/92', (r) => {
    if (r.request().method() !== 'PATCH') return r.fallback();
    sent.push(r.request().postDataJSON());
    return r.fulfill({ json: { ...DETAIL, changed: ['due'] } satisfies Updated });
  });
  await page.goto('/t/92/edit');
  await page.getByRole('button', { name: 'Take the deadline off' }).click();
  await page.getByRole('button', { name: 'Save' }).click();
  await page.waitForURL('**/t/92');
  expect(sent).toEqual([{ clear_due: true }]);
});

test('editing a task — an edit refused keeps what was typed', async ({ page }) => {
  await mockApi(page);
  await page.route('**/api/tasks/92', (r) =>
    r.request().method() === 'PATCH'
      ? r.fulfill({
          status: 400,
          json: { error: "#92's text was written by health after this" } satisfies Refusal,
        })
      : r.fallback(),
  );
  await page.goto('/t/92/edit');
  await page.getByLabel('Notes').fill('What I typed.');
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByRole('alert')).toContainText('was written by health');
  await expect(page.getByLabel('Notes')).toHaveValue('What I typed.');
  await expect(page).toHaveURL(/\/t\/92\/edit$/);
});

test('a task named in the notes opens in the app, not as a new page load', async ({ page }) => {
  await mockApi(page);
  await page.goto('/t/92');
  // Gone if the document is loaded again.
  await page.evaluate(() => (document.body.dataset['kept'] = 'yes'));
  await page.locator('.md-content').getByRole('link', { name: '#80' }).click();
  await page.waitForURL('**/t/80');
  expect(await page.evaluate(() => document.body.dataset['kept'])).toBe('yes');
});

test('a task — closed with nothing written, and what came of it added @ phone width', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  const sent: unknown[] = [];
  await page.route('**/api/tasks/92', (r) => {
    if (r.request().method() !== 'PATCH') return r.fallback();
    const change: unknown = r.request().postDataJSON();
    sent.push(change);
    // Only the close finds the text unwritten; the note is the writing.
    const closing = typeof change === 'object' && change !== null && 'status' in change;
    return r.fulfill({
      json: (closing
        ? { ...DETAIL, changed: ['status'], unwritten: '2026-09-20T10:00:00Z' }
        : { ...DETAIL, changed: ['edited'] }) satisfies Updated,
    });
  });
  await page.goto('/t/92');
  await page
    .getByRole('radiogroup', { name: 'Status' })
    .getByRole('radio', { name: 'done' })
    .click();
  const note = page.getByRole('heading', { name: 'Closed with its text as it was' });
  await note.waitFor();
  const add = page.getByRole('button', { name: 'Add it above the notes' });
  await expect(add).toBeDisabled();
  await page.getByLabel('What came of it?').fill('It works: deployed in a2c3ab6.');
  await expectCleanLayout(page, testInfo, { allow: MD_SCROLLERS });

  await add.click();
  await expect(note).toHaveCount(0);
  expect(sent).toEqual([{ status: 'done' }, { prepend: 'It works: deployed in a2c3ab6.' }]);
});

test('a task — a refused change says why, and a retry that works clears it', async ({
  page,
}, testInfo) => {
  await mockApi(page);
  let refuse = true;
  await page.route('**/api/tasks/*', (r) => {
    if (r.request().method() !== 'PATCH') return r.fulfill({ json: DETAIL });
    if (refuse)
      return r.fulfill({ status: 400, json: { error: 'more urgent than #80' } satisfies Refusal });
    return r.fulfill({ json: { ...DETAIL, changed: ['ranked'] } satisfies Updated });
  });
  await page.goto('/t/92');
  const rank = async () => {
    await page.getByRole('button', { name: 'P4' }).click();
    await page.getByRole('menuitem', { name: /^P0/ }).click();
  };
  await rank();
  await expect(page.getByRole('alert')).toHaveText('more urgent than #80');
  await expectCleanLayout(page, testInfo, { allow: MD_SCROLLERS });

  refuse = false;
  await rank();
  await expect(page.getByRole('alert')).toHaveCount(0);
});

test('a task — a refused status is not shown as the status', async ({ page }) => {
  await mockApi(page);
  await page.route('**/api/tasks/*', (r) =>
    r.request().method() === 'PATCH'
      ? r.fulfill({ status: 400, json: { error: 'no' } satisfies Refusal })
      : r.fulfill({ json: DETAIL }),
  );
  await page.goto('/t/92');
  const status = page.getByRole('radiogroup', { name: 'Status' });
  await status.getByRole('radio', { name: 'done' }).click();
  await expect(page.getByRole('alert')).toHaveText('no');
  await expect(status.getByRole('radio', { name: 'in progress' })).toBeChecked();
});

test('a task that cannot be read is not shown as the one before it', async ({ page }) => {
  await mockApi(page);
  await page.route('**/api/tasks/80', (r) =>
    r.fulfill({ status: 404, json: { error: 'not found' } satisfies Refusal }),
  );
  await page.goto('/t/92');
  await page.locator('header').getByRole('link', { name: '#80' }).click();
  await expect(page.getByRole('alert')).toHaveText('not found');
  await expect(page.getByRole('heading', { name: DETAIL.subject })).toHaveCount(0);
});

test('filing a task that names one you just closed @ phone width', async ({ page }, testInfo) => {
  await mockApi(page);
  await page.route('**/api/tasks', (r) =>
    r.request().method() === 'POST'
      ? r.fulfill({
          json: {
            ...TASKS[1],
            closed: [{ id: 89, status: 'done', at: '2026-09-26T10:00:00Z' }],
          } satisfies Created,
        })
      : r.fulfill({ json: TASKS }),
  );
  await page.goto('/new');
  await page.getByLabel('Title').fill('four more bugs found after #89');
  await page.getByLabel('Priority').click();
  await page.getByRole('option', { name: 'P2', exact: false }).click();
  await page.getByRole('button', { name: 'File it' }).click();
  await page.getByRole('heading', { name: 'You closed what this names' }).waitFor();
  await page.getByRole('link', { name: '#89' }).waitFor();
  await expectCleanLayout(page, testInfo, { allow: MD_SCROLLERS });

  // One tap: reopen the closed task first, then drop the filing, then go there.
  const patches: string[] = [];
  page.on('request', (req) => {
    if (req.method() === 'PATCH') patches.push(`${new URL(req.url()).pathname} ${req.postData()}`);
  });
  await page.getByRole('button', { name: 'Continue in #89' }).click();
  await page.waitForURL('**/t/89');
  expect(patches).toEqual([
    '/api/tasks/89 {"status":"open"}',
    `/api/tasks/${TASKS[1].id} {"status":"dropped"}`,
  ]);
});
