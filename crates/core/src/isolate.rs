use super::*;

#[cfg(target_os = "linux")]
const BWRAP: &str = "/usr/bin/bwrap";

#[cfg(target_os = "linux")]
fn bubblewrap() -> std::process::Command {
    let mut cmd = std::process::Command::new(BWRAP);
    cmd.args([
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--clearenv",
        "--ro-bind",
        "/usr",
        "/usr",
        "--ro-bind-try",
        "/lib",
        "/lib",
        "--ro-bind-try",
        "/lib64",
        "/lib64",
        "--tmpfs",
        "/tmp",
    ]);
    cmd
}

/// Why bubblewrap cannot start a sandbox for this program, if it cannot. It needs the
/// capabilities of a user namespace, which Ubuntu 24.04 gives only to a program with an
/// AppArmor profile for it. WebKitGTK starts its web processes in bubblewrap as well.
#[cfg(target_os = "linux")]
pub fn sandbox_fault() -> Option<&'static str> {
    use std::process::Stdio;
    if !std::path::Path::new(BWRAP).exists() {
        return Some(crate::t("Install bubblewrap. /usr/bin/bwrap is missing."));
    }
    let starts = bubblewrap()
        .args([BWRAP, "--version"])
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    (!starts).then_some(crate::t(
        "Cannot start bubblewrap. Check the AppArmor profile.",
    ))
}

pub fn run(source: &str, command: &str, selection: &str) -> Result<String> {
    start(source, command, selection, true)
}

/// Starts the worker with a command that needs no plugin and no Vault. What the sandbox
/// itself reports goes to the terminal.
pub fn check() -> Result<()> {
    start(
        "function check() { return { items: [] } }",
        "check",
        "x",
        false,
    )
    .map(drop)
}

#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
fn start(source: &str, command: &str, selection: &str, quiet: bool) -> Result<String> {
    use std::{io::Write, time::Duration};
    ensure!(
        std::env::var_os("SANUKITE_SAFE_MODE").is_none(),
        crate::t("Safe mode is on.")
    );
    ensure!(
        selection.len() <= 1_048_576,
        crate::t("Selection too large.")
    );
    let worker = std::env::current_exe()?
        .with_file_name(format!("sanukite-plugin{}", std::env::consts::EXE_SUFFIX));
    ensure!(worker.is_file(), crate::t("Plugin host not found."));
    let input = serde_json::to_vec(&(source, command, selection))?;
    let timeout = Duration::from_secs(3);
    #[cfg(windows)]
    let output = {
        use sandboxrs_windows::{Sandbox, Stdio};
        // The sandbox of Windows reports through its result, not through a stream.
        let _ = quiet;
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("sanukite-plugin.exe");
        std::fs::copy(worker, &exe)?;
        let sandbox = Sandbox::builder(dir.path())
            .timeout(timeout)
            .max_memory(128 * 1024 * 1024)
            .max_processes(1)
            .build()?;
        // A parent started from cmd.exe carries hidden per-drive variables such as "=C:".
        // sandboxrs 0.1.1 copies them with an empty name and then adds its own entry for
        // every drive, so CreateProcessW rejects the duplicated block with error 203.
        // Dropping the empty-named copies leaves one entry per drive.
        let mut child = sandbox
            .command(&exe)
            .env_clear()
            .env_remove("")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child
            .stdin
            .take()
            .context(crate::t("Cannot start the plugin."))?;
        let sender = std::thread::spawn(move || pipe.write_all(&input));
        let result = child.wait_with_output()?;
        sender
            .join()
            .map_err(|_| anyhow::anyhow!(crate::t("Plugin interrupted.")))??;
        ensure!(result.status.success(), crate::t("Plugin failed."));
        result.stdout
    };
    #[cfg(unix)]
    let output = {
        #[cfg(target_os = "macos")]
        use std::process::Command;
        use std::{io::Read, process::Stdio};
        use wait_timeout::ChildExt;
        #[cfg(target_os = "linux")]
        let mut cmd = {
            ensure!(
                std::path::Path::new(BWRAP).exists(),
                crate::t("Install bubblewrap. /usr/bin/bwrap is missing.")
            );
            let mut cmd = bubblewrap();
            cmd.arg("--ro-bind")
                .arg(&worker)
                .args(["/worker", "/worker"]);
            cmd
        };
        #[cfg(target_os = "macos")]
        let mut cmd = {
            // The loader of macOS 26 lists the root folder while it looks for its shared
            // cache, and ends the worker with SIGABRT when the profile refuses that. The
            // runtime then asks the kernel for the size of a page, and without it cannot
            // map the guard page of its stack. Other facts it asks for may stay refused.
            let mut cmd = Command::new("/usr/bin/sandbox-exec");
            cmd.arg("-D").arg(format!("WORKER={}",worker.display()))
                .args(["-p",r#"(version 1)(deny default)(allow process-exec (literal (param "WORKER")))(allow file-read* (literal (param "WORKER")) (subpath "/usr/lib") (subpath "/System/Library"))(allow file-read-data (literal "/"))(allow sysctl-read (sysctl-name "hw.pagesize_compat"))"#]).arg(&worker);
            cmd
        };
        let mut child = cmd
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(if quiet {
                Stdio::null()
            } else {
                Stdio::inherit()
            })
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        let reader = child.stdout.take().unwrap();
        let sender = std::thread::spawn(move || pipe.write_all(&input));
        let result = std::thread::spawn(move || {
            let mut b = Vec::new();
            reader.take(2_097_153).read_to_end(&mut b).map(|_| b)
        });
        match child.wait_timeout(timeout)? {
            Some(s) if s.success() => {}
            Some(s) => {
                #[cfg(target_os = "linux")]
                if let Some(fault) = sandbox_fault() {
                    bail!(fault);
                }
                ensure!(quiet, crate::tr!("Isolated process failed ({0}).", s));
                bail!(crate::t("Plugin failed."))
            }
            None => {
                child.kill()?;
                child.wait()?;
                bail!(crate::t("Plugin timed out."))
            }
        }
        sender
            .join()
            .map_err(|_| anyhow::anyhow!(crate::t("Send error")))??;
        result
            .join()
            .map_err(|_| anyhow::anyhow!(crate::t("Receive error")))??
    };
    ensure!(output.len() <= 2_097_152, crate::t("Output too large."));
    Ok(String::from_utf8(output)?)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
fn start(_: &str, _: &str, _: &str, _: bool) -> Result<String> {
    bail!(crate::t("External plugins are disabled on this device."))
}
