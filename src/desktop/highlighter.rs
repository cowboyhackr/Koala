//! Native selection and painting always use byte offsets in the original text.
use std::ops::Range;
type Tokens = Vec<(Range<usize>, usize)>;

// One ASCII color per UTF-16 code unit keeps the result bounded by the source
// size even for dense files. Coalesce adjacent runs on the worker thread.
fn decode(text: &str, colors: &[u8]) -> Option<Tokens> {
    if colors.len() > text.len() || text.len() > crate::engine::EDITOR_LIMIT {
        return None;
    }
    let mut tokens = Tokens::new();
    let mut units = 0;
    for (start, c) in text.char_indices() {
        let &color = colors.get(units)?;
        units += c.len_utf16();
        if c.len_utf16() == 2 && colors.get(units - 1) != Some(&color) {
            return None;
        }
        let index = match color {
            b'.' => continue,
            b'0'..=b'5' => usize::from(color - b'0'),
            _ => return None,
        };
        let end = start + c.len_utf8();
        if let Some((range, other)) = tokens.last_mut()
            && range.end == start
            && *other == index
        {
            range.end = end;
        } else {
            tokens.push((start..end, index));
        }
    }
    (units == colors.len()).then_some(tokens)
}
#[cfg(target_os = "macos")]
fn ranges(name: &str, text: &str) -> Option<Tokens> {
    use std::ffi::{CStr, c_char};
    unsafe extern "C" {
        fn bb_highlight(
            program: *const u8,
            bytes: usize,
            name: *const u8,
            n: usize,
            text: *const u8,
            len: usize,
        ) -> *mut c_char;
        fn bb_release_tokens(value: *mut c_char);
    }
    let script = include_bytes!(concat!(env!("OUT_DIR"), "/highlight.bundle")).as_slice();
    if script.is_empty() {
        return None;
    }
    // The native function copies the three borrowed strings before returning.
    let out = unsafe {
        bb_highlight(
            script.as_ptr(),
            script.len(),
            name.as_ptr(),
            name.len(),
            text.as_ptr(),
            text.len(),
        )
    };
    if out.is_null() {
        return None;
    }
    // The palette string belongs to this call and stays alive until decode returns.
    let result = decode(text, unsafe { CStr::from_ptr(out) }.to_bytes());
    unsafe {
        bb_release_tokens(out);
    }
    result
}

#[cfg(target_os = "macos")]
pub fn queue(name: &str, text: &str, key: String, cx: &mut gpui::Context<crate::Desktop>) {
    use std::{sync::LazyLock, time::Duration};
    if text.is_empty() || text.len() > crate::engine::EDITOR_LIMIT {
        return;
    }
    struct Job {
        name: String,
        source: String,
        reply: async_channel::Sender<Option<Tokens>>,
    }
    static WORKER: LazyLock<async_channel::Sender<Job>> = LazyLock::new(|| {
        let (tx, rx) = async_channel::bounded::<Job>(2);
        std::thread::spawn(move || {
            while let Ok(job) = rx.recv_blocking() {
                let _ = job.reply.try_send(ranges(&job.name, &job.source));
            }
        });
        tx
    });
    let name = std::path::Path::new(name)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_owned();
    let source = text.to_owned();
    cx.spawn(async move |this, cx| {
        cx.background_executor()
            .timer(Duration::from_millis(70))
            .await;
        if !this
            .read_with(cx, |app, _| app.panel.colors.borrow().current(&key))
            .unwrap_or(false)
        {
            return;
        }
        let (reply, rx) = async_channel::bounded(1);
        if WORKER
            .try_send(Job {
                name,
                source,
                reply,
            })
            .is_err()
        {
            return;
        }
        if let Ok(Some(tokens)) = rx.recv().await {
            let _ = this.update(cx, |app, cx| {
                if app.panel.colors.borrow_mut().replace(&key, tokens) {
                    cx.notify();
                }
            });
        }
    })
    .detach();
}
#[test]
fn colors_cannot_split_surrogates_or_escape_the_palette() {
    let sample = "🚀éx";
    assert_eq!(decode(sample, b"1100"), Some(vec![(0..4, 1), (4..7, 0)]));
    assert_eq!(decode(sample, b"00.0"), Some(vec![(0..4, 0), (6..7, 0)]));
    for bad in ["10..", "....5", "..0", "....6", "..6.", "77..", "11..00."] {
        assert!(decode(sample, bad.as_bytes()).is_none());
    }
}
#[cfg(target_os = "macos")]
#[test]
fn grammar_recognizes_nested_strings_types_and_shebangs_without_evaluating_files() {
    if include_bytes!(concat!(env!("OUT_DIR"), "/highlight.bundle")).is_empty() {
        return;
    }
    for (name, source, needle, color) in [
        ("example.rs", "fn main(){let crab = r#\"é🦀\"#;}", "fn", 0),
        ("index.html", "<main class=\"hero\">🚀</main>", "main", 3),
        (
            "task",
            "#!/usr/bin/env python3\nprint('🦀') # note",
            "# note",
            4,
        ),
        ("review.sql", "SELECT 42 FROM records", "42", 2),
        ("test.js", "throw new Error('never execute');", "throw", 0),
        (
            "main.ts",
            "interface Item { readonly name: string }",
            "interface",
            0,
        ),
    ] {
        let tokens = ranges(name, source).unwrap_or_else(|| panic!("Missing grammar for {name}"));
        assert!(
            tokens
                .iter()
                .any(|(range, i)| *i == color && source[range.clone()].contains(needle)),
            "{name}: {tokens:?}"
        );
    }
    assert!(ranges("plain.txt", "let n = 5;").is_none());
}

#[cfg(target_os = "macos")]
#[test]
fn colors_reach_the_end_of_large_files_with_many_ranges() {
    if include_bytes!(concat!(env!("OUT_DIR"), "/highlight.bundle")).is_empty() {
        return;
    }
    let mut source = "/* 🔍 */\n".to_string();
    source.push_str(&"1,2,3,4,5,6,7,8,9,0,\n".repeat(25000));
    source.push_str("const last = 789;");
    assert!(source.len() > 524288 && source.len() <= crate::engine::EDITOR_LIMIT);
    let tokens = ranges("example.js", &source).unwrap();
    assert!(tokens.len() > 131_072);
    assert!(
        tokens
            .iter()
            .any(|(r, c)| *c == 2 && &source[r.clone()] == "789")
    );
}
