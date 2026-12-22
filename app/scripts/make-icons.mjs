#!/usr/bin/env node
/**
 * Make every app icon from public/logo.svg, the one source of the logo.
 *
 *   node scripts/make-icons.mjs
 *
 * macOS icons leave a margin around the shape, so the logo is drawn at 824 of
 * 1024 before `tauri icon` cuts the sizes.
 */
import { execFileSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { chromium } from 'playwright';

const logo = readFileSync('public/logo.svg', 'utf8').replace('<svg ', '<svg width="824" height="824" ');
const work = mkdtempSync(join(tmpdir(), 'bcm-icons-'));
const source = join(work, 'source.png');
const browser = await chromium.launch({ channel: 'chrome' });
const page = await browser.newPage({ viewport: { width: 1024, height: 1024 } });
await page.setContent(`<body style="margin:0;display:grid;place-items:center;height:1024px">${logo}</body>`);
await page.screenshot({ path: source, omitBackground: true });
await browser.close();
execFileSync('npx', ['tauri', 'icon', source, '-o', join(work, 'out')], { stdio: 'ignore' });
for (const name of ['icon.icns', 'icon.ico', 'icon.png']) copyFileSync(join(work, 'out', name), join('src-tauri/icons', name));
for (const name of readdirSync('src-tauri/icons/icon.iconset')) {
  const size = Number(name.match(/icon_(\d+)x/)[1]) * (name.includes('@2x') ? 2 : 1);
  execFileSync('sips', ['-z', size, size, source, '--out', join('src-tauri/icons/icon.iconset', name)].map(String), { stdio: 'ignore' });
}
for (const name of readdirSync('src-tauri/icons/ico-tmp')) {
  const size = Number.parseInt(name, 10);
  execFileSync('sips', ['-z', size, size, source, '--out', join('src-tauri/icons/ico-tmp', name)].map(String), { stdio: 'ignore' });
}
console.log('icons written to src-tauri/icons');
