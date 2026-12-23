#!/usr/bin/env node
/**
 * Make docs/media/mcp-tour.gif: the tool calls an agent sends, beside real
 * screenshots of the control panel pages those calls open.
 *
 *   node scripts/record-mcp.mjs
 *
 * The screenshots are the ones the repository already holds: the last frame of
 * docs/media/filter-products.gif and the page inventory under docs/features.
 * Needs `npm install` in app/ (for Playwright) and ffmpeg.
 */
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';

const root = join(import.meta.dirname, '..');
const { chromium } = await import(join(root, 'app/node_modules/playwright/index.mjs'));
const work = mkdtempSync(join(tmpdir(), 'bcm-mcp-'));
const filtered = join(work, 'filtered.png');
execFileSync('ffmpeg', ['-y', '-v', 'error', '-sseof', '-0.5', '-i', join(root, 'docs/media/filter-products.gif'), '-update', '1', '-frames:v', '1', filtered]);

const shot = (file) => `data:image/${file.endsWith('png') ? 'png' : 'jpeg'};base64,${readFileSync(file).toString('base64')}`;
const images = join(root, 'docs/features/features/images');
const STEPS = [
  { tool: 'bc_goto', args: '{ "path": "/manage/products" }', result: 'went to products', page: filtered },
  { tool: 'bc_type', args: '{ "text": "Filter by Keyword", "value": "sample" }', result: 'typed into "Filter by Keyword"', page: filtered },
  { tool: 'bc_click', args: '{ "text": "Filter" }', result: 'products matching "sample" listed', page: filtered },
  { tool: 'bc_goto', args: '{ "path": "/manage/orders" }', result: 'went to orders', page: join(images, 'orders/orders.jpg') },
  { tool: 'bc_goto', args: '{ "path": "/manage/customers" }', result: 'went to customers', page: join(images, 'customers/customers.jpg') },
  { tool: 'bc_session', args: '{ "action": "stop" }', result: 'report.html, report.md, video.mp4', page: join(images, 'customers/customers.jpg') },
];

const logo = readFileSync(join(root, 'app/public/logo.svg'), 'utf8').replace('<svg ', '<svg width="22" height="22" ');
// The frame is the screenshot's own shape (1440x900 at 720px wide is 450px
// tall), so neither side is left with a blank band.
const frame = (upTo) => `<body style="margin:0;width:1100px;height:450px;display:flex;background:#121118;color:#edeff3;font:13px/1.45 ui-monospace,Menlo,monospace">
<div style="width:380px;padding:16px;box-sizing:border-box;border-right:1px solid #2b2a37">
  <div style="display:flex;gap:8px;align-items:center;font:600 14px system-ui;margin-bottom:14px">${logo}Any MCP agent</div>
  ${STEPS.slice(0, upTo + 1).map((s, i) => `<div style="margin-bottom:10px;opacity:${i === upTo ? 1 : 0.55}">
    <div style="color:#9d8cff">${s.tool} <span style="color:#b1b8c5">${s.args}</span></div>
    <div style="color:#7d8194">&#10003; ${s.result}</div></div>`).join('')}
</div>
<div style="flex:1;overflow:hidden;background:#fff"><img src="${shot(STEPS[upTo].page)}" style="width:100%;height:100%;object-fit:cover;object-position:top left;display:block"></div>
</body>`;

const browser = await chromium.launch({ channel: 'chrome' });
const page = await browser.newPage({ viewport: { width: 1100, height: 450 } });
for (let i = 0; i < STEPS.length; i += 1) {
  await page.setContent(frame(i), { waitUntil: 'load' });
  await page.screenshot({ path: join(work, `frame-${String(i + 1).padStart(3, '0')}.png`) });
}
await browser.close();
const target = join(root, 'docs/media/mcp-tour.gif');
execFileSync('ffmpeg', ['-y', '-v', 'error', '-framerate', '2/3', '-i', join(work, 'frame-%03d.png'), '-vf', 'fps=2,scale=900:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=96[p];[b][p]paletteuse=dither=bayer:bayer_scale=3', '-loop', '0', target]);
console.log(target);
