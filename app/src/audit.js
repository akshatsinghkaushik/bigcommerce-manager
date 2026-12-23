// The audit trail in the window: every call the agent made, what it did, and
// for a call that changed something, whether it can be put back and its history
// of being put back and applied again.

const READS = new Set(['status', 'page', 'query', 'read', 'find', 'wait', 'nav', 'access', 'session', 'login', 'config', 'screenshot']);
const VIEW_ONLY = new Set(['scroll', 'next_page']);
const NOT_UNDOABLE = new Set(['click', 'click_at', 'key', 'upload']);

const CHECK = '<svg class="mark" viewBox="0 0 16 16" aria-hidden="true"><path d="M3 8.5l3.5 3.5L13 4.5" /></svg>';
const CROSS = '<svg class="mark bad" viewBox="0 0 16 16" aria-hidden="true"><path d="M4 4l8 8M12 4l-8 8" /></svg>';
const SPINNER = '<svg class="mark spin" viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="5.5" /></svg>';

const svg = (markup) => {
  const box = document.createElement('div');
  box.innerHTML = markup;
  return box.firstElementChild;
};

const el = (tag, cls, text) => {
  const node = document.createElement(tag);
  if (cls) node.className = cls;
  if (text != null) node.textContent = text;
  return node;
};

const clock = new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit', second: '2-digit' });
const timeOf = (iso) => {
  const date = new Date(iso || 0);
  return Number.isNaN(date.getTime()) ? '' : clock.format(date);
};
const short = (text, max = 120) => {
  const value = String(text ?? '').replace(/\s+/g, ' ').trim();
  return value.length > max ? `${value.slice(0, max - 1)}...` : value;
};
const pathOf = (url) => String(url || '').split('?')[0].split('#')[0];

const sameJson = (a, b) => JSON.stringify(a ?? {}) === JSON.stringify(b ?? {});

export class Audit {
  constructor({ invoke, changed, notify, isBusy }) {
    this.invoke = invoke;
    this.changed = changed;
    this.notify = notify;
    this.isBusy = isBusy;
    this.titles = {};
    this.lines = [];
    this.turn = null;
    this.open = new Set();
    this.run = '';
    this.drawn = '';
  }

  setTitles(tools) {
    for (const tool of tools || []) {
      this.titles[tool.name.replace(/^bc_/, '')] = tool.title || tool.name;
    }
  }

  // ------------------------------------------------------------ reading a line

  title(line) {
    return this.titles[line.tool] || line.tool.replace(/^bc_/, '');
  }

  /// Can this call be put back, and what should the window say about it?
  kind(line) {
    if (line.tool === 'revert') return { state: 'revert' };
    if (!line.ok) return { state: 'failed', note: 'This action failed, so there is nothing to undo.' };
    const has = line.undo && !Array.isArray(line.undo) && line.undo.kind;
    if (has) {
      const note = line.tool === 'type' && line.args && line.args.submit
        ? 'Enter was pressed after typing. If that saved a change, putting the text back does not undo the save.'
        : '';
      return { state: 'value', note };
    }
    if (READS.has(line.tool)) return { state: 'read', note: 'Read only. Nothing to undo.' };
    if (VIEW_ONLY.has(line.tool)) return { state: 'view', note: 'Only moved the view. Nothing on the store changed.' };
    if (NOT_UNDOABLE.has(line.tool)) {
      return { state: 'cannot', note: 'Cannot be put back from here. A click or key press may have saved, sent or deleted something. Undo that on the page.' };
    }
    return { state: 'cannot', note: 'Cannot be put back from here.' };
  }

