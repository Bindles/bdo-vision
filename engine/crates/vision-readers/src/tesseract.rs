//! Bounded Tesseract child processes.

use crate::{Error, Result};
use image::{DynamicImage, ImageFormat};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Run one OCR request through stdin/stdout. The image and output are bounded;
/// a timeout kills the child so a wedged OCR process cannot own the bridge.
pub fn run(
    executable: &Path,
    image: &DynamicImage,
    psm: u8,
    tsv: bool,
    timeout: Duration,
) -> Result<String> {
    run_with_limit(executable, image, psm, tsv, timeout, 5_000)
}

pub fn run_with_limit(
    executable: &Path,
    image: &DynamicImage,
    psm: u8,
    tsv: bool,
    timeout: Duration,
    limit: usize,
) -> Result<String> {
    if !executable.is_file() {
        return Err(Error::unavailable(format!(
            "Tesseract was not found at {}; set it in Settings",
            executable.display()
        )));
    }
    let mut png = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png)?;
    if png.len() > 8_000_000 {
        return Err(Error::invalid("OCR image is too large"));
    }

    let mut command = Command::new(executable);
    command
        .args(["stdin", "stdout", "-l", "eng", "--psm"])
        .arg(psm.to_string());
    if tsv {
        command.arg("tsv");
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .env("OMP_THREAD_LIMIT", "1")
        .env("OMP_NUM_THREADS", "1");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW | BELOW_NORMAL_PRIORITY_CLASS
        command.creation_flags(0x0800_0000 | 0x0000_4000);
    }

    let mut child = command
        .spawn()
        .map_err(|error| Error::unavailable(format!("Tesseract could not start: {error}")))?;
    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| Error::unavailable("Tesseract stdin was unavailable"))?;
    let writer = thread::spawn(move || {
        let _ = stdin.write_all(&png);
    });
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::unavailable("Tesseract stdout was unavailable"))?;
    let reader = thread::spawn(move || {
        let mut output = Vec::new();
        let _ = stdout.read_to_end(&mut output);
        output
    });

    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(10)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                let _ = reader.join();
                return Err(Error::unavailable("Tesseract timed out"));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = writer.join();
                let _ = reader.join();
                return Err(Error::unavailable(format!(
                    "Tesseract could not be observed: {error}"
                )));
            }
        }
    };
    let _ = writer.join();
    let output = reader
        .join()
        .map_err(|_| Error::unavailable("Tesseract output could not be read"))?;
    if !status.success() || output.len() > 4_000_000 {
        return Err(Error::unavailable(
            "Tesseract could not read this image; check the reader in Settings",
        ));
    }
    Ok(String::from_utf8_lossy(&output[..output.len().min(limit.max(1))]).into_owned())
}

pub fn resolve(profile: Option<&Path>) -> PathBuf {
    crate::default_tesseract(profile)
}
