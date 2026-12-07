//! Starts a project's dev server (`npm run dev`, Vite, Next.js…) in its folder, with the
//! project's tools on PATH. The port it prints becomes the project's proxy, so `name.test`
//! goes to it. Output goes to logs\dev-<name>.log. The process tree is in a job object:
//! stopping the server (or quitting Locarust) ends node and everything it started.

use crate::core::*;
use crate::win::Job;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// A running dev server; dropping it ends the whole process tree.
pub struct DevServer {
    child: Child,
    _job: Job,
    pub port: Option<u16>,
}

impl DevServer {
    /// False once the command has exited (crashed, closed from outside).
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

impl Drop for DevServer {
    fn drop(&mut self) {
        // The job closes right after and takes node and its children with it.
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The command a Node project usually starts with, from package.json scripts.
pub fn default_command(dir: &Path) -> Option<String> {
    let package: serde_json::Value = serde_json::from_str(&fs::read_to_string(dir.join("package.json")).ok()?).ok()?;
    let scripts = package["scripts"].as_object()?;
    if scripts.contains_key("dev") {
        Some("npm run dev".into())
    } else if scripts.contains_key("start") {
        Some("npm start".into())
    } else if scripts.contains_key("serve") {
        Some("npm run serve".into())
    } else {
        None
    }
}

pub fn valid_command(command: &str) -> bool {
    !command.trim().is_empty() && command.len() <= 500 && !command.contains(['\r', '\n'])
}

/// Drops terminal color codes (ESC [ … letter) so addresses can be read.
fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// The local port a dev server says it listens on ("Local: http://localhost:5173/").
fn listen_port(line: &str) -> Option<u16> {
    let line = plain(line);
    for host in ["localhost:", "127.0.0.1:", "[::1]:", "0.0.0.0:", "[::]:"] {
        if let Some(at) = line.find(host) {
            let digits: String = line[at + host.len()..].chars().take_while(char::is_ascii_digit).collect();
            if let Ok(port) = digits.parse::<u16>() {
                if port != 0 {
                    return Some(port);
                }
            }
        }
    }
    None
}

/// What went wrong, for an error message: the first error line of the log, else its last lines.
fn log_tail(path: &Path) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<String> = text.lines().skip(1).map(|l| plain(l).trim().to_string()).filter(|l| !l.is_empty()).collect();
    let error = ["Error:", "ERR!", "is not recognized", "not found", "error:"];
    match lines.iter().find(|l| error.iter().any(|e| l.contains(e))) {
        Some(line) => line.clone(),
        None => lines[lines.len().saturating_sub(3)..].join(" · "),
    }
}

/// Runs `command` in the project folder and waits (up to 60 s) for the port it prints.
/// `port` is the proxy port already set, passed as PORT (Next.js, Express and CRA honor it).
pub fn start(home: &Path, settings: &Settings, name: &str, command: &str, port: Option<u16>) -> Result<DevServer, String> {
    let dir = home.join("www").join(name);
    if !valid_name(name) || !dir.is_dir() {
        return Err(t!("Unknown project."));
    }
    if !valid_command(command) {
        return Err(t!("Enter the command that starts the dev server (e.g. npm run dev)."));
    }
    let log_path = home.join("logs").join(format!("dev-{name}.log"));
    io(fs::create_dir_all(home.join("logs")), &log_path)?;
    let mut log = io(fs::File::create(&log_path), &log_path)?;
    let _ = writeln!(log, "[{}] {command}", crate::win::stamp());
    let path = crate::services::project_path(home, settings, Some(name))?;
    let job = Job::new()?;
    let mut cmd = Command::new("cmd.exe");
    // As typed: /S strips only the outer quotes; 2>&1 puts errors in the same log.
    hidden(cmd.args(["/D", "/S", "/C"]).raw_arg(format!("\"{command} 2>&1\"")))
        .current_dir(&dir)
        .env("PATH", path)
        .env("BROWSER", "none")
        .env("NO_COLOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if let Some(p) = port {
        cmd.env("PORT", p.to_string());
    }
    let mut child = cmd.spawn().map_err(|e| format!("cmd.exe: {e}"))?;
    job.add(&child);
    let stdout = child.stdout.take().expect("piped");
    let (tx, rx) = mpsc::channel();
    // Keeps reading after the port is found, so the server never blocks on a full pipe.
    std::thread::spawn(move || {
        let mut sent = false;
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = writeln!(log, "{}", plain(&line));
            if !sent {
                if let Some(p) = listen_port(&line) {
                    sent = tx.send(p).is_ok();
                }
            }
        }
    });
    let mut server = DevServer { child, _job: job, port: None };
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(60) {
        if let Ok(p) = rx.recv_timeout(Duration::from_millis(250)) {
            server.port = Some(p);
            return Ok(server);
        }
        if !server.alive() {
            std::thread::sleep(Duration::from_millis(200));
            return Err(t!("The dev server stopped: {output}", output = log_tail(&log_path)));
        }
        // Some servers print nothing useful; the known port answering is enough.
        if port.is_some_and(port_busy) && started.elapsed() > Duration::from_secs(3) {
            server.port = port;
            return Ok(server);
        }
    }
    Ok(server)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_port_a_dev_server_prints() {
        assert_eq!(listen_port("  \u{1b}[32m➜\u{1b}[39m  \u{1b}[1mLocal\u{1b}[22m:   \u{1b}[36mhttp://localhost:\u{1b}[1m5173\u{1b}[22m/\u{1b}[39m"), Some(5173));
        assert_eq!(listen_port("   - Local:        http://localhost:3000"), Some(3000));
        assert_eq!(listen_port("Server listening on http://127.0.0.1:8000"), Some(8000));
        assert_eq!(listen_port("  ➜  Local:   http://[::1]:4321/"), Some(4321));
        assert_eq!(listen_port("VITE v6.0.0  ready in 300 ms"), None);
    }

    #[test]
    fn picks_the_usual_script() {
        let dir = std::env::temp_dir().join(format!("lr-dev-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("package.json"), r#"{"scripts":{"start":"node server.js","dev":"vite"}}"#).unwrap();
        assert_eq!(default_command(&dir).as_deref(), Some("npm run dev"));
        fs::write(dir.join("package.json"), r#"{"scripts":{"start":"node server.js"}}"#).unwrap();
        assert_eq!(default_command(&dir).as_deref(), Some("npm start"));
        fs::write(dir.join("package.json"), r#"{"name":"x"}"#).unwrap();
        assert_eq!(default_command(&dir), None);
        let _ = fs::remove_dir_all(&dir);
    }
}