  /// Follow an action's reverts to the newest one. `undone` says whether the
  /// action is currently put back: each revert flips that.
  chain(seq) {
    let head = seq;
    let undone = false;
    const history = [];
    const step = (target) => this.lines
      .filter((line) => line.tool === 'revert' && line.reverts === target)
      .sort((a, b) => a.seq - b.seq);
    for (let guard = 0; guard < 50; guard += 1) {
      const atHead = step(head);
      const newest = atHead.filter((line) => line.ok).pop();
      history.push(...atHead.filter((line) => line.seq > head));
      if (!newest || newest.seq <= head) break;
      head = newest.seq;
      undone = !undone;
    }
    return { head, undone, history };
  }

  // ------------------------------------------------------------ the Actions tab

  renderSteps(lines) {
    this.lines = lines || [];
    const list = document.getElementById('steps');
    const signature = `${this.isBusy()}|${this.run}|${this.lines.map((line) => `${line.run}:${line.seq}:${line.ok}:${line.reverts ?? ''}`).join(',')}`;
    if (signature === this.drawn) return;
    this.drawn = signature;
    list.replaceChildren();
    const shown = this.lines.filter((line) => line.tool !== 'revert');
    const failed = shown.filter((line) => !line.ok).length;
    const count = document.getElementById('counts');
    count.textContent = shown.length ? `${shown.length}${failed ? ` (${failed} failed)` : ''}` : '';
    document.getElementById('steps-empty').hidden = shown.length > 0;
    for (const line of [...shown].slice(-80).reverse()) {
      const card = this.stepCard(line);
      card.classList.add('in-list');
      if (this.open.has(line.seq)) {
        card.querySelector('.step-body').hidden = false;
        card.querySelector('.step-more').setAttribute('aria-expanded', 'true');
      }
      list.append(card);
    }
  }

  stepCard(line) {
    const kind = this.kind(line);
    const card = el('li', `step ${line.ok ? 'ok' : 'failed'}`);
    card.dataset.seq = line.seq || '';
    card._line = line;
    card.append(this.stepRow(line, kind));
    const body = el('div', 'step-body');
    body.hidden = true;
    const facts = el('dl', 'facts');
    const add = (name, value) => {
      if (value == null || value === '') return;
      facts.append(el('dt', '', name));
      const dd = el('dd', '', '');
      dd.textContent = String(value);
      facts.append(dd);
    };
    add('Action', line.seq ? `#${line.seq}` : '');
    add('Arguments', JSON.stringify(line.args ?? {}));
    if (line.ok) add('Result', line.summary);
    if (!line.ok) add('Error', line.error || line.summary);
    body.append(facts);
    if (kind.state === 'value' || kind.state === 'revert') body.append(this.revertArea(line));
    if (kind.state === 'failed' || kind.state === 'cannot' || kind.state === 'view' || kind.state === 'read') {
      body.append(el('p', 'step-note', kind.note));
    }
    card.append(body);
    const row = card.firstElementChild;
    const more = row.querySelector('.step-more');
    more.onclick = () => {
      body.hidden = !body.hidden;
      more.setAttribute('aria-expanded', String(!body.hidden));
      if (body.hidden) this.open.delete(line.seq);
      else this.open.add(line.seq);
    };
    return card;
  }

  stepRow(line, kind) {
    const row = el('div', 'step-row');
    const mark = line.ok == null ? svg(SPINNER) : line.ok === false ? svg(CROSS) : svg(CHECK);
    mark.classList.add('step-mark');
    row.append(mark);
    const main = el('div', 'step-main');
    const title = el('div', 'step-title');
    title.append(el('span', 'step-name', this.title(line)));
    const detail = short(line.summary || line.error || '', 90);
    if (detail) title.append(document.createTextNode(`: ${detail}`));
    main.append(title);
    if (kind && (kind.state === 'value' || kind.state === 'revert') && line.seq != null) {
      const { undone, history } = this.chain(line.seq);
      const badge = el('span', `tag ${undone ? '' : 'ok'}`, undone ? 'Put back' : history.length ? 'Applied again' : 'Can be put back');
      main.append(badge);
    }
    if (kind && kind.note && kind.state !== 'value') main.append(el('div', 'step-note', kind.note));
    row.append(main);
    if (line.ms != null && line.ms > 0) row.append(el('span', 'step-time', line.ms < 1000 ? `${line.ms}ms` : `${(line.ms / 1000).toFixed(1)}s`));
    if (line.at) row.append(el('span', 'step-time', timeOf(line.at)));
    const more = el('button', 'step-more', 'Details');
    more.type = 'button';
    more.setAttribute('aria-expanded', 'false');
    row.append(more);
    return row;
  }

