import { invoke as tauriInvoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { Audit } from './audit.js';

// `?mock=1` renders the app against fixed data, the same convention the other
// desktop apps use. It is what the docs GIFs are recorded from, and what the UI
// smoke test drives, without a native window.
const PARAMS = new URLSearchParams(location.search);
const MOCK = PARAMS.has('mock');

const STORE = 'https://store-g2h5i5tjyh.mybigcommerce.com/manage/products';

const mockLines = () => [
  { seq: 1, at: '2026-12-22T10:00:00Z', tool: 'goto', args: { path: '/manage/products' }, ok: true, summary: 'went to products', url: STORE, undo: { kind: 'location', before: 'https://store-g2h5i5tjyh.mybigcommerce.com/manage/dashboard', after: STORE } },
  { seq: 2, at: '2026-12-22T10:00:04Z', tool: 'type', args: { text: 'Filter by Keyword', value: 'terrarium', submit: false }, ok: true, summary: 'typed into "Filter by Keyword"', url: STORE, undo: { kind: 'text', name: 'Filter by Keyword', before: '', after: 'terrarium' } },
  { seq: 3, at: '2026-12-22T10:00:09Z', tool: 'query', args: { selector: 'table tbody tr' }, ok: true, summary: '2 rows for table tbody tr', url: STORE },
  { seq: 4, at: '2026-12-22T10:00:12Z', tool: 'click', args: { text: 'Save' }, ok: true, summary: 'clicked button "Save"', url: STORE },
  { seq: 5, at: '2026-12-22T10:00:20Z', tool: 'wait', args: { text: 'Saved' }, ok: false, error: 'timeout: "Saved" did not appear', summary: '', url: STORE },
  ...mock.extra,
];

const mockChats = [{ id: 1, title: 'Show me the products', messages: [{ who: 'user', text: 'Show me the products' }, { who: 'agent', text: 'Here they are.' }], actions: [1, 2, 3, 4, 5] }];
let mockActive = 1;

const mockSummary = () => ({
  active: mockActive,
  chats: mockChats.map((c) => ({ id: c.id, title: c.title, actions: c.actions.length })),
  messages: JSON.parse(JSON.stringify(mockChats.find((c) => c.id === mockActive).messages)),
});

const CALLS = [
  { tool: 'bc_goto', args: { path: '/manage/products' }, summary: 'went to products', ms: 900 },
  { tool: 'bc_type', args: { text: 'Filter by Keyword', value: 'terrarium', submit: false }, summary: 'typed into "Filter by Keyword"', ms: 1600 },
  { tool: 'bc_query', args: { selector: 'table tbody tr' }, summary: '2 rows for table tbody tr', ms: 700 },
];

const mock = {
  serverLog: [],
  ops: [],
  models: {},
  extra: [],
  turn: null,
};

// The next action number, counting both the base lines and every revert, so
// sequences never collide.
const nextMockSeq = () => Math.max(5, ...mock.extra.map((line) => line.seq || 0)) + 1;

const CATALOG = [
  { id: 'qwen2.5-7b-instruct', name: 'Qwen2.5 7B Instruct', bytes: 4683074240, licence: 'Apache 2.0', note: 'A local model.', present: true, sizeBytes: 4683074240 },
  { id: 'qwen3.5-4b', name: 'Qwen3.5 4B', bytes: 2740937888, licence: 'Apache 2.0', note: 'A local model.', present: true, sizeBytes: 2740937888 },
  { id: 'qwen3-4b-instruct', name: 'Qwen3 4B Instruct (2507)', bytes: 2497281120, licence: 'Apache 2.0', note: 'A local model.', present: false, sizeBytes: 0 },
  { id: 'ministral-3-3b-instruct', name: 'Ministral 3 3B Instruct', bytes: 2146497824, licence: 'Apache 2.0', note: 'A local model.', present: false, sizeBytes: 0 },
  { id: 'gemma-4-e2b-it', name: 'Gemma 4 E2B', bytes: 3106738272, licence: 'Gemma Terms of Use', note: 'A local model.', present: false, sizeBytes: 0 },
  { id: 'qwen3.5-9b', name: 'Qwen3.5 9B', bytes: 5680522464, licence: 'Apache 2.0', note: 'A local model.', present: false, sizeBytes: 0 },
];

const OLLAMA_LOCAL = [
  { id: 'qwen3:4b', name: 'qwen3:4b', bytes: 2620000000, parameterSize: '4.0B', quantization: 'Q4_K_M', tools: true },
  { id: 'qwen2.5vl:7b', name: 'qwen2.5vl:7b', bytes: 5969245856, parameterSize: '8.3B', quantization: 'Q4_K_M', tools: false },
];
const OLLAMA_CLOUD = [
  { id: 'deepseek-v4.1-flash:1214', name: 'deepseek-v4.1-flash:1214', tools: true },
  { id: 'glm-5.4', name: 'glm-5.4', tools: true },
  { id: 'capability-unknown', name: 'capability-unknown', tools: null },
];
const mockOllama = () => ({
  local: {
    reachable: !mock.models.localDown,
    base: 'http://127.0.0.1:11434',
    models: mock.models.localDown ? [] : OLLAMA_LOCAL,
    error: mock.models.localDown ? 'Ollama is not answering at http://127.0.0.1:11434' : null,
  },
  cloud: {
    reachable: Boolean(mock.models.key) && !mock.models.cloudDown,
    base: 'https://ollama.com/v1',
    keySet: Boolean(mock.models.key),
    models: mock.models.key && !mock.models.cloudDown ? OLLAMA_CLOUD : [],
    error: !mock.models.key ? 'Add an Ollama Cloud API key' : mock.models.cloudDown ? 'Ollama Cloud did not answer' : null,
  },
});
const mockActiveModel = () => {
  const id = mock.models.active || 'qwen2.5-7b-instruct';
  const ollama = mockOllama();
  const local = id.startsWith('ollama-local:') ? ollama.local.models.find((m) => `ollama-local:${m.id}` === id) : null;
  if (local) {
    return { ...local, id, provider: 'ollama-local', providerLabel: 'Ollama on this computer', sizeBytes: local.bytes, licence: '', note: 'Served by Ollama on this computer.', present: true, reachable: ollama.local.reachable, error: ollama.local.error };
  }
  const cloudId = id.startsWith('ollama-cloud:') ? id.slice('ollama-cloud:'.length) : null;
  const cloud = cloudId !== null ? (OLLAMA_CLOUD.find((m) => m.id === cloudId) || { id: cloudId, name: cloudId, tools: null }) : null;
  if (cloud) {
    return { ...cloud, id, provider: 'ollama-cloud', providerLabel: 'Ollama Cloud', bytes: 0, sizeBytes: 0, parameterSize: '', quantization: '', licence: '', note: 'Served by Ollama Cloud.', present: true, reachable: ollama.cloud.reachable, error: ollama.cloud.error };
  }
  const entry = CATALOG.find((m) => m.id === id) || CATALOG[0];
  return { ...entry, provider: 'llama.cpp', providerLabel: 'llama.cpp on this computer', tools: true, present: mock.models[entry.id] ?? entry.present, sizeBytes: (mock.models[entry.id] ?? entry.present) ? entry.bytes : 0 };
};
const mockStatus = () => {
  const active = mockActiveModel();
  return {
    active,
    catalog: CATALOG.map((m) => ({ ...m, provider: 'llama.cpp', providerLabel: 'llama.cpp on this computer', tools: true, present: mock.models[m.id] ?? m.present })),
    serverInstalled: true,
    serverPath: '/Users/you/Library/Application Support/bigcommerce-manager/llama.cpp/llama-server',
    running: Boolean(mock.models.running),
    reachable: Boolean(mock.models.running),
    endpoint: 'http://127.0.0.1:8081/v1',
    log: mock.serverLog,
    ollama: mockOllama(),
  };
};

const mockLive = () => ({
  run: '2026-12-17-182600-run',
  dir: '/Users/you/.local/share/bigcommerce-manager/sessions/2026-12-17-182600-run',
  frame: '/mock-frame.jpg',
  steps: mockLines(),
  counts: { events: mockLines().length, failed: 0 },
});

const mockMarkdown = `# Run 2026-12-17-182600-run

- store: https://store-g2h5i5tjyh.mybigcommerce.com
- started: 2026-12-17T18:26:00Z
- outcome: 5 steps, 1 failed

## Steps

| # | at | action | page | summary |
|---|---|---|---|---|
| 1 | 18:26:00Z | goto | products | went to products |
| 2 | 18:26:04Z | type | products | typed into "Filter by Keyword" |
| 3 | 18:26:09Z | query | products | 2 rows for table tbody tr |
| 5 | 18:26:20Z | wait | products | timeout |

## Network

\`\`\`
GET /manage/products 200 575ms
GET /manage/microapps/ng-products 200 500ms
\`\`\`
`;
const mockReportHtml = 'data:text/html,' + encodeURIComponent(`<!doctype html><html><head><meta charset="utf-8"><style>body{margin:0;background:#121118;color:#edeff3;font:14px/1.5 system-ui;padding:20px}h1{font-size:17px;margin:0 0 4px}p.sub{color:#b1b8c5;margin:0 0 16px;font-size:12px}.stats{display:flex;gap:18px;list-style:none;padding:0;margin:0 0 16px}.stats b{display:block;font-size:20px}.stats span{font-size:11px;color:#b1b8c5}section{background:#191822;border:1px solid #2b2a37;border-radius:10px;padding:12px;margin-bottom:8px}section b{font-size:13px}section small{display:block;color:#b1b8c5;margin-top:2px}.bad{color:#ff8a80}h2{font-size:13px;margin:16px 0 8px}</style></head><body><h1>Control panel run</h1><p class="sub">store-g2h5i5tjyh.mybigcommerce.com, started 2026-12-17T18:26:00Z</p><ul class="stats"><li><b>5</b><span>steps</span></li><li><b>4</b><span>changes</span></li><li><b class="bad">1</b><span>failed</span></li></ul><h2>Timeline</h2><section><b>goto</b><small>went to products</small></section><section><b>type</b><small>typed into "Filter by Keyword"</small></section><section><b>query</b><small>2 rows for table tbody tr</small></section><section class="bad"><b>wait</b><small>timeout: "Saved" did not appear</small></section></body></html>`);
const mockArtifacts = () => {
  const steps = mockLines().map((line, index) => ({
    ...line,
    ms: line.tool === 'goto' ? 3753 : 700,
    section: 'products',
    screenshot: index === 0 ? 'mock-frame.jpg' : undefined,
    network: line.tool === 'goto' ? [{ kind: 'Document', method: 'GET', path: '/manage/products', status: 200, ms: 575 }] : [],
  }));
  return {
    dir: mockLive().dir,
    name: mockLive().run,
    base: '',
    report: mockReportHtml,
    reportHtml: '/run/report.html',
    reportMd: '/run/report.md',
    markdown: mockMarkdown,
    video: null,
    videoRel: null,
    session: { label: 'run', startedAt: '2026-12-17T18:26:00Z' },
    files: [
      { name: 'report.html', bytes: 5132, kind: 'report' },
      { name: 'report.md', bytes: 3523, kind: 'report' },
      { name: 'audit.jsonl', bytes: 1720, kind: 'log' },
      { name: 'session.json', bytes: 64, kind: 'log' },
      { name: 'mock-frame.jpg', bytes: 30218, kind: 'image' },
    ],
    steps,
  };
};
const mockRunText = (name) => {
  if (name === 'report.md') return mockMarkdown;
  if (name === 'audit.jsonl') return mockLines().map((line) => JSON.stringify(line)).join('\n');
  if (name === 'session.json') return JSON.stringify({ label: 'run', startedAt: '2026-12-17T18:26:00Z' }, null, 2);
  return `${name}: sample run file`;
};

const mockInvoke = async (name, args = {}) => {
  if (name === 'boot') {
    mock.store = mock.store === undefined ? (PARAMS.has('nostore') ? null : 'https://store-g2h5i5tjyh.mybigcommerce.com') : mock.store;
    return {
      store: mock.store,
      signedIn: Boolean(mock.store) && !PARAMS.has('signedout'),
      tools: 24,
      model: mockStatus(),
      live: mockLive(),
      version: '0.1.4',
    };
  }
  if (name === 'live_state') return mockLive();
  if (name === 'chats_list') return mockSummary();
  if (name === 'chat_create') {
    const empty = mockChats.find((c) => !c.messages.length && !c.actions.length);
    if (empty) mockActive = empty.id;
    else {
      mockActive = mockChats.length + 1;
      mockChats.unshift({ id: mockActive, title: 'New chat', messages: [], actions: [] });
    }
    return mockSummary();
  }
  if (name === 'chat_select') { mockActive = args.id; return mockSummary(); }
  if (name === 'chat_actions') {
    const mine = [...mockChats.find((c) => c.id === mockActive).actions];
    const lines = mockLines().filter((line) => {
      const takes = mine.includes(line.seq) || mine.includes(line.reverts);
      if (takes && !mine.includes(line.seq)) mine.push(line.seq);
      return takes;
    });
    return { lines: lines.map((line) => ({ ...line, run: mockLive().dir })), run: mockLive().dir };
  }
  if (name === 'mcp_tools') return [{ name: 'bc_type', title: 'Type into a field' }, { name: 'bc_query', title: 'Read a table' }, { name: 'bc_click', title: 'Click' }, { name: 'bc_page', title: 'Read the page' }];
  if (name === 'turn_state') return JSON.parse(JSON.stringify(mock.turn || { running: false, thinking: false, calls: [], stopping: false }));
  if (name === 'agent_cancel') { mock.turn = { ...mock.turn, stopping: true }; return null; }
  if (name === 'chat_revert') {
    const seq = nextMockSeq();
    args = { args };
    const target = mockLines().find((line) => line.seq === args.args.seq);
    const undo = target?.undo ? { ...target.undo, before: target.undo.after, after: target.undo.before } : undefined;
    const call = { seq, at: '2026-12-22T10:05:00Z', tool: 'revert', args: args.args, ok: true, reverts: args.args.seq, summary: `put back what action ${args.args.seq} changed`, url: target?.url, undo };
    let head = args.args.seq;
    for (let guard = 0; guard < 20; guard += 1) {
      const newest = mockLines().filter((line) => line.tool === 'revert' && line.ok && line.reverts === head && line.seq > head).map((line) => line.seq).pop();
      if (!newest) break;
      head = newest;
    }
    if (!target?.undo) Object.assign(call, { ok: false, error: 'not_revertible: that action did not change a value that can be put back', summary: '' });
    else if (head !== args.args.seq) Object.assign(call, { ok: false, error: 'not_the_newest: that action was already put back. Revert the newest one instead.', summary: '' });
    mock.extra.push(call);
    return { ok: call.ok, text: JSON.stringify({ error: call.error, summary: call.summary }) };
  }
  if (name === 'artifacts') return mockArtifacts();
  if (name === 'run_text') return mockRunText(args.name);
  if (name === 'model_status_command') return mockStatus();
  if (name === 'agent_message') {
    const chat = mockChats.find((c) => c.id === mockActive);
    if (chat.title === 'New chat') chat.title = args.text;
    chat.messages.push({ who: 'user', text: args.text });
    mock.turn = { running: true, thinking: true, calls: [], stopping: false };
    const done = new Promise((resolve) => {
      let index = 0;
      const next = () => {
        if (mock.turn.stopping) {
          mock.turn = { ...mock.turn, running: false, thinking: false };
          resolve(CALLS.slice(0, index));
          return;
        }
        if (index === CALLS.length) {
          mock.turn = { ...mock.turn, running: false, thinking: false };
          resolve(CALLS);
          return;
        }
        mock.turn = { ...mock.turn, thinking: false, calls: [...mock.turn.calls, { ...CALLS[index], ok: true }] };
        const call = CALLS[index];
        mock.extra.push({
          seq: nextMockSeq(),
          at: '2026-12-22T10:01:00Z',
          tool: call.tool.replace(/^bc_/, ''),
          args: call.args,
          ok: true,
          summary: call.summary,
          ms: call.ms,
          url: STORE,
          undo: call.tool === 'bc_type' ? { kind: 'text', name: 'Filter by Keyword', before: '', after: call.args.value } : call.tool === 'bc_goto' ? { kind: 'location', before: STORE, after: STORE } : undefined,
        });
        index += 1;
        mock.turn = { ...mock.turn, thinking: index === CALLS.length ? false : true };
        setTimeout(next, 900);
      };
      setTimeout(next, 900);
    });
    const steps = await done;
    chat.actions.push(...mock.extra.filter((line) => line.tool !== 'revert').slice(-steps.length).map((line) => line.seq));
    chat.messages.push({ who: 'agent', text: 'Filtered the products list to "terrarium": two products remain.' });
    return {
      reply: 'Filtered the products list to "terrarium": two products remain, Orbit Terrarium - Small and Orbit Terrarium - Large.',
      summary: `${steps.length} actions, 0 failed`,
      steps,
      live: mockLive(),
    };
  }
  if (name === 'store_set') {
    mock.store = `https://${String(args.store).trim().replace(/^https:\/\//, '').replace(/^http:\/\//, '').replace(/\/+$/, '')}`;
    return { store: mock.store.replace(/^https:\/\//, '') };
  }
  if (name === 'login') {
    return args.action === 'done'
      ? { signedIn: mock.signedIn ?? true, message: '{ "signedIn": true }' }
      : { signedIn: false, message: 'a sign-in window is open' };
  }
  if (name === 'model_select') {
    mock.models.active = args.id;
    mock.models.running = false;
    return mockStatus();
  }
  if (name === 'ollama_set_key') {
    mock.models.key = String(args.key || '').trim();
    return mockStatus();
  }
  if (name === 'ollama_refresh') return mockStatus();
  if (name === 'model_start') {
    const entry = mockActiveModel();
    if (entry.provider !== 'llama.cpp') {
      const message = entry.tools === false
        ? `${entry.name} does not support tools`
        : entry.tools == null ? `${entry.name} does not report tool support, so the agent cannot use it. Refresh the model list and try again.` : 'Served by Ollama; nothing to load';
      return { ok: Boolean(entry.reachable) && entry.tools === true, message, status: mockStatus() };
    }
    const id = mock.ops.length + 1;
    const op = { id, kind: 'model', title: `Load ${entry.name}`, state: 'running', seen: 0, total: null, lines: [], started: 1, finished: null, message: null };
    mock.ops.push(op);
    setTimeout(() => {
      mock.models.running = true;
      mock.serverLog.push(`llama_server: server is listening on 127.0.0.1:8081`);
      Object.assign(op, { state: 'done', lines: [{ time: 1, level: 'info', text: `serving ${entry.name}` }], finished: 2, message: 'ready' });
    }, 2500);
    return { ok: true, message: 'started on port 8081', status: mockStatus() };
  }
  if (name === 'model_stop') {
    mock.models.running = false;
    return mockStatus();
  }
  if (name === 'model_download') {
    const entry = CATALOG.find((m) => m.id === args.id);
    const id = mock.ops.length + 1;
    const total = entry.bytes;
    const op = { id, kind: 'download', title: `Download ${entry.name}`, state: 'running', seen: 0, total, lines: [], started: 1, finished: null, message: null };
    mock.ops.push(op);
    setTimeout(() => {
      mock.models[args.id] = true;
      Object.assign(op, { state: 'done', seen: total, lines: [{ time: 1, level: 'info', text: `${entry.name} is ready` }], finished: 3, message: '' });
    }, 6000);
    return mockStatus();
  }
  if (name === 'deps_status') {
    return {
      platform: 'macos-arm64',
      deps: [
        { name: 'chrome', label: 'Chrome', ok: true, detail: '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome', note: 'The agent drives this browser. The app does not install it for you.', action: 'open download page', command: 'brew install --cask google-chrome', url: 'https://www.google.com/chrome/' },
        { name: 'ffmpeg', label: 'ffmpeg', ok: true, detail: '/opt/homebrew/bin/ffmpeg', note: 'Turns each run\'s frames into its video. Without it a run still records, but has no video.', action: 'install', command: 'brew install ffmpeg' },
        { name: 'llama-server', label: 'llama.cpp server', ok: false, detail: '/Users/you/Library/Application Support/bigcommerce-manager/llama.cpp/llama-server', note: 'Runs the chat model on this computer. Downloaded from the llama.cpp releases.', action: 'install' },
      ],
    };
  }
  if (name === 'deps_install') {
    if (args.kind === 'chrome') throw new Error('Chrome has to be installed by you. Run: brew install --cask google-chrome');
    const id = mock.ops.length + 1;
    const running = { id, kind: 'install', title: `Install ${args.kind}`, state: 'running', seen: 0, total: 17900000, lines: [{ time: 1, level: 'info', text: 'downloading llama.cpp b13581' }], started: 1, finished: null, message: null };
    mock.ops.push(running);
    setTimeout(() => Object.assign(running, { lines: [...running.lines, { time: 2, level: 'error', text: 'unpacking exited with 2' }], finished: 3, message: 'unpacking exited with 2' }), 900);
    setTimeout(() => Object.assign(running, { state: 'failed' }), 1800);
    return { ok: false };
  }
  if (name === 'update_check') {
    if (PARAMS.has('noasset')) {
      return { app: { current: '0.1.4', latest: '0.1.5', available: true, url: 'https://github.com/akshatsinghkaushik/bigcommerce-manager/releases/tag/v0.1.5', publishedAt: '2026-12-22T10:00:00Z', asset: null, note: 'this release has no download for this platform' } };
    }
    return { app: { current: '0.1.4', latest: '0.1.5', available: true, url: 'https://github.com/akshatsinghkaushik/bigcommerce-manager/releases/tag/v0.1.5', publishedAt: '2026-12-22T10:00:00Z', asset: { name: 'BigCommerce-Manager-0.1.5-universal-macos.app.zip', bytes: 8900000, inPlace: true } } };
  }
  if (name === 'update_install') return { ok: true };
  if (name === 'ops_history') return JSON.parse(JSON.stringify(mock.ops));
  if (name === 'open_path') return null;
  return {};
};

const invoke = MOCK ? mockInvoke : tauriInvoke;

const $ = (id) => document.getElementById(id);
const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};
const button = (label, cls, onClick) => {
  const node = el('button', cls, label);
  node.type = 'button';
  node.onclick = onClick;
  return node;
};

const state = { busy: false, ops: new Map(), serverLog: [], model: null, run: null, store: null, signedIn: false, artifacts: null };

const audit = new Audit({
  invoke,
  isBusy: () => state.busy,
  changed: () => refresh(),
  notify: (notice) => toast(notice),
});

const gb = (n) => {
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  return `${Math.max(0, Math.round(n / 1e3))} KB`;
};
const clock = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit', second: '2-digit' });
const day = new Intl.DateTimeFormat(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
const timeOf = (seconds) => clock.format(new Date(seconds * 1000));

const text = (value) => String(value ?? '');

// ---------------------------------------------------------------- toasts

function toast({ what, why, kind = 'info', ttl = 6000, actions = [] }) {
  const node = el('div', kind === 'error' ? 'toast error' : 'toast');
  if (kind === 'error') node.setAttribute('role', 'alert');
  node.append(el('div', 'what', what));
  if (why) node.append(el('div', 'why', why));
  const row = el('div', 'actions');
  for (const [label, run] of actions) row.append(button(label, '', () => { run(); node.remove(); }));
  row.append(button('Dismiss', '', () => node.remove()));
  node.append(row);
  ($('settings').open ? $('sheet-toasts') : $('toasts')).append(node);
  if (ttl !== null) setTimeout(() => node.remove(), ttl);
}

function report(error, what) {
  console.error(error);
  toast({ what: `${what} failed`, why: text(error), kind: 'error', ttl: null });
}

// ---------------------------------------------------------------- actions

function assetUrl(name) {
  if (!name) return '';
  if (/^(data:|blob:|https?:|\/)/.test(name)) return name;
  const base = state.artifacts?.base || '';
  return base + name.split('/').map(encodeURIComponent).join('/');
}

const atTime = (iso) => {
  const date = new Date(iso);
  return Number.isNaN(date.getTime()) ? text(iso) : date.toLocaleTimeString([], { hour12: false });
};

const fileKind = (name) => {
  const lower = name.toLowerCase();
  if (/\.(mp4|webm|mov)$/.test(lower)) return 'video';
  if (/\.(png|jpe?g|gif|webp|svg)$/.test(lower)) return 'image';
  if (lower.endsWith('report.html') || lower.endsWith('report.md')) return 'report';
  if (/\.(jsonl|json|log|txt)$/.test(lower)) return 'log';
  if (lower.endsWith('.html')) return 'page';
  return 'file';
};

const fileSize = (bytes) => (bytes >= 1024 * 1024 ? `${(bytes / 1024 / 1024).toFixed(1)} MB` : bytes >= 1024 ? `${Math.round(bytes / 1024)} KB` : `${bytes} B`);
const duration = (ms) => (ms >= 1000 ? `${(ms / 1000).toFixed(1)}s` : `${ms || 0}ms`);

function inlineMarkdown(parent, line) {
  const tokens = line.split(/(\*\*[^*]+\*\*|`[^`]+`|\[[^\]]+\]\([^)]+\))/g);
  for (const token of tokens) {
    if (!token) continue;
    if (token.startsWith('**') && token.endsWith('**')) {
      parent.append(el('strong', '', token.slice(2, -2)));
    } else if (token.startsWith('`') && token.endsWith('`')) {
      parent.append(el('code', '', token.slice(1, -1)));
    } else if (token.startsWith('[') && token.includes('](')) {
      const label = token.slice(1, token.indexOf(']('));
      const href = token.slice(token.indexOf('](') + 2, -1);
      if (/^https?:\/\//.test(href)) {
        const link = el('a', '', label);
        link.href = href;
        link.target = '_blank';
        link.rel = 'noreferrer';
        parent.append(link);
      } else {
        parent.append(document.createTextNode(label));
      }
    } else {
      parent.append(document.createTextNode(token));
    }
  }
}

function renderMarkdownInto(container, markdown) {
  container.replaceChildren();
  const lines = text(markdown).split('\n');
  let index = 0;
  const cells = (line) => line.trim().replace(/^\|/, '').replace(/\|$/, '').split('|').map((cell) => cell.trim());
  while (index < lines.length) {
    const line = lines[index];
    if (line.startsWith('```')) {
      const code = [];
      index += 1;
      while (index < lines.length && !lines[index].startsWith('```')) code.push(lines[index++]);
      index += 1;
      const pre = el('pre');
      pre.append(el('code', '', code.join('\n')));
      container.append(pre);
      continue;
    }
    const heading = line.match(/^(#{1,3})\s+(.*)$/);
    if (heading) {
      const h = el(`h${heading[1].length}`);
      inlineMarkdown(h, heading[2]);
      container.append(h);
      index += 1;
      continue;
    }
    if (line.startsWith('|') && lines[index + 1]?.match(/^\|\s*-/)) {
      const table = el('table');
      const thead = el('thead');
      const headRow = el('tr');
      for (const cell of cells(line)) headRow.append(el('th', '', cell));
      thead.append(headRow);
      table.append(thead);
      const body = el('tbody');
      index += 2;
      while (index < lines.length && lines[index].startsWith('|')) {
        const row = el('tr');
        for (const cell of cells(lines[index])) {
          const td = el('td');
          inlineMarkdown(td, cell);
          row.append(td);
        }
        body.append(row);
        index += 1;
      }
      table.append(body);
      container.append(table);
      continue;
    }
    if (/^\s*[-*]\s+/.test(line) || /^\s*\d+\.\s+/.test(line)) {
      const ordered = /^\s*\d+\./.test(line);
      const list = el(ordered ? 'ol' : 'ul');
      while (index < lines.length && (/^\s*[-*]\s+/.test(lines[index]) || /^\s*\d+\.\s+/.test(lines[index]))) {
        const item = el('li');
        inlineMarkdown(item, lines[index].replace(/^\s*(?:[-*]|\d+\.)\s+/, ''));
        list.append(item);
        index += 1;
      }
      container.append(list);
      continue;
    }
    if (!line.trim()) {
      index += 1;
      continue;
    }
    const paragraph = el('p');
    const chunk = [];
    while (index < lines.length && lines[index].trim() && !/^(#{1,3}\s|```|\s*[-*]\s|\|)/.test(lines[index])) {
      chunk.push(lines[index++]);
    }
    if (!chunk.length) chunk.push(lines[index++]);
    inlineMarkdown(paragraph, chunk.join(' '));
    container.append(paragraph);
  }
}

let reportMode = 'html';

async function refreshArtifacts() {
  try {
    renderArtifacts(await invoke('artifacts'));
  } catch (error) {
    console.error(error);
  }
}

function renderArtifacts(artifacts) {
  state.artifacts = artifacts || {};
  renderViewPanel();
}

function runCard(step) {
  const bad = step.ok === false || Boolean(step.error);
  const card = el('article', `run-card${bad ? ' bad' : ''}`);
  const head = el('div', 'run-card-head');
  head.append(el('span', 'run-seq', `#${step.seq ?? '-'}`));
  head.append(el('span', 'run-tool', step.tool || 'action'));
  head.append(el('span', 'run-time', atTime(step.at)));
  card.append(head);
  card.append(el('div', 'run-summary', step.error || step.summary || step.label || ''));
  const meta = [];
  if (step.section) meta.push(step.section);
  if (step.ms != null) meta.push(duration(step.ms));
  if (step.undo) meta.push(`can put back (${step.undo.kind})`);
  if (Array.isArray(step.network) && step.network.length) meta.push(`${step.network.length} request${step.network.length === 1 ? '' : 's'}`);
  if (meta.length) card.append(el('div', 'run-meta', meta.join('  |  ')));
  if (step.screenshot) {
    const shot = button('', 'run-shot', () => openAsset({ name: step.screenshot, kind: 'image' }));
    shot.setAttribute('aria-label', `View the screenshot after action ${step.seq}`);
    const img = el('img');
    img.src = assetUrl(step.screenshot);
    img.alt = '';
    img.loading = 'lazy';
    shot.append(img);
    card.append(shot);
  }
  if (step.args && Object.keys(step.args).length) {
    const details = el('details');
    details.append(el('summary', '', 'Arguments'));
    details.append(el('pre', '', JSON.stringify(step.args, null, 2)));
    card.append(details);
  }
  if (Array.isArray(step.network) && step.network.length) {
    const details = el('details');
    details.append(el('summary', '', `Network (${step.network.length})`));
    details.append(el('pre', '', step.network.map((n) => `${n.method || 'GET'} ${n.path || ''} ${n.status ?? ''} ${n.ms != null ? `${n.ms}ms` : ''}`.trim()).join('\n')));
    card.append(details);
  }
  return card;
}

function assetCard(file) {
  const card = el('button', 'asset-card');
  card.type = 'button';
  card.title = file.name;
  const thumb = el('div', 'asset-thumb');
  if (file.kind === 'image') {
    const img = el('img');
    img.src = assetUrl(file.name);
    img.alt = '';
    img.loading = 'lazy';
    thumb.append(img);
  } else if (file.kind === 'video') {
    thumb.append(el('span', 'asset-kind', 'Play video'));
  } else {
    thumb.append(el('span', 'asset-kind', file.kind));
  }
  card.append(thumb);
  card.append(el('span', 'asset-name', file.name));
  card.append(el('span', 'asset-meta', `${file.kind}, ${fileSize(file.bytes)}`));
  card.onclick = () => {
    if (file.name.endsWith('report.html')) {
      reportMode = 'html';
      showView('view-tab-report');
    } else if (file.name.endsWith('report.md')) {
      reportMode = 'md';
      showView('view-tab-report');
    } else {
      openAsset(file);
    }
  };
  return card;
}

async function openAsset(file) {
  const name = typeof file === 'string' ? file : file.name;
  const kind = typeof file === 'string' ? fileKind(name) : file.kind || fileKind(name);
  $('asset-view-title').textContent = name;
  const body = $('asset-view-body');
  body.replaceChildren();
  if (kind === 'image') {
    const img = el('img');
    img.src = assetUrl(name);
    img.alt = name;
    body.append(img);
  } else if (kind === 'video') {
    const video = el('video');
    video.controls = true;
    video.src = assetUrl(name);
    body.append(video);
  } else {
    body.append(el('p', 'muted', 'Reading...'));
    try {
      const raw = await invoke('run_text', { name });
      const clipped = raw.length > 200000 ? `${raw.slice(0, 200000)}\n... (truncated)` : raw;
      body.replaceChildren(el('pre', '', clipped));
    } catch (error) {
      body.replaceChildren(el('p', 'empty', text(error)));
    }
  }
  $('asset-view').showModal();
}

function renderViewPanel() {
  const artifacts = state.artifacts || {};
  // Report
  const reportUrl = artifacts.report || null;
  const markdown = artifacts.markdown || '';
  const showMd = reportMode === 'md' || (!reportUrl && Boolean(markdown));
  $('report-html-btn').disabled = !reportUrl;
  $('report-md-btn').disabled = !markdown;
  $('report-html-btn').setAttribute('aria-pressed', String(!showMd));
  $('report-md-btn').setAttribute('aria-pressed', String(showMd));
  $('report-open-btn').hidden = !artifacts.reportHtml || !reportUrl || /^(data:|blob:)/.test(reportUrl);
  $('report-open-btn').onclick = () => invoke('open_path', { path: artifacts.reportHtml }).catch((error) => report(error, 'Opening the report'));
  const hasReport = Boolean(reportUrl || markdown);
  $('report-empty').hidden = hasReport;
  $('report-frame').hidden = !hasReport || showMd;
  $('report-md').hidden = !hasReport || !showMd;
  if (hasReport) {
    if (showMd) {
      renderMarkdownInto($('report-md'), markdown || '_No markdown report for this run._');
    } else {
      const src = assetUrl(reportUrl);
      if ($('report-frame').getAttribute('src') !== src) $('report-frame').src = src;
    }
  }

  // Video
  const videoSrc = artifacts.videoRel ? assetUrl(artifacts.videoRel) : null;
  $('video-wrap').hidden = !videoSrc;
  $('video-empty').hidden = Boolean(videoSrc);
  const video = $('run-video');
  if (videoSrc) {
    if (video.getAttribute('src') !== videoSrc) video.src = videoSrc;
  } else if (video.getAttribute('src')) {
    video.removeAttribute('src');
    video.load();
  }

  // Run log
  const steps = artifacts.steps || [];
  $('run-log').replaceChildren(...steps.map(runCard));
  $('run-log-empty').hidden = steps.length > 0;

  // Assets
  const files = artifacts.files || [];
  $('assets-summary').textContent = files.length
    ? `${files.length} file${files.length === 1 ? '' : 's'}, ${fileSize(files.reduce((sum, f) => sum + (f.bytes || 0), 0))}`
    : '';
  $('open-folder').disabled = !artifacts.dir;
  $('open-folder').onclick = () => artifacts.dir && invoke('open_path', { path: artifacts.dir }).catch((error) => report(error, 'Opening the run folder'));
  $('asset-grid').replaceChildren(...files.map(assetCard));
  $('assets-empty').hidden = files.length > 0;
}

let currentView = 'view-tab-live';
const showView = wireTabs(['view-tab-live', 'view-tab-report', 'view-tab-video', 'view-tab-log', 'view-tab-assets'].map((id) => $(id)), (id) => {
  currentView = id;
  if (id !== 'view-tab-video') $('run-video').pause?.();
  if (id === 'view-tab-live') return;
  refreshArtifacts();
});

function renderLive(live) {
  if (!live) return;
  $('run').textContent = live.run ? `Run ${live.run}` : 'No run yet';
  if (live.frame) {
    $('frame').src = live.frame;
    $('frame').classList.add('on');
  }
  if (live.dir && live.dir !== state.run) {
    state.run = live.dir;
    refreshArtifacts();
  }
}

function say(who, textValue, extraClass = '') {
  const wrap = el('div', `msg ${who}${extraClass ? ` ${extraClass}` : ''}`);
  wrap.append(el('div', 'who', who === 'user' ? 'You' : 'Agent'));
  const body = el('div', 'body', textValue);
  wrap.append(body);
  $('messages').append(wrap);
  $('messages').scrollTop = $('messages').scrollHeight;
  return body;
}

async function refreshActions() {
  try {
    const { lines, run } = await invoke('chat_actions');
    audit.run = run;
    audit.renderSteps(lines);
  } catch (error) {
    console.error(error);
  }
}

async function refresh() {
  try {
    renderLive(await invoke('live_state'));
  } catch (error) {
    console.error(error);
  }
  await refreshActions();
}

// ---------------------------------------------------------------- chats

const NEW_CHAT_PLUS = ['new-chat', 'new-chat-in-list'];

function greeting() {
  if (state.signedIn) return 'Connected to your store. Ask me to do something in the control panel, and I will show every action I take under Actions and in the live view.';
  return state.store
    ? 'Your store is saved, but the agent is signed out of it. Open Settings, choose Store, and sign in once.'
    : 'No store is set up yet. Open Settings, save your store address and sign in once.';
}

function renderChatList(summary) {
  const list = $('chat-list');
  list.replaceChildren();
  for (const chat of summary.chats) {
    const item = el('li');
    const open = button('', 'chat-item', () => switchChat('chat_select', { id: chat.id }));
    open.append(el('span', 'chat-name', chat.title));
    open.append(el('span', 'chat-count', chat.actions ? `${chat.actions} action${chat.actions === 1 ? '' : 's'}` : 'No actions'));
    open.setAttribute('aria-current', String(chat.id === summary.active));
    open.disabled = state.busy;
    item.append(open);
    list.append(item);
  }
  for (const id of NEW_CHAT_PLUS) $(id).disabled = state.busy;
}

function renderChat(summary) {
  renderChatList(summary);
  $('messages').replaceChildren();
  $('chat-summary').textContent = '';
  for (const message of summary.messages) say(message.who, message.text);
  if (!summary.messages.length) say('agent', greeting());
}

async function refreshChatList() {
  try {
    renderChatList(await invoke('chats_list'));
  } catch (error) {
    console.error(error);
  }
}

async function switchChat(command, args) {
  if (state.busy) return;
  try {
    renderChat(await invoke(command, args));
    await refreshActions();
  } catch (error) {
    report(error, 'Opening the chat');
  }
}

async function send(event) {
  event.preventDefault();
  if (state.busy) {
    stopTurn();
    return;
  }
  const input = $('input');
  const typed = input.value.trim();
  if (!typed) return;
  input.value = '';
  say('user', typed);
  state.busy = true;
  setSendButton(false);
  let before = 0;
  try {
    const live = await invoke('live_state');
    before = Math.max(0, ...(live.steps || []).map((line) => line.seq || 0));
  } catch (error) {
    console.error(error);
  }
  const block = audit.beginTurn(before);
  audit.turn = block;
  refreshChatList();
  try {
    const result = await invoke('agent_message', { text: typed });
    await audit.endTurn(block, result);
    say('agent', result.reply || '(no reply)');
    $('chat-summary').textContent = result.summary || '';
    renderLive(result.live);
    await refreshArtifacts();
  } catch (error) {
    audit.failTurn(block, text(error));
    say('agent', `That failed: ${text(error).replace('start it from the model panel', 'load it from Settings')}`, 'error');
  } finally {
    state.busy = false;
    setSendButton(false);
    await refreshActions();
    audit.refreshTurnCards();
    await refreshChatList();
    input.focus();
  }
}

function setSendButton(stopping) {
  const send = $('send');
  send.classList.toggle('stop', state.busy);
  send.classList.toggle('primary', !state.busy);
  send.textContent = state.busy ? 'Stop' : 'Send';
  send.setAttribute('aria-label', state.busy ? 'Stop the agent after its current action' : 'Send');
  if (state.busy && stopping) {
    send.disabled = true;
    send.textContent = 'Stopping...';
  } else {
    send.disabled = false;
  }
}

async function stopTurn() {
  setSendButton(true);
  try {
    await invoke('agent_cancel');
  } catch (error) {
    report(error, 'Stopping the agent');
    setSendButton(false);
  }
}

// ---------------------------------------------------------------- operations

const OP_STATE = { running: 'Running', done: 'Done', failed: 'Failed', interrupted: 'Interrupted' };

function takeOp(op) {
  const now = performance.now();
  const prev = state.ops.get(op.id);
  let speed = 0;
  if (prev && op.seen > prev.op.seen) {
    const instant = (op.seen - prev.op.seen) / Math.max(0.05, (now - prev.at) / 1000);
    speed = prev.speed > 0 ? instant * 0.5 + prev.speed * 0.5 : instant;
  } else if (prev) {
    speed = prev.speed;
  }
  const justFinished = prev?.op.state === 'running' && op.state !== 'running';
  state.ops.set(op.id, { op: { ...op }, at: now, speed, expanded: prev?.expanded ?? (justFinished && op.state === 'failed') });
  if (justFinished) announce(op);
}

function announce(op) {
  const show = () => {
    $('settings').close();
    state.ops.get(op.id).expanded = true;
    openNotifications(true);
  };
  if (op.state === 'done') {
    toast({ what: op.title, why: op.message || 'Finished.', ttl: 6000, actions: [['Show', show]] });
  } else {
    toast({ what: `${op.title} did not finish`, why: op.message || '', kind: 'error', ttl: null, actions: [['Show log', show]] });
  }
}

function opMeta(op, speed) {
  const parts = [];
  if (op.total) {
    parts.push(`${gb(op.seen)} of ${gb(op.total)} (${Math.min(100, Math.round((op.seen / op.total) * 100))}%)`);
  } else if (op.seen) {
    parts.push(gb(op.seen));
  }
  if (speed > 0) parts.push(`${gb(speed)}/s`);
  if (speed > 0 && op.total) parts.push(`about ${Math.max(1, Math.round((op.total - op.seen) / speed))}s left`);
  if (!parts.length) return null;
  return parts.join('  |  ');
}

const DISMISSED = 'bcm-dismissed';

function dismissed() {
  try {
    return new Set(JSON.parse(localStorage.getItem(DISMISSED) || '[]'));
  } catch {
    return new Set(state.dismissed);
  }
}

function dismiss(ids) {
  const all = [...dismissed(), ...ids].slice(-200);
  state.dismissed = all;
  try {
    localStorage.setItem(DISMISSED, JSON.stringify(all));
  } catch (error) {
    console.error(error);
  }
  renderOps();
}

function openNotifications(open) {
  $('notifications').hidden = !open;
  $('notifications-btn').setAttribute('aria-expanded', String(open));
  if (open) renderOps();
}

let lastOpsSignature = '';

function renderOps() {
  const list = $('ops');
  const gone = dismissed();
  const entries = [...state.ops.values()].filter(({ op }) => op.state === 'running' || !gone.has(op.id)).sort((a, b) => b.op.id - a.op.id);
  // Rebuilding identical rows would drop focus from a control in the list.
  const signature = JSON.stringify([
    entries.map(({ op, expanded, speed }) => [op.id, op.state, op.seen, op.total, op.message, op.lines.length, Boolean(expanded), speed || 0]),
    [...gone],
  ]);
  if (signature === lastOpsSignature) return;
  lastOpsSignature = signature;
  list.replaceChildren();
  let running = 0;
  for (const entry of entries.slice(0, 60)) {
    const { op } = entry;
    if (op.state === 'running') running += 1;
    const card = el('article', 'op');
    card.dataset.state = op.state;
    const head = el('div', 'op-head');
    head.append(el('span', 'op-title', op.title));
    head.append(el('span', 'op-state', OP_STATE[op.state] || op.state));
    if (op.state !== 'running') {
      const close = button('Dismiss', 'log-toggle', () => dismiss([op.id]));
      close.setAttribute('aria-label', `Dismiss ${op.title}`);
      head.append(close);
    }
    card.append(head);
    if (op.state === 'running' || op.total) {
      const bar = el('progress');
      bar.max = 100;
      bar.value = op.total ? Math.min(100, (op.seen / op.total) * 100) : 0;
      bar.setAttribute('role', 'progressbar');
      bar.setAttribute('aria-label', op.title);
      if (!op.total) bar.classList.add('indeterminate');
      card.append(bar);
    }
    const meta = opMeta(op, op.state === 'running' ? entry.speed : 0) || `${timeOf(op.started)}${op.finished ? `, ended ${timeOf(op.finished)}` : ', started'}`;
    card.append(el('div', 'op-meta', meta));
    if (op.message) card.append(el('p', 'op-message', op.message));
    if (op.lines.length) {
      const id = op.id;
      const toggle = button(`Log (${op.lines.length})`, 'log-toggle', () => {
        const current = state.ops.get(id);
        if (!current) return;
        current.expanded = !current.expanded;
        renderOps();
      });
      toggle.setAttribute('aria-expanded', String(entry.expanded));
      card.append(toggle);
    }
    if (entry.expanded) {
      const log = el('ol', 'op-log');
      for (const line of op.lines) {
        const item = el('li', line.level === 'error' ? 'error' : '');
        item.append(el('time', '', timeOf(line.time)), document.createTextNode(line.text));
        log.append(item);
      }
      card.append(log);
    }
    list.append(card);
  }
  $('ops-empty').hidden = entries.length > 0;
  $('ops-active').textContent = entries.length ? String(entries.length) : '';
  $('ops-active').classList.toggle('busy', running > 0);
  $('dismiss-all').disabled = entries.length === running;
}

async function pollOps() {
  try {
    for (const op of await invoke('ops_history')) takeOp(op);
    renderOps();
  } catch (error) {
    console.error(error);
  }
}

function runningOp(kind, title) {
  for (const { op } of state.ops.values()) {
    if (op.state === 'running' && op.title === title) return op;
  }
  return null;
}

// ---------------------------------------------------------------- tabs

function wireTabs(tabs, onShow) {
  let current = 0;
  const show = (index) => {
    current = index;
    tabs.forEach((tab, i) => {
      tab.setAttribute('aria-selected', String(i === index));
      tab.tabIndex = i === index ? 0 : -1;
      $(tab.getAttribute('aria-controls')).hidden = i !== index;
    });
    tabs[index].focus();
    onShow?.(tabs[index].id);
  };
  tabs.forEach((tab, index) => {
    tab.onclick = () => show(index);
  });
  for (const tab of tabs) {
    tab.addEventListener('keydown', (event) => {
      if (event.key === 'ArrowRight') show((current + 1) % tabs.length);
      if (event.key === 'ArrowLeft') show((current + tabs.length - 1) % tabs.length);
    });
  }
  return (name) => show(tabs.findIndex((tab) => tab.id === name));
}

wireTabs([$('tab-chats'), $('tab-actions')]);

// ---------------------------------------------------------------- model

const modelState = (status) => {
  const name = status.active?.name || 'No model';
  const provider = status.active?.provider || 'llama.cpp';
  const ollama = status.ollama || {};
  if (provider === 'ollama-local') {
    const local = ollama.local || {};
    if (!local.reachable) return { key: 'off', label: 'Ollama not running', name, provider };
    if (status.active?.tools === false) return { key: 'warn', label: 'no tool support', name, provider };
    if (status.active?.tools == null) return { key: 'warn', label: 'tool support unknown', name, provider };
    return { key: 'loaded', label: 'loaded', name, provider };
  }
  if (provider === 'ollama-cloud') {
    const cloud = ollama.cloud || {};
    if (!cloud.keySet) return { key: 'missing', label: 'needs key', name, provider };
    if (!cloud.reachable) return { key: 'off', label: 'not reachable', name, provider };
    if (status.active?.tools === false) return { key: 'warn', label: 'no tool support', name, provider };
    if (status.active?.tools == null) return { key: 'warn', label: 'tool support unknown', name, provider };
    return { key: 'loaded', label: 'loaded', name, provider };
  }
  if (!status.active?.present) return { key: 'missing', label: 'not downloaded', name, provider };
  if (runningOp('model', `Load ${name}`)) return { key: 'loading', label: 'loading', name, provider };
  if (status.running) return { key: 'loaded', label: 'loaded', name, provider };
  if (status.reachable) return { key: 'external', label: 'served by another program', name, provider };
  return { key: 'off', label: 'not loaded', name, provider };
};

function renderModelChip(model) {
  const chip = $('model-chip');
  chip.textContent = `${model.name}, ${model.label}`;
  chip.className = `status ${model.key === 'loaded' ? 'good' : model.key === 'missing' || model.key === 'off' || model.key === 'warn' ? 'warn' : 'ready'}`;
}

function renderNotice(model) {
  const notice = $('model-notice');
  notice.replaceChildren();
  if (!state.store || !state.signedIn) {
    notice.hidden = false;
    notice.append(el('span', '', state.store
      ? 'The agent is signed out of your store. Sign in once and it can carry on.'
      : 'No store is configured. The agent needs one before it can do anything.'));
    notice.append(button(state.store ? 'Sign in' : 'Set up a store', 'primary', () => openSettings('stab-store')));
    return;
  }
  notice.hidden = model.key === 'loaded' || model.key === 'external' || model.key === 'loading';
  if (notice.hidden) return;
  const entry = state.model?.active;
  const ollama = state.model?.ollama || {};
  if (model.provider === 'ollama-local') {
    const local = ollama.local || {};
    if (!local.reachable) {
      notice.append(el('span', '', `${model.name} is served by Ollama, and Ollama is not answering at ${local.base}. Start Ollama, or pick another model.`));
    } else if (entry?.tools == null) {
      notice.append(el('span', '', `${model.name} did not report whether it supports tools, so the agent cannot use it. Refresh the model list in Settings and pick another model.`));
    } else {
      notice.append(el('span', '', `${model.name} does not support tools, so it cannot run the agent. Pick a model that supports tools.`));
    }
    notice.append(button('Open settings', '', () => openSettings('stab-model')));
    return;
  }
  if (model.provider === 'ollama-cloud') {
    const cloud = ollama.cloud || {};
    const message = !cloud.keySet
      ? 'Ollama Cloud needs an API key. Add one in Settings.'
      : !cloud.reachable
        ? `Ollama Cloud is not answering${cloud.error ? `: ${cloud.error}` : ''}. Check the API key and your connection.`
        : entry?.tools == null
          ? `${model.name} did not report whether it supports tools, so the agent cannot use it. Refresh the model list in Settings and pick another model.`
          : `${model.name} does not support tools, so it cannot run the agent. Pick a model that supports tools.`;
    notice.append(el('span', '', message));
    notice.append(button('Open settings', '', () => openSettings('stab-model')));
    return;
  }
  notice.append(el('span', '', model.key === 'missing' ? `${model.name} is not downloaded yet. The chat cannot answer until a model is loaded.` : `${model.name} is ${model.label}. The chat cannot answer until it is loaded.`));
  if (model.key === 'off' && entry?.present) {
    notice.append(button('Load model', 'primary', async () => {
      try {
        await invoke('model_start');
        await refreshModel();
      } catch (error) {
        report(error, 'Loading the model');
      }
    }));
  }
  notice.append(button(model.key === 'missing' ? 'Download a model' : 'Open settings', '', () => openSettings('stab-model')));
}

function fact(label, value, cls = '') {
  const term = el('dt', '', label);
  const desc = el('dd', cls, text(value));
  return [term, desc];
}

function choiceRow(choice, entry, model, status) {
  const ollama = choice.provider !== 'llama.cpp';
  const disabled = ollama && choice.tools !== true;
  const row = el('div', `choice${choice.id === entry?.id ? ' current' : ''}${disabled ? ' disabled' : ''}`);
  const radio = el('input');
  radio.type = 'radio';
  radio.name = 'model';
  radio.id = `model-${choice.id}`;
  radio.value = choice.id;
  radio.checked = choice.id === entry?.id;
  radio.disabled = disabled;
  radio.onchange = async () => {
    try {
      renderModelPanel(await invoke('model_select', { id: choice.id }));
      await refreshModel();
    } catch (error) {
      report(error, 'Choosing the model');
    }
  };
  row.append(radio);
  const main = el('div');
  main.append(el('label', 'choice-name', choice.name));
  main.lastChild.htmlFor = radio.id;
  const tags = el('div', 'choice-tags');
  if (ollama) {
    if (choice.bytes) tags.append(el('span', 'tag', gb(choice.bytes)));
    if (choice.parameterSize) tags.append(el('span', 'tag', choice.parameterSize));
    const toolsLabel = choice.tools === true ? 'tools' : choice.tools === false ? 'no tool support' : 'tool support unknown';
    tags.append(el('span', `tag${choice.tools === true ? ' ok' : ''}`, toolsLabel));
  } else {
    tags.append(el('span', 'tag', gb(choice.bytes)));
    tags.append(el('span', 'tag', choice.licence));
  }
  main.append(tags);
  row.append(main);

  const action = el('div', 'choice-action');
  if (ollama) {
    // Ollama serves its models directly; there is nothing to download or load.
  } else {
    const title = `Download ${choice.name}`;
    const download = runningOp('download', title);
    if (!choice.present) {
      const start = button(download ? `Downloading ${download.total ? `${Math.round((download.seen / download.total) * 100)}%` : ''}`.trim() : 'Download', download ? '' : 'primary', async () => {
        try {
          await invoke('model_download', { id: choice.id });
        } catch (error) {
          report(error, title);
        }
      });
      start.disabled = Boolean(download);
      start.setAttribute('aria-label', `Download ${choice.name}`);
      action.append(start);
    } else if (choice.id === entry?.id && model.key === 'off') {
      action.append(button('Load', 'primary', async () => {
        try {
          await invoke('model_start');
          await refreshModel();
        } catch (error) {
          report(error, 'Loading the model');
        }
      }));
    }
  }
  row.append(action);
  row.append(el('p', 'choice-note', choice.note || ''));
  return row;
}

let lastModelPanel = '';

function renderModelPanel(status) {
  $('model-log').textContent = state.serverLog.join('\n') || 'No output yet. The server writes here when it loads a model.';
  // Polling must not rebuild unchanged controls under the user's focus. A
  // running download or load still has to redraw its progress, and focus is
  // restored to the same control when it does.
  const { log: _log, ...stable } = status || {};
  const jobs = [...state.ops.values()]
    .filter(({ op }) => op.state === 'running')
    .map(({ op }) => [op.kind, op.title, op.seen, op.total]);
  const signature = JSON.stringify([stable, jobs]);
  if (signature === lastModelPanel && $('model-list').children.length) return;
  lastModelPanel = signature;
  const focused = document.activeElement?.id || '';
  const selectionStart = document.activeElement?.selectionStart;
  const selectionEnd = document.activeElement?.selectionEnd;
  const model = modelState(status);
  const entry = status.active;
  const provider = entry?.provider || 'llama.cpp';
  const ollama = status.ollama || {};
  const side = provider === 'ollama-local' ? ollama.local : provider === 'ollama-cloud' ? ollama.cloud : null;
  const facts = $('model-current');
  facts.replaceChildren();
  if (entry) {
    facts.append(...fact('Model', entry.name));
    if (provider === 'llama.cpp') {
      facts.append(...fact('State', model.label, model.key === 'loaded' ? 'good' : model.key === 'missing' ? 'bad' : 'warn'));
      facts.append(...fact('Download size', gb(entry.bytes)));
      facts.append(...fact('On disk', entry.sizeBytes ? gb(entry.sizeBytes) : 'Not downloaded'));
      facts.append(...fact('Licence', entry.licence));
    } else {
      facts.append(...fact('Provider', entry.providerLabel));
      facts.append(...fact('State', model.label, model.key === 'loaded' ? 'good' : model.key === 'missing' || model.key === 'off' ? 'bad' : 'warn'));
      facts.append(...fact('Size', entry.bytes ? gb(entry.bytes) : 'Not reported'));
      if (entry.parameterSize || entry.quantization) facts.append(...fact('Details', [entry.parameterSize, entry.quantization].filter(Boolean).join(' ')));
      facts.append(...fact('Tools', entry.tools === true ? 'Supported' : entry.tools === false ? 'Not supported' : 'Unknown', entry.tools === true ? 'good' : entry.tools === false ? 'bad' : 'warn'));
    }
  } else {
    facts.append(...fact('Model', 'None selected', 'bad'));
  }
  if (provider === 'llama.cpp') {
    facts.append(...fact('Server', status.serverInstalled ? status.serverPath : 'Not installed. Install it below.', status.serverInstalled ? '' : 'bad'));
  } else if (side) {
    facts.append(...fact('Server', `${side.base}${side.reachable ? '' : ' (not answering)'}`, side.reachable ? '' : 'bad'));
  }

  const actions = $('model-current-actions');
  actions.replaceChildren();
  if (provider === 'llama.cpp') {
    if (!status.serverInstalled) {
      actions.append(button('Install model server', 'primary', () => installDep('llama-server')));
    } else if (entry?.present && model.key !== 'loading' && !status.running) {
      const load = button('Load model', 'primary', async () => {
        load.disabled = true;
        try {
          await invoke('model_start');
          lastModelPanel = '';
          await refreshModel();
        } catch (error) {
          report(error, 'Loading the model');
        } finally {
          // A failed start leaves the status unchanged; redraw so the button
          // comes back instead of staying disabled.
          load.disabled = false;
          lastModelPanel = '';
          await refreshModel().catch(() => {});
        }
      });
      actions.append(load);
    }
    if (status.running) {
      actions.append(button('Stop model', 'danger', async () => {
        try {
          renderModelPanel(await invoke('model_stop'));
        } catch (error) {
          report(error, 'Stopping the model');
        }
      }));
    }
  }
  if (provider === 'llama.cpp') {
    $('model-load-note').textContent = status.reachable && !status.running
      ? 'Another program is already answering on this port. The chat uses it, so this app cannot say which file it serves.'
      : 'Loading takes up to a minute for a large file. Progress is in Notifications.';
  } else {
    $('model-load-note').textContent = side?.reachable
      ? 'Ollama serves this model directly. Nothing is downloaded or loaded by the app.'
      : side?.error || '';
  }

  const list = $('model-list');
  list.replaceChildren();
  for (const choice of status.catalog) list.append(choiceRow(choice, entry, model, status));
  const local = ollama.local || {};
  list.append(el('h4', 'choice-group', 'Ollama on this computer'));
  if (!local.reachable && local.error) list.append(el('p', 'choice-note', local.error));
  for (const choice of local.models || []) {
    list.append(choiceRow({ ...choice, id: `ollama-local:${choice.id}`, provider: 'ollama-local', note: 'Served by Ollama on this computer.' }, entry, model, status));
  }
  const cloud = ollama.cloud || {};
  list.append(el('h4', 'choice-group', 'Ollama Cloud'));
  if (!cloud.keySet) list.append(el('p', 'choice-note', 'Save an API key below to list the Ollama Cloud models.'));
  for (const choice of cloud.models || []) {
    list.append(choiceRow({ ...choice, id: `ollama-cloud:${choice.id}`, provider: 'ollama-cloud', note: 'Served by Ollama Cloud.' }, entry, model, status));
  }

  $('ollama-line').textContent = [
    local.reachable ? `Ollama on this computer answers at ${local.base}.` : local.error || `Ollama is not answering at ${local.base}.`,
    cloud.keySet ? `Ollama Cloud key saved${cloud.error ? `: ${cloud.error}` : '.'}` : 'No Ollama Cloud key saved.',
  ].join(' ');
  if (focused && document.getElementById(focused)) {
    const again = document.getElementById(focused);
    again.focus();
    if (selectionStart != null && again.setSelectionRange) {
      try { again.setSelectionRange(selectionStart, selectionEnd); } catch (error) {}
    }
  }
}

async function refreshModel() {
  try {
    state.model = await invoke('model_status_command');
    state.serverLog = state.model.log || [];
    const model = modelState(state.model);
    renderModelChip(model);
    renderNotice(model);
    if ($('settings').open && !$('spanel-model').hidden) renderModelPanel(state.model);
  } catch (error) {
    console.error(error);
  }
}

// ---------------------------------------------------------------- updates

async function checkUpdates() {
  const line = $('update-line');
  const check = $('check-updates');
  check.disabled = true;
  line.textContent = 'Checking...';
  try {
    renderUpdates(await invoke('update_check'));
  } catch (error) {
    line.textContent = `Could not check for updates: ${text(error)}. Check your connection and try again.`;
  } finally {
    check.disabled = false;
  }
}

function renderUpdates(info) {
  const app = info.app || {};
  const facts = $('update-facts');
  facts.replaceChildren();
  facts.append(...fact('Installed version', app.current));
  facts.append(...fact('Latest release', app.latest || 'None published', app.latest ? '' : 'warn'));
  const available = Boolean(app.available);
  facts.append(...fact('Status', available ? 'Update available' : app.latest ? 'Up to date' : 'Nothing to compare against', available ? 'warn' : app.latest ? 'good' : ''));
  if (app.publishedAt) facts.append(...fact('Released', day.format(new Date(app.publishedAt))));
  const line = $('update-line');
  const install = $('install-update');
  install.hidden = !(available && app.asset?.inPlace);
  install.onclick = async () => {
    install.disabled = true;
    line.textContent = 'Downloading and installing. The app restarts when it is ready.';
    try {
      await invoke('update_install');
    } catch (error) {
      report(error, 'Installing the update');
      line.textContent = text(error);
      install.disabled = false;
    }
  };
  const fromRelease = $('from-release');
  fromRelease.hidden = !(available && (!app.asset || !app.asset.inPlace));
  fromRelease.onclick = () => invoke('open_path', { path: app.url }).catch((error) => report(error, 'Opening the release page'));
  if (available) {
    line.textContent = !app.asset
      ? `${app.note || 'This release has no download for this platform'}. Open the release page to choose another download.`
      : app.asset.bytes ? `Download size ${gb(app.asset.bytes)}. Checked ${clock.format(new Date())}.` : `Checked ${clock.format(new Date())}.`;
  } else {
    line.textContent = app.note ? `${app.note}. Checked ${clock.format(new Date())}.` : `Checked ${clock.format(new Date())}.`;
  }
}

// ---------------------------------------------------------------- dependencies

function renderDeps(status) {
  const list = $('deps');
  list.replaceChildren();
  for (const dep of status.deps || []) {
    const li = el('li', dep.ok ? '' : 'missing');
    const name = el('div', 'dep-name');
    name.append(el('span', '', dep.label));
    name.append(el('span', 'dep-state', dep.ok ? 'Installed' : 'Missing'));
    li.append(name);
    li.append(el('div', 'dep-detail', dep.detail));
    li.append(el('p', 'dep-note', dep.note || ''));
    if (!dep.ok) {
      const action = el('div', 'dep-action');
      if (dep.action === 'install') {
        action.append(button(`Install ${dep.label}`, 'primary', () => installDep(dep.name)));
      } else if (dep.action === 'open download page') {
        action.append(button(`Open the ${dep.label} download page`, '', () => invoke('open_path', { path: dep.url }).catch((error) => report(error, 'Opening the download page'))));
      }
      li.append(action);
      if (dep.action !== 'install') {
        li.append(el('p', 'dep-note', `Or run: ${dep.command}`));
      }
    }
    list.append(li);
  }
}

async function installDep(kind) {
  try {
    await invoke('deps_install', { kind });
    renderDeps(await invoke('deps_status'));
    await refreshModel();
  } catch (error) {
    report(error, 'Installing');
    renderDeps(await invoke('deps_status'));
  }
}

// ---------------------------------------------------------------- store

function setConnection(signedIn) {
  state.signedIn = Boolean(state.store && signedIn);
  const chip = $('bridge');
  chip.textContent = state.signedIn ? 'Connected' : state.store ? 'Signed out' : 'Not set up';
  chip.className = `status ${state.signedIn ? 'good' : 'warn'}`;
  if (state.model) renderNotice(modelState(state.model));
}

function setStore(value) {
  state.store = value || null;
  $('store').textContent = value ? value.replace(/^https:\/\//, '') : 'No store configured';
  $('store').classList.toggle('warn', !value);
  if (value && state.model) renderNotice(modelState(state.model));
}

async function renderStorePanel() {
  $('store-input').value = state.store ? state.store.replace(/^https:\/\//, '') : '';
  if (!state.store) {
    $('login-line').textContent = 'Save a store address first. The sign-in window opens at that store.';
    $('login-open').disabled = true;
  } else {
    $('login-open').disabled = false;
    $('login-line').textContent = '';
  }
}

async function saveStore(event) {
  const line = $('store-line');
  const save = $('store-save');
  save.disabled = true;
  line.textContent = 'Saving...';
  try {
    const result = await invoke('store_set', { store: $('store-input').value });
    setStore(`https://${result.store}`);
    await renderStorePanel();
    setConnection(false);
    line.textContent = 'Saved. Now sign in below, so the agent can use this store.';
  } catch (error) {
    line.textContent = text(error);
  } finally {
    save.disabled = false;
  }
}

async function login(action) {
  const line = $('login-line');
  const open = $('login-open');
  const done = $('login-done');
  open.disabled = true;
  done.disabled = true;
  line.textContent = action === 'open' ? 'Opening a window for you to sign in...' : 'Checking...';
  try {
    const result = await invoke('login', { action });
    if (action === 'open') {
      line.textContent = 'The window is open. Sign in, then choose Check sign-in.';
    } else if (result.signedIn) {
      setConnection(true);
      line.textContent = 'Signed in. The agent can use this store now.';
    } else {
      line.textContent = `Not signed in yet. Choose Open sign-in window, sign in, then check again. (${result.message})`;
    }
  } catch (error) {
    line.textContent = `${text(error)}. Try again.`;
  } finally {
    open.disabled = false;
    done.disabled = false;
  }
}

// ---------------------------------------------------------------- settings

let settingsTrigger = null;

function openSettings(tab) {
  settingsTrigger = document.activeElement;
  $('settings').showModal();
  showSettingsTab(tab || (state.store ? 'stab-model' : 'stab-store'));
}

const showSettingsTab = wireTabs([$('stab-store'), $('stab-model'), $('stab-updates'), $('stab-deps')], async (id) => {
  if (id === 'stab-store') await renderStorePanel();
  if (id === 'stab-model') await refreshModel();
  if (id === 'stab-deps') {
    try {
      renderDeps(await invoke('deps_status'));
    } catch (error) {
      report(error, 'Reading the dependencies');
    }
  }
});

// ---------------------------------------------------------------- wiring

$('settings-btn').addEventListener('click', () => openSettings());
for (const id of NEW_CHAT_PLUS) $(id).addEventListener('click', () => switchChat('chat_create'));
$('notifications-btn').addEventListener('click', () => openNotifications($('notifications').hidden));
$('dismiss-all').addEventListener('click', () => dismiss([...state.ops.values()].filter(({ op }) => op.state !== 'running').map(({ op }) => op.id)));
document.addEventListener('click', (event) => {
  if (!event.target.isConnected || event.target.closest('.dropdown, .toast')) return;
  openNotifications(false);
});
document.addEventListener('keydown', (event) => {
  if (event.key !== 'Escape' || $('notifications').hidden) return;
  openNotifications(false);
  $('notifications-btn').focus();
});
$('store-save').addEventListener('click', saveStore);
$('store-input').addEventListener('keydown', (event) => {
  if (event.key === 'Enter') saveStore();
});
$('login-open').addEventListener('click', () => login('open'));
$('login-done').addEventListener('click', () => login('done'));
$('settings').addEventListener('close', () => settingsTrigger?.focus());
$('ollama-key-save').addEventListener('click', async () => {
  const input = $('ollama-key');
  const key = input.value.trim();
  try {
    input.value = '';
    lastModelPanel = '';
    renderModelPanel(await invoke('ollama_set_key', { key }));
    await refreshModel();
  } catch (error) {
    report(error, 'Saving the Ollama key');
  }
});
$('ollama-refresh').addEventListener('click', async () => {
  try {
    lastModelPanel = '';
    renderModelPanel(await invoke('ollama_refresh'));
    await refreshModel();
  } catch (error) {
    report(error, 'Refreshing the model list');
  }
});
$('report-html-btn').addEventListener('click', () => {
  reportMode = 'html';
  renderViewPanel();
});
$('report-md-btn').addEventListener('click', () => {
  reportMode = 'md';
  renderViewPanel();
});
$('asset-view-close').addEventListener('click', () => $('asset-view').close());
$('asset-view').addEventListener('click', (event) => {
  if (event.target === $('asset-view')) $('asset-view').close();
});
$('asset-view').addEventListener('close', () => {
  $('asset-view-body').replaceChildren();
});
$('composer').addEventListener('submit', send);
$('input').addEventListener('keydown', (event) => {
  if (event.key === 'Enter' && !event.shiftKey) {
    event.preventDefault();
    $('composer').requestSubmit();
  }
});
$('check-updates').addEventListener('click', checkUpdates);
$('titlebar').addEventListener('mousedown', async (event) => {
  if (MOCK || event.button !== 0 || event.target.closest('button, a, input')) return;
  event.preventDefault();
  try {
    await getCurrentWindow().startDragging();
  } catch (error) {
    console.error(error);
  }
});

async function boot() {
  try {
    const platform = (await invoke('deps_status')).platform;
    document.body.classList.toggle('macos', text(platform).startsWith('macos'));
  } catch (error) {
    console.error(error);
  }
  try {
    const info = await invoke('boot');
    setStore(info.store);
    setConnection(info.signedIn);
    renderLive(info.live);
    renderChat(await invoke('chats_list'));
  } catch (error) {
    say('agent', `Could not start the manager: ${text(error)}`, 'error');
  }
  try {
    audit.setTitles(await invoke('mcp_tools'));
  } catch (error) {
    console.error(error);
  }
  await refresh();
  await pollOps();
  await refreshModel();
}

let tick = 0;
function poll() {
  pollOps();
  if (state.busy) audit.liveTurn();
  if (tick % 3 === 0) refresh();
  if (tick % 8 === 0) refreshModel();
  if ($('settings').open && !$('spanel-model').hidden) {
    refreshModel();
    $('model-log').textContent = state.serverLog.join('\n') || '';
  }
  tick += 1;
}

setInterval(poll, 500);
boot();
