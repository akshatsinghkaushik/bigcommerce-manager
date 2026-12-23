// The window, against the mock transport. Playwright drives the real markup
// and the real script, so what passes here is what ships.
//
//   cd app && npx vite build && node --test tests/ui.test.mjs

import { spawn } from 'node:child_process';
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { chromium } from 'playwright';

const URL = 'http://127.0.0.1:4184/?mock=1';
let server;
let browser;
let page;

const until = (condition, message) => page.waitForFunction(condition, null, { timeout: 5000 }).catch((error) => {
  throw new Error(`${message}: ${error.message}`);
});

// Vite is started directly, so killing it kills the server, and on a named
// address, because `localhost` can mean IPv6 only.
async function answers() {
  try {
    return (await fetch(URL)).ok;
  } catch {
    return false;
  }
}

before(async () => {
  const vite = 'node_modules/vite/bin/vite.js';
  server = spawn(process.execPath, [vite, 'preview', '--host', '127.0.0.1', '--port', '4184', '--strictPort'], { stdio: 'ignore' });
  const deadline = Date.now() + 15000;
  while (!(await answers())) {
    if (Date.now() > deadline) {
      server.kill();
      throw new Error('vite preview did not start');
    }
    await new Promise((resolve) => setTimeout(resolve, 300));
  }
  browser = await chromium.launch({ channel: 'chrome' });
  page = await browser.newPage({ viewport: { width: 1280, height: 840 } });
});

after(async () => {
  await browser?.close();
  server?.kill();
});

async function open() {
  await page.goto(URL, { waitUntil: 'networkidle' });
  await page.waitForFunction(() => document.querySelector('#store').textContent !== '');
}

test('the header holds no buttons and settings open from the chat pane', async () => {
  await open();
  assert.equal(await page.locator('#titlebar button, #titlebar a, #titlebar input').count(), 0);
  await page.click('#settings-btn');
  assert.equal(await page.locator('#settings').evaluate((dialog) => dialog.open), true);
  assert.equal(await page.evaluate(() => document.activeElement.id), 'stab-model');
});

test('closing settings with Escape returns focus to its button', async () => {
  await open();
  await page.click('#settings-btn');
  await page.keyboard.press('Escape');
  await until(() => !document.querySelector('#settings').open, 'settings did not close');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'settings-btn');
});

test('the settings tabs move with the arrow keys and show one section', async () => {
  await open();
  await page.click('#settings-btn');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'stab-model');
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'stab-updates');
  assert.equal(await page.locator('#spanel-updates').isVisible(), true);
  assert.equal(await page.locator('#spanel-model').isVisible(), false);
  assert.equal(await page.locator('#spanel-store').isVisible(), false);
});

test('an available update offers an in-place install', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-updates');
  await page.click('#check-updates');
  await page.waitForFunction(() => document.querySelector('#update-facts').textContent.includes('0.1.5'));
  assert.equal(await page.locator('#install-update').isVisible(), true);
  assert.equal(await page.locator('#from-release').isVisible(), false);
});

test('the dependency list shows what is missing with the action to take', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-deps');
  await page.waitForFunction(() => document.querySelectorAll('#deps li').length === 3);
  assert.equal(await page.locator('#deps li.missing').count(), 1);
  assert.match(await page.locator('#deps li.missing').textContent(), /llama\.cpp server/);
  assert.equal(await page.locator('#deps li.missing button').textContent(), 'Install llama.cpp server');
});

test('a failed operation is announced and its log can be opened', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-deps');
  await page.click('#deps li.missing button');
  await page.waitForFunction(() => document.querySelector('.toast.error') !== null);
  assert.match(await page.locator('.toast.error .what').textContent(), /did not finish/);
  await page.click('.toast.error .actions button:first-child');
  assert.equal(await page.locator('#notifications').isVisible(), true);
  assert.match(await page.locator('#notifications .op-message').first().textContent(), /unpacking exited with 2/);
  assert.equal(await page.locator('#settings').evaluate((dialog) => dialog.open), false);
  assert.equal(await page.locator('#notifications .op-log').first().isVisible(), true);
});

test('a model download shows its progress in the row and ends as done', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-model');
  await page.click('button[aria-label="Download Qwen3.5 9B"]');
  await page.waitForFunction(() => /Downloading \d+%/.test(document.querySelector('button[aria-label="Download Qwen3.5 9B"]').textContent));
  await page.keyboard.press('Escape');
  await page.waitForFunction(() => document.querySelector('.op[data-state="running"]') !== null);
  assert.match(await page.locator('.op[data-state="running"] .op-title').textContent(), /Download Qwen3\.5 9B/);
  await page.waitForFunction(() => document.querySelector('.op[data-state="done"]') !== null, null, { timeout: 9000 });
  assert.equal(await page.locator('.toast.error').count(), 0);
});

