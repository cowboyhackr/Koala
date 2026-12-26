pub mod census;
#[cfg(any(test, not(target_os = "macos")))]
mod portable;
use super::{capabilities::Grants, engine, services, store::*};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[cfg(not(target_os = "macos"))]
fn extract(_: &Path, bytes: Vec<u8>, page: u64, ocr: bool, table: bool) -> Result<Value> {
    portable::read(bytes, page, ocr, table)
}
#[cfg(target_os = "macos")]
fn extract(helper: &Path, bytes: Vec<u8>, page: u64, ocr: bool, table: bool) -> Result<Value> {
    let mut command = Command::new(helper);
    if ocr || table {
        command.arg("--ocr");
    }
    if table {
        command.arg("--census");
    }
    command.arg(page.to_string());
    let data = run_reader(command, bytes, 55)?;
    if data["page"] != page
        || data["pages"].as_u64().is_none_or(|n| n < page)
        || data["text"].as_str().is_none_or(|s| s.trim().is_empty())
    {
        return Err("No readable text on that page.".into());
    }
    Ok(data)
}
pub(crate) fn manual_page(bytes: Vec<u8>, page: u64) -> Result<String> {
    #[cfg(test)]
    let helper = std::path::PathBuf::from(
        std::env::var_os("BB_TEST_DOCUMENT_READER").ok_or("Missing document test helper.")?,
    );
    #[cfg(not(test))]
    let helper = std::env::current_exe()
        .map_err(|_| "Missing application.")?
        .with_file_name("KoalaDocumentReader");
    extract(&helper, bytes, page, true, false)?["text"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "No readable text.".into())
}
fn run_reader(command: Command, bytes: Vec<u8>, seconds: u64) -> Result<Value> {
    let bytes = run_bytes(command, bytes, seconds, 1_048_576)?;
    serde_json::from_slice(&bytes).map_err(|_| "Invalid document reader response.".into())
}
fn run_bytes(mut command: Command, bytes: Vec<u8>, seconds: u64, limit: u64) -> Result<Vec<u8>> {
    crate::tool_settings::remaining(Duration::MAX)?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot start the document reader.")?;
    let mut input = child.stdin.take().unwrap();
    let mut errors = child.stderr.take().unwrap();
    let diagnostic = std::thread::spawn(move || {
        let mut message = Vec::new();
        let _ = errors.by_ref().take(2048).read_to_end(&mut message);
        let _ = std::io::copy(&mut errors, &mut std::io::sink());
        message
    });
    let write = std::thread::spawn(move || input.write_all(&bytes));
    let mut output = child.stdout.take().unwrap();
    let read = std::thread::spawn(move || {
        let mut result = Vec::new();
        output
            .by_ref()
            .take(limit + 1)
            .read_to_end(&mut result)
            .map(|_| result)
    });
    let start = Instant::now();
    while child
        .try_wait()
        .map_err(|_| "Document reader unavailable.")?
        .is_none()
    {
        if start.elapsed() > Duration::from_secs(seconds)
            || crate::tool_settings::remaining(Duration::MAX).is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Document reader timed out.".into());
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let result = child
        .wait_with_output()
        .map_err(|_| "Cannot read document.")?;
    let errors = diagnostic.join().unwrap_or_default();
    if !result.status.success() {
        let message = String::from_utf8_lossy(&errors);
        return Err(if message.trim().is_empty() {
            "Document extraction failed.".into()
        } else {
            message.chars().take(300).collect()
        });
    }
    write
        .join()
        .map_err(|_| "Document write failed.")?
        .map_err(|_| "Incomplete document.")?;
    let bytes = read
        .join()
        .map_err(|_| "Document read failed.")?
        .map_err(|_| "Document read failed.")?;
    if bytes.len() as u64 > limit {
        return Err("Document reader output exceeds the limit.".into());
    }
    Ok(bytes)
}
fn transcribe(root: &Path, bytes: Vec<u8>, boxes: Value) -> Result<Value> {
    let python = root.join("env/bin/python");
    if root.is_symlink() || !python.is_file() {
        return Err("Install the local handwriting model.".into());
    }
    let mut command = Command::new(python);
    command
        .current_dir(root)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args([
            "-I",
            "-B",
            "-c",
            include_str!("../../platform/handwriting.py"),
            &boxes.to_string(),
        ]);
    let data = run_reader(command, bytes, 46)?;
    let mut readings = vec![];
    for row in data["rows"].as_array().ok_or("No handwriting result.")? {
        if let Some(text) = row[1].as_str()
            && row[2]
                .as_f64()
                .is_some_and(|score| (0.18..=1.).contains(&score))
            && (3..=80).contains(&text.chars().count())
            && text
                .chars()
                .all(|c| c.is_alphabetic() || " .,’'-".contains(c))
        {
            readings.push(json!({"line":row[0],"text":text,"score":row[2],"role":row[3],"box":row[4],"confirmed":false}));
        }
    }
    Ok(
        json!({"model":"TrOCR-small-handwritten","lines":data["lines"],"grid":data["grid"],"passes":"two agreeing crops","alternatives":readings}),
    )
}
pub fn screen(scope: &Scope, action: &Value) -> Result<Value> {
    if !["document", "research_browser"]
        .iter()
        .all(|name| scope.tools.iter().any(|t| t == name))
    {
        return Err("Grant Document Reader and Research Browser first.".into());
    }
    if *action != json!({"tool":"document","action":"screen"}) {
        return Err("Screen takes no additional arguments.".into());
    }
    let (bytes, metadata) = scope.grants.browser.borrow().viewport()?;
    #[cfg(test)]
    let helper = std::path::PathBuf::from(
        std::env::var_os("BB_TEST_DOCUMENT_READER").ok_or("Missing document test helper.")?,
    );
    #[cfg(not(test))]
    let helper = std::env::current_exe()
        .map_err(|_| "Missing application.")?
        .with_file_name("KoalaDocumentReader");
    let data = extract(&helper, bytes, 1, true, false)?;
    let text = data["text"].as_str().ok_or("No readable text.")?;
    // Filled controls can put model-generated words in a viewport. Report them
    // to the caller but never register that mixed text as a source.
    if metadata["enteredFields"].as_u64().unwrap_or_default() > 0 {
        return Ok(
            json!({"method":"form-ocr","screenText":text,"citable":false,
            "scrollTop":metadata["scrollTop"],"zoom":metadata["zoom"],
            "confidence":data["confidence"],"truncated":data["truncated"],
            "notice":"This view includes entered fields. Open the result page to cite it."}),
        );
    }
    let source = json!({"title":metadata["title"],"url":metadata["url"],"method":"browser-ocr",
        "scrollTop":metadata["scrollTop"],"zoom":metadata["zoom"],"checked":now(),
        "confidence":data["confidence"],"truncated":data["truncated"],"version":engine::version(text),"text":text,"notice":"OCR can contain errors. Verify against the original."});
    scope.grants.sources.borrow_mut().push(source.clone());
    Ok(source)
}
pub fn read(
    g: &Grants,
    connections: &[Connection],
    allowed: &[String],
    v: &Value,
) -> Result<Value> {
    let page = match v.get("page") {
        None => 1,
        Some(n) => n
            .as_u64()
            .filter(|n| (1..=100000).contains(n))
            .ok_or("Choose a valid page number.")?,
    };
    let table = v["tool"] == "census_reader";
    let ocr = match v.get("ocr") {
        None => false,
        Some(value) => value.as_bool().ok_or("Choose true or false for OCR.")?,
    };
    let (data, source) = if let Some(url) = v.get("url") {
        if v.get("path").is_some() || v.get("connection").is_some() {
            return Err("Choose one document source.".into());
        }
        let url = url
            .as_str()
            .filter(|s| s.len() <= 4096)
            .ok_or("Select a document URL.")?;
        if !g.policy.sources.iter().any(|s| s == url)
            && !g.discovered.borrow().iter().any(|s| s == url)
        {
            return Err("Document URL not authorized.".into());
        }
        (services::download(url, 16_777_216)?, Some(url))
    } else {
        let c = connections
            .iter()
            .find(|c| c.id == v["connection"] && allowed.contains(&c.id))
            .ok_or("Folder not granted.")?;
        let path = v["path"].as_str().ok_or("Missing document path.")?;
        let file = c.checked(path, false)?;
        if !file.is_file()
            || file.metadata().map_err(|_| "Cannot read document.")?.len() > 16_777_216
        {
            return Err("Choose a document below 16 MiB.".into());
        }
        let format = file
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(
            format.as_str(),
            "pdf" | "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tif" | "tiff" | "heic" | "gif"
        ) {
            if page != 1 || ocr || table {
                return Err("Select a PDF or image for this operation.".into());
            }
            #[cfg(target_os = "macos")]
            if matches!(format.as_str(), "docx" | "rtf" | "doc" | "odt") {
                let out = Command::new("/usr/bin/textutil")
                    .args(["-convert", "txt", "-stdout"])
                    .arg(&file)
                    .output()
                    .map_err(|_| "Cannot extract document.")?;
                if !out.status.success() {
                    return Err("Document extraction failed.".into());
                }
                return Ok(
                    json!({"text":String::from_utf8_lossy(&out.stdout).chars().take(64000).collect::<String>()}),
                );
            }
            return Ok(json!({"text":c.read(path)?}));
        }
        (
            std::fs::read(file).map_err(|_| "Cannot open document.")?,
            None,
        )
    };
    let mut record = extract_document(data, page, ocr, table)?;
    if let Some(url) = source {
        save_source(g, &mut record, url);
    }
    Ok(record)
}

fn extract_document(data: Vec<u8>, page: u64, ocr: bool, table: bool) -> Result<Value> {
    let helper = std::env::current_exe()
        .map_err(|_| "Missing application.")?
        .with_file_name("KoalaDocumentReader");
    let scan = if table && !data.starts_with(b"%PDF") {
        Some(data.clone())
    } else {
        None
    };
    let mut record = extract(&helper, data, page, ocr, table)?;
    let boxes = record
        .as_object_mut()
        .and_then(|o| o.remove("handwritingBoxes"))
        .unwrap_or_else(|| json!([]));
    if let Some(scan) = scan
        && record["method"] != "vision-table"
    {
        record["handwriting"] = transcribe(&crate::home().join("handwriting-v1"), scan, boxes)
            .unwrap_or_else(|_| json!({"error":"Local transcription unavailable."}));
    }

    Ok(record)
}
fn save_source(g: &Grants, record: &mut Value, url: &str) {
    record["url"] = json!(url);
    record["checked"] = json!(now());
    record["version"] = json!(engine::version(record["text"].as_str().unwrap()));
    g.sources.borrow_mut().push(record.clone());
}

#[test]
fn invalid_page_or_unapproved_source_does_not_reach_reader() {
    let g = Grants::default();
    for v in [
        json!({"url":"https://example.org/test.pdf","page":1}),
        json!({"connection":"unknown","path":"test.pdf"}),
        json!({"url":"https://example.org/","path":"a.pdf"}),
        json!({"page":0}),
        json!({"ocr":"true"}),
    ] {
        assert!(read(&g, &[], &[], &v).is_err());
    }
    assert!(g.sources.borrow().is_empty());
}

#[test]
#[ignore = "Run with the packaged macOS document helper"]
fn pdf_text_and_vision() {
    let helper = std::env::var_os("BB_TEST_DOCUMENT_READER").unwrap();
    let input = sample_pdf();
    for ocr in [false, true] {
        let v = extract(Path::new(&helper), input.clone(), 1, ocr, false).unwrap();
        assert_eq!(v["text"].as_str().unwrap().trim(), "Native document check");
        assert_eq!(v["method"], if ocr { "ocr" } else { "pdf" });
    }
    let path = std::env::temp_dir().join(format!("{}.pdf", id()));
    std::fs::write(&path, &input).unwrap();
    let manual = crate::manual_records::read_file(&path, 1);
    std::fs::remove_file(path).unwrap();
    assert_eq!(manual.unwrap(), "Native document check");
    assert!(extract(Path::new(&helper), input, 2, false, false).is_err());
}

#[test]
fn missing_handwriting_model_does_not_start_a_process() {
    assert!(transcribe(&std::env::temp_dir().join(id()), vec![], json!([])).is_err());
}

#[test]
#[ignore = "Requires a separate local TrOCR runtime and the synthetic program review capture"]
fn local_line_review() {
    let model = std::path::PathBuf::from(std::env::var_os("BB_TEST_HANDWRITING").unwrap());
    let bytes = std::fs::read(std::env::var_os("BB_TEST_LINE_SAMPLE").unwrap()).unwrap();
    let result = transcribe(
        &model,
        bytes,
        json!([[0.07, 0.34, 0.23, 0.38], [0.07, 0.277, 0.325, 0.32]]),
    )
    .unwrap();
    assert_eq!(result["lines"], 2);
    assert!(result["alternatives"].as_array().unwrap().iter().any(|s| {
        s["text"].as_str().unwrap().eq_ignore_ascii_case("Outline") && s["confirmed"] == false
    }));
}

#[cfg(test)]
fn sample_pdf() -> Vec<u8> {
    // A generated PDF keeps the fixture independent of user files and installed fonts.
    let content = "BT /F1 20 Tf 32 232 Td (Native document check) Tj ET";
    let stream = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 420 300] /Resources << /Font << /F1 4 0 R >> >> /Contents 5 0 R >>",
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        &stream,
    ];
    let mut pdf = "%PDF-1.4\n".to_string();
    let mut xref = "xref\n0 6\n0000000000 65535 f \n".to_string();
    for (i, obj) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", pdf.len()));
        pdf.push_str(&format!("{} 0 obj\n{obj}\nendobj\n", i + 1));
    }
    pdf.push_str(&format!(
        "{xref}trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{}\n%%EOF\n",
        pdf.len()
    ));
    pdf.into_bytes()
}

#[test]
#[ignore = "Requires Poppler"]
fn portable_pdf() {
    let record = portable::read(sample_pdf(), 1, false, false).unwrap();
    assert_eq!(record["text"], "Native document check");
    assert_eq!(record["method"], "pdf");
    assert!(portable::read(sample_pdf(), 2, false, false).is_err());
}

#[test]
#[ignore = "Requires Poppler and Tesseract"]
fn portable_ocr() {
    let record = portable::read(sample_pdf(), 1, true, false).unwrap();
    assert!(record["text"].as_str().unwrap().contains("document"));
    assert_eq!(record["method"], "ocr");
}
