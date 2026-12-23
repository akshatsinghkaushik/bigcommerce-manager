// The in-page helpers that decide whether a control accepts text and what it is
// called. They need no DOM, so they can be tested here; the rest of probe.js
// needs a page and is covered by the live suites.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

globalThis.window = {};
globalThis.document = {};
globalThis.location = { pathname: '/', href: 'about:blank' };

const source = readFileSync(new URL('../src/probe.js', import.meta.url), 'utf8');
const bc = new Function(`${source}\nreturn __bc;`)();

const el = (tagName, props = {}) => ({
  tagName: tagName.toUpperCase(),
  type: props.type,
  disabled: props.disabled || false,
  readOnly: props.readOnly || false,
  isContentEditable: props.editable || false,
  getAttribute: (name) => props.attrs?.[name] ?? null,
});

test('text can only go into a field that holds it', () => {
  assert.equal(bc.typeable(el('input', { type: 'text' })), true);
  assert.equal(bc.typeable(el('input', { type: 'search' })), true);
  assert.equal(bc.typeable(el('textarea')), true);
  assert.equal(bc.typeable(el('div', { editable: true })), true);

  // The shapes that swallowed a value or sent it somewhere else.
  assert.equal(bc.typeable(el('button')), false);
  assert.equal(bc.typeable(el('a')), false);
  assert.equal(bc.typeable(el('select')), false);
  assert.equal(bc.typeable(el('input', { type: 'checkbox' })), false);
  assert.equal(bc.typeable(el('input', { type: 'file' })), false);
  assert.equal(bc.typeable(el('input', { type: 'date' })), false);
  assert.equal(bc.typeable(el('input', { type: 'text', disabled: true })), false);
  assert.equal(bc.typeable(el('input', { type: 'text', readOnly: true })), false);
});

test('a control is named by what it is, and pickers are not textboxes', () => {
  assert.equal(bc.roleOf(el('input', { type: 'text' })), 'textbox');
  assert.equal(bc.roleOf(el('input', { type: 'file' })), 'button');
  assert.equal(bc.roleOf(el('input', { type: 'range' })), 'slider');
  assert.equal(bc.roleOf(el('select')), 'combobox');
  assert.equal(bc.roleOf(el('a')), 'link');
  assert.equal(bc.roleOf(el('button')), 'button');
  assert.equal(bc.roleOf(el('div', { attrs: { role: 'tab' } })), 'tab');
});

test('a field reports its value, including a contenteditable field', () => {
  assert.equal(bc.fieldValue({ tagName: 'INPUT', type: 'text', value: 'hello' }), 'hello');
  assert.equal(bc.fieldValue({ tagName: 'INPUT', type: 'password', value: 'secret' }), null);
  assert.equal(
    bc.fieldValue({ tagName: 'DIV', isContentEditable: true, innerText: 'rich text', textContent: 'rich text' }),
    'rich text',
  );
  assert.equal(
    bc.fieldValue({ tagName: 'DIV', isContentEditable: true, textContent: 'fallback text' }),
    'fallback text',
  );
  assert.equal(bc.fieldValue({ tagName: 'SELECT', value: 'a' }), 'a');
});
