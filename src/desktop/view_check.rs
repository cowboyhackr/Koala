//! Offline comparison of synthetic window captures. Never read a desktop profile.
use image::{
    ImageFormat, ImageReader, RgbImage,
    imageops::{FilterType, resize},
};
use std::path::Path;
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[cfg(target_os = "macos")]
fn srgb(path: &Path, w: u32, h: u32) -> Result<RgbImage> {
    use std::ffi::{CString, c_char};
    use std::os::unix::ffi::OsStrExt;
    unsafe extern "C" {
        fn bb_srgb(
            file: *const c_char,
            width: u32,
            height: u32,
            bytes: *mut u8,
            capacity: usize,
        ) -> i32;
    }
    let file = CString::new(path.as_os_str().as_bytes())?;
    let mut rgba = image::RgbaImage::new(w, h);
    // Width and height are validated by read. The native call checks the
    // destination capacity and keeps neither pointer after returning.
    let ok = unsafe { bb_srgb(file.as_ptr(), w, h, rgba.as_mut_ptr(), rgba.len()) };
    if ok != 1 || rgba.pixels().any(|pixel| pixel.0[3] != 255) {
        return Err(format!("Invalid or transparent screenshot {}", path.display()).into());
    }
    Ok(image::DynamicImage::ImageRgba8(rgba).into_rgb8())
}
fn read(path: &Path, width: u32) -> Result<RgbImage> {
    let mut reader = ImageReader::open(path)?;
    reader.set_format(ImageFormat::Png);
    let (w, h) = reader.into_dimensions()?;
    if w % width != 0 || !(1..=4).contains(&(w / width)) || h != 748 * (w / width) {
        return Err("Unexpected scale or aspect ratio".into());
    }
    #[cfg(target_os = "macos")]
    let frame = srgb(path, w, h)?;
    #[cfg(not(target_os = "macos"))]
    let frame = image::open(path)?.to_rgb8();
    if w == width {
        Ok(frame)
    } else {
        Ok(resize(&frame, width, 748, FilterType::Triangle))
    }
}
fn difference(actual: &RgbImage, reference: &RgbImage) -> (u64, u64) {
    let mut changed = 0;
    let mut total = 0;
    for (a, b) in actual.pixels().zip(reference.pixels()) {
        let error: u64 =
            a.0.into_iter()
                .zip(b.0)
                .map(|(x, y)| u64::from(x.abs_diff(y)))
                .sum();
        changed += u64::from(error > 0);
        total += error;
    }
    (changed, total)
}
pub fn run(actual: &Path, reference: Option<&Path>) -> Result<()> {
    let names: Vec<String> = serde_json::from_reader(std::io::stdin())?;
    let mut matched = 0;
    let mut identical = 0;
    for name in &names {
        if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("Unexpected view name".into());
        }
        for width in [1180, 390] {
            let filename = format!("{name}-{width}.png");
            let window = read(&actual.join(&filename), width)?;
            let (low, high) = window
                .pixels()
                .map(|p| p.0.into_iter().map(u16::from).sum::<u16>())
                .fold((u16::MAX, 0), |(low, high), v| (low.min(v), high.max(v)));
            if high - low < 90 {
                return Err(format!("Empty or unreadable capture {filename}").into());
            }
            if let Some(dir) = reference {
                let path = dir.join(&filename);
                if !path.try_exists()? {
                    println!("Missing {filename}");
                    continue;
                }
                let baseline = read(&path, width)?;
                let (changed, total) = difference(&window, &baseline);
                let pixels = f64::from(width * 748);
                matched += 1;
                identical += usize::from(changed == 0);
                println!(
                    "{filename}  {:.2}% different  mean RGB error {:.3}",
                    100. * changed as f64 / pixels,
                    total as f64 / (3. * pixels)
                );
            }
        }
    }
    if reference.is_some() {
        println!(
            "{identical} identical, {matched} compared, {} missing",
            names.len() * 2 - matched
        );
        if matched == 0 {
            return Err("No reference captures matched".into());
        }
    }
    Ok(())
}
#[test]
fn detects_one_changed_channel() {
    let a = RgbImage::new(2, 2);
    let mut b = a.clone();
    assert_eq!(difference(&a, &b), (0, 0));
    b.put_pixel(1, 0, image::Rgb([1, 0, 0]));
    assert_eq!(difference(&a, &b), (1, 1));
}

#[cfg(target_os = "macos")]
#[test]
fn compare_pngs_with_original_coordinates_and_single_channel_differences() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.png");
    let mut frame = RgbImage::new(7, 4);
    frame.put_pixel(6, 1, image::Rgb([31, 98, 146]));
    frame.put_pixel(2, 0, image::Rgb([24, 24, 24]));
    frame.save(&path).unwrap();
    let decoded = srgb(&path, 7, 4).unwrap();
    assert_eq!(decoded, frame);
    frame.put_pixel(2, 0, image::Rgb([24, 24, 25]));
    frame.save(&path).unwrap();
    assert_eq!(difference(&decoded, &srgb(&path, 7, 4).unwrap()), (1, 1));
    assert!(srgb(&path, 4, 7).is_err());
}
