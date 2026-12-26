//! Lancement de programmes externes avec délai maximum.

use std::env;
use std::ffi::OsStr;
use std::io::{self, BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use super::{interrupt, stage};

/// Commande externe ; lancée depuis la fenêtre, elle n'ouvre pas de console noire.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut command = Command::new(program);
    #[cfg(windows)]
    if stage::windowed() {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Cherche un programme dans le PATH, puis dans des sous-dossiers de Program Files.
pub fn find_program(names: &[&str], folders: &[&str]) -> Option<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let installed = ["ProgramFiles", "ProgramFiles(x86)"]
        .into_iter()
        .filter_map(env::var_os)
        .flat_map(|base| {
            folders
                .iter()
                .map(move |folder| Path::new(&base).join(folder))
        });
    env::split_paths(&path)
        .chain(installed)
        .flat_map(|folder| {
            names
                .iter()
                .map(move |name| folder.join(format!("{name}{}", env::consts::EXE_SUFFIX)))
        })
        .find(|program| program.is_file())
}

/// Ouvre un dossier dans l'Explorateur.
pub fn open_folder(path: &Path) -> io::Result<()> {
    let program = if cfg!(windows) {
        "explorer"
    } else {
        "xdg-open"
    };
    Command::new(program).arg(path).spawn().map(drop)
}

/// Montre un fichier dans l'Explorateur.
pub fn show_file(path: &Path) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let argument = format!("/select,\"{}\"", path.display());
        Command::new("explorer").raw_arg(argument).spawn().map(drop)
    }
    #[cfg(not(windows))]
    open_folder(path.parent().unwrap_or(path))
}

/// Exécute la commande et récupère sa sortie. Au-delà de `timeout`, ou sur
/// Ctrl+C, le programme et ceux qu'il a lancés sont arrêtés.
pub fn run(command: &mut Command, timeout: Duration) -> io::Result<Output> {
    supervise(command, timeout, |stdout| read_all(Some(stdout)))
}

/// Comme `run`, sans délai : `told` reçoit chaque ligne de la sortie dès
/// qu'elle est écrite.
pub fn follow(command: &mut Command, mut told: impl FnMut(&str) + Send) -> io::Result<Output> {
    supervise(command, Duration::MAX, |stdout| {
        let lines = BufReader::new(stdout).lines();
        lines.map_while(Result::ok).for_each(|line| told(&line));
        Vec::new()
    })
}

/// Comme `run`, sans délai : `read` reçoit la sortie au fur et à mesure.
pub fn stream(command: &mut Command, read: impl FnOnce(ChildStdout) + Send) -> io::Result<Output> {
    supervise(command, Duration::MAX, |stdout| {
        read(stdout);
        Vec::new()
    })
}

fn supervise(
    command: &mut Command,
    timeout: Duration,
    read: impl FnOnce(ChildStdout) -> Vec<u8> + Send,
) -> io::Result<Output> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
    thread::scope(|scope| {
        let stdout = scope.spawn(|| stdout.map(read).unwrap_or_default());
        let stderr = scope.spawn(|| read_all(stderr));
        let started = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            if interrupt::requested() {
                break Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "Opération interrompue.",
                ));
            }
            if started.elapsed() >= timeout {
                let message = format!("délai de {} secondes dépassé", timeout.as_secs());
                break Err(io::Error::new(io::ErrorKind::TimedOut, message));
            }
            thread::sleep(Duration::from_millis(20));
        };
        if status.is_err() {
            stop(&mut child);
        }
        let (stdout, stderr) = (stdout.join(), stderr.join());
        Ok(Output {
            status: status?,
            stdout: stdout.unwrap_or_default(),
            stderr: stderr.unwrap_or_default(),
        })
    })
}

fn read_all(stream: Option<impl Read>) -> Vec<u8> {
    let mut data = Vec::new();
    if let Some(mut stream) = stream {
        let _ = stream.read_to_end(&mut data);
    }
    data
}

fn stop(child: &mut Child) {
    stop_tree(child.id().to_string());
    let _ = child.kill();
    let _ = child.wait();
}

/// Arrête un programme et ses descendants (sous Windows uniquement).
pub fn stop_tree(id: impl AsRef<OsStr>) {
    if cfg!(windows) {
        let _ = command("taskkill")
            .args(["/T", "/F", "/PID"])
            .arg(id)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Message d'erreur d'un programme : la fin de sa sortie, sinon son code.
pub fn failure(output: &Output) -> String {
    let text = |data: &[u8]| String::from_utf8_lossy(data).trim().to_string();
    let detail = Some(text(&output.stderr))
        .filter(|detail| !detail.is_empty())
        .unwrap_or_else(|| text(&output.stdout));
    if detail.is_empty() {
        return output.status.to_string();
    }
    let skipped = detail.chars().count().saturating_sub(1000);
    detail.chars().skip(skipped).collect()
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn delai_et_descendants() {
        // `ping` hérite des sorties : sans arrêt complet, la lecture bloquerait.
        let started = Instant::now();
        let mut command = Command::new("cmd");
        command.args(["/c", "ping -n 20 127.0.0.1"]);
        let error = run(&mut command, Duration::from_millis(300)).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(10));
        let output = run(
            Command::new("cmd").args(["/c", "echo oui& exit 3"]),
            Duration::from_secs(20),
        );
        let output = output.unwrap();
        assert_eq!(
            (output.status.code(), failure(&output).as_str()),
            (Some(3), "oui")
        );
        let mut lines = Vec::new();
        let mut command = Command::new("cmd");
        command.args(["/c", "echo un& echo deux"]);
        let output = follow(&mut command, |line| lines.push(line.trim().to_string()));
        assert!(output.unwrap().status.success());
        assert_eq!(lines, ["un", "deux"]);
        assert!(find_program(&["absent"], &[]).is_none());
        assert!(find_program(&["absent", "cmd"], &[]).is_some());
    }
}
