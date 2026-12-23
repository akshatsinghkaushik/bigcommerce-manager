#!/usr/bin/env node
/**
 * Record the app's window as GIFs, from the built app in mock mode.
 *
 *   node scripts/record-gifs.mjs <scene> [--keep]
 *   node scripts/record-gifs.mjs all
 *
 * Needs `npx vite build` to have been run and ffmpeg. Frames come from
 * Playwright screenshots of the real markup and the real styles, so a GIF
 * shows what ships. Each scene is named after the changelog entry it belongs
 * to and lands in docs/media/changelog/. The tour lands in docs/media/app/.
 */
import { chromium } from 'playwright';
import { execFileSync, spawn } from 'node:child_process';
import { mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const PORT = '4183';
const BASE = `http://127.0.0.1:${PORT}/?mock=1`;
const W = 1280;
const H = 840;
const CHANGELOG_OUT = '../docs/media/changelog';

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

const SCENES = {
  async 'store-setup'(page, shot) {
    await page.goto(`${BASE}&nostore=1`, { waitUntil: 'networkidle' });
    await page.waitForFunction(() => !document.querySelector('#model-notice').hidden);
    await shot();
    await page.click('#model-notice button');
    await page.waitForTimeout(500);
    await shot();
    await page.fill('#store-input', 'store-example.mybigcommerce.com');
    await shot();
    await page.click('#store-save');
    await page.waitForFunction(() => document.querySelector('#store-line').textContent.startsWith('Saved'));
    await shot();
  },
  async 'agent-trail'(page, shot) {
    await page.fill('#input', 'Go to products, filter to terrarium and tell me which products remain.');
    await page.click('#send');
    for (let frame = 0; frame < 9; frame += 1) {
      await wait(500);
      await shot();
    }
  },
  async 'put-an-action-back'(page, shot) {
    await page.click('#steps .step[data-seq="2"] .step-more');
    await page.waitForTimeout(400);
    await shot();
    await page.click('#steps .step[data-seq="2"] button[aria-label="Revert action #2"]');
    await page.waitForFunction(() => document.querySelector('#steps .step[data-seq="2"] .revert button')?.textContent === 'Apply again');
    await page.waitForTimeout(400);
    await shot();
    await page.click('#steps .step[data-seq="2"] button[aria-label="Apply again action #2"]');
    await page.waitForFunction(() => document.querySelector('#steps .step[data-seq="2"] .step-main .tag')?.textContent === 'Applied again');
    await page.waitForTimeout(400);
    await shot();
  },
  async settings(page, shot) {
    await page.click('#settings-btn');
    await page.waitForTimeout(500);
    await shot();
    await page.click('#stab-updates');
    await page.click('#check-updates');
    await page.waitForFunction(() => document.querySelector('#update-facts').textContent.includes('0.1.5'));
    await shot();
    await page.click('#stab-deps');
    await page.waitForTimeout(300);
    await shot();
  },
  async operations(page, shot) {
    await page.click('#settings-btn');
    await page.click('#stab-model');
    await page.click('button[aria-label="Download Qwen3.5 9B"]');
    await page.keyboard.press('Escape');
    await page.click('#notifications-btn');
    await page.waitForTimeout(1800);
    await shot();
    await page.waitForTimeout(2400);
    await shot();
  },
  async models(page, shot) {
    await page.click('#settings-btn');
    await page.click('#stab-model');
    await page.waitForTimeout(400);
    await shot();
    await page.click('[id="model-qwen3.5-4b"]');
    await page.waitForFunction(() => document.querySelector('#model-chip').textContent.includes('Qwen3.5 4B'));
    await shot();
    await page.click('[id="model-qwen2.5-7b-instruct"]');
  },
  async ollama(page, shot) {
    await page.click('#settings-btn');
    await page.click('#stab-model');
    await page.waitForFunction(() => document.querySelectorAll('#model-list .choice').length > 6);
    await page.locator('#model-list input[value="ollama-local:qwen3:4b"]').scrollIntoViewIfNeeded();
    await page.waitForTimeout(300);
    await shot();
    await page.locator('#model-list input[value="ollama-local:qwen3:4b"]').check();
    await page.waitForFunction(() => document.querySelector('#model-chip').textContent.includes('qwen3:4b'));
    await page.waitForTimeout(300);
    await shot();
    await page.fill('#ollama-key', 'demo-key');
    await page.click('#ollama-key-save');
    await page.waitForFunction(() => document.querySelector('#model-list input[value="ollama-cloud:glm-5.4"]') !== null);
    await page.locator('#model-list input[value="ollama-cloud:glm-5.4"]').scrollIntoViewIfNeeded();
    await page.waitForTimeout(300);
    await shot();
    await page.locator('#model-list input[value="ollama-cloud:glm-5.4"]').check();
    await page.waitForFunction(() => document.querySelector('#model-chip').textContent.includes('glm-5.4'));
    await page.waitForTimeout(300);
    await shot();
  },
  async viewer(page, shot) {
    await page.click('#view-tab-report');
    await page.waitForTimeout(400);
    await shot();
    await page.click('#report-md-btn');
    await page.waitForTimeout(300);
    await shot();
    await page.click('#view-tab-log');
    await page.waitForTimeout(300);
    await shot();
    await page.click('#view-tab-assets');
    await page.waitForTimeout(400);
    await shot();
    await page.locator('#asset-grid .asset-card', { hasText: 'mock-frame.jpg' }).click();
    await page.waitForFunction(() => document.querySelector('#asset-view').open);
    await page.waitForTimeout(300);
    await shot();
    await page.click('#asset-view-close');
  },
  async update(page, shot) {
    await page.click('#settings-btn');
    await page.click('#stab-updates');
    await page.click('#check-updates');
    await page.waitForFunction(() => document.querySelector('#update-facts').textContent.includes('0.1.5'));
    await shot();
    await page.click('#install-update');
    await page.waitForFunction(() => document.querySelector('#update-line').textContent.startsWith('Downloading'));
    await shot();
  },
  async dependencies(page, shot) {
    await page.click('#settings-btn');
    await page.click('#stab-deps');
    await page.waitForTimeout(300);
    await shot();
    await page.click('#deps li.missing button');
    await page.waitForFunction(() => document.querySelector('.toast.error') !== null, null, { timeout: 8000 });
    await page.waitForTimeout(300);
    await shot();
  },
  async 'signed-out'(page, shot) {
    await page.goto(`${BASE}&signedout=1`, { waitUntil: 'networkidle' });
    await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Signed out');
    await shot();
    await page.click('#model-notice button');
    await page.waitForTimeout(400);
    await shot();
    await page.click('#login-done');
    await page.waitForFunction(() => document.querySelector('#bridge').textContent === 'Connected');
    await shot();
  },
  async chats(page, shot) {
    await shot();
    await page.click('#tab-chats');
    await page.click('#new-chat');
    await page.waitForFunction(() => document.querySelectorAll('#chat-list li').length === 2);
    await shot();
    await page.click('#chat-list li:nth-child(2) button');
    await page.click('#tab-actions');
    await page.waitForFunction(() => document.querySelectorAll('#steps .step').length > 0);
    await shot();
  },
  async notifications(page, shot) {
    await page.click('#settings-btn');
    await page.click('#stab-deps');
    await page.click('#deps li.missing button');
    await page.waitForFunction(() => document.querySelector('.toast.error') !== null, null, { timeout: 8000 });
    await page.keyboard.press('Escape');
    await page.click('#notifications-btn');
    await page.waitForTimeout(300);
    await shot();
    await page.click('#ops .op button[aria-label^="Dismiss"]');
    await page.waitForTimeout(300);
    await shot();
  },
  async tour(page, shot) {
    await shot();
    await page.fill('#input', 'Filter the products list to terrarium and tell me which products remain.');
    await page.click('#send');
    await page.waitForTimeout(1500);
    await shot();
    await page.waitForFunction(() => document.querySelector('#send').textContent === 'Send', null, { timeout: 15000 });
    await shot();
    await page.click('#steps .step[data-seq="2"] .step-more');
    await page.click('#steps .step[data-seq="2"] button[aria-label="Revert action #2"]');
    await page.waitForTimeout(900);
    await shot();
    await page.click('#tab-chats');
    await shot();
    await page.click('#settings-btn');
    await page.click('#stab-model');
    await page.waitForTimeout(500);
    await shot();
  },
};

async function main() {
  const wanted = process.argv[2] || 'all';
  const names = wanted === 'all' ? ['tour', ...Object.keys(SCENES).filter((name) => name !== 'tour')] : [wanted];
  for (const name of names) {
    if (!SCENES[name]) {
      console.error(`unknown scene ${name}. Scenes: ${Object.keys(SCENES).join(', ')}`);
      process.exit(2);
    }
  }
  // One frame directory per recorder process, created only once the scenes
  // are valid and removed by the cleanup below.
  const FRAMES_ROOT = mkdtempSync(join(tmpdir(), 'app-gif-frames-'));
  const server = spawn(process.execPath, ['node_modules/vite/bin/vite.js', 'preview', '--host', '127.0.0.1', '--port', PORT, '--strictPort'], { stdio: 'ignore' });
  let browser;
  try {
    await new Promise((resolve) => setTimeout(resolve, 1500));
    browser = await chromium.launch({ channel: 'chrome' });
    for (const name of names) {
      const FRAMES = join(FRAMES_ROOT, name);
      rmSync(FRAMES, { recursive: true, force: true });
      mkdirSync(FRAMES, { recursive: true });
      const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: 1 });
      let count = 0;
      const shot = async () => page.screenshot({ path: join(FRAMES, `frame-${String(++count).padStart(3, '0')}.png`) });
      await page.goto(BASE, { waitUntil: 'networkidle' });
      await page.waitForFunction(() => document.querySelector('#store').textContent !== '' && document.querySelectorAll('#steps .step').length > 0);
      await SCENES[name](page, shot);
      const target = name === 'tour' ? '../docs/media/app/app-tour.gif' : `${CHANGELOG_OUT}/${name}.gif`;
      mkdirSync(CHANGELOG_OUT, { recursive: true });
      execFileSync('ffmpeg', [
        '-y', '-v', 'error',
        '-framerate', '1',
        '-i', join(FRAMES, 'frame-%03d.png'),
        '-vf', `fps=${name === 'tour' || name === 'agent-trail' ? 4 : 2},scale=900:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=bayer:bayer_scale=3`,
        '-loop', '0',
        target,
      ]);
      console.log(`${name}: ${count} frames -> ${target}`);
      await page.close();
    }
  } finally {
    try {
      await browser?.close();
    } finally {
      server.kill();
      rmSync(FRAMES_ROOT, { recursive: true, force: true });
    }
  }
}

await main();
