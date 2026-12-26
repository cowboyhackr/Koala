// Runs only in WebKit's isolated client world, inside the sandboxed document.
(() => {
  if (window === window.top || window.parent !== window.top || (location.href.split('#')[0] !== 'about:srcdoc' &&
      !['bb-asset:', 'koala-preview:'].includes(location.protocol))) return;
  setTimeout(async () => {
    await Promise.race([document.fonts.ready, new Promise(resolve => setTimeout(resolve, 1000))]);
    const delay = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
    // Let responsive scripts, fonts and the compositor settle before sampling.
    let signature;
    for (let i = 0; i < 8; i++) {
      const next = [
        document.body.innerText.length,
        document.body.scrollHeight,
        document.documentElement.scrollWidth,
        document.images.length,
        document.querySelectorAll('*').length,
      ].join('/');
      if (next === signature) break;
      signature = next;
      await delay(100);
    }
    // An offscreen WebKit view can suspend animation frames.
    await Promise.race([delay(100), new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)))]);
    const root = document.documentElement;
    const problems = new Set(),
      samples = [];
    let controls = 0;
    const describe = (el) =>
      (el.localName + (el.id ? '#' + el.id : el.classList.length ? '.' + el.classList[0] : '')).slice(0, 70);
    const report = (el, issue) => {
      if (problems.size < 12) problems.add(describe(el) + ' ' + issue);
    };
    const rgb = (s) =>
      s
        .match(/^rgb\((\d+), (\d+), (\d+)\)$/)
        ?.slice(1)
        .map(Number);
    function luminance(color) {
      const [r, g, b] = color
        .map((c) => c / 255)
        .map((c) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4));
      return 0.2126 * r + 0.7152 * g + 0.0722 * b;
    }
    function contrast(el, style, size) {
      const fg = rgb(style.color);
      if (!fg || style.textShadow !== 'none' || style.backgroundClip === 'text') return;
      for (let node = el; node; node = node.parentElement) {
        const css = getComputedStyle(node);
        if (css.backgroundImage !== 'none' || css.opacity !== '1' || css.mixBlendMode !== 'normal') return;
        const transparent = css.backgroundColor === 'rgba(0, 0, 0, 0)';
        if (transparent && node !== root) continue;
        const bg = transparent
          ? css.colorScheme === 'normal'
            ? [255, 255, 255]
            : null
          : rgb(css.backgroundColor);
        if (!bg) return;
        const a = luminance(fg) + 0.05,
          b = luminance(bg) + 0.05;
        const ratio = Math.max(a, b) / Math.min(a, b);
        const large = size >= 24 || (size >= 18.66 && Number(style.fontWeight) >= 700);
        if (ratio < (large ? 3 : 4.5))
          report(
            el,
            'text contrast ' +
              ratio.toFixed(2) +
              ' to 1 against ' +
              describe(node) +
              ' needs ' +
              (large ? 3 : 4.5) +
              ' to 1',
          );
        return;
      }
    }
    if (root.scrollWidth > root.clientWidth + 2)
      report(root, 'Horizontal document overflow by ' + (root.scrollWidth - root.clientWidth) + 'px');
    if (!document.body.innerText.trim() && !document.querySelector('svg,canvas,video,img'))
      problems.add('Empty document');
    const ids = new Set();
    for (const element of document.querySelectorAll('[id]')) {
      if (element.id && ids.has(element.id)) report(element, 'duplicate element ID');
      ids.add(element.id);
      if (ids.size >= 4000) break;
    }
    const selector = 'a[href],button,input,textarea,select,[role=button]';
    for (const el of Array.from(document.body.querySelectorAll('*')).slice(0, 4000)) {
      if (!(el instanceof HTMLElement)) continue;
      const r = el.getBoundingClientRect();
      if (
        r.width < 2 ||
        r.height < 2 ||
        (el.checkVisibility ? !el.checkVisibility({ opacityProperty: true, visibilityProperty: true }) : getComputedStyle(el).visibility === 'hidden')
      )
        continue;
      const style = getComputedStyle(el),
        size = parseFloat(style.fontSize);
      const control = el.matches(selector);
      const hasText = Array.from(el.childNodes).some((n) => n.nodeType === 3 && n.textContent.trim());
      if (
        samples.length < 20 &&
        (el.matches('header,nav,h1,h2,main,section,aside,footer,p,img,canvas,video') || control)
      ) {
        samples.push([
          describe(el),
          ...[r.x, r.y, r.width, r.height, size].map(Math.round),
          style.color,
          style.backgroundColor,
        ]);
      }
      if (el instanceof HTMLImageElement && el.complete && !el.naturalWidth && el.getAttribute('src'))
        report(el, 'image failed to load');
      if (hasText) {
        if (size < 11 && !(size === 0 && el.querySelector('svg,img'))) report(el, 'text only ' + size + 'px');
        contrast(el, style, size);
      }
      if ((hasText || control) && style.textOverflow !== 'ellipsis' && style.webkitLineClamp === 'none') {
        if (['hidden', 'clip'].includes(style.overflowX) && el.scrollWidth > el.clientWidth + 3)
          report(el, 'clips text horizontally');
        if (['hidden', 'clip'].includes(style.overflowY) && el.scrollHeight > el.clientHeight + 3)
          report(el, 'clips text vertically');
      }
      if (
        !control ||
        el.disabled ||
        style.pointerEvents === 'none' ||
        r.bottom <= 0 ||
        r.top >= innerHeight ||
        r.right < 0 ||
        r.left >= innerWidth
      )
        continue;
      if (innerWidth < 600 && el.matches('button,[role=button],select') && (r.width < 24 || r.height < 24))
        report(el, 'small touch target ' + Math.round(r.width) + '×' + Math.round(r.height));
      if (controls++ < 120) {
        const x = r.left + r.width / 2,
          y = r.top + r.height / 2;
        if (x >= 0 && x < innerWidth && y >= 0 && y < innerHeight) {
          const hit = document.elementFromPoint(x, y)?.closest(selector);
          if (hit && hit !== el && !el.contains(hit) && !hit.contains(el))
            report(el, 'covered by ' + describe(hit));
        }
      }
    }
    let interactions;
    if (globalThis.checkDocument) {
      try {
        interactions = await globalThis.checkDocument();
        if (interactions === null) return;
      } catch { interactions = {passed:false,error:'Browser test stopped'}; }
      if (!interactions.passed) problems.add('Interaction check failed');
    }
    window.webkit.messageHandlers.layoutReport.postMessage({
      width:innerWidth, height:innerHeight, scrollWidth:root.scrollWidth, scrollHeight:root.scrollHeight, issues:[...problems].slice(0,12), samples,
      ...(interactions ? {interactions} : {})
    });
  }, 300);
})();