test('saving a store address updates the header', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-store');
  await page.fill('#store-input', 'https://store-example.mybigcommerce.com/');
  await page.click('#store-save');
  await page.waitForFunction(() => document.querySelector('#store-line').textContent.startsWith('Saved'));
  assert.equal(await page.locator('#bridge').textContent(), 'Signed out');
  assert.equal(await page.locator('#store').textContent(), 'store-example.mybigcommerce.com');
});

test('with no store the chat says so and leads to the store settings', async () => {
  await page.goto(`${URL}&nostore=1`, { waitUntil: 'networkidle' });
  await page.waitForFunction(() => !document.querySelector('#model-notice').hidden);
  assert.match(await page.locator('#model-notice').textContent(), /No store is configured/);
  await page.click('#model-notice button');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'stab-store');
  assert.equal(await page.locator('#login-open').isDisabled(), true);
  assert.equal(await page.locator('#login-line').textContent(), 'Save a store address first. The sign-in window opens at that store.');
});

async function openActions() {
  await open();
  await page.waitForFunction(() => document.querySelectorAll('#steps .step').length >= 5);
}

test('a chat turn lists each action while it runs and can be stopped', async () => {
  await open();
  await page.fill('#input', 'Filter the products list to terrarium.');
  await page.click('#send');
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Stop');
  await page.waitForFunction(() => document.querySelector('.turn .turn-list').children.length > 0);
  assert.equal(await page.locator('#send').getAttribute('aria-label'), 'Stop the agent after its current action');
  await page.click('#send');
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Send' && !document.querySelector('#send').disabled, null, { timeout: 15000 });
  assert.match(await page.locator('.turn-foot').textContent(), /^\d+s, \d+ actions?$/);
});

test('a finished turn shows its recorded actions with their numbers and the time taken', async () => {
  await open();
  await page.fill('#input', 'Filter the products list to terrarium.');
  await page.click('#send');
  await page.waitForFunction(() => /\d+s, \d+ actions?/.test(document.querySelector('.turn-foot').textContent), null, { timeout: 15000 });
  assert.match(await page.locator('.turn .step[data-seq="7"] .step-title').textContent(), /Type into a field: typed into "Filter by Keyword"/);
  assert.equal(await page.locator('.turn .step[data-seq]').count(), 3);
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Send');
});

test('each recorded action says whether it can be put back', async () => {
  await openActions();
  await page.click('#steps .step[data-seq="2"] .step-more');
  assert.equal(await page.locator('#steps .step[data-seq="2"] button[aria-label="Revert action #2"]').count(), 1);
  for (const seq of [3, 4, 5]) await page.click(`#steps .step[data-seq="${seq}"] .step-more`);
  assert.match(await page.locator('#steps .step[data-seq="3"] .step-body').textContent(), /Read only/);
  assert.match(await page.locator('#steps .step[data-seq="4"] .step-body').textContent(), /Cannot be put back/);
  assert.match(await page.locator('#steps .step[data-seq="5"] .step-body').textContent(), /nothing to undo/);
  assert.equal(await page.locator('#steps .step[data-seq="3"] button, #steps .step[data-seq="4"] button, #steps .step[data-seq="5"] button').filter({ hasText: /Revert|Apply/ }).count(), 0);
});

