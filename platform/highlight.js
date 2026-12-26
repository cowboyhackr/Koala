// Source is passed as a string argument. Never evaluate it or create HTML views.
// Emit one palette symbol per UTF-16 unit. A dot keeps the default color.
function koalaTokens(name, source) {
  const language = codeGrammar(name, source);
  if (!language || !hljs.getLanguage(language)) return null;
  const output = hljs.highlight(source, {language, ignoreIllegals: true});
  if (output.errorRaised || !output._emitter?.rootNode) return null;
  let offset = 0;
  const colors = new Uint8Array(source.length).fill(46);
  function visit(node, inherited) {
    if (typeof node === 'string') {
      if (!source.startsWith(node, offset)) throw Error('Token mismatch');
      const start = offset;
      offset += node.length;
      if (offset > start && inherited != null) {
        colors.fill(48 + inherited, start, offset);
      }
      return;
    }
    const color = palette.get(node.scope?.split('.')[0]) ?? inherited;
    for (const child of node.children) visit(child, color);
  }
  visit(output._emitter.rootNode, null);
  if (offset !== source.length) return null;
  let map = '';
  for (let i = 0; i < colors.length; i += 4096) {
    map += String.fromCharCode(...colors.subarray(i, i + 4096));
  }
  return map;
}
const palette = new Map();
[
  'keyword selector-tag meta doctag',
  'string regexp addition bullet',
  'number literal symbol deletion',
  'title name attr attribute section selector-class selector-id',
  'comment quote',
  'type built_in variable template-variable'
].forEach((names, index) => {
  for (const name of names.split(' ')) palette.set(name, index);
});
