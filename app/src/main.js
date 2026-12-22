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

const CATALOG = [
  { id: 'qwen2.5-7b-instruct', name: 'Qwen2.5 7B Instruct', bytes: 4683074240, licence: 'Apache 2.0', tests: 'passed-task-turns', note: 'The default. The smallest model that passed the app\'s chat tests when they were written.', present: true, sizeBytes: 4683074240 },
  { id: 'qwen3.5-4b', name: 'Qwen3.5 4B', bytes: 2740937888, licence: 'Apache 2.0', tests: 'untested', note: 'Newer than the default and less than half the size. Needs a current llama.cpp server.', present: true, sizeBytes: 2740937888 },
  { id: 'qwen3-4b-instruct', name: 'Qwen3 4B Instruct (2507)', bytes: 2497281120, licence: 'Apache 2.0', tests: 'untested', note: 'Answers in one pass with no thinking step, so its turns are short.', present: false, sizeBytes: 0 },
  { id: 'ministral-3-3b-instruct', name: 'Ministral 3 3B Instruct', bytes: 2146497824, licence: 'Apache 2.0', tests: 'untested', note: 'Built for tool calling. Its maker says to keep the tool list short and the temperature low.', present: false, sizeBytes: 0 },
  { id: 'gemma-4-e2b-it', name: 'Gemma 4 E2B', bytes: 3106738272, licence: 'Gemma Terms of Use', tests: 'untested', note: 'Google\'s small model with function calling. Its licence adds use restrictions the Apache models do not have.', present: false, sizeBytes: 0 },
  { id: 'qwen3.5-9b', name: 'Qwen3.5 9B', bytes: 5680522464, licence: 'Apache 2.0', tests: 'untested', note: 'The most capable option here and the slowest. For a machine with more memory than a laptop has.', present: false, sizeBytes: 0 },
];

const mockStatus = () => {
  const active = CATALOG.find((m) => m.id === (mock.models.active || 'qwen2.5-7b-instruct'));
  return {
    active,
    catalog: CATALOG.map((m) => ({ ...m, present: mock.models[m.id] ?? m.present })),
    serverInstalled: true,
    serverPath: '/Users/you/Library/Application Support/bigcommerce-manager/llama.cpp/llama-server',
    running: Boolean(mock.models.running),
    reachable: Boolean(mock.models.running),
    endpoint: 'http://127.0.0.1:8081/v1',
    log: mock.serverLog,
  };
};

