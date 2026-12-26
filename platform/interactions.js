// Runs in WKContentWorld.defaultClientWorld, never the site's script world.
// Rebuild one model-selected interaction at a time against the same offline
// response. Stale or ambiguous controls invalidate the entire reconstruction.
async function interactWithDocument(
  steps,
  { compact, available, sensitive, privateUrl, hasBox },
) {
  const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
  function read() {
    const text = (document.body?.innerText || '').trim();
    if (
      Array.from(
        document.querySelectorAll(
          'input[type=password],iframe[src*="captcha" i],iframe[src*="challenges." i],[autocomplete="one-time-code"]',
        ),
      ).some(hasBox) ||
      /verify you are human|checking your browser|enable javascript and cookies to continue|access denied|sign in to continue|restricted access/i.test(
        text,
      )
    )
      return { gated: true };
    const modal = document.querySelector('dialog:modal');
    const controls = [],
      elements = [];
    let remaining = 1500;
    for (const el of document.querySelectorAll(
      'a[href],input,select,button,details > summary,[role="button"],[role="tab"]',
    )) {
      if (controls.length === 100) break;
      if (
        (modal && !modal.contains(el)) ||
        !available(el) ||
        el.closest('[hidden],[aria-hidden="true" i],[inert],[download]') ||
        !el.checkVisibility?.({
          opacityProperty: true,
          visibilityProperty: true,
        })
      )
        continue;
      const label = compact(
        el.getAttribute('aria-label') ||
          el.labels?.[0]?.innerText ||
          el.placeholder ||
          el.innerText ||
          el.title ||
          el.name ||
          (el instanceof HTMLInputElement &&
            ['submit', 'button'].includes(el.type) &&
            el.value),
      );
      if (
        !label ||
        sensitive.test(
          [label, el.id, el.name, el.autocomplete, el.innerText].join(' '),
        )
      )
        continue;
      if (
        el.form &&
        (el.form.method !== 'get' ||
          el.form.querySelector('input[type=password],input[type=file]') ||
          privateUrl(el.form.getAttribute('action') || '') ||
          el.hasAttribute('formaction') ||
          el.hasAttribute('formmethod'))
      )
        continue;
      const common = {
        ref: controls.length + 1,
        label,
        y: Math.floor(el.getBoundingClientRect().top + scrollY),
      };
      let control;
      if (el instanceof HTMLAnchorElement) {
        const href = el.getAttribute('href');
        if (
          !href ||
          href.length > 4096 ||
          privateUrl(href) ||
          href.startsWith('#')
        )
          continue;
        control = { ...common, kind: 'link', href };
      } else if (
        el instanceof HTMLInputElement &&
        ['search', 'text', 'number', 'date'].includes(el.type) &&
        !el.readOnly &&
        (el.type === 'search' ||
          el.closest('[role="search"]') ||
          /search|find|filter|date|query|\bq\b|year|place|name|keyword|location|term/i.test(
            [label, el.id, el.name].join(' '),
          ))
      ) {
        control = { ...common, kind: 'field', type: el.type };
      } else if (
        el instanceof HTMLSelectElement &&
        !el.multiple &&
        el.options.length <= Math.min(500, remaining)
      ) {
        remaining -= el.options.length;
        const options = Array.from(el.options)
          .filter(
            (o) =>
              !o.matches(':disabled,[hidden]') &&
              o.value.length <= 500 &&
              !/[\r\n\0]/.test(o.value),
          )
          .map((o) => ({ label: compact(o.label), value: o.value }))
          .filter((o) => o.label);
        control = { ...common, kind: 'select', options };
      } else if (
        el.matches('button,summary,input[type=button],input[type=submit]') ||
        (!el.matches('input,textarea,select,a') &&
          el.matches('[role=button],[role=tab]'))
      ) {
        control = { ...common, kind: 'button' };
      } else continue;
      control.identity = JSON.stringify([
        el.tagName,
        el.type,
        el.id,
        el.name,
        control.kind,
        label,
        el.getAttribute('role'),
      ]).slice(0, 1000);
      controls.push(control);
      elements.push(el);
    }
    return {
      controls,
      elements,
      text: text.slice(0, 200000),
      title: compact(document.title),
      height: document.documentElement.scrollHeight,
      width: innerWidth,
      scrollTop: Math.max(0, Math.round(scrollY)),
    };
  }
  // Allow client-side rendering to replace controls. The worker also has a
  // hard deadline enforced outside the page's process.
  const signature = (state) =>
    JSON.stringify([state.text, state.title, state.controls]);
  const settle = async (initial, previous) => {
    let prior,
      stable = 0;
    const end = performance.now() + (initial ? 1450 : 650);
    do {
      await sleep(60);
      const state = read();
      if (state.gated) return state;
      const key = signature(state);
      stable = key === prior ? stable + 1 : 0;
      if (
        stable >= 2 &&
        key !== previous &&
        (!initial || state.controls.length)
      )
        return state;
      prior = key;
    } while (performance.now() < end);
    return read();
  };
  let state = await settle(true);
  for (const step of steps) {
    if (state.gated) return state;
    if (step.action === 'scroll') {
      if (!Number.isInteger(step.delta) || Math.abs(step.delta) > 3000)
        return { changed: true };
      window.scrollBy({ top: step.delta, behavior: 'instant' });
      state = await settle(false, signature(state));
      continue;
    }
    const i = step.ref - 1,
      target = state.elements[i],
      item = state.controls[i];
    if (
      !item ||
      item.identity !== step.identity ||
      !target.isConnected ||
      !available(target) ||
      state.controls.filter((c) => c.identity === item.identity).length !== 1
    )
      return { changed: true };
    if (step.action === 'click' && item.kind === 'button') {
      target.click();
    } else if (
      step.action === 'fill' &&
      ['field', 'select'].includes(item.kind) &&
      typeof step.value === 'string' &&
      Array.from(step.value).length <= 500 &&
      (item.kind !== 'select' ||
        (item.options.filter((v) => v.value === step.value).length === 1 &&
          item.options.some(
            (v) => v.value === step.value && v.label === step.choice,
          )))
    ) {
      target.value = step.value;
      if (target.value !== step.value) return { changed: true };
      for (const name of ['input', 'change'])
        target.dispatchEvent(new Event(name, { bubbles: true }));
    } else return { changed: true };
    state = await settle(
      false,
      step.action === 'click' ? signature(state) : undefined,
    );
  }
  if (state.gated) return state;
  delete state.elements;
  return {
    ...state,
    applied: steps.length,
    restoredFields: steps.filter((s) => s.action === 'fill').length,
  };
}
