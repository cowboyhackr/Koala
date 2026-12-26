// The opaque frame keeps both areas across reloads. Only the local area
// can leave a saved preview, through its private parent frame.
(() => {
  if (window === top || parent !== top || (location.href.split('#')[0] !== 'about:srcdoc' &&
      !['bb-asset:', 'koala-preview:'].includes(location.protocol))) return;
  const prefix = 'bb-preview-v1:';
  const areas = [new Map(),new Map()];
  if (window.name.startsWith(prefix)) {
    try {
      const data=JSON.parse(window.name.slice(prefix.length));
      for (let i=0; i<2; i++) areas[i]=new Map(data[i]);
    } catch { window.name=''; }
  }
  function change(i,fn) {
    const next = new Map(areas[i]);
    fn(next);
    const state=prefix+JSON.stringify(areas.map((area,n)=>[...(n===i?next:area)]));
    if (state.length>1048576) throw new DOMException('Preview storage full','QuotaExceededError');
    window.name=state;
    areas[i]=next;
    if (i===0 && typeof bbSaveLocal==='function') bbSaveLocal(JSON.stringify([...next]));
  }
  ['localStorage','sessionStorage'].forEach((name,i)=>{
    try { if (window[name]) return; } catch {}
    const api={
      get length(){return areas[i].size;},
      key(n){return [...areas[i].keys()][n]??null;},
      getItem(k){return areas[i].get(String(k))??null;},
      setItem(k,v){change(i,m=>m.set(String(k),String(v)));},
      removeItem(k){change(i,m=>m.delete(String(k)));},
      clear(){change(i,m=>m.clear());}
    };
    Object.defineProperty(window,name,{value:new Proxy(api,{
      get(target,key){return key in target?target[key]:areas[i].get(String(key));},
      set(target,key,value){target.setItem(key,value);return true;},
      deleteProperty(target,key){target.removeItem(key);return true;},
      ownKeys(){return [...areas[i].keys()];},
      getOwnPropertyDescriptor(target,key){
        if (areas[i].has(key)) return {value:areas[i].get(key),enumerable:true,configurable:true,writable:true};
        return Reflect.getOwnPropertyDescriptor(target,key);
      }
    })});
  });
})();
