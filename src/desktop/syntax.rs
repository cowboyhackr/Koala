// Styling works on byte ranges. No escaping or rewriting the editor buffer.
use super::*;
use regex::Regex;
use std::{ops::Range, sync::LazyLock};
type Spans = Vec<(Range<usize>, HighlightStyle)>;
#[derive(Default)]
pub struct Colors {
    key: String,
    tokens: Vec<(Range<usize>, usize)>,
}
static LANGUAGES: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [r"//[^\n]*|(?s:/\*.*?\*/)",r"#[^\n]*",r"--[^\n]*|(?s:/\*.*?\*/)",r"(?s:<!--.*?-->)",r"(?m:^[ \t]*[;#][^\n]*)",r";[^\n]*",r"%[^\n]*",r"![^\n]*",r"(?s:\(\*.*?\*\))",r"(?m:^\s*(?:[Rr][Ee][Mm]\b|::).*?$)",r"'[^\n]*",r"(?m:^[ \t]*\x22[^\n]*)",r"(?m:^#.*$)",r"(?m:^\\ No newline.*$)"].iter().map(|comment|{
        Regex::new(&format!(r#"(?P<comment>{comment})|(?P<string>"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'|`(?:\\.|[^`\\])*`)|(?P<number>\b(?:0x[\dA-Fa-f]+|\d+(?:\.\d+)?|true|false|null|None|nil|True|False)\b)|(?P<name>\b[a-zA-Z_][\w-]*\b)|(?P<code>\$[\w_]+)"#)).unwrap()
    }).collect()
});
fn language(path: &str, text: &str) -> Option<usize> {
    let key = std::path::Path::new(path)
        .file_name()?
        .to_str()?
        .to_lowercase();
    match key.as_str() {
        "gnumakefile" | "cmakelists.txt" | "gemfile" | "rakefile" | "nginx.conf" | ".bashrc"
        | ".zshrc" => return Some(1),
        ".gitconfig" | ".editorconfig" => return Some(4),
        _ if key.starts_with("dockerfile.") || key.starts_with("containerfile.") => return Some(1),
        _ => {}
    }
    let extension = key.rsplit('.').next()?;
    match extension {
        "rs" | "js" | "mjs" | "cjs" | "jsx" | "ts" | "mts" | "cts" | "tsx" | "go" | "swift"
        | "h" | "c" | "cs" | "cpp" | "cc" | "cxx" | "hpp" | "java" | "kt" | "php" | "m" | "mm"
        | "dart" | "json" | "geojson" | "jsonc" | "ipynb" | "css" | "scss" | "less" | "scala"
        | "gradle" | "proto" | "groovy" | "hh" | "hxx" | "ino" | "csx" | "kts" | "phtml" | "sc"
        | "fs" | "fsi" | "fsx" | "d" | "styl" | "aj" | "v" | "vh" | "sv" | "svh" => Some(0),
        "yaml" | "yml" | "py" | "pyi" | "pyw" | "sh" | "bash" | "zsh" | "ps1" | "rb" | "rake"
        | "makefile" | "cmake" | "dockerfile" | "containerfile" | "pl" | "r" | "jl" | "graphql"
        | "gql" | "toml" | "ex" | "exs" | "awk" | "gemspec" | "psd1" | "psm1" | "pm" | "mk"
        | "nginx" | "console" | "coffee" | "nim" | "cr" | "tcl" => Some(1),
        "sql" | "lua" | "hs" | "elm" | "applescript" | "vhd" | "vhdl" => Some(2),
        "html" | "htm" | "xml" | "svg" | "xhtml" | "xsl" | "plist" | "vue" | "svelte" | "hbs"
        | "handlebars" | "xslt" => Some(3),
        "ini" | "cfg" | "properties" => Some(4),
        "clj" | "cljs" | "cljc" | "lisp" | "el" | "scm" | "ss" | "wat" => Some(5),
        "tex" | "sty" | "erl" | "hrl" => Some(6),
        "f" | "f90" | "f95" => Some(7),
        "ml" | "mli" => Some(8),
        "cmd" | "bat" => Some(9),
        "vb" | "vbs" => Some(10),
        "vim" => Some(11),
        "md" | "markdown" | "mdx" | "adoc" | "asciidoc" => Some(12),
        "diff" | "patch" => Some(13),
        _ if text.starts_with("#!") && text.lines().next().is_some_and(|l| l.contains("node")) => {
            Some(0)
        }
        _ if text.starts_with("#!") => Some(1),
        _ => None,
    }
}
fn classify(word: &str, before: &str, after: &str, grammar: usize) -> Option<usize> {
    if grammar == 3 && (before.ends_with('<') || before.ends_with("</")) {
        return Some(3);
    }
    if matches!(after.as_bytes().first(), Some(b':' | b'('))
        || grammar == 3 && after.starts_with('=')
    {
        return Some(3);
    }
    if word.len() > 32 {
        return None;
    }
    match word.to_ascii_lowercase().as_str() {
        "fn" | "function" | "class" | "let" | "const" | "var" | "import" | "export" | "from"
        | "return" | "default" | "use" | "mod" | "as" | "def" | "async" | "await" | "new"
        | "this" | "self" | "if" | "elif" | "then" | "else" | "for" | "in" | "of" | "while"
        | "do" | "loop" | "match" | "case" | "switch" | "break" | "continue" | "try" | "catch"
        | "finally" | "throw" | "except" | "raise" | "with" | "yield" | "pass" | "and" | "or"
        | "not" | "struct" | "enum" | "trait" | "interface" | "impl" | "pub" | "mut" | "static"
        | "unsafe" | "public" | "private" | "protected" | "extends" | "type" | "where"
        | "select" | "group" | "by" | "order" | "join" | "on" | "into" | "values" | "insert"
        | "update" | "create" | "delete" | "set" | "table" | "limit" | "end" | "fi" | "done"
        | "echo" | "package" | "func" | "guard" | "move" | "ref" | "extern" | "final"
        | "override" | "print" | "println" => Some(0),
        "bool" | "int" | "float" | "double" | "char" | "number" | "str" | "string" | "vec"
        | "usize" | "u8" | "i32" | "i64" | "u32" | "u64" | "f32" | "f64" | "void" | "object"
        | "list" | "boolean" | "array" | "map" | "dict" => Some(5),
        _ if word.as_bytes()[0].is_ascii_uppercase() && grammar == 0 => Some(5),
        _ => None,
    }
}
impl Colors {
    #[cfg(target_os = "macos")]
    pub fn current(&self, key: &str) -> bool {
        self.key == key
    }
    #[cfg(target_os = "macos")]
    pub fn replace(&mut self, key: &str, tokens: Vec<(Range<usize>, usize)>) -> bool {
        if !self.current(key) {
            return false;
        }
        self.tokens = tokens;
        true
    }
    pub fn editor(
        &mut self,
        path: &str,
        text: &str,
        dark: bool,
        selection: Range<usize>,
        _cx: &mut Context<Desktop>,
    ) -> Spans {
        #[cfg(target_os = "macos")]
        let previous = self.key.clone();
        let spans = self.spans(path, text, dark, selection);
        #[cfg(target_os = "macos")]
        if previous != self.key {
            crate::highlighter::queue(path, text, self.key.clone(), _cx);
        }
        spans
    }
    pub fn spans(&mut self, path: &str, text: &str, dark: bool, selection: Range<usize>) -> Spans {
        let grammar = language(path, text);
        let key = format!("{path}/{}", engine::version(text));
        if self.key != key {
            self.tokens.clear();
            self.key = key;
            if let Some(g @ (12 | 13)) = grammar {
                let mut start = 0;
                let mut fenced = false;
                for line in text.split_inclusive('\n').take(32000) {
                    let len = line.trim_end_matches(['\n', '\r']).len();
                    let color = if g == 13 {
                        match line.as_bytes().first() {
                            Some(b'+') => Some(1),
                            Some(b'-') => Some(6),
                            Some(b'@') => Some(3),
                            _ => None,
                        }
                    } else if line.starts_with("```") || line.starts_with("~~~") {
                        fenced = !fenced;
                        Some(4)
                    } else if fenced {
                        Some(1)
                    } else if line.starts_with(['#', '=']) {
                        Some(3)
                    } else if line.starts_with('>') {
                        Some(4)
                    } else {
                        None
                    };
                    if let Some(color) = color
                        && len > 0
                    {
                        self.tokens.push((start..start + len, color));
                    }
                    start += line.len();
                }
            } else if let Some(g) = grammar {
                for captures in LANGUAGES[g].captures_iter(text).take(32000) {
                    let token = captures.get(0).unwrap();
                    let color = if captures.name("comment").is_some() {
                        Some(4)
                    } else if captures.name("string").is_some() {
                        Some(1)
                    } else if captures.name("number").is_some() {
                        Some(2)
                    } else if captures.name("code").is_some() {
                        Some(5)
                    } else {
                        classify(
                            token.as_str(),
                            &text[..token.start()],
                            &text[token.end()..],
                            g,
                        )
                    };
                    if let Some(color) = color {
                        self.tokens.push((token.range(), color));
                    }
                }
            }
        }
        let palette = if dark {
            [
                0xd5a0ef, 0xa3d992, 0xefb47c, 0x8fc7ff, 0xa2adb6, 0x77d5ca, 0xff8585,
            ]
        } else {
            [
                0x8235a1, 0x116536, 0x975015, 0x195ba0, 0x59636c, 0x006968, 0xaf202c,
            ]
        };
        let mut result = Vec::new();
        let mut push = |range: Range<usize>, style: HighlightStyle| {
            if range.is_empty() {
                return;
            }
            let left = range.start.max(selection.start);
            let right = range.end.min(selection.end);
            if left >= right {
                if style != HighlightStyle::default() {
                    result.push((range, style));
                }
            } else {
                if range.start < left {
                    result.push((range.start..left, style));
                }
                result.push((
                    left..right,
                    HighlightStyle {
                        background_color: Some(rgba(0x429dff60).into()),
                        ..style
                    },
                ));
                if right < range.end {
                    result.push((right..range.end, style));
                }
            }
        };
        let mut end = 0;
        for (range, color) in &self.tokens {
            push(end..range.start, Default::default());
            push(
                range.clone(),
                HighlightStyle {
                    color: Some(rgb(palette[*color]).into()),
                    font_style: (*color == 4).then_some(FontStyle::Italic),
                    ..Default::default()
                },
            );
            end = range.end;
        }
        push(end..text.len(), Default::default());
        result
    }
}
#[::core::prelude::v1::test]
fn selections_do_not_corrupt_unicode_or_overwrite_syntax() {
    let mut c = Colors::default();
    let input = "let s = \"é🦀\"; // note";
    let start = input.find('é').unwrap();
    let spans = c.spans("sample.rs", input, false, start..input.len());
    assert!(spans.windows(2).all(|p| p[0].0.end <= p[1].0.start));
    let selected = spans
        .iter()
        .filter(|(_, s)| s.background_color.is_some())
        .map(|(r, _)| &input[r.clone()])
        .collect::<String>();
    assert_eq!(selected, &input[start..]);
    assert_eq!(spans.last().unwrap().1.font_style, Some(FontStyle::Italic));
    assert!(c.spans("plain.txt", input, true, 0..0).is_empty());
    assert!(
        !c.spans("run", "#!/usr/bin/python\nprint(2)", true, 0..0)
            .is_empty()
    );
}

