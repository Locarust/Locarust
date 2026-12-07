//! Ready commands for a project (npm and Composer scripts, Artisan, Symfony console), run in a
//! console window in the project folder with the project's PHP and Locarust's tools on PATH.
//! The window stays open, so output can be read and interactive commands (tinker) work.

use crate::core::*;
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;

/// A script name that is safe to put after `npm run` / `composer run-script` unquoted.
fn safe_script(name: &str) -> bool {
    !name.is_empty() && name.len() <= 64 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b":._-".contains(&b))
}

fn scripts(file: &Path) -> Vec<String> {
    let Ok(text) = fs::read_to_string(file) else { return Vec::new() };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(&text) else { return Vec::new() };
    json["scripts"].as_object().map(|o| o.keys().filter(|k| safe_script(k)).cloned().collect()).unwrap_or_default()
}

/// (group, command) pairs for the project, in the order they are shown.
pub fn list(dir: &Path) -> Vec<(&'static str, String)> {
    let mut out = Vec::new();
    if dir.join("package.json").is_file() {
        for script in scripts(&dir.join("package.json")).into_iter().take(30) {
            out.push(("npm", format!("npm run {script}")));
        }
        out.push(("npm", "npm install".into()));
    }
    if dir.join("composer.json").is_file() {
        out.push(("Composer", "composer install".into()));
        out.push(("Composer", "composer update".into()));
        // pre-/post- scripts are Composer's own hooks; they run by themselves.
        for script in scripts(&dir.join("composer.json")).into_iter().filter(|s| !s.starts_with("pre-") && !s.starts_with("post-")).take(30) {
            out.push(("Composer", format!("composer run-script {script}")));
        }
    }
    if dir.join("artisan").is_file() {
        for c in ["migrate", "db:seed", "optimize:clear", "storage:link", "route:list", "queue:work", "tinker", "test"] {
            out.push(("Artisan", format!("php artisan {c}")));
        }
    }
    if dir.join("bin/console").is_file() {
        for c in ["cache:clear", "doctrine:migrations:migrate", "debug:router"] {
            out.push(("Symfony", format!("php bin/console {c}")));
        }
    }
    out
}

/// Opens a console window in the project folder and runs `command` there.
pub fn run(home: &Path, settings: &Settings, name: &str, command: &str) -> Result<(), String> {
    const CREATE_NEW_CONSOLE: u32 = 0x0000_0010;
    let dir = home.join("www").join(name);
    if !valid_name(name) || !dir.is_dir() {
        return Err(t!("Unknown project."));
    }
    let command = command.trim();
    if !crate::devserver::valid_command(command) {
        return Err(t!("Enter a command."));
    }
    let path = crate::services::project_path(home, settings, Some(name))?;
    // As typed: /S strips only the outer quotes, so the command's own quotes reach cmd intact.
    Command::new("cmd.exe")
        .args(["/D", "/S", "/K"])
        .raw_arg(format!("\"title {name} & {command}\""))
        .current_dir(&dir)
        .env("PATH", path)
        .creation_flags(CREATE_NEW_CONSOLE)
        .spawn()
        .map(|_| ())
        .map_err(|e| t!("Could not open a terminal: {error}", error = e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_the_project_commands() {
        let dir = std::env::temp_dir().join(format!("lr-cmd-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("package.json"), r#"{"scripts":{"dev":"vite","build":"vite build","bad name":"x","x&y":"z"}}"#).unwrap();
        fs::write(dir.join("composer.json"), r#"{"scripts":{"post-install-cmd":["x"],"test":"phpunit"}}"#).unwrap();
        fs::write(dir.join("artisan"), "").unwrap();
        let list: Vec<String> = list(&dir).into_iter().map(|(_, c)| c).collect();
        assert!(list.contains(&"npm run dev".to_string()) && list.contains(&"npm run build".to_string()));
        assert!(!list.iter().any(|c| c.contains("bad name") || c.contains('&')));
        assert!(list.contains(&"composer run-script test".to_string()));
        assert!(!list.iter().any(|c| c.contains("post-install")));
        assert!(list.contains(&"php artisan migrate".to_string()));
        let _ = fs::remove_dir_all(&dir);
    }
}
