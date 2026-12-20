use super::*;
#[cfg(any(windows, target_os = "linux", target_os = "macos"))]
pub fn run(source: &str, command: &str, selection: &str) -> Result<String> {
    use std::{io::Write, time::Duration};
    ensure!(
        std::env::var_os("SANUKITE_SAFE_MODE").is_none(),
        "セーフモード中です"
    );
    ensure!(selection.len() <= 1_048_576, "選択範囲が大きすぎます");
    let worker = std::env::current_exe()?
        .with_file_name(format!("sanukite-plugin{}", std::env::consts::EXE_SUFFIX));
    ensure!(worker.is_file(), "プラグイン用の実行ファイルがありません");
    let input = serde_json::to_vec(&(source, command, selection))?;
    let timeout = Duration::from_secs(3);
    #[cfg(windows)]
    let output = {
        use sandboxrs_windows::{Sandbox, Stdio};
        let dir = tempfile::tempdir()?;
        let exe = dir.path().join("sanukite-plugin.exe");
        std::fs::copy(worker, &exe)?;
        let sandbox = Sandbox::builder(dir.path())
            .timeout(timeout)
            .max_memory(128 * 1024 * 1024)
            .max_processes(1)
            .build()?;
        let mut child = sandbox
            .command(&exe)
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child.stdin.take().context("プラグインを起動できません")?;
        let sender = std::thread::spawn(move || pipe.write_all(&input));
        let result = child.wait_with_output()?;
        sender
            .join()
            .map_err(|_| anyhow::anyhow!("プラグインが中断されました"))??;
        ensure!(result.status.success(), "プラグインが失敗しました");
        result.stdout
    };
    #[cfg(unix)]
    let output = {
        use std::{
            io::Read,
            process::{Command, Stdio},
        };
        use wait_timeout::ChildExt;
        #[cfg(target_os = "linux")]
        let mut cmd = {
            let mut cmd = Command::new("/usr/bin/bwrap");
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
                "--ro-bind",
            ])
            .arg(&worker)
            .args(["/worker", "/worker"]);
            cmd
        };
        #[cfg(target_os = "macos")]
        let mut cmd = {
            let mut cmd = Command::new("/usr/bin/sandbox-exec");
            cmd.arg("-D").arg(format!("WORKER={}",worker.display()))
                .args(["-p",r#"(version 1)(deny default)(allow process-exec (literal (param "WORKER")))(allow file-read* (literal (param "WORKER")) (subpath "/usr/lib") (subpath "/System/Library"))"#]).arg(&worker);
            cmd
        };
        let mut child = cmd
            .env_clear()
            .current_dir("/")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        let reader = child.stdout.take().unwrap();
        let sender = std::thread::spawn(move || pipe.write_all(&input));
        let result = std::thread::spawn(move || {
            let mut b = Vec::new();
            reader.take(2_097_153).read_to_end(&mut b).map(|_| b)
        });
        match child.wait_timeout(timeout)? {
            Some(s) => ensure!(s.success(), "プラグインが失敗しました"),
            None => {
                child.kill()?;
                child.wait()?;
                bail!("プラグインがタイムアウトしました")
            }
        }
        sender.join().map_err(|_| anyhow::anyhow!("送信エラー"))??;
        result.join().map_err(|_| anyhow::anyhow!("受信エラー"))??
    };
    ensure!(output.len() <= 2_097_152, "出力が大きすぎます");
    Ok(String::from_utf8(output)?)
}

#[cfg(not(any(windows, target_os = "linux", target_os = "macos")))]
pub fn run(_: &str, _: &str, _: &str) -> Result<String> {
    bail!("外部プラグインはこの端末では無効です")
}