#[::core::prelude::v1::test]
fn preview_recognizes_special_filenames_and_patches() {
    for path in [
        "makefile",
        "Dockerfile.dev",
        "nginx.conf",
        ".editorconfig",
        "app.svh",
        "main.f90",
        "hello.ml",
        "note.tex",
        "widget.cljs",
        "patch.diff",
        "NOTES.adoc",
    ] {
        assert!(language(path, "").is_some());
    }
    let mut colors = Colors::default();
    let patch = "@@ -2 +2 @@\n-before\n+after\n";
    let spans = colors.spans("review.patch", patch, false, 0..0);
    assert_eq!(spans.len(), 3);
    assert_ne!(spans[1].1.color, spans[2].1.color);
    assert_eq!(&patch[spans[2].0.clone()], "+after");
}

#[cfg(target_os = "macos")]
#[::core::prelude::v1::test]
fn late_tokens_cannot_recolor_the_next_editor() {
    let mut colors = Colors::default();
    let source = "const x = 1";
    colors.spans("script.js", source, false, 0..0);
    let js = colors.key.clone();
    colors.spans("another.rs", source, false, 0..0);
    assert!(!colors.replace(&js, vec![(0..5, 4)]));
    let first = colors.key.clone();
    colors.spans("another.rs", "fn x() {}", false, 0..0);
    assert!(!colors.replace(&first, vec![(0..3, 2)]));
    let current = colors.key.clone();
    assert!(colors.replace(&current, vec![(0..2, 0)]));
    assert_eq!(colors.tokens, vec![(0..2, 0)]);
}