test('putting an action back records it, and putting that back applies it again', async () => {
  await openActions();
  await page.click('#steps .step[data-seq="2"] .step-more');
  await page.click('#steps .step[data-seq="2"] button[aria-label="Revert action #2"]');
  await page.waitForFunction(() => document.querySelector('#steps .step[data-seq="2"] button[aria-label="Apply again action #2"]') !== null);
  assert.match(await page.locator('.toast .what').first().textContent(), /Put back/);
  assert.equal(await page.locator('#steps .step[data-seq="6"]').count(), 0);
  const timeline = await page.locator('#steps .step[data-seq="2"] .timeline').textContent();
  assert.match(timeline, /Action #2: typed into "Filter by Keyword"/);
  assert.match(timeline, /Reverted: put back what action 2 changed/);
  assert.match(await page.locator('#steps .step[data-seq="2"] .revert').textContent(), /Currently put back/);
  await page.click('#steps .step[data-seq="2"] button[aria-label="Apply again action #2"]');
  await page.waitForFunction(() => document.querySelector('#steps .step[data-seq="2"] .step-main .tag')?.textContent === 'Applied again');
  assert.equal(await page.locator('#steps .step[data-seq="2"] .revert button').textContent(), 'Revert');
  assert.match(await page.locator('#steps .step[data-seq="2"] .step-main .tag').textContent(), /Applied again/);
  assert.match(await page.locator('#steps .step[data-seq="2"] .timeline').textContent(), /Reverted, then applied again/);
  assert.equal(await page.locator('.toast.error').count(), 0);
});

test('a signed-in store shows as connected', async () => {
  await open();
  await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Connected');
});

test('a signed-out store says so and leads to the sign-in', async () => {
  await page.goto(`${URL}&signedout=1`, { waitUntil: 'networkidle' });
  await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Signed out');
  assert.match(await page.locator('#model-notice').textContent(), /signed out of your store/);
  await page.click('#model-notice button');
  assert.equal(await page.evaluate(() => document.activeElement.id), 'stab-store');
  await page.click('#login-done');
  await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Connected');
});

test('an action over a second shows its time in seconds', async () => {
  await open();
  await page.fill('#input', 'Filter the products list to terrarium.');
  await page.click('#send');
  await page.waitForFunction(() => /\d+s, \d+ actions?/.test(document.querySelector('.turn-foot').textContent), null, { timeout: 15000 });
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Send');
  const times = await page.locator('.turn .step-time').allTextContents();
  assert.ok(times.includes('900ms') || times.includes('1.6s'), `no short action time in ${times}`);
  assert.equal(times.includes('16s'), false);
});

test('the window uses the dark logo and its colours', async () => {
  await open();
  assert.equal(await page.locator('#titlebar img.logo').evaluate((img) => img.complete && img.naturalWidth > 0), true);
  const colour = (selector, property) => page.locator(selector).first().evaluate((node, name) => getComputedStyle(node)[name], property);
  assert.equal(await colour('body', 'backgroundColor'), 'rgb(18, 17, 24)');
  assert.equal(await colour('#send', 'backgroundColor'), 'rgb(75, 61, 245)');
  assert.equal(await colour('#send', 'color'), 'rgb(255, 255, 255)');
});

test('the store, connection and model sit in a status bar at the bottom, as plain text', async () => {
  await open();
  assert.equal(await page.locator('#titlebar #store, #titlebar #bridge, #titlebar #model-chip').count(), 0);
  assert.equal(await page.locator('#statusbar #store, #statusbar #bridge, #statusbar #model-chip').count(), 3);
  assert.equal(await page.locator('#statusbar button').count(), 0);
  const borders = await page.locator('#statusbar span').evaluateAll((nodes) => nodes.map((node) => getComputedStyle(node).borderTopWidth));
  assert.deepEqual([...new Set(borders)], ['0px']);
  const bar = await page.locator('#statusbar').boundingBox();
  assert.equal(Math.round(bar.y + bar.height), 840);
});

const actionCards = () => page.locator('#steps .step').count();

test('the left pane lists chats, and a chat shows only its own actions', async () => {
  await openActions();
  assert.equal(await actionCards(), 5);
  await page.click('#new-chat');
  await page.waitForFunction(() => document.querySelectorAll('#steps .step').length === 0);
  assert.equal(await page.locator('#counts').textContent(), '');
  assert.equal(await page.locator('#chat-list li').count(), 2);
  await page.click('#tab-chats');
  await page.click('#chat-list li:nth-child(2) button');
  await page.waitForFunction(() => document.querySelectorAll('#steps .step').length === 5);
  assert.match(await page.locator('#messages').textContent(), /Show me the products/);
});

test('the chat list has its own new chat button, and an unused chat is not doubled', async () => {
  await openActions();
  await page.click('#tab-chats');
  await page.click('#new-chat-in-list');
  await page.click('#new-chat-in-list');
  await page.waitForFunction(() => document.querySelectorAll('#chat-list li').length === 2);
  assert.equal(await page.locator('#chat-list li:first-child button').getAttribute('aria-current'), 'true');
  assert.match(await page.locator('#messages').textContent(), /Connected to your store/);
});

test('a sent message names the chat and gives it the actions of that turn', async () => {
  await openActions();
  await page.click('#new-chat');
  await page.fill('#input', 'Filter the products list to terrarium.');
  await page.click('#send');
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Stop');
  assert.equal(await page.locator('#new-chat').isDisabled(), true);
  await page.waitForFunction(() => document.querySelectorAll('#steps .step').length === 3, null, { timeout: 15000 });
  await page.click('#tab-chats');
  assert.match(await page.locator('#chat-list li:first-child').textContent(), /Filter the products list to terrarium\.\s*3 actions/);
});

test('notifications drop down beside settings and can be dismissed', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-deps');
  await page.click('#deps li.missing button');
  await page.waitForFunction(() => document.querySelector('.toast.error') !== null, null, { timeout: 8000 });
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#notifications').isVisible(), false);
  await page.click('#notifications-btn');
  assert.equal(await page.locator('#notifications').isVisible(), true);
  assert.equal(await page.locator('#ops .op').count(), 1);
  await page.click('#ops .op button[aria-label^="Dismiss"]');
  assert.equal(await page.locator('#ops .op').count(), 0);
  assert.equal(await page.locator('#ops-empty').isVisible(), true);
  assert.equal(await page.locator('#ops-active').textContent(), '');
  await page.keyboard.press('Escape');
  assert.equal(await page.locator('#notifications').isVisible(), false);
});

