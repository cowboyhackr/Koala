// Extensions used by the file preview. Match the filename before checking a script's shebang.
const extensions = new Map();
export const grammarNames = new Set();
for (const [language, suffixes] of Object.entries({
  python:'py pyw pyi', javascript:'js mjs cjs jsx', typescript:'ts mts cts tsx',
  go:'go', rust:'rs', c:'c h', cpp:'cc cpp cxx hpp hh hxx ino', csharp:'cs csx',
  java:'java', kotlin:'kt kts', swift:'swift', ruby:'rb rake gemspec', php:'php phtml',
  bash:'sh bash zsh', powershell:'ps1 psd1 psm1', r:'r', dart:'dart', lua:'lua',
  perl:'pl pm', scala:'scala sc', objectivec:'m mm', fsharp:'fs fsi fsx', groovy:'groovy',
  xml:'html htm xhtml xml svg xsl xslt plist vue svelte', css:'css', scss:'scss', less:'less',
  json:'json jsonc geojson ipynb', yaml:'yaml yml', ini:'ini toml cfg properties',
  markdown:'md markdown mdx', sql:'sql', graphql:'graphql gql', diff:'diff patch',
  makefile:'mk', cmake:'cmake', dockerfile:'dockerfile', nginx:'nginx', gradle:'gradle',
  shell:'console', elixir:'ex exs', erlang:'erl hrl', haskell:'hs', clojure:'clj cljs cljc',
  julia:'jl', fortran:'f f90 f95', lisp:'lisp el', latex:'tex sty', wasm:'wat', dos:'bat cmd', vbnet:'vb', vbscript:'vbs',
  coffeescript:'coffee', d:'d', elm:'elm', nim:'nim', crystal:'cr', ocaml:'ml mli',
  scheme:'scm ss', protobuf:'proto', handlebars:'hbs handlebars',
  stylus:'styl', aspectj:'aj', verilog:'v vh sv svh', vhdl:'vhd vhdl', tcl:'tcl',
  vim:'vim', awk:'awk', applescript:'applescript', asciidoc:'adoc asciidoc',
})) {
  grammarNames.add(language);
  for (const ext of suffixes.split(' ')) extensions.set(ext, language);
}
const filenames = new Map(Object.entries({
  dockerfile:'dockerfile', containerfile:'dockerfile', makefile:'makefile', gnumakefile:'makefile',
  'cmakelists.txt':'cmake', gemfile:'ruby', rakefile:'ruby', 'nginx.conf':'nginx',
  '.gitconfig':'ini', '.editorconfig':'ini', '.bashrc':'bash', '.zshrc':'bash',
}));
export function codeGrammar(name, text) {
  const basename = name.toLowerCase();
  if (filenames.has(basename)) return filenames.get(basename);
  if (/^(dockerfile|containerfile)\./.test(basename)) return 'dockerfile';
  const extension = basename.includes('.') && basename.split('.').pop();
  if (extensions.has(extension)) return extensions.get(extension);
  const shebang = /^#![^\n]*?(?:\/|\s)(python[\d.]*|bash|zsh|sh|node|ruby|perl|pwsh)(?:\s|$)/.exec(text);
  if (shebang) return ({node:'javascript', ruby:'ruby', perl:'perl', pwsh:'powershell'})[shebang[1]] ||
    (shebang[1].startsWith('python') ? 'python' : 'bash');
  return null;
}
