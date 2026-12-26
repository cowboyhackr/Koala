fn main() {
    icons();
    println!("cargo:rerun-if-changed=platform/content.m");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rerun-if-changed=platform/measure.js");
        let out = std::env::var("OUT_DIR").unwrap();
        println!("cargo:rerun-if-changed=platform/research.js");
        println!("cargo:rerun-if-changed=platform/interactions.js");
        println!("cargo:rerun-if-changed=platform/checks.js");
        let checks = std::fs::read_to_string("platform/checks.js").unwrap();
        std::fs::write(format!("{out}/checks.inc"), format!("@{checks:?}")).unwrap();
        println!("cargo:rerun-if-changed=platform/page-storage.js");
        let storage = std::fs::read_to_string("platform/page-storage.js").unwrap();
        std::fs::write(format!("{out}/storage.inc"), format!("@{storage:?}")).unwrap();
        let interactions = std::fs::read_to_string("platform/interactions.js").unwrap();
        std::fs::write(
            format!("{out}/interactions.inc"),
            format!("@{interactions:?}"),
        )
        .unwrap();
        let research = std::fs::read_to_string("platform/research.js").unwrap();
        std::fs::write(format!("{out}/research.inc"), format!("@{research:?}")).unwrap();
        let source = std::fs::read_to_string("platform/measure.js").unwrap();
        std::fs::write(format!("{out}/measure.inc"), format!("@{source:?}")).unwrap();
        build_highlighter(&out);
        let mut compiler = cc::Build::new();
        if std::env::var_os("CARGO_FEATURE_SNAPSHOTS").is_some() {
            compiler.define("BB_SNAPSHOTS", None);
        }
        compiler
            .include(out)
            .file("platform/content.m")
            .file("platform/highlight.m")
            .flag("-fobjc-arc")
            .flag("-fblocks")
            .flag("-mmacosx-version-min=14.0")
            .compile("koala_content");
        for f in [
            "AppKit",
            "WebKit",
            "Speech",
            "AVFoundation",
            "JavaScriptCore",
        ] {
            println!("cargo:rustc-link-lib=framework={f}");
        }
    }
}

// Reuse the repository's pinned syntax package and filename rules. Only the
// tokenizer is embedded. The GPUI view owns all display, input and selection.
fn build_highlighter(out: &str) {
    let assets = std::path::Path::new("node_modules/@highlightjs/cdn-assets");
    let rules = "platform/code-grammar.js";
    for path in [
        "platform/highlight.m",
        "platform/highlight.js",
        rules,
        "package-lock.json",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    println!("cargo:rerun-if-changed={}", assets.display());
    if !assets.join("highlight.min.js").is_file() {
        println!("cargo:warning=Run npm ci at the repository root for the full syntax library");
        std::fs::write(format!("{out}/highlight.bundle"), "").unwrap();
        return;
    }
    let grammar = std::fs::read_to_string(rules).unwrap();
    let mut bundle = std::fs::read_to_string(assets.join("highlight.min.js")).unwrap();
    let mapping = grammar
        .split_once("Object.entries({")
        .unwrap()
        .1
        .split_once("})")
        .unwrap()
        .0;
    for entry in mapping.split(',').filter(|s| !s.trim().is_empty()) {
        let key = entry.split_once(':').unwrap().0.trim();
        assert!(key.bytes().all(|b| b.is_ascii_alphanumeric()));
        let file = assets.join("languages").join(format!("{key}.min.js"));
        let source =
            std::fs::read_to_string(&file).unwrap_or_else(|_| panic!("Missing grammar {key}"));
        bundle.push_str(&format!(
            "\n;if(!hljs.getLanguage('{key}')){{\n{source}\n;}}"
        ));
    }
    bundle.push_str("\n;");
    bundle.push_str(&grammar.replace("export ", ""));
    bundle.push_str(&std::fs::read_to_string("platform/highlight.js").unwrap());
    std::fs::write(format!("{out}/highlight.bundle"), bundle).unwrap();
}

use std::env;
fn icons() {
    use resvg::{tiny_skia, usvg};
    use std::fs;
    println!("cargo:rerun-if-changed=icons");
    let mut output = String::from("pub fn pixels(name:&str)-> &'static [u8] {match name {");
    let dir = env::var("OUT_DIR").unwrap();
    for file in fs::read_dir("icons").unwrap() {
        let path = file.unwrap().path();
        if path.extension().and_then(|s| s.to_str()) != Some("svg") {
            continue;
        }
        let name = path.file_stem().unwrap().to_str().unwrap();
        for (suffix, color) in [
            ("", "#1a1c1f"),
            ("-light", "#ffffff"),
            ("-muted", "#5d6167"),
        ] {
            let source = fs::read_to_string(&path)
                .unwrap()
                .replace("currentColor", color);
            let tree = usvg::Tree::from_str(&source, &usvg::Options::default()).unwrap();
            let mut img = tiny_skia::Pixmap::new(96, 96).unwrap();
            let scale = 96. / tree.size().width();
            resvg::render(
                &tree,
                tiny_skia::Transform::from_scale(scale, scale),
                &mut img.as_mut(),
            );
            let rgba = img
                .pixels()
                .iter()
                .flat_map(|p| {
                    let p = p.demultiply();
                    [p.red(), p.green(), p.blue(), p.alpha()]
                })
                .collect::<Vec<_>>();
            let key = format!("{name}{suffix}");
            fs::write(format!("{dir}/{key}.rgba"), rgba).unwrap();
            output.push_str(&format!("\"{key}\"=>include_bytes!(\"{key}.rgba\"),"));
        }
    }
    fs::write(
        format!("{dir}/icons.rs"),
        output + "_=>panic!(\"Unknown icon\")}}",
    )
    .unwrap();
}