test('active states are blue-violet and inactive ones grey', async () => {
  await page.goto(`${URL}&signedout=1`, { waitUntil: 'networkidle' });
  await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Signed out');
  const colour = (selector, name) => page.locator(selector).first().evaluate((node, property) => getComputedStyle(node)[property], name);
  assert.equal(await colour('#bridge', 'color'), 'rgb(125, 129, 148)');
  await open();
  await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Connected');
  assert.equal(await colour('#bridge', 'color'), 'rgb(157, 140, 255)');
  assert.equal(await colour('#send', 'backgroundColor'), 'rgb(75, 61, 245)');
});

test('on macOS the title sits level with the window buttons, in a 28px bar', async () => {
  await open();
  await page.waitForFunction(() => document.body.classList.contains('macos'));
  const bar = await page.locator('#titlebar').boundingBox();
  assert.equal(Math.round(bar.height), 28);
  for (const selector of ['#titlebar .brand', '#titlebar .logo']) {
    const box = await page.locator(selector).boundingBox();
    assert.ok(Math.abs(box.y + box.height / 2 - 14) <= 1, `${selector} is centred at ${box.y + box.height / 2}`);
  }
});

test('no model row claims more or less than another', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-model');
  await page.waitForFunction(() => document.querySelectorAll('#model-list .choice').length > 1);
  assert.doesNotMatch(await page.locator('#model-list').textContent(), /tested|chat test|Passed|Failed/i);
});

test('Ollama models set up on this computer are listed, and one that cannot call tools is not selectable', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-model');
  await page.waitForFunction(() => document.querySelectorAll('#model-list .choice').length > 7);
  assert.match(await page.locator('#model-list').textContent(), /Ollama on this computer/);
  assert.equal(await page.locator('#model-list input[value="ollama-local:qwen3:4b"]').isDisabled(), false);
  assert.equal(await page.locator('#model-list input[value="ollama-local:qwen2.5vl:7b"]').isDisabled(), true);
  assert.match(await page.locator('#model-list .choice.disabled').textContent(), /no tool support/);
  await page.locator('#model-list input[value="ollama-local:qwen3:4b"]').check();
  await page.waitForFunction(() => document.querySelector('#model-chip').textContent === 'qwen3:4b, loaded');
  assert.match(await page.locator('#model-current').textContent(), /Ollama on this computer/);
  assert.match(await page.locator('#ollama-line').textContent(), /answers at http:\/\/127\.0\.0\.1:11434/);
});

test('Ollama Cloud lists its models once an API key is saved, and the key is not shown again', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-model');
  assert.match(await page.locator('#model-list').textContent(), /Save an API key below/);
  await page.fill('#ollama-key', 'test-key');
  await page.click('#ollama-key-save');
  await page.waitForFunction(() => document.querySelector('#model-list input[value="ollama-cloud:glm-5.4"]') !== null);
  assert.equal(await page.locator('#ollama-key').inputValue(), '');
  assert.match(await page.locator('#ollama-line').textContent(), /key saved/);
  await page.locator('#model-list input[value="ollama-cloud:glm-5.4"]').check();
  await page.waitForFunction(() => document.querySelector('#model-chip').textContent === 'glm-5.4, loaded');
  assert.match(await page.locator('#model-current').textContent(), /Ollama Cloud/);
});

test('an Ollama Cloud model with no key says so before a turn is sent', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-model');
  await page.fill('#ollama-key', 'test-key');
  await page.click('#ollama-key-save');
  await page.waitForFunction(() => document.querySelector('#model-list input[value="ollama-cloud:glm-5.4"]') !== null);
  await page.fill('#ollama-key', '');
  await page.click('#ollama-key-save');
  await page.waitForFunction(() => document.querySelector('#model-list input[value="ollama-cloud:glm-5.4"]') === null);
  assert.match(await page.locator('#ollama-line').textContent(), /No Ollama Cloud key saved/);
});