const mockLive = () => ({
  run: '2026-12-17-182600-run',
  dir: '/Users/you/.local/share/bigcommerce-manager/sessions/2026-12-17-182600-run',
  frame: '/mock-frame.jpg',
  steps: mockLines(),
  counts: { events: mockLines().length, failed: 0 },
});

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
    const seq = 6 + mock.extra.length;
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
  if (name === 'artifacts') return { dir: mockLive().dir, reportHtml: '/run/report.html', reportMd: '/run/report.md', video: '/run/video.mp4' };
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
          seq: 5 + mock.extra.filter((line) => line.tool !== 'revert').length + 1,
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
    mock.store = `https://${args.store.replace(/^https:\/\//, '').replace(/\/+$/, '')}`;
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
  if (name === 'model_start') {
    const entry = CATALOG.find((m) => m.id === (mock.models.active || 'qwen2.5-7b-instruct'));
    const id = mock.ops.length + 1;
    mock.ops.push({ id, kind: 'model', title: `Load ${entry.name}`, state: 'running', seen: 0, total: null, lines: [], started: 1, finished: null, message: null });
    setTimeout(() => {
      mock.models.running = true;
      mock.serverLog.push(`llama_server: server is listening on 127.0.0.1:8081`);
      mock.ops[mock.ops.length - 1] = { ...mock.ops[mock.ops.length - 1], state: 'done', lines: [{ time: 1, level: 'info', text: `serving ${entry.name}` }], finished: 2, message: 'ready' };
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
    mock.ops.push({ id, kind: 'download', title: `Download ${entry.name}`, state: 'running', seen: 0, total, lines: [], started: 1, finished: null, message: null });
    setTimeout(() => {
      mock.models[args.id] = true;
      mock.ops[mock.ops.length - 1] = { ...mock.ops[mock.ops.length - 1], state: 'done', seen: total, lines: [{ time: 1, level: 'info', text: `${entry.name} is ready` }], finished: 3, message: '' };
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
    setTimeout(() => Object.assign(mock.ops[mock.ops.length - 1], { lines: [...running.lines, { time: 2, level: 'error', text: 'unpacking exited with 2' }], finished: 3, message: 'unpacking exited with 2' }), 900);
    setTimeout(() => Object.assign(mock.ops[mock.ops.length - 1], { state: 'failed' }), 1800);
    return { ok: false };
  }
  if (name === 'update_check') {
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

const state = { busy: false, ops: new Map(), serverLog: [], model: null, run: null, store: null, signedIn: false };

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
const TESTS = { passed: 'Passed the app chat tests', 'passed-task-turns': 'Passed the task turns, not putting an action back', failed: 'Failed a chat test' };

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

function renderArtifacts(artifacts) {
  const bar = $('artifacts');
  bar.replaceChildren();
  const items = [['Open report', artifacts.reportHtml], ['Open report as markdown', artifacts.reportMd], ['Open video', artifacts.video], ['Open run folder', artifacts.dir]];
  for (const [label, path] of items) {
    if (!path) continue;
    const link = button(label, 'link', () => invoke('open_path', { path }).catch((error) => report(error, label)));
    bar.append(link);
  }
}

function renderLive(live) {
  if (!live) return;
  $('run').textContent = live.run ? `Run ${live.run}` : 'No run yet';
  if (live.frame) {
    $('frame').src = live.frame;
    $('frame').classList.add('on');
  }
  if (live.dir && live.dir !== state.run) {
    state.run = live.dir;
    invoke('artifacts').then(renderArtifacts).catch(() => {});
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
  } catch (error) {
    audit.failTurn(block, text(error));
    say('agent', `That failed: ${text(error).replace('start it from the model panel', 'load it from Settings')}`, 'error');
  } finally {
    state.busy = false;
    setSendButton(false);
    await refreshActions();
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

function renderOps() {
  const list = $('ops');
  list.replaceChildren();
  const gone = dismissed();
  const entries = [...state.ops.values()].filter(({ op }) => op.state === 'running' || !gone.has(op.id)).sort((a, b) => b.op.id - a.op.id);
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
      const toggle = button(`Log (${op.lines.length})`, 'log-toggle', () => {
        entry.expanded = !entry.expanded;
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
  if (!status.active?.present) return { key: 'missing', label: 'not downloaded', name };
  if (runningOp('model', `Load ${name}`)) return { key: 'loading', label: 'loading', name };
  if (status.running) return { key: 'loaded', label: 'loaded', name };
  if (status.reachable) return { key: 'external', label: 'served by another program', name };
  return { key: 'off', label: 'not loaded', name };
};

function renderModelChip(model) {
  const chip = $('model-chip');
  chip.textContent = `${model.name}, ${model.label}`;
  chip.className = `status ${model.key === 'loaded' ? 'good' : model.key === 'missing' || model.key === 'off' ? 'warn' : 'ready'}`;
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

function renderModelPanel(status) {
  const model = modelState(status);
  const entry = status.active;
  const facts = $('model-current');
  facts.replaceChildren();
  if (entry) {
    facts.append(...fact('Model', entry.name));
    facts.append(...fact('State', model.label, model.key === 'loaded' ? 'good' : model.key === 'missing' ? 'bad' : 'warn'));
    facts.append(...fact('Download size', gb(entry.bytes)));
    facts.append(...fact('On disk', entry.sizeBytes ? gb(entry.sizeBytes) : 'Not downloaded'));
    facts.append(...fact('Licence', entry.licence));
  } else {
    facts.append(...fact('Model', 'None selected', 'bad'));
  }
  facts.append(...fact('Server', status.serverInstalled ? status.serverPath : 'Not installed. Install it below.', status.serverInstalled ? '' : 'bad'));

  const actions = $('model-current-actions');
  actions.replaceChildren();
  if (!status.serverInstalled) {
    actions.append(button('Install model server', 'primary', () => installDep('llama-server')));
  } else if (entry?.present && model.key !== 'loading' && !status.running) {
    const load = button('Load model', 'primary', async () => {
      load.disabled = true;
      try {
        await invoke('model_start');
        await refreshModel();
      } catch (error) {
        report(error, 'Loading the model');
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
  $('model-load-note').textContent = status.reachable && !status.running
    ? 'Another program is already answering on this port. The chat uses it, so this app cannot say which file it serves.'
    : 'Loading takes up to a minute for a large file. Progress is in Operations.';

  const list = $('model-list');
  list.replaceChildren();
  for (const choice of status.catalog) {
    const row = el('div', `choice${choice.id === entry?.id ? ' current' : ''}`);
    const radio = el('input');
    radio.type = 'radio';
    radio.name = 'model';
    radio.id = `model-${choice.id}`;
    radio.value = choice.id;
    radio.checked = choice.id === entry?.id;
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
    tags.append(el('span', 'tag', gb(choice.bytes)));
    tags.append(el('span', 'tag', choice.licence));
    tags.append(el('span', `tag ${choice.tests === 'passed' ? 'ok' : 'accent'}`, TESTS[choice.tests] || 'Not yet tested in this app'));
    main.append(tags);
    row.append(main);

    const title = `Download ${choice.name}`;
    const download = runningOp('download', title);
    const action = el('div', 'choice-action');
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
    row.append(action);
    row.append(el('p', 'choice-note', choice.note));
    list.append(row);
  }

  $('model-log').textContent = state.serverLog.join('\n') || 'No output yet. The server writes here when it loads a model.';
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
  fromRelease.hidden = !(available && app.asset && !app.asset.inPlace);
  fromRelease.onclick = () => invoke('open_path', { path: app.url }).catch((error) => report(error, 'Opening the release page'));
  if (available) {
    line.textContent = app.asset?.bytes ? `Download size ${gb(app.asset.bytes)}. Checked ${clock.format(new Date())}.` : `Checked ${clock.format(new Date())}.`;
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