  revertArea(line) {
    const area = el('div', 'revert');
    const target = line.seq;
    const { head, undone, history } = this.chain(target);
    if (history.length) {
      const timeline = el('ol', 'timeline');
      const first = el('li', '');
      first.append(el('span', 'timeline-what', `Action #${target}: ${short(line.summary, 80)}`));
      first.append(el('time', '', timeOf(line.at)));
      timeline.append(first);
      for (const entry of history) {
        const item = el('li', entry.ok ? '' : 'bad');
        item.append(el('span', 'timeline-what', `${entry.ok ? (undone ? 'Reverted' : 'Reverted, then applied again') : 'Revert failed'}: ${short(entry.summary || entry.error, 90)}`));
        item.append(el('time', '', timeOf(entry.at)));
        timeline.append(item);
      }
      area.append(timeline);
    }
    const status = el('span', `tag ${undone ? '' : 'ok'}`, undone ? 'Currently put back' : 'Currently in place');
    const button = el('button', undone ? '' : 'quiet', undone ? 'Apply again' : 'Revert');
    button.type = 'button';
    button.setAttribute('aria-label', `${undone ? 'Apply again' : 'Revert'} action #${target}`);
    const earlier = Boolean(line.run && this.run && line.run !== this.run);
    button.disabled = this.isBusy() || earlier;
    if (this.isBusy()) button.title = 'Wait until the agent has finished';
    button.onclick = () => this.revert(head, line);
    const row = el('div', 'row');
    row.append(status, button);
    area.append(row);
    if (earlier) area.append(el('p', 'step-note', 'From an earlier run, so it can no longer be reverted here.'));
    return area;
  }

  async revert(seq, line) {
    if (seq == null) return;
    const now = this.lines.filter((entry) => entry.url).pop();
    if (now && line.url && pathOf(now.url) !== pathOf(line.url)) {
      const ok = await this.confirm(
        'This action was on another page. To put it back, the app has to reopen that page. Anything typed on the current page that was not saved will be lost.',
        'Reopen the page and put it back',
      );
      if (!ok) return;
    }
    try {
      const result = await this.invoke('chat_revert', { seq });
      const body = JSON.parse(result.text || '{}');
      if (result.ok) {
        this.notify({ what: body.summary ? `Put back: ${short(body.summary, 110)}` : 'Put back', ttl: 6000 });
      } else {
        this.notify({ what: 'This action could not be put back', why: String(body.error || result.text), kind: 'error', ttl: null });
      }
      await this.changed();
      this.refreshTurnCards();
    } catch (error) {
      this.notify({ what: 'Putting the action back failed', why: String(error), kind: 'error', ttl: null });
    }
  }

  /// Chat cards keep their own copy of the action line they were drawn from.
  /// After a revert, redraw their revert controls from the fresh action state.
  refreshTurnCards() {
    for (const card of document.querySelectorAll('.turn .step')) {
      const line = card._line;
      if (!line || line.seq == null) continue;
      const fresh = this.lines.find((entry) => entry.seq === line.seq && (entry.run || '') === (line.run || '')) || line;
      card._line = fresh;
      const area = card.querySelector('.step-body .revert');
      if (!area) continue;
      area.replaceWith(this.revertArea(fresh));
    }
  }

