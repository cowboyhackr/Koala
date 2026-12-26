// This world has access only to the disposable document and its test plan.
globalThis.checkDocument = async () => {
  const channel = window.webkit.messageHandlers.browserSteps;
  const {steps, state} = await channel.postMessage(null);
  let index = state?.index || 0;
  const images = new Map(state?.images), files = new Map(state?.files);
  const results = state?.results || [];
  let startedAt = state?.startedAt || Date.now();
  const record = (n, error) => {
    results.push({index:n, action:steps[n].action, startedAt, finishedAt:Date.now(),
      ...(error === undefined ? {status:'passed'} : {status:'failed',error})});
  };
  // A replacement document resumes after the click or reload that opened it.
  if (index) record(index - 1);
  const pause = ms => new Promise(resolve => setTimeout(resolve, ms));
  const fileInput = (element, file) => {
    if (!(element instanceof HTMLInputElement) || element.type !== 'file')
      throw Error('Select a file input');
    const data = new DataTransfer();
    const bytes = file.base64 == null ? file.text : Uint8Array.from(atob(file.base64), c => c.charCodeAt(0));
    data.items.add(new File([bytes], file.name, {type:file.mime || 'application/octet-stream'}));
    element.files = data.files;
    for (const name of ['input', 'change']) element.dispatchEvent(new Event(name,{bubbles:true}));
  };
  async function download(element) {
    let captured;
    const listen = event => {
      const a = event.target.closest?.('a[download]');
      if (!a) return;
      event.preventDefault();
      if (!a.href.startsWith('blob:') && !a.href.startsWith('data:')) return;
      captured = fetch(a.href).then(r=>r.blob()).then(async b=>{
        if (b.size > 4194304) throw Error('Backup exceeds 4 MB');
        const bytes = new Uint8Array(await b.arrayBuffer());
        let raw = '';
        for (let i=0; i<bytes.length; i+=8192) raw += String.fromCharCode(...bytes.subarray(i,i+8192));
        return {name:a.download || 'backup',mime:b.type,base64:btoa(raw)};
      });
    };
    document.addEventListener('click', listen, true);
    try {
      element.click();
      for (let n=0; n<30 && !captured; n++) await pause(25);
      if (!captured) throw Error('No local download');
      return await captured;
    } finally { document.removeEventListener('click',listen,true); }
  }
  try {
    for (;index<steps.length;index++) {
      const s = steps[index];
      startedAt = Date.now();
      if (s.action==='reload') {
        await channel.postMessage({index:index+1,startedAt,results,images:[...images],files:[...files]});
        location.reload();
        return null;
      }
      if (s.action==='assert') {
        // Re-query on each poll. Async rendering can replace the entire element.
        const until = performance.now() + 5000;
        for (;;) {
          const nodes = document.querySelectorAll(s.selector), e = nodes[0];
          let error;
          if (s.count!==undefined && nodes.length!==s.count) error='Element count differs';
          else if (!e && s.count!==0) error='Element missing';
          else if (s.text!==undefined && !e?.textContent.includes(s.text)) error='Text differs';
          else if (s.value!==undefined && e?.value!==s.value) error='Value differs';
          else if (s.visible!==undefined) {
            const visible = !!e?.getClientRects().length && getComputedStyle(e).visibility==='visible' && getComputedStyle(e).opacity!=='0';
            if (s.visible!==visible) error='Visibility differs';
          }
          if (!error) break;
          if (performance.now()>=until) throw Error(error);
          await pause(50);
        }
        record(index);
        continue;
      }
      // Client rendering may create or replace the target after the last step.
      const deadline = performance.now() + 5000;
      let nodes;
      do {
        nodes = document.querySelectorAll(s.selector);
        if (nodes.length > 0 || performance.now() >= deadline) break;
        await pause(50);
      } while (true);
      const e = nodes[0];
      if (nodes.length!==1) throw Error('Select exactly one element');
      switch(s.action) {
        case 'click':
          if (e.matches('input[type=file]')) throw Error('Use an upload fixture');
          if (location.protocol === 'bb-asset:') {
            await channel.postMessage({index:index+1,startedAt,results,images:[...images],files:[...files]});
            if (!e.isConnected || document.querySelector(s.selector)!==e) throw Error('Click target changed');
          }
          e.click(); break;
        case 'fill':
          if (!e.matches('textarea,input:not([type=file],[type=password]),select')) throw Error('Select an editable field');
          if (e.disabled || e.readOnly) throw Error('Field unavailable');
          e.focus();
          const proto = e instanceof HTMLSelectElement ? HTMLSelectElement.prototype :
            e instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
          Object.getOwnPropertyDescriptor(proto,'value').set.call(e,s.value);
          for (const name of ['input','change']) e.dispatchEvent(new Event(name,{bubbles:true}));
          break;
        case 'upload': fileInput(e,s); break;
        case 'download': files.set(s.key,await download(e)); break;
        case 'restore': fileInput(e,files.get(s.key)); break;
        case 'canvasSnapshot':
        case 'canvasChanged': {
          if (!(e instanceof HTMLCanvasElement) || e.width*e.height>4000000) throw Error('Select a canvas up to 4 megapixels');
          const pixels=e.toDataURL();
          if (s.action==='canvasSnapshot') images.set(s.key,pixels);
          else if (!images.has(s.key) || images.get(s.key)===pixels) throw Error('Canvas pixels did not change');
          break;
        }
        case 'draw': {
          if (!(e instanceof HTMLCanvasElement)) throw Error('Select a canvas');
          e.scrollIntoView();
          const r=e.getBoundingClientRect();
          const send=(phase,[x,y])=>{
            if (x>=r.width || y>=r.height) throw Error('Point outside canvas');
            const event={clientX:r.left+x,clientY:r.top+y,bubbles:true,buttons:phase==='up'?0:1,button:0,cancelable:true};
            e.dispatchEvent(new PointerEvent('pointer'+phase,{...event,pointerId:1,pointerType:'mouse',isPrimary:true}));
            e.dispatchEvent(new MouseEvent('mouse'+phase,event));
          };
          s.points.forEach((p,n)=>send(n?'move':'down',p)); send('up',s.points.at(-1));
          break;
        }
        default: throw Error('Unsupported step');
      }
      const retained = [...images.values(), ...[...files.values()].map(f=>f.base64)]
        .reduce((total, value)=> total + value.length, 0);
      if (retained > 10485760) throw Error('Combined test snapshots exceed 10 MB');
      await pause(40);
      record(index);
    }
    return {passed:true,completed:index,steps:results,skipped:0,storage:'isolated-test'};
  } catch (err) {
    const error = String(err.message).slice(0,160);
    record(index,error);
    return {passed:false,completed:index,action:steps[index].action,error,
      steps:results,skipped:steps.length-results.length,storage:'isolated-test'};
  }
};
