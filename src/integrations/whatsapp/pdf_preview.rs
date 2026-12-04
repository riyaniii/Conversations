use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const LIMIT: Duration = Duration::from_secs(15);

pub fn tool() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let prefix = exe.canonicalize().unwrap_or(exe).parent()?.parent()?.to_path_buf();
    let bundled = prefix.join("libexec").join("conversations").join("pdftoppm");
    if bundled.is_file() {
        return Some(bundled);
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join("pdftoppm"))
            .find(|candidate| candidate.is_file())
    })
}

pub fn is_pdf(mime: &str, name: &str) -> bool {
    mime == "application/pdf" || name.to_ascii_lowercase().ends_with(".pdf")
}

pub fn first_page_jpeg(pdf: &Path, width: u32, scratch: &Path) -> Result<Vec<u8>, String> {
    let tool = tool().ok_or("pdftoppm is not available")?;
    std::fs::create_dir_all(scratch).map_err(|error| error.to_string())?;
    let prefix = scratch.join(format!("page-{}-{}", std::process::id(), key(pdf)));
    let mut child = Command::new(tool)
        .args(["-f", "1", "-l", "1", "-singlefile", "-jpeg", "-jpegopt", "quality=80", "-scale-to"])
        .arg(width.to_string())
        .arg(pdf)
        .arg(&prefix)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| error.to_string())?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            break status;
        }
        if started.elapsed() > LIMIT {
            let _ = child.kill();
            let _ = child.wait();
            return Err("rendering the first page took too long".to_owned());
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let output = prefix.with_extension("jpg");
    if !status.success() {
        let _ = std::fs::remove_file(&output);
        return Err(format!("pdftoppm failed with {status}"));
    }
    let bytes = std::fs::read(&output).map_err(|error| error.to_string());
    let _ = std::fs::remove_file(&output);
    bytes
}

fn key(pdf: &Path) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    pdf.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(pdf) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            modified.hash(&mut hasher);
        }
    }
    hasher.finish()
}

pub fn cached_preview(cache_dir: &Path, pdf: &Path) -> Result<PathBuf, String> {
    let dir = cache_dir.join("pdf-previews");
    let path = dir.join(format!("{:016x}.jpg", key(pdf)));
    if path.is_file() {
        return Ok(path);
    }
    let bytes = first_page_jpeg(pdf, 480, &dir)?;
    std::fs::write(&path, bytes).map_err(|error| error.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pdfs_are_recognised_by_type_or_name() {
        assert!(is_pdf("application/pdf", "x"));
        assert!(is_pdf("application/octet-stream", "Report.PDF"));
        assert!(!is_pdf("text/plain", "notes.txt"));
    }
}
