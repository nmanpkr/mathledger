pub fn is_web(url: &str) -> bool {
    (url.starts_with("https://") || url.starts_with("http://")) && !url.chars().any(char::is_control)
}

/// Open a project PDF or HTML file in its default viewer. Other file types are refused, so a
/// listed file can never be run as a program.
pub fn open_file(path: &std::path::Path) -> Result<(), String> {
    let ext = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if !matches!(ext.as_str(), "pdf" | "html") || !path.is_file() {
        return Err("Only PDF and HTML files open in an external viewer.".into());
    }
    launch(&path.to_string_lossy())
}

pub fn open(url: &str) -> Result<(), String> {
    if !is_web(url) {
        return Err("Expected an HTTP or HTTPS link.".into());
    }
    launch(url)
}

#[cfg(windows)]
fn launch(url: &str) -> Result<(), String> {
    use std::ptr::null;
    use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
    let url: Vec<u16> = url.encode_utf16().chain([0]).collect();
    let operation: Vec<u16> = "open".encode_utf16().chain([0]).collect();
    // Both strings are NUL-terminated and live through the call. Only HTTP(S) reaches here.
    let code =
        unsafe { ShellExecuteW(std::ptr::null_mut(), operation.as_ptr(), url.as_ptr(), null(), null(), SW_SHOWNORMAL) }
            as isize;
    if code > 32 {
        Ok(())
    } else if code == 31 {
        Err("Windows has no default browser associated with this link.".into())
    } else {
        Err(format!("Windows declined the browser request (code {code})."))
    }
}

#[cfg(not(windows))]
fn launch(url: &str) -> Result<(), String> {
    let program = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    let mut child =
        std::process::Command::new(program).arg(url).spawn().map_err(|error| format!("{program}: {error}"))?;
    std::thread::spawn(move || {
        if let Ok(status) = child.wait() {
            if !status.success() {
                tracing::warn!("browser launcher exited with {status}");
            }
        }
    });
    Ok(())
}
