// Only pass bytes from the already authorized source. No filenames, links or
// model-supplied switches reach the system readers.
use super::*;

fn tool(name: &str, args: &[&str], input: Vec<u8>, limit: u64) -> Result<Vec<u8>> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let binary = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    let exe = std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join(&binary))
        .find(|p| p.is_file())
        .ok_or_else(|| format!("Install {name} and add it to PATH."))?;
    let mut command = Command::new(exe);
    command.args(args).env("LC_ALL", "C");
    run_bytes(command, input, 25, limit)
}

pub(super) fn read(bytes: Vec<u8>, page: u64, ocr: bool, table: bool) -> Result<Value> {
    if table {
        return Err("Table recognition requires the macOS document reader.".into());
    }
    let pdf = bytes.starts_with(b"%PDF-");
    let pages = if pdf {
        let info = tool("pdfinfo", &["-"], bytes.clone(), 65536)?;
        String::from_utf8_lossy(&info)
            .lines()
            .find_map(|line| line.strip_prefix("Pages:")?.trim().parse::<u64>().ok())
            .ok_or("Cannot read the PDF page count.")?
    } else {
        1
    };
    if page == 0 || page > pages {
        return Err("Choose a page in this document.".into());
    }
    let n = page.to_string();
    let mut text = String::new();
    let mut method = "pdf";
    if pdf && !ocr {
        let data = tool(
            "pdftotext",
            &["-f", &n, "-l", &n, "-enc", "UTF-8", "-", "-"],
            bytes.clone(),
            1_048_576,
        )?;
        text = String::from_utf8_lossy(&data).trim().to_string();
    }
    if text.is_empty() {
        let image = if pdf {
            tool(
                "pdftoppm",
                &[
                    "-f",
                    &n,
                    "-l",
                    &n,
                    "-singlefile",
                    "-scale-to",
                    "2500",
                    "-png",
                    "-",
                ],
                bytes,
                24_000_000,
            )?
        } else {
            bytes
        };
        // Do not allow Tesseract to interpret arbitrary text as a file list.
        if !matches!(
            image::guess_format(&image),
            Ok(image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::Tiff
                | image::ImageFormat::Bmp
                | image::ImageFormat::WebP)
        ) {
            return Err("Choose a supported PDF or image.".into());
        }
        let data = tool("tesseract", &["stdin", "stdout"], image, 1_048_576)?;
        text = String::from_utf8_lossy(&data).trim().to_string();
        method = "ocr";
    }
    if text.is_empty() {
        return Err("No readable text on that page.".into());
    }
    let mut chars = text.chars();
    let excerpt = chars.by_ref().take(64_000).collect::<String>();
    Ok(
        json!({"page":page,"pages":pages,"text":excerpt,"method":method,"truncated":chars.next().is_some()}),
    )
}

#[test]
fn reject_lists_and_invalid_pages_before_starting_tools() {
    for (page, table) in [(1, false), (0, false), (2, false), (1, true)] {
        assert!(read(b"example.png".to_vec(), page, true, table).is_err());
    }
}
