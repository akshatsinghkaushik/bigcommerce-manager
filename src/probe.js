// The in-page half of the driver. This file is include_str!'d into the binary
// and injected into the page with Runtime.evaluate, so it must stay a plain
// script: no modules, no imports, no persistent state.
//
// The control panel renders every section inside a same-origin iframe
// (#content-iframe), so each call walks the frame tree, reads the DOM and
// returns plain JSON. Nothing survives between calls: navigating inside the
// iframe, or a React re-render, cannot leave us holding a stale element.
const __bc = (() => {
  const MAX_EL = 600;
  const INTER = 'a[href],button,input,select,textarea,summary,[role="button"],[role="link"],[role="tab"],[role="checkbox"],[role="radio"],[role="switch"],[role="menuitem"],[role="option"],[role="combobox"],[contenteditable="true"]';
  const coll = (s) => String(s == null ? '' : s).replace(/\s+/g, ' ').trim();

  // Every same-origin document reachable from the top window, with the offset
  // its content starts at in top-level viewport pixels.
  function docs() {
    const out = [];
    const seen = new Set();
    const visit = (win, ox, oy, depth, label) => {
      if (!win || depth > 5) return;
      let doc = null;
      try { doc = win.document; } catch (e) { return; }
      if (!doc || seen.has(doc)) return;
      seen.add(doc);
      out.push({ doc, win, ox, oy, depth, label });
      let frames = [];
      try { frames = Array.from(doc.querySelectorAll('iframe,frame')); } catch (e) { return; }
      for (const f of frames) {
        let r = null, w = null;
        try { r = f.getBoundingClientRect(); w = f.contentWindow; } catch (e) { continue; }
        if (!r || r.width < 2 || r.height < 2) continue;
        // Empty editor frames (TinyMCE and friends) only add noise.
        let src = '';
        try { src = String(f.src || ''); } catch (e) {}
        if (src === 'about:blank' || src === '') continue;
        visit(w, ox + r.left + (f.clientLeft || 0), oy + r.top + (f.clientTop || 0), depth + 1, f.id || f.name || 'iframe');
      }
    };
    visit(window, 0, 0, 0, 'top');
    return out;
  }

  // Every root a selector can be run against: the document, then each open
  // shadow root beneath it. querySelectorAll does not cross a shadow boundary,
  // and the control panel's newer screens put dialogs and menus behind one.
  function roots(doc) {
    const out = [doc];
    const walk = (node) => {
      let list = [];
      try { list = Array.from(node.querySelectorAll('*')); } catch (e) { return; }
      for (const el of list) {
        if (!el.shadowRoot) continue;
        out.push(el.shadowRoot);
        walk(el.shadowRoot);
      }
    };
    walk(doc);
    return out;
  }

  function deepQuery(doc, selector, visibleOnly) {
    for (const root of roots(doc)) {
      let list = null;
      try { list = Array.from(root.querySelectorAll(selector)); } catch (e) { throw new Error('bad selector: ' + selector); }
      if (!visibleOnly) {
        if (list[0]) return list[0];
        continue;
      }
      const hit = list.find((el) => shown(el));
      if (hit) return hit;
    }
    return null;
  }

  function inShadow(el) {
    try { return el.getRootNode() instanceof ShadowRoot; } catch (e) { return false; }
  }

  function shown(el) {
    if (!el.isConnected) return false;
    let r;
    try { r = el.getBoundingClientRect(); } catch (e) { return false; }
    if (r.width < 3 || r.height < 3) return false;
    const s = el.ownerDocument.defaultView.getComputedStyle(el);
    if (s.visibility === 'hidden' || s.display === 'none') return false;
    if (Number(s.opacity) < 0.05) return false;
    return true;
  }

  function roleOf(el) {
    const r = el.getAttribute('role');
    if (r) return r;
    const t = el.tagName.toLowerCase();
    if (t === 'a') return 'link';
    if (t === 'button' || t === 'summary') return 'button';
    if (t === 'select') return 'combobox';
    if (t === 'textarea') return 'textbox';
    if (t === 'input') {
      const ty = (el.type || 'text').toLowerCase();
      if (ty === 'checkbox') return 'checkbox';
      if (ty === 'radio') return 'radio';
      if (/^(submit|button|reset|image|file)$/.test(ty)) return 'button';
      if (ty === 'range') return 'slider';
      return 'textbox';
    }
    return t;
  }

  function nameOf(el) {
    const al = el.getAttribute('aria-label');
    if (al) return coll(al);
    const lb = el.labels && el.labels[0] ? coll(el.labels[0].innerText) : '';
    if (lb) return lb;
    if (el.tagName === 'SELECT') {
      return coll(el.getAttribute('aria-label') || el.getAttribute('name') || '') || 'select';
    }
    // Cards and links often carry a title and a description in one block. The
    // first line is the name; the rest is prose about it.
    const first = String(el.innerText || '')
      .split('\n')
      .map(coll)
      .find((line) => line.length > 0);
    if (first) return first.slice(0, 90);
    return coll(el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || el.getAttribute('name') || el.value).slice(0, 90);
  }

  // A stable identity that does not depend on the field's current value: an
  // input with no label, placeholder, title, alt or name gets no name here
  // rather than falling back to its text.
  function stableNameOf(el) {
    const al = el.getAttribute('aria-label');
    if (al) return coll(al);
    const lb = el.labels && el.labels[0] ? coll(el.labels[0].innerText) : '';
    if (lb) return lb;
    if (el.tagName === 'SELECT') {
      return coll(el.getAttribute('aria-label') || el.getAttribute('name') || '') || 'select';
    }
    return coll(el.getAttribute('placeholder') || el.getAttribute('title') || el.getAttribute('alt') || el.getAttribute('name') || '').slice(0, 90);
  }

  function identOf(el) {
    return { role: roleOf(el), tag: (el.tagName || '').toLowerCase(), type: el.type || '', name: stableNameOf(el) };
  }

  function stateOf(el) {
    const st = [];
    if (el.disabled) st.push('disabled');
    if (el.readOnly) st.push('readonly');
    if (el.required) st.push('required');
    if (el.type === 'checkbox' || el.type === 'radio') st.push(el.checked ? 'checked' : 'unchecked');
    if (el.getAttribute('aria-expanded') === 'true') st.push('expanded');
    if (el.getAttribute('aria-selected') === 'true') st.push('selected');
    if (el.tagName === 'SELECT') {
      const o = el.options[el.selectedIndex];
      if (o) st.push('value=' + coll(o.text).slice(0, 40));
    } else if (el.value && /^(text|search|email|number|tel|url|password|date|datetime-local)$/i.test(el.type || '')) {
      st.push('value=' + String(el.value).slice(0, 60));
    }
    return st;
  }

  // A child-index path from documentElement: stable across re-renders that do
  // not change the shape of the tree, and cheap to resolve again next call.
  function pathOf(el) {
    const p = [];
    let cur = el;
    while (cur && cur.parentElement) {
      p.unshift(Array.prototype.indexOf.call(cur.parentElement.children, cur));
      cur = cur.parentElement;
    }
    return p;
  }

  function at(doc, path) {
    let el = doc.documentElement;
    for (const i of path || []) {
      if (!el) return null;
      el = el.children[i];
    }
    return el || null;
  }

  // Scroll the element into view, then every frame that holds it. Only then can
  // a real mouse press at its centre land on it.
  function reveal(d, el) {
    try { el.scrollIntoView({ block: 'center', inline: 'center' }); } catch (e) {}
    let w = d.doc.defaultView;
    let guard = 0;
    while (w && w !== window.top && guard++ < 6) {
      let fe = null;
      try { fe = w.frameElement; } catch (e) { break; }
      if (!fe) break;
      try { fe.scrollIntoView({ block: 'center' }); } catch (e) {}
      w = fe.ownerDocument.defaultView;
    }
    return el.getBoundingClientRect();
  }

  // A checkbox or radio reports whether it is ticked; anything else reports nothing.
  function checkedState(el) {
    return { checked: el.type === 'checkbox' || el.type === 'radio' ? !!el.checked : null };
  }

  function fieldValue(el) {
    if (el.isContentEditable) {
      try { return String(el.innerText != null ? el.innerText : (el.textContent || '')); } catch (e) { return null; }
    }
    if (el.value === undefined || el.value === null) return null;
    if (el.type === 'password') return null;
    return String(el.value);
  }

  // Only these accept typed text; a button, link or picker must not swallow a
  // value, and a disabled or read-only field would send the text elsewhere.
  function typeable(el) {
    const tag = (el.tagName || '').toLowerCase();
    if (el.disabled || el.readOnly) return false;
    if (tag === 'textarea') return true;
    if (tag === 'input') {
      const bad = ['button','submit','reset','checkbox','radio','file','image','range','color','date','datetime-local','time','month','week'];
      return !bad.includes((el.type || '').toLowerCase());
    }
    return !!el.isContentEditable;
  }

  // The current offset of a document inside the top-level viewport, read from
  // the live frame rectangles. reveal() can scroll a parent frame after docs()
  // recorded the old offsets, so callers measure again after scrolling.
  function frameOffset(d) {
    let ox = 0, oy = 0;
    let win = d.win;
    let guard = 0;
    while (win && win !== window.top && guard++ < 8) {
      let fe = null;
      try { fe = win.frameElement; } catch (e) { break; }
      if (!fe) break;
      const r = fe.getBoundingClientRect();
      ox += r.left + (fe.clientLeft || 0);
      oy += r.top + (fe.clientTop || 0);
      win = fe.ownerDocument.defaultView;
    }
    return { ox, oy };
  }

  function pointOf(d, el, scroll) {
    let r;
    let ox = d.ox, oy = d.oy;
    if (scroll) {
      r = reveal(d, el);
      const off = frameOffset(d);
      ox = off.ox;
      oy = off.oy;
    } else {
      r = el.getBoundingClientRect();
    }
    return {
      x: Math.round(ox + r.left + Math.max(Math.min(r.width / 2, r.width - 2), 2)),
      y: Math.round(oy + r.top + Math.max(Math.min(r.height / 2, r.height - 2), 2)),
      w: Math.round(r.width),
      h: Math.round(r.height),
      box: [Math.round(ox + r.left), Math.round(oy + r.top), Math.round(r.width), Math.round(r.height)],
    };
  }

  // The counter lives on the window, so markers stay unique across probe calls
  // even though a new copy of this library is injected each time. Old markers
  // are never cleared or reused: an undo recipe may still point at one.
  let markerSeq = Number(window.__bcMarkerSeq) || 0;

  // One ownership index per probe call: marker -> element, or null when more
  // than one element carries it. Avoids a whole-page walk per shadow control.
  let markerOwners = null;

  function markerIndex() {
    const owners = new Map();
    for (const d of docs()) {
      for (const root of roots(d.doc)) {
        let found = [];
        try { found = Array.from(root.querySelectorAll('[data-bc-ref]')); } catch (e) {}
        for (const el of found) {
          const m = el.getAttribute('data-bc-ref');
          if (!m) continue;
          owners.set(m, owners.has(m) ? null : el);
        }
      }
    }
    return owners;
  }

  // Reuse the element's own marker when it still identifies only this element;
  // otherwise allocate a marker no other element carries. Markers from earlier
  // probe calls stay on the page because undo recipes may refer to them.
  function markerFor(el) {
    if (!markerOwners) markerOwners = markerIndex();
    const existing = el.getAttribute('data-bc-ref');
    if (existing && markerOwners.get(existing) === el) return existing;
    let n = markerSeq;
    for (;;) {
      n++;
      const m = 'r' + n;
      if (markerOwners.get(m) === undefined) {
        markerSeq = n;
        window.__bcMarkerSeq = n;
        try { el.setAttribute('data-bc-ref', m); } catch (e) {}
        markerOwners.set(m, el);
        return m;
      }
    }
  }

  // A shadow element has no child-index path from the document. Give it a
  // marker and return m only, never a path relative to its shadow root.
  function refOf(el, f) {
    if (inShadow(el)) return { f, m: markerFor(el) };
    return { f, p: pathOf(el) };
  }

  // Resolve a concrete element from either a child-index path or a marker.
  function resolve(d, ref) {
    if (ref && ref.p) return at(d.doc, ref.p);
    if (ref && ref.m) return deepQuery(d.doc, '[data-bc-ref="' + ref.m + '"]');
    return null;
  }

  function rowTextOf(el) {
    let tr = null;
    try { tr = el.closest('tr'); } catch (e) {}
    if (!tr) return undefined;
    return coll(tr.innerText).slice(0, 120);
  }

  function scan(opts) {
    opts = opts || {};
    const max = Math.min(Number(opts.max) || 300, MAX_EL);
    const ds = docs();
    // Deepest frame first: the page body is what an agent reads, and the shell's
    // side navigation would otherwise eat every ref before the content.
    const groups = ds.map((d, fi) => ({ d, fi, els: [], heads: [] })).reverse();
    for (const g of groups) {
      let list = [];
      for (const root of roots(g.d.doc)) {
        try { list = list.concat(Array.from(root.querySelectorAll(INTER))); } catch (e) {}
      }
      for (const el of list) {
        if (!shown(el)) continue;
        const pt = pointOf(g.d, el, false);
        const item = {
          ref: 0,
          f: g.fi,
          p: inShadow(el) ? undefined : pathOf(el),
          m: undefined,
          role: roleOf(el),
          name: nameOf(el),
          state: stateOf(el),
          inputType: el.type || undefined,
          inTable: el.closest('table') ? true : undefined,
          row: (() => {
            // Which row this control lives in, so a probe can count per-row
            // controls (approve, edit) instead of only page-level actions.
            let n = el.closest('tr');
            if (!n) return undefined;
            const tbody = n.parentElement;
            if (!tbody) return undefined;
            return Array.prototype.indexOf.call(tbody.children, n);
          })(),
          rowText: rowTextOf(el),
          options: el.tagName === 'SELECT' ? Array.from(el.options).slice(0, 60).map((o) => ({ text: coll(o.text).slice(0, 60), value: String(o.value).slice(0, 60), selected: o.selected })) : undefined,
          x: pt.x,
          y: pt.y,
          box: pt.box,
        };
        if (!item.p) {
          // A shadow element has no child-index path from the document, so it
          // carries a marker attribute and is found by it next time.
          item.m = markerFor(el);
        }
        const href = el.getAttribute('href');
        if (href && el.tagName === 'A') item.href = href;
        g.els.push(item);
      }
      let hs = [];
      try { hs = Array.from(g.d.doc.querySelectorAll('h1,h2,h3')); } catch (e) {}
      for (const h of hs) {
        if (!shown(h)) continue;
        const t = coll(h.innerText);
        if (t) g.heads.push({ f: g.fi, level: h.tagName.toLowerCase(), text: t.slice(0, 120) });
      }
    }
    const elements = [];
    const headings = [];
    for (const g of groups) {
      for (const el of g.els) {
        if (elements.length >= max) break;
        el.ref = elements.length;
        elements.push(el);
      }
      for (const h of g.heads) headings.push(h);
      if (elements.length >= max) break;
    }
    // The section body is the deepest document that carries real text; the top
    // document is just the shell's side navigation.
    let main = ds[ds.length - 1] || ds[0];
    let best = -1;
    ds.forEach((d) => {
      let len = 0;
      try { len = d.doc.body ? d.doc.body.innerText.length : 0; } catch (e) {}
      if (d.depth > 0 && len > best) { best = len; main = d; }
    });
    let text = '';
    try { text = coll(main.doc.body.innerText); } catch (e) {}
    const frames = ds.map((d, i) => {
      let url = '', title = '';
      try { url = d.doc.location.href; } catch (e) {}
      try { title = coll(d.doc.title); } catch (e) {}
      return { i, depth: d.depth, label: d.label, url, title };
    });
    return {
      url: location.href,
      title: document.title || '',
      frames,
      mainFrame: ds.indexOf(main),
      elements,
      headings: headings.slice(0, 40),
      text: String(opts.text) === '0' ? '' : text.slice(0, Number(opts.limit) || 6000),
      counts: { elements: elements.length, docs: ds.length },
    };
  }

  // Cheap fingerprint used to tell whether the page has stopped changing.
  function sig() {
    let n = 0, len = 0;
    const urls = [];
    const ds = docs();
    ds.forEach((d) => {
      try { n += d.doc.querySelectorAll(INTER).length; } catch (e) {}
      try { len += d.doc.body ? d.doc.body.innerText.length : 0; } catch (e) {}
      try { urls.push(d.doc.location.href); } catch (e) {}
    });
    let ready = true;
    ds.forEach((d) => { try { if (d.doc.readyState !== 'complete') ready = false; } catch (e) {} });
    // The shell mounts its content frame empty and fills it a moment later, so
    // a blank content frame means the page is not ready even though it is
    // "complete".
    let pending = false;
    try {
      const onShell = location.pathname.startsWith('/manage') && location.pathname.indexOf('/microapps/') === -1;
      const frame = document.querySelector('#content-iframe');
      if (onShell && !frame) {
        // The shell mounts its content frame from script, so its absence on a
        // control panel page means the page has not started yet.
        pending = true;
      } else if (frame) {
        const inner = frame.contentDocument;
        const url = inner && inner.location ? String(inner.location.href) : '';
        const body = inner && inner.body ? coll(inner.body.innerText) : '';
        pending = !inner || url === 'about:blank' || body.length < 60;
      }
    } catch (e) {}
    return { n, len, ready, pending, urls: urls.join('|') };
  }

  function locate(ref) {
    const ds = docs();
    const d = ds[Number(ref.f)];
    if (!d) return { ok: false, reason: 'frame gone' };
    const el = resolve(d, ref);
    if (!el) return { ok: false, reason: 'element gone' };
    const pt = pointOf(d, el, true);
    return { ok: true, f: Number(ref.f), p: !inShadow(el) ? pathOf(el) : undefined, m: inShadow(el) ? (ref.m || el.getAttribute('data-bc-ref') || undefined) : undefined, name: nameOf(el), role: roleOf(el), ident: identOf(el), value: fieldValue(el), typeable: typeable(el), editable: !!el.isContentEditable, href: el.getAttribute('href') || undefined, rowText: rowTextOf(el), ...checkedState(el), ...pt };
  }

  // Focus the element itself rather than clicking its coordinates, which can
  // land on whatever scrolled under the point.
  function focus(q) {
    const ds = docs();
    const d = ds[Number(q.f)];
    if (!d) return { ok: false, reason: 'frame gone' };
    const el = resolve(d, q);
    if (!el) return { ok: false, reason: 'element gone' };
    try { el.scrollIntoView({ block: 'center' }); } catch (e) {}
    try { el.focus(); } catch (e) {}
    const active = d.doc.activeElement === el || (d.doc.activeElement && el.contains(d.doc.activeElement));
    return { ok: !!active, focused: nameOf(el), active: !!active };
  }

  function matches(el, need) {
    return coll(nameOf(el)).toLowerCase() === need || coll(el.innerText).toLowerCase() === need;
  }

  function disabledOf(el) {
    try { return !!el.disabled || el.getAttribute('aria-disabled') === 'true'; } catch (e) { return false; }
  }

  function firstMatch(ds, need, exact) {
    for (const pass of exact ? [0] : [0, 1]) {
      for (let fi = 0; fi < ds.length; fi++) {
        let list = [];
        try { list = Array.from(ds[fi].doc.querySelectorAll(INTER)); } catch (e) { continue; }
        for (const el of list) {
          if (!shown(el) || disabledOf(el)) continue;
          if (pass === 0 ? matches(el, need) : coll(nameOf(el) + ' ' + el.innerText).toLowerCase().indexOf(need) !== -1) {
            return { f: fi, p: pathOf(el), el, d: ds[fi] };
          }
        }
      }
    }
    // A label is the visible half of a control that is often hidden. Match it
    // and hand back the control it owns.
    for (let fi = 0; fi < ds.length; fi++) {
      let labels = [];
      try { labels = Array.from(ds[fi].doc.querySelectorAll('label')); } catch (e) { continue; }
      for (const label of labels) {
        if (!shown(label)) continue;
        if (coll(label.innerText).toLowerCase() === need) {
          const control = label.control || label;
          if (disabledOf(control)) continue;
          return { f: fi, p: pathOf(control), el: control, d: ds[fi] };
        }
      }
    }
    return null;
  }

  // Resolve by CSS selector (across the frame tree) or by visible text.
  function seek(q) {
    const ds = docs();
    if (q.selector) {
      const fi = q.frame == null ? null : Number(q.frame);
      const order = fi == null ? ds.map((d, i) => i) : [fi];
      // A small model often passes an ARIA role ("textbox") where a CSS
      // selector belongs. CSS wins; a role only resolves when exactly one
      // element on the whole page has it.
      const ROLE = ['textbox', 'combobox', 'button', 'link', 'checkbox', 'radio'];
      const byRole = ROLE.includes(String(q.selector).toLowerCase());
      for (const i of order) {
        const d = ds[i];
        if (!d) continue;
        let el = null;
        try { el = deepQuery(d.doc, q.selector, true); } catch (e) {
          if (!byRole) throw new Error('bad selector: ' + q.selector);
        }
        if (el && shown(el)) {
          const pt = pointOf(d, el, true);
          return { ok: true, ...refOf(el, i), name: nameOf(el), role: roleOf(el), ident: identOf(el), value: fieldValue(el), typeable: typeable(el), editable: !!el.isContentEditable, disabled: disabledOf(el), ...checkedState(el), ...pt };
        }
      }
      if (byRole) {
        const hits = [];
        for (const i of order) {
          const d = ds[i];
          if (!d) continue;
          let list = [];
          for (const root of roots(d.doc)) {
            try { list = list.concat(Array.from(root.querySelectorAll(INTER))); } catch (e) {}
          }
          for (const e of list) {
            if (shown(e) && roleOf(e).toLowerCase() === String(q.selector).toLowerCase()) hits.push({ i, e });
          }
        }
        if (hits.length === 1) {
          const { i, e } = hits[0];
          const pt = pointOf(ds[i], e, true);
          return { ok: true, ...refOf(e, i), name: nameOf(e), role: roleOf(e), ident: identOf(e), value: fieldValue(e), typeable: typeable(e), editable: !!e.isContentEditable, disabled: disabledOf(e), ...checkedState(e), ...pt };
        }
        if (hits.length > 1) {
          const names = hits.slice(0, 10).map(({ e }) => '"' + nameOf(e) + '"').join(', ');
          const more = hits.length > 10 ? ' and ' + (hits.length - 10) + ' more' : '';
          return { ok: false, reason: 'several ' + q.selector + ' elements: ' + names + more + '; pass text with the label you want' };
        }
      }
      return { ok: false, reason: 'no visible element matches ' + q.selector };
    }
    if (q.text) {
      const hit = firstMatch(ds, coll(q.text).toLowerCase(), !!q.exact);
      if (!hit) return { ok: false, reason: 'no element with text ' + q.text };
      const pt = pointOf(hit.d, hit.el, true);
      const el = hit.el;
      return { ok: true, ...refOf(el, hit.f), name: nameOf(el), role: roleOf(el), ident: identOf(el), value: fieldValue(el), typeable: typeable(el), editable: !!el.isContentEditable, disabled: disabledOf(el), ...checkedState(el), ...pt };
    }
    if (q.focused) {
      for (let i = ds.length - 1; i >= 0; i--) {
        let el = ds[i].doc.activeElement;
        if (!el || el === ds[i].doc.body) continue;
        // The active element of a shadow root is reported as its host.
        while (el && el.shadowRoot && el.shadowRoot.activeElement) el = el.shadowRoot.activeElement;
        if (!shown(el)) continue;
        const pt = pointOf(ds[i], el, true);
        return { ok: true, ...refOf(el, i), name: nameOf(el), role: roleOf(el), ident: identOf(el), value: fieldValue(el), typeable: typeable(el), editable: !!el.isContentEditable, ...checkedState(el), ...pt };
      }
      return { ok: false, reason: 'no field is focused; click one first or give ref, selector or text' };
    }
    return { ok: false, reason: 'need ref, selector or text' };
  }

  function text(opts) {
    opts = opts || {};
    const ds = docs();
    const d = opts.f != null ? ds[Number(opts.f)] : ds[ds.length - 1];
    if (!d) return '';
    try { return coll(d.doc.body.innerText).slice(0, Number(opts.limit) || 20000); } catch (e) { return ''; }
  }

  function links() {
    const out = [];
    const ds = docs();
    ds.forEach((d, fi) => {
      let list = [];
      try { list = Array.from(d.doc.querySelectorAll('a[href]')); } catch (e) { return; }
      for (const a of list) {
        if (out.length > 500) return;
        if (!shown(a)) continue;
        out.push({ text: coll(a.innerText).slice(0, 90), href: a.href, f: fi });
      }
    });
    return out;
  }

  function query(q) {
    const ds = docs();
    const fi = q.frame == null ? null : Number(q.frame);
    const order = fi == null ? ds.map((d, i) => i) : [fi];
    const limit = Math.min(Number(q.limit) || 50, 300);
    const rows = [];
    for (const i of order) {
      const d = ds[i];
      if (!d) continue;
      let list = [];
      for (const root of roots(d.doc)) {
        try { list = list.concat(Array.from(root.querySelectorAll(q.selector))); } catch (e) { throw new Error('bad selector: ' + q.selector); }
      }
      for (const el of list) {
        if (rows.length >= limit) break;
        if (!shown(el)) continue;
        rows.push({
          tag: el.tagName.toLowerCase(),
          text: coll(el.innerText).slice(0, 300),
          href: el.getAttribute('href') || null,
          value: el.value === undefined ? null : String(el.value),
          type: el.type || null,
          checked: el.type === 'checkbox' || el.type === 'radio' ? !!el.checked : null,
          ...refOf(el, i),
        });
      }
      if (rows.length >= limit) break;
    }
    return rows;
  }

  function find(q) {
    const needle = coll(q.text).toLowerCase();
    if (!needle) return [];
    const ds = docs();
    const out = [];
    ds.forEach((d, fi) => {
      let body = null;
      try { body = d.doc.body; } catch (e) { return; }
      if (!body) return;
      const walker = d.doc.createTreeWalker(body, NodeFilter.SHOW_TEXT);
      let node;
      while ((node = walker.nextNode()) && out.length < 20) {
        const raw = node.nodeValue || '';
        if (raw.toLowerCase().indexOf(needle) === -1) continue;
        const el = node.parentElement;
        if (!el || !shown(el)) continue;
        const host = el.closest(INTER) || el;
        out.push({
          context: coll(raw).slice(0, 160),
          ...refOf(host, fi),
          role: roleOf(host),
          name: nameOf(host),
        });
      }
    });
    return out;
  }

  function setValue(ref) {
    const ds = docs();
    const d = ds[Number(ref.f)];
    if (!d) return { ok: false, reason: 'frame gone' };
    const el = resolve(d, ref);
    if (!el) return { ok: false, reason: 'element gone' };
    if (el.tagName !== 'SELECT' || !el.options) {
      return { ok: false, reason: '"' + nameOf(el) + '" is not a select' };
    }
    const value = ref.value;
    // A caller usually has the option's label, not its value: match the text
    // when the value itself selects nothing.
    let pick = String(value);
    const options = Array.from(el.options);
    if (!options.some((o) => o.value === pick)) {
      const byText = options.find((o) => coll(o.text).toLowerCase() === String(value).toLowerCase());
      if (!byText) {
        const names = options.slice(0, 12).map((o) => coll(o.text)).join(', ');
        return { ok: false, reason: 'select has no option "' + value + '"; options: ' + names };
      }
      pick = byText.value;
    }
    const proto = Object.getPrototypeOf(el);
    const desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (desc && desc.set) desc.set.call(el, pick);
    else el.value = pick;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    el.dispatchEvent(new Event('blur', { bubbles: true }));
    return { ok: true, value: el.value, tags: Array.from(el.selectedOptions || []).map((o) => o.text) };
  }

  // Empty a field through the native setter so a controlled input updates its
  // state, then leave the caret there for real keystrokes to land on.
  function clearField(ref) {
    const ds = docs();
    const d = ds[Number(ref.f)];
    if (!d) return { ok: false, reason: 'frame gone' };
    const el = resolve(d, ref);
    if (!el) return { ok: false, reason: 'element gone' };
    try { el.focus(); } catch (e) {}
    if (el.isContentEditable) el.textContent = '';
    else {
      const desc = Object.getOwnPropertyDescriptor(Object.getPrototypeOf(el), 'value');
      if (desc && desc.set) desc.set.call(el, '');
      else el.value = '';
    }
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    const sel = el.setSelectionRange;
    if (sel) { try { el.setSelectionRange(el.value.length, el.value.length); } catch (e) {} }
    return { ok: true, value: fieldValue(el) };
  }

  // Check or uncheck through the element's own click, which every framework
  // listens to, then report what actually happened.
  function setChecked(ref) {
    const ds = docs();
    const d = ds[Number(ref.f)];
    if (!d) return { ok: false, reason: 'frame gone' };
    let el = resolve(d, ref);
    if (!el) return { ok: false, reason: 'element gone' };
    if (el.tagName === 'LABEL' && el.control) el = el.control;
    const want = ref.checked === undefined ? !el.checked : !!ref.checked;
    if (el.checked !== want) el.click();
    return { ok: true, checked: el.checked, name: nameOf(el) };
  }

  // Set many labelled checkboxes in one pass. The permission grid is a hundred
  // controls behind labels, and a round trip per control drifts as the list
  // re-renders. The input is often hidden, so a click that does not take is
  // retried on the label itself, and the state read back is the input's.
  function setCheckedMany(q) {
    const ds = docs();
    const wantOn = (q.on || []).map((n) => coll(n).toLowerCase());
    const wantOff = (q.off || []).map((n) => coll(n).toLowerCase());
    const touched = {};
    let changed = 0;
    let missed = [];
    for (const name of wantOn.concat(wantOff)) touched[name] = false;
    for (const d of ds) {
      let labels = [];
      try { labels = Array.from(d.doc.querySelectorAll('label')); } catch (e) { continue; }
      for (const label of labels) {
        const text = coll(label.innerText).toLowerCase();
        if (!(text in touched) || touched[text]) continue;
        const ctl = label.control || null;
        if (!ctl || (ctl.type !== 'checkbox' && ctl.type !== 'radio')) continue;
        const want = q.on ? wantOn.includes(text) : !wantOff.includes(text);
        if (ctl.checked !== want) {
          ctl.click();
          if (ctl.checked !== want) label.click();
        }
        touched[text] = true;
        if (ctl.checked === want) changed += 1;
        else missed.push(text);
      }
    }
    const notFound = Object.keys(touched).filter((k) => !touched[k]);
    return { changed, missed, notFound };
  }

  // Read checkbox states by label text in one pass, so a later call knows
  // what to put back. A label that is not on the page reports null.
  function readChecked(q) {
    const ds = docs();
    const want = (q.names || []).map((n) => coll(n).toLowerCase());
    const seen = {};
    for (const d of ds) {
      let labels = [];
      try { labels = Array.from(d.doc.querySelectorAll('label')); } catch (e) { continue; }
      for (const label of labels) {
        const text = coll(label.innerText).toLowerCase();
        const ctl = label.control || null;
        if (!want.includes(text) || seen[text] !== undefined) continue;
        if (!ctl || (ctl.type !== 'checkbox' && ctl.type !== 'radio')) continue;
        seen[text] = !!ctl.checked;
      }
    }
    return { values: want.map((n) => ({ name: n, checked: seen[n] === undefined ? null : seen[n] })) };
  }

  function scroll(q) {
    const ds = docs();
    let d = q.f != null ? ds[Number(q.f)] : null;
    if (!d) {
      d = ds.slice().reverse().find((x) => {
        try { return x.doc.documentElement.scrollHeight > x.doc.defaultView.innerHeight + 20; } catch (e) { return false; }
      }) || ds[ds.length - 1];
    }
    const win = d.doc.defaultView;
    const amount = Number(q.amount) || Math.round(win.innerHeight * 0.8);
    if (q.dir === 'top') win.scrollTo(0, 0);
    else if (q.dir === 'bottom') win.scrollTo(0, d.doc.documentElement.scrollHeight);
    else win.scrollBy(0, q.dir === 'up' ? -amount : amount);
    const y = Math.round(win.scrollY);
    const h = d.doc.documentElement.scrollHeight;
    return { f: ds.indexOf(d), scrollY: y, scrollHeight: h, pct: h ? Math.round((y / h) * 100) : 0 };
  }

  // Resolve a target to the live element, for callers that need a remote
  // object rather than coordinates (setting files on a file input).
  function node(q) {
    const ds = docs();
    if (q.text && !q.selector) {
      const hit = firstMatch(ds, coll(q.text).toLowerCase());
      if (!hit) return null;
      return hit.el.tagName === 'LABEL' && hit.el.control ? hit.el.control : hit.el;
    }
    if (q.f != null && (q.p || q.m)) {
      const d = ds[Number(q.f)];
      return d ? resolve(d, q) : null;
    }
    if (q.selector) {
      for (const d of ds) {
        let el = null;
        try { el = deepQuery(d.doc, q.selector, true); } catch (e) { throw new Error('bad selector: ' + q.selector); }
        if (el && shown(el)) return el;
      }
      return null;
    }
    if (q.text) {
      const hit = firstMatch(ds, coll(q.text).toLowerCase());
      return hit ? hit.el : null;
    }
    return null;
  }

  return { docs, scan, sig, locate, focus, seek, text, links, query, find, setValue, clearField, setChecked, setCheckedMany, readChecked, scroll, node, roleOf, typeable, checkedState, fieldValue };
})();
