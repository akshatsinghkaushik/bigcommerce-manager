#!/usr/bin/env node
/**
 * Record the app's UI as GIFs, from the built app in mock mode.
 *
 *   node scripts/record-app-gifs.mjs
 *
 * Needs the preview server (`cd app && npx vite preview --port 4183`) and
 * ffmpeg. Frames come from Playwright screenshots, so the GIFs show the real
 * markup and the real styles, not a mock-up.
 */
import { chromium } from 'playwright';
import { execFileSync } from 'node:child_process';
import { mkdirSync, rmSync } from 'node:fs';
import { join } from 'node:path';

const BASE = process.env.APP_URL || 'http://localhost:4183/?mock=1';
const OUT = '../docs/media/app';
const FRAMES = '/tmp/app-gif-frames';
const W = 1280;
const H = 840;

rmSync(FRAMES, { recursive: true, force: true });
mkdirSync(FRAMES, { recursive: true });
mkdirSync(OUT, { recursive: true });

const browser = await chromium.launch({ channel: 'chrome' });
const page = await browser.newPage({ viewport: { width: W, height: H }, deviceScaleFactor: 2 });
await page.goto(BASE, { waitUntil: 'networkidle' });
await page.waitForTimeout(800);

let frame = 0;
const snap = async () => {
  frame += 1;
  await page.screenshot({ path: join(FRAMES, `${String(frame).padStart(4, '0')}.png`) });
};

await snap();
await page.waitForTimeout(600);

await page.fill('#input', 'Filter the products list to terrarium and tell me which products remain.');
await snap();
await page.click('#send');
await page.waitForTimeout(400);
await snap();
await page.waitForTimeout(1200);
await snap();

await page.click('#settings-btn');
await page.waitForTimeout(500);
await snap();
await page.click('button[aria-label="Download Qwen3.5 9B"]');
await page.waitForTimeout(1500);
await snap();
await page.keyboard.press('Escape');
await page.click('#tab-ops');
await page.waitForTimeout(3500);
await snap();
await browser.close();

execFileSync('ffmpeg', [
  '-y', '-v', 'error',
  '-framerate', '1',
  '-i', join(FRAMES, '%04d.png'),
  '-vf', 'fps=8,scale=900:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=bayer:bayer_scale=3',
  '-loop', '0',
  join(OUT, 'app-tour.gif'),
]);
console.log(`frames: ${frame} -> ${OUT}/app-tour.gif`);
