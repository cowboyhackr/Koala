// WKContentWorld.defaultClientWorld in a transient, network-disabled frame.
// This enumerates search controls. It never evaluates an action from a model.
(async () => {
  if (window === top || window.parent !== top) return;
  const send = report => {
    const post = () => webkit.messageHandlers.layoutReport.postMessage(report);
    if (typeof viewportTop !== 'number' || report.gated) return post();
    const position = () => {
      window.scrollTo({top:viewportTop,behavior:'instant'});
      setTimeout(() => { report.scrollTop = Math.round(window.scrollY); post(); }, 120);
    };
    if (document.readyState === 'complete') position();
    else window.addEventListener('load',position,{once:true});
  };
  const hasBox = el => el.getClientRects().length > 0 &&
    !['hidden','collapse'].includes(getComputedStyle(el).visibility);
  const visible = el => {
    if (!hasBox(el)) return false;
    // WebKit may give a descendant of closed details a nonempty box.
    for (let node=el.parentElement; node; node=node.parentElement) {
      if (node.tagName==='DETAILS' && !node.open &&
          !node.querySelector(':scope > summary')?.contains(el)) return false;
    }
    return true;
  };
  // Recreate only the browser's built-in disclosure state. No synthetic
  // clicks, page event handlers, arbitrary selectors or navigation.
  const triggers = [...document.querySelectorAll('details > summary,button[popovertarget],input[popovertarget],button[commandfor][command]')];
  const disclosure = new Map(triggers.map((el,index)=>[el,index]));
  const modals = [];
  function available(el) {
    const active = modals.at(-1);
    return (!active || active.contains(el)) && !el.closest('[inert],[aria-disabled="true" i]') &&
      !el.matches(':disabled') && !el.isContentEditable && visible(el);
  }
  function disclosureTarget(el) {
    if (el.tagName === 'SUMMARY') {
      const target = el.parentElement;
      return target.querySelector(':scope > summary') === el ? {target,mode:'details',expanded:target.open} : null;
    }
    if (el.form || (el.type !== 'button' && el.hasAttribute('type'))) return null;
    if (el.hasAttribute('commandfor')) {
      // Only browser-defined, local disclosure commands. Never dispatch a
      // command event or interpret a page-provided script or selector.
      const target = document.getElementById(el.getAttribute('commandfor'));
      const command = el.getAttribute('command')?.toLowerCase();
      if (!target || el.hasAttribute('popovertarget')) return null;
      if (target.tagName === 'DIALOG' && !target.hasAttribute('popover')) {
        if (command === 'show-modal' && !target.open)
          return {target,mode:'dialog-open',expanded:false};
        if (command === 'close' && target === modals.at(-1) && target.open)
          return {target,mode:'dialog-close',expanded:true};
      }
      if (!['show-popover','hide-popover','toggle-popover'].includes(command) ||
          !target.hasAttribute('popover')) return null;
      return {target,mode:command.split('-')[0],expanded:target.matches(':popover-open')};
    }
    const target = el.popoverTargetElement;
    if (el.type !== 'button' || !target?.hasAttribute('popover')) return null;
    return {target,mode:el.popoverTargetAction,expanded:target.matches(':popover-open')};
  }
  for (const index of disclosureSteps) {
    const trigger = triggers[index], change = trigger && disclosureTarget(trigger);
    if (!change || !available(trigger)) return send({gated:true});
    const {target,mode,expanded} = change;
    try {
      if (mode === 'details') target.open = !expanded;
      else if (mode === 'dialog-open') { target.showModal(); modals.push(target); }
      else if (mode === 'dialog-close') { target.close(); modals.pop(); }
      else if (mode === 'hide' && expanded) target.hidePopover();
      else if (mode === 'show' && !expanded) target.showPopover();
      else if (mode === 'toggle') target.togglePopover();
      else return send({gated:true});
    } catch { return send({gated:true}); }
  }
  const compact = s => (s || '').replace(/\s+/g, ' ').trim().slice(0, 180);
  const text = (document.body?.innerText || '').trim();
  if ([...document.querySelectorAll('input[type=password],iframe[src*="captcha" i],iframe[src*="challenges." i],[autocomplete="one-time-code"]')].some(hasBox)
      || /verify you are human|checking your browser|enable javascript and cookies to continue/i.test(text)
      || /^(access denied|sign in to continue|restricted access|verify you are human)/i.test(text)) {
    send({gated: true});
    return;
  }
  const sensitive = /password|secret|token|api.key|authorization|credential|e-?mail|phone|credit|\bpin\b|captcha|checkout|sign.?in|log.?in|subscribe|payment|delete|remove|purchase|log.?out|sign.?out|download/i;
  function privateUrl(raw) {
    try {
      const url = new URL(raw, "https://example.invalid/");
      return Boolean(url.username || url.password || !/^https?:$/.test(url.protocol) ||
        sensitive.test(decodeURIComponent(raw)) ||
        [...url.searchParams.keys()].some(k => /^(key|code|auth)$|session|cookie|signature/i.test(k)));
    } catch { return true; }
  }
  if (typeof interactWithDocument === 'function') {
    try {
      const steps = await webkit.messageHandlers.researchFields.postMessage(null);
      send(await interactWithDocument(steps,{compact, available, sensitive, privateUrl, hasBox}));
    } catch { send({changed:true}); }
    return;
  }
  const controls = [];
  // Consider only the primary frame of a thin wrapper. Never request a
  // subresource here, inspect another origin, or expose a sandboxed frame.
  let inlineDocument = '';
  const frames = [...document.querySelectorAll('iframe')].filter(visible);
  if (frames.length === 1 && text.length < 100 && !disclosureSteps.length &&
      !document.querySelector('form,button,input,select,textarea,details,dialog')) {
    const frame = frames[0], box = frame.getBoundingClientRect();
    const label = compact(frame.getAttribute('aria-label') || frame.title || frame.name || 'Embedded page');
    if (box.width >= 100 && box.height >= 60 && box.right > 0 && box.left < innerWidth && box.bottom > 0 &&
        !frame.hasAttribute('sandbox') && !frame.hasAttribute('credentialless') &&
        !frame.closest('[hidden],[aria-hidden="true" i],[inert]') &&
        !sensitive.test([label,frame.name,frame.id].join(' ')) &&
        frame.checkVisibility?.({opacityProperty:true,visibilityProperty:true}) !== false) {
      if (frame.hasAttribute('srcdoc')) {
        inlineDocument = frame.getAttribute('srcdoc') || '';
      } else {
        const href = frame.getAttribute('src')?.trim();
        if (href && !href.startsWith('#') && href.length <= 4096 && !privateUrl(href))
          controls.push({ref:1,label,kind:'link',href,y:Math.floor(box.top),embedded:true});
      }
    }
  }
  // Resolve labels only from visible text in this same document. Never read
  // input values, hidden descriptions or content outside the active dialog.
  function referencedLabel(el) {
    const ids = el.getAttribute('aria-labelledby')?.trim();
    if (!ids || ids.length > 512) return '';
    const labels = [];
    for (const id of ids.split(/\s+/).slice(0, 8)) {
      const node = document.getElementById(id);
      if (node && available(node) && !node.closest('[aria-hidden="true" i]') &&
          !node.matches('input,textarea,select') && !node.querySelector('input,textarea,select,[contenteditable]'))
        labels.push(compact(node.innerText));
    }
    return compact(labels.join(' '));
  }
  const fields = new Map();
  let remaining = 1500;
  for (const el of document.querySelectorAll('a[href],input,select,button,details > summary')) {
    if (controls.length >= 100) break;
    if (!available(el)) continue;
    const named = referencedLabel(el);
    const label = compact(el.getAttribute('aria-label') || named || el.labels?.[0]?.innerText ||
      el.placeholder || el.innerText || (['button','submit'].includes(el.type) && el.value) || el.title || el.name ||
      [...el.querySelectorAll('img[alt]')].find(image => visible(image) && image.alt.trim())?.alt);
    if (!label || sensitive.test([label,named,el.innerText,el.id,el.name].join(' '))) continue;
    const common = {ref: controls.length + 1, label, y: Math.floor(el.getBoundingClientRect().top)};
    if (disclosure.has(el)) {
      const index = disclosure.get(el), change = disclosureTarget(el);
      if (index <= 65535 && change) {
        const {mode,expanded} = change;
        if (['details','dialog-open','dialog-close','toggle'].includes(mode) ||
            (mode === 'show' && !expanded) || (mode === 'hide' && expanded))
          controls.push({...common, kind:'disclosure', index, expanded});
      }
      continue;
    }
    if (el.tagName === 'A') {
      const href = el.getAttribute('href');
      if (el.hasAttribute("download") || !href || href.length > 4096 || privateUrl(href)) continue;
      if (href.startsWith('#')) {
        const id = decodeURIComponent(href.slice(1));
        const target = id && (document.getElementById(id) ||
          [...document.getElementsByName(id)].find(node => node.tagName === 'A'));
        if (id && !target && id.toLowerCase() !== 'top') continue;
        if (target && (!visible(target) || target.closest('[hidden],[inert],[aria-hidden="true" i]'))) continue;
        const top = target ? Math.max(0,Math.floor(target.getBoundingClientRect().top + scrollY)) : 0;
        // Only point to text actually present in the same visible report.
        const heading = target && target.innerText?.trim().split('\n')[0]?.trim().slice(0,180);
        const pos = heading ? text.indexOf(heading) : -1;
        const unique = pos >= 0 && pos === text.lastIndexOf(heading);
        const offset = unique ? Array.from(text.slice(0,pos)).length : 0;
        controls.push({...common,kind:'anchor',top,offset:offset<200000 ? offset : 0});
      } else controls.push({...common, kind: 'link', href});
      continue;
    }
    const form = el.form;
    if (!form || form.method.toLowerCase() !== 'get' || form.querySelector('input[type=password],input[type=file]')) continue;
    let action = form.getAttribute('action') || '';
    if (action.length > 4096 || privateUrl(action)) continue;
    if (el.hasAttribute('formaction') || el.hasAttribute('formmethod')) {
      // An explicit public GET submitter may select a root-relative path.
      // Rust resolves it against the final page and checks the origin again.
      if (el.type !== 'submit' || el.hasAttribute('formnovalidate') ||
          (el.getAttribute('formmethod') ?? 'get').toLowerCase() !== 'get' ||
          (el.getAttribute('formtarget') ?? '_self').toLowerCase() !== '_self') continue;
      if (el.hasAttribute('formaction')) {
        const path = el.getAttribute('formaction');
        if (!path.startsWith('/') || path.startsWith('//') || path.includes('\\') ||
            /[\u0000-\u001f]/.test(path) || path.length > 4096 || privateUrl(path)) continue;
        action = path;
      }
    }
    const fid = Array.from(document.forms).indexOf(form);
    if (fid < 0 || /^(key|code|auth)$|session|cookie|signature/i.test(el.name)) continue;
    if (el.type === 'submit' && /^(?:next|previous|more results|show results)\b/i.test(label)
        && /^(?:p|page|page_?number|page_?index|offset|start)$/i.test(el.name)
        && /^[0-9]{1,8}$/.test(el.value)) {
      controls.push({...common,kind:'button',form:fid,action,pageField:el.name,pageValue:el.value});
    } else if (el.type === 'submit' && !el.name &&
               /^(?:next|previous|more results|view)\b/i.test(label) &&
               !el.hasAttribute('formnovalidate') &&
               (el.getAttribute('formtarget') ?? form.getAttribute('target') ?? '_self').toLowerCase() === '_self') {
      // A GET navigation button with no editable fields can point directly
      // at another public path. Never reconstruct a page's hidden fields.
      const fields = Array.from(form.elements).some(v =>
        ['INPUT','SELECT','TEXTAREA'].includes(v.tagName) && !['submit','button','hidden','reset'].includes(v.type));
      if (fields) controls.push({...common,kind:'button',form:fid,action});
      else if (/^\/(?!\/)[^?#\\]+$/.test(action)) controls.push({...common,kind:'link',href:action});
    } else if (el.type === 'submit' && /^(?:search|discover|find|refine|filter|look up|apply|submit query|show results|go)\b/i.test(label)) {
      controls.push({...common,kind:'button',form:fid,action});
    } else if (/^[a-zA-Z0-9_.-]{1,80}$/.test(el.name)) {
      if (['search','text','number','date'].includes(el.type) && !el.readOnly &&
          (el.type === 'search' || el.closest('[role=search]') ||
           /search|filter|query|\bq\b|date|year|place|location|name|keyword|census|term/i.test([label,el.name,el.id].join(' ')))) {
        fields.set(common.ref, el);
        controls.push({...common,kind:'field',type:el.type,form:fid,name:el.name});
      } else if (el.type === 'select-one' && el.options.length <= Math.min(500, remaining)) {
        remaining -= el.options.length;
        fields.set(common.ref, el);
        controls.push({...common,kind:'select',form:fid,name:el.name,
          options:Array.from(el.options).filter(o=>!o.matches(':disabled') &&
            o.value.length <= 500 && !/[\r\n\0]/.test(o.value))
            .map(o=>({label:o.label.replace(/\s+/g,' ').trim(),value:o.value}))
            .filter(o=>o.label.length > 0 && o.label.length <= 180)});
      }
    }
  }
  // Search cards are read from inert markup. Discard a snippet if its
  // surrounding container includes more than one result.
  const results = [];
  for (const heading of document.querySelectorAll('a[href] h3')) {
    if (results.length === 100) break;
    const link = heading.closest('a'), href = link.getAttribute('href');
    if (!href || href.length > 4096 || privateUrl(href) || !visible(heading)) continue;
    let description = '';
    for (let card = link.parentElement, depth = 0; card && depth < 12; card = card.parentElement, depth++) {
      if (card.querySelectorAll('a h3').length !== 1) break;
      const snippet = card.querySelector('.VwiC3b, [data-sncf], .IsZvec');
      if (snippet && visible(snippet) && snippet.innerText.trim()) {
        description = snippet.innerText.trim().slice(0, 4000);
        break;
      }
    }
    results.push({href, title:heading.innerText.trim().slice(0,1000), description});
  }
  const inlineImage = [...document.images].some(el => /^data:image\/(?:png|jpeg|webp|gif);base64,/i.test(el.getAttribute('src') || '') && visible(el));
  let restoredFields = 0;
  if (typeof viewportTop === 'number') {
    try {
      const saved = await webkit.messageHandlers.researchFields.postMessage(null);
      const restored = new Set();
      for (const {ref, form, name, value} of saved) {
        const el = fields.get(ref), control = controls[ref-1];
        if (!el || !available(el) || restored.has(ref) || control.form !== form ||
            control.name !== name || typeof value !== 'string' || Array.from(value).length > 500 ||
            (control.kind === 'select' && !control.options.some(option => option.value === value)))
          return send({gated:true});
        // Values go to the native control property. Never fire handlers, set
        // attributes, construct HTML, or submit the form in the renderer.
        el.value = value;
        if (el.value !== value) return send({gated:true});
        restored.add(ref);
      }
      if ([...restored].some(ref => !available(fields.get(ref))) ||
          (document.body?.innerText || '').trim() !== text)
        return send({gated:true});
      restoredFields = restored.size;
    } catch { return send({gated:true}); }
  }
  // Only parsed script elements in this inert document can introduce an
  // external dependency. Keep document order, type, defer and integrity.
  // Never derive an external grant from a URL supplied by page code.
  let prepared;
  if (typeof viewportTop === 'undefined' && document.querySelector('script[src]')) {
    const root = document.documentElement.cloneNode(true);
    const scripts = [];
    for (const el of root.querySelectorAll('script[src]')) {
      const raw = el.getAttribute('src').trim();
      if (!/^(?:https:)?\/\//i.test(raw) || raw.length > 2048 ||
          el.crossOrigin === 'use-credentials' || privateUrl(raw)) continue;
      const url = new URL(raw, 'https://example.invalid/');
      if (url.protocol !== 'https:' || url.port || url.username || url.password || url.hash) continue;
      let index = scripts.indexOf(url.href);
      if (index < 0) {
        if (scripts.length >= 32) continue;
        index = scripts.push(url.href) - 1;
      }
      el.setAttribute('src', '/.bb-script/' + index);
    }
    if (scripts.length) {
      const html = (document.doctype ? '<!doctype html>' : '') + root.outerHTML;
      if (html.length <= 1048576) prepared = {scripts, html};
    }
  }
  send({results, ...(prepared ? {prepared} : {}), restoredFields, inlineImage, inlineDocument, text:text.slice(0,200000), title:compact(document.title),controls,
    height:document.documentElement.scrollHeight, width:innerWidth});
})();
