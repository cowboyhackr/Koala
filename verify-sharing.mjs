// Offline client checks. No HTTP requests, LAN listener or browser profile.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';
const file = readFileSync(new URL('./platform/shared-updates.html', import.meta.url), 'utf8');
const source = file.split('<script>')[1].split('</script>')[0];

function client(storage = new Map(), path = '/chat/sample') {
  const state = { reloads: 0, sends: 0, cleared: false };
  const events = {};
  const nodes = Object.fromEntries(
    [
      'reload',
      'retry',
      'copy',
      'use-mac',
      'recovery',
      'save-status',
      'workspace-connection',
      'connection-message',
      'reconnect',
    ].map((id) => [id, {}]),
  );
  const elements = Object.entries({ title: 'First', text: 'Draft', version: 'a.b' }).map(([name, value]) => ({
    name,
    value,
    disabled: false,
  }));
  elements.namedItem = (k) => elements.find((e) => e.name === k);
  const form = {
    elements,
    requestSubmit() {
      return form.onsubmit({ preventDefault() {} });
    },
    after(el) {
      state.previous = el;
    },
  };
  const runtime = {
    document: {
      body: {
        replaceChildren() {
          state.cleared = true;
        },
      },
      createElement() {
        return {
          append(...items) {
            this.items = items;
          },
        };
      },
      getElementById: (id) => nodes[id],
      querySelector: (selector) => (selector === 'form' ? form : selector === 'aside' ? {} : null),
    },
    sessionStorage: {
      getItem: (k) => storage.get(k) ?? null,
      setItem: (k, v) => storage.set(k, v),
      removeItem: (k) => storage.delete(k),
    },
    FormData: class {
      constructor(f) {
        return f.elements.filter((e) => !e.disabled).map((e) => [e.name, e.value]);
      }
    },
    URLSearchParams,
    location: {
      pathname: path,
      reload() {
        state.reloads++;
      },
      replace(url) {
        state.next = url;
      },
    },
    navigator: {
      clipboard: {
        writeText: async (text) => {
          state.copy = text;
        },
      },
    },
    addEventListener: (name, fn) => {
      events[name] = fn;
    },
    setTimeout(fn, delay) {
      state.delay = delay;
      return (state.timeout = fn);
    },
    clearTimeout(id) {
      if (id === state.timeout) state.timeout = undefined;
    },
    EventSource: class {
      static CLOSED = 2;
      readyState = 0;
      constructor() {
        state.stream = this;
      }
      close() {
        this.closed = true;
      }
    },
    async fetch(url, options) {
      state.sends++;
      state.sent = Object.fromEntries(options.body);
      if (state.receive) return state.receive(state.sent, options.headers);
      if (state.offline) throw Error('Unreachable');
      return { ok: !!state.ok, redirected: !!state.ok };
    },
  };
  runInNewContext(source, runtime);
  events.pageshow();
  const field = (name) => elements.namedItem(name);
  function type(text) {
    field('text').value = text;
    form.oninput();
  }
  function update(editable = true) {
    state.stream.onmessage({ data: JSON.stringify({ revision: 'new', editable }) });
  }
  return { form, nodes, field, state, type, update, events };
}

test('host changes preserve edits and retry sends the original field versions', async () => {
  const storage = new Map();
  const a = client(storage);
  a.type('Remote + draft');
  a.update();
  assert.equal(a.state.reloads, 0);
  assert.equal(a.nodes.recovery.hidden, false);
  a.state.offline = true;
  await a.form.requestSubmit();
  assert.equal(a.field('text').disabled, false);
  const other = client(storage, '/page/sample');
  assert.equal(other.field('text').value, 'Draft');
  const b = client(storage);
  assert.equal(b.field('text').value, 'Remote + draft');
  await b.nodes.retry.onclick();
  assert.equal(b.state.reloads, 0);
  await b.nodes.copy.onclick();
  assert.deepEqual(JSON.parse(b.state.copy), { title: 'First', text: 'Remote + draft' });
  b.state.ok = true;
  await b.nodes.retry.onclick();
  assert.deepEqual(b.state.sent, { version: 'a.b', text: 'Remote + draft', title: 'First' });
  assert.equal(b.state.reloads, 1);
  assert.equal(storage.size, 0);
});
test('Mac version retains a separate tab backup and revocation clears it', () => {
  const storage = new Map();
  const a = client(storage);
  a.type('<p>unsaved</p>');
  a.nodes['use-mac'].onclick();
  assert.equal(a.state.reloads, 1);
  const b = client(storage);
  assert.equal(b.field('text').value, 'Draft');
  assert.equal(JSON.parse(b.state.previous.items[1].textContent).text, '<p>unsaved</p>');
  b.type('Second');
  b.update(false);
  assert.equal(b.state.cleared, true);
  assert.equal(b.state.stream.closed, true);
  assert.equal(storage.size, 0);
});
test('a storage failure does not reload over unsaved edits', () => {
  const a = client({
    get() {
      throw Error();
    },
    set() {
      throw Error();
    },
  });
  a.type('Retain this draft');
  a.nodes['use-mac'].onclick();
  assert.equal(a.state.reloads, 0);
  assert.equal(a.field('text').value, 'Retain this draft');
  assert.equal(a.nodes.recovery.hidden, false);
});

