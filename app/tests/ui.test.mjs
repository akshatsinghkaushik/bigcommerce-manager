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

const until = (condition, message) => {
  page.waitForFunction(condition, null, { timeout: 5000 }).catch((error) => {
    throw new Error(`${message}: ${error.message}`);
  });
};

before(async () => {
  server = spawn('npx', ['vite', 'preview', '--port', '4184', '--strictPort'], { stdio: 'ignore' });
  await new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(new Error('vite preview did not start')), 15000);
    const poll = async () => {
      try {
        const response = await fetch(URL);
        if (response.ok) {
          clearTimeout(timer);
          resolve();
          return;
        }
      } catch {}
      setTimeout(poll, 300);
    };
    poll();
  });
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
  assert.equal(await page.locator('#panel-ops').isVisible(), true);
  assert.match(await page.locator('#panel-ops .op-message').first().textContent(), /unpacking exited with 2/);
  assert.equal(await page.locator('#settings').evaluate((dialog) => dialog.open), false);
  assert.equal(await page.locator('#panel-ops .op-log').first().isVisible(), true);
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