  confirm(message, action) {
    let dialog = document.getElementById('confirm');
    if (!dialog) {
      dialog = el('dialog', 'confirm');
      dialog.id = 'confirm';
      document.body.append(dialog);
    }
    dialog.replaceChildren();
    dialog.append(el('p', '', message));
    const row = el('div', 'row');
    const answer = new Promise((resolve) => {
      const no = el('button', '', 'Cancel');
      no.type = 'button';
      no.onclick = () => { dialog.close('cancel'); };
      const yes = el('button', 'primary', action);
      yes.type = 'button';
      yes.onclick = () => { dialog.close('yes'); };
      dialog.addEventListener('close', () => resolve(dialog.returnValue === 'yes'), { once: true });
      row.append(no, yes);
    });
    dialog.append(row);
    // Reset the reused dialog, so a previous yes cannot survive Escape.
    dialog.returnValue = 'cancel';
    dialog.showModal();
    return answer;
  }

  // ------------------------------------------------------------ a live turn

  /// Open the block that lists what the agent does for one message.
  beginTurn(before) {
    const block = el('div', 'turn');
    const list = el('ol', 'turn-list');
    const foot = el('p', 'turn-foot');
    block.append(list, foot);
    document.getElementById('messages').append(block);
    this.scroll();
    return { block, list, foot, before, started: Date.now() };
  }

  scroll() {
    const box = document.getElementById('messages');
    box.scrollTop = box.scrollHeight;
  }

  async liveTurn() {
    const turn = this.turn;
    if (!turn) return;
    let state;
    try {
      state = await this.invoke('turn_state');
    } catch (error) {
      return;
    }
    // The turn may have ended or been replaced while the reply was pending.
    if (this.turn !== turn) return;
    this.drawTurn(turn, state);
  }

  drawTurn(block, state) {
    block.list.replaceChildren();
    if (state.thinking && state.running) {
      const row = el('li', 'turn-row thinking');
      row.append(svg(SPINNER));
      row.append(el('span', '', state.calls.length ? 'Waiting for the model to decide the next step' : 'Waiting for the model'));
      block.list.append(row);
    }
    for (const call of state.calls || []) {
      const line = { tool: call.tool, args: call.args, ok: call.ok, summary: call.summary, ms: call.ms };
      const row = el('li', 'turn-row');
      row.append(this.stepRow(line, { state: 'turn' }));
      block.list.append(row);
    }
    const seconds = Math.round((Date.now() - block.started) / 1000);
    block.foot.textContent = state.stopping
      ? `Stopping after the current action (${seconds}s)`
      : state.running ? `${seconds}s` : '';
  }

  /// The turn ended: replace the live rows with the recorded actions, so each
  /// one carries its number and its put-back control.
  async endTurn(block, result) {
    this.turn = null;
    block.foot.textContent = `${Math.round((Date.now() - block.started) / 1000)}s, ${result.steps.length} action${result.steps.length === 1 ? '' : 's'}`;
    let live;
    try {
      live = await this.invoke('live_state');
    } catch (error) {
      live = null;
    }
    const recorded = ((live && live.steps) || []).filter((line) => line.seq > block.before).map((line) => ({ ...line, run: live.dir }));
    const used = new Set();
    block.list.replaceChildren();
    for (const step of result.steps) {
      const match = recorded.find((line) => !used.has(line.seq) && line.tool === step.tool.replace(/^bc_/, '') && sameJson(line.args, step.args));
      if (match) used.add(match.seq);
      block.list.append(match ? this.stepCard(match) : this.plainStep(step));
    }
    this.scroll();
  }

  plainStep(step) {
    const card = el('li', `step ${step.ok ? 'ok' : 'failed'}`);
    card.append(this.stepRow(step, { state: 'turn' }));
    return card;
  }

  failTurn(block, message) {
    this.turn = null;
    block.foot.textContent = '';
    const row = el('li', 'turn-row bad');
    row.append(svg(CROSS));
    row.append(el('span', '', short(message, 200)));
    block.list.append(row);
  }
}