test('only explicit send includes a grant and retry never submits a message', async () => {
  const storage = new Map();
  const { form, nodes, state, type } = client(storage);
  type('Check this draft');
  await form.onsubmit({ preventDefault() {}, submitter: { name: 'send', value: 'once' } });
  assert.equal(state.sent.send, 'once');
  assert.ok([...storage.values()].every((entry) => !entry.includes('once')));
  await nodes.retry.onclick();
  assert.equal(state.sent.send, undefined);
  assert.equal(state.sent.text, 'Check this draft');
});

test('retry reply leaves the draft separate and does not enter recovery storage', async () => {
  const storage = new Map();
  const { form, nodes, state, type } = client(storage);
  type('Continue editing');
  await form.onsubmit({ preventDefault() {}, submitter: { name: 'retry_reply', value: 'grant' } });
  assert.equal(state.sent.retry_reply, 'grant');
  assert.equal(state.sent.send, undefined);
  assert.equal(state.sent.text, 'Continue editing');
  assert.ok([...storage.values()].every((entry) => !entry.includes('grant')));
  await nodes.retry.onclick();
  assert.equal(state.sent.retry_reply, undefined);
});

test('creating a shared draft returns to Workspace only after a successful save', async () => {
  const storage = new Map();
  const a = client(storage, '/compose/example');
  a.type('New chat draft');
  await a.form.requestSubmit();
  assert.equal(a.state.next, undefined);
  assert.equal(storage.size, 1);
  a.state.ok = true;
  await a.nodes.retry.onclick();
  assert.equal(a.state.sent.text, 'New chat draft');
  assert.equal(a.state.sent.send, undefined);
  assert.equal(a.state.next, '/');
  assert.equal(a.state.reloads, 0);
  assert.equal(storage.size, 0);
});

test('a one-use run button never enters draft storage or retry handling', () => {
  const storage = new Map();
  const a = client(storage, '/agent/sample');
  assert.equal(a.form.onsubmit, undefined);
  assert.equal(a.form.oninput, undefined);
  assert.equal(a.nodes.retry.onclick, undefined);
  assert.equal(storage.size, 0);
  assert.equal(a.state.sends, 0);
});

test('file requests cannot be stored as drafts or resubmitted by recovery', () => {
  const storage = new Map();
  const a = client(storage, '/file-request/sample');
  assert.equal(a.form.onsubmit, undefined);
  assert.equal(a.form.oninput, undefined);
  assert.equal(a.nodes.retry.onclick, undefined);
  assert.equal(storage.size, 0);
  assert.equal(a.state.sends, 0);
});

test('normal stream ends do not interrupt editing and a manual reconnect only reads', () => {
  const a = client();
  const heartbeat = () =>
    a.state.stream.onmessage({ data: JSON.stringify({ revision: '{REVISION}', editable: true }) });
  heartbeat();
  a.type('Work in progress');
  const banner = a.nodes['workspace-connection'];
  const stream = a.state.stream;
  stream.onerror();
  assert.equal(banner.hidden, true);
  assert.ok(a.state.delay > 3000);
  a.state.timeout();
  assert.equal(banner.hidden, false);
  assert.match(a.nodes['connection-message'].textContent, /Reconnecting/);
  a.nodes.reconnect.onclick();
  assert.equal(stream.closed, true);
  assert.equal(stream.onmessage, null);
  assert.notEqual(stream, a.state.stream);
  heartbeat();
  assert.equal(banner.hidden, true);
  a.update();
  assert.equal(a.field('text').value, 'Work in progress');
  assert.equal(a.nodes.recovery.hidden, false);
  assert.equal(a.state.reloads, 0);
  assert.equal(a.state.sends, 0);
});