test('the run viewer opens reports, the run log and assets inside the window', async () => {
  await open();
  await page.waitForFunction(() => document.querySelector('#model-chip').textContent !== '');
  await page.click('#view-tab-report');
  await page.waitForFunction(() => !document.querySelector('#report-frame').hidden);
  assert.equal(await page.locator('#report-frame').getAttribute('src').then((src) => src.startsWith('data:text/html')), true);
  await page.click('#report-md-btn');
  await page.waitForFunction(() => !document.querySelector('#report-md').hidden);
  assert.match(await page.locator('#report-md').textContent(), /Run 2026-12-17-182600-run/);
  assert.equal(await page.locator('#report-md table tbody tr').count(), 4);
  await page.click('#view-tab-log');
  await page.waitForFunction(() => document.querySelectorAll('#run-log .run-card').length === 5);
  assert.match(await page.locator('#run-log').textContent(), /timeout: "Saved" did not appear/);
  await page.click('#view-tab-assets');
  await page.waitForFunction(() => document.querySelectorAll('#asset-grid .asset-card').length === 5);
  assert.match(await page.locator('#assets-summary').textContent(), /5 files/);
  await page.locator('#asset-grid .asset-card', { hasText: 'mock-frame.jpg' }).click();
  await page.waitForFunction(() => document.querySelector('#asset-view').open);
  assert.equal(await page.locator('#asset-view img').getAttribute('src'), 'mock-frame.jpg');
  await page.click('#asset-view-close');
  await page.waitForFunction(() => !document.querySelector('#asset-view').open);
});

test('the run viewer reads a text asset without leaving the app', async () => {
  await open();
  await page.click('#view-tab-assets');
  await page.waitForFunction(() => document.querySelectorAll('#asset-grid .asset-card').length === 5);
  await page.locator('#asset-grid .asset-card', { hasText: 'audit.jsonl' }).click();
  await page.waitForFunction(() => document.querySelector('#asset-view pre') !== null);
  assert.match(await page.locator('#asset-view pre').textContent(), /"tool":"goto"/);
  await page.click('#asset-view-close');
});

test('the video tab says when a run has no video yet', async () => {
  await open();
  await page.click('#view-tab-video');
  await page.waitForFunction(() => !document.querySelector('#video-empty').hidden);
  assert.match(await page.locator('#video-empty').textContent(), /no video yet/i);
});

test('an Ollama Cloud model that does not report tool support cannot be chosen', async () => {
  await open();
  await page.click('#settings-btn');
  await page.click('#stab-model');
  await page.fill('#ollama-key', 'test-key');
  await page.click('#ollama-key-save');
  await page.waitForFunction(() => document.querySelector('#model-list input[value="ollama-cloud:capability-unknown"]') !== null);
  const input = page.locator('#model-list input[value="ollama-cloud:capability-unknown"]');
  assert.equal(await input.isDisabled(), true);
  assert.match(await page.locator('#model-list .choice').filter({ has: page.locator('input[value="ollama-cloud:capability-unknown"]') }).textContent(), /tool support unknown/);
});

test('an update with no download for this platform says so and offers the release page', async () => {
  await page.goto(`${URL}&noasset=1`, { waitUntil: 'networkidle' });
  await page.waitForFunction(() => document.querySelector('#store').textContent !== '');
  await page.click('#settings-btn');
  await page.click('#stab-updates');
  await page.click('#check-updates');
  await page.waitForFunction(() => document.querySelector('#update-facts').textContent.includes('0.1.5'));
  assert.match(await page.locator('#update-line').textContent(), /no download for this platform/);
  assert.equal(await page.locator('#from-release').isVisible(), true);
  assert.equal(await page.locator('#install-update').isVisible(), false);
});

test('a chat card refreshes its revert control after a revert', async () => {
  await open();
  await page.fill('#input', 'Filter the products list to terrarium.');
  await page.click('#send');
  await page.waitForFunction(() => document.querySelectorAll('.turn .step[data-seq="7"]').length === 1, null, { timeout: 15000 });
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Send', null, { timeout: 15000 });
  await page.click('.turn .step[data-seq="7"] .step-more');
  await page.click('.turn .step[data-seq="7"] button[aria-label="Revert action #7"]');
  await page.waitForFunction(() => document.querySelector('.turn .step[data-seq="7"] .revert button')?.textContent === 'Apply again', null, { timeout: 5000 });
  assert.match(await page.locator('.turn .step[data-seq="7"] .revert').textContent(), /Currently put back/);
  await page.waitForFunction(() => document.querySelector('#send').textContent === 'Send');
});