test('permanent closure and page restoration have only one live subscription', () => {
  const a = client();
  const first = a.state.stream;
  first.readyState = 2;
  first.onerror();
  assert.equal(a.nodes['workspace-connection'].hidden, false);
  assert.equal(a.nodes['connection-message'].textContent, 'Mac disconnected.');
  a.events.pagehide();
  assert.equal(first.closed, true);
  assert.equal(a.state.timeout, undefined);
  a.events.pageshow();
  assert.notEqual(first, a.state.stream);
  a.update(false);
  assert.equal(a.state.cleared, true);
  assert.equal(a.state.timeout, undefined);
  a.events.pageshow();
  assert.equal(a.state.stream.closed, true);
  assert.equal(a.state.sends, 0);
});

function accepted(version) {
  return { ok: true, status: 204, headers: { get: (key) => (key === 'X-Koala-Version' ? version : null) } };
}
test('shared editors keep typing and coalesce explicit saves without submitting later text', async () => {
  for (const type of ['chat', 'page', 'context', 'memory']) {
    const storage = new Map();
    const path = '/' + type + '/example';
    const a = client(storage, path);
    const sent = [];
    let resume;
    a.state.receive = (data, headers) => {
      assert.equal(headers['X-Koala-Save'], 'draft');
      sent.push(data);
      if (sent.length === 1)
        return new Promise((resolve) => {
          resume = resolve;
        });
      return accepted('second.receipt');
    };
    a.type('One');
    const pending = a.form.requestSubmit();
    assert.equal(a.field('text').disabled, false);
    a.type('Two');
    await a.form.requestSubmit();
    a.type('Three');
    await a.form.requestSubmit();
    a.type('Keep here');
    await a.form.onsubmit({ preventDefault() {}, submitter: { name: 'send', value: 'never' } });
    assert.equal(sent.length, 1);
    resume(accepted('first.receipt'));
    await pending;
    assert.deepEqual(sent, [
      { title: 'First', text: 'One', version: 'a.b' },
      { title: 'First', text: 'Three', version: 'first.receipt' },
    ]);
    assert.equal(a.state.reloads, 0);
    assert.equal(a.field('text').value, 'Keep here');
    a.state.stream.onmessage({
      data: JSON.stringify({ revision: 'current', version: 'second.receipt', editable: true }),
    });
    assert.equal(a.nodes['save-status'].textContent, 'Unsaved changes');
    a.update();
    assert.match(a.nodes['save-status'].textContent, /newer changes/);
    const b = client(storage, path);
    assert.equal(b.field('text').value, 'Keep here');
    assert.equal(b.field('version').value, 'second.receipt');
    b.state.receive = () => accepted('third.receipt');
    await b.nodes.retry.onclick();
    assert.equal(b.state.sent.text, 'Keep here');
    assert.equal(b.state.reloads, 1);
    assert.equal(storage.size, 0);
  }
});
test('a failed save stops the queue and access removal discards pending edits', async () => {
  for (const removed of [false, true]) {
    const storage = new Map();
    const a = client(storage);
    let resume;
    a.state.receive = () =>
      new Promise((resolve) => {
        resume = resolve;
      });
    a.type('One');
    const pending = a.form.requestSubmit();
    a.type('Two');
    await a.form.requestSubmit();
    if (removed) a.update(false);
    resume(removed ? accepted('ignored') : { ok: false, status: 409 });
    await pending;
    assert.equal(a.state.sends, 1);
    assert.equal(a.state.reloads, 0);
    if (removed) {
      assert.equal(storage.size, 0);
      assert.equal(a.state.cleared, true);
    } else {
      const b = client(storage);
      assert.equal(b.field('text').value, 'Two');
      assert.equal(b.field('version').value, 'a.b');
    }
  }
});
test('send, retry reply and new chat cannot queue any edits', async () => {
  for (const action of ['send', 'retry_reply', 'create']) {
    const a = client(new Map(), action === 'create' ? '/compose/new' : '/chat/sample');
    let resume;
    a.state.receive = (_, headers) => {
      assert.equal(headers['X-Koala-Save'], undefined);
      return new Promise((resolve) => {
        resume = resolve;
      });
    };
    const pending = a.form.onsubmit({ preventDefault() {}, submitter: { name: action, value: 'once' } });
    assert.equal(a.field('text').disabled, true);
    await a.form.requestSubmit();
    resume({ ok: true, redirected: true });
    await pending;
    assert.equal(a.state.sends, 1);
    assert.equal(a.field('text').disabled, false);
  }
});
