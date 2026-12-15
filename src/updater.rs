use std::process::{Command, Stdio};

#[derive(Debug, PartialEq, Eq)]
pub enum UpdateStatus {
    UpToDate {
        local_short: String,
        latest_tag: Option<String>,
    },
    Available {
        behind: usize,
        local_short: String,
        remote_short: String,
        latest_tag: Option<String>,
        changelog: String,
    },
}

pub fn current_version_string() -> String {
    let pkg = env!("CARGO_PKG_VERSION");
    let hash = option_env!("GIT_HASH").unwrap_or("unknown");
    let tag = option_env!("GIT_TAG").unwrap_or("");
    if tag.is_empty() {
        format!("rustrss v{} ({})", pkg, hash)
    } else {
        format!("rustrss {} / v{} ({})", tag, pkg, hash)
    }
}

fn run_git(args: &[&str]) -> Result<String, String> {
    let output = Command::new("git")
        .args(args)
        .output()
        .map_err(|e| format!("No se pudo ejecutar git: {}", e))?;
    if !output.status.success() {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("git {:?} falló con código {}", args, output.status)
        } else {
            err
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

pub fn check_for_updates() -> Result<UpdateStatus, String> {
    run_git(&["fetch", "--tags", "origin"])?;

    let local_short = run_git(&["rev-parse", "--short", "HEAD"])?;
    let remote_short = run_git(&["rev-parse", "--short", "origin/main"])?;
    let behind_str = run_git(&["rev-list", "--count", "HEAD..origin/main"])?;
    let behind: usize = behind_str.parse().unwrap_or(0);
    let latest_tag = run_git(&["describe", "--tags", "--abbrev=0", "origin/main"]).ok();

    if behind == 0 {
        return Ok(UpdateStatus::UpToDate {
            local_short,
            latest_tag,
        });
    }

    let changelog = run_git(&["log", "--oneline", "-n", "10", "HEAD..origin/main"]).unwrap_or_default();

    Ok(UpdateStatus::Available {
        behind,
        local_short,
        remote_short,
        latest_tag,
        changelog,
    })
}

pub fn run_self_update() -> Result<(), String> {
    println!("Versión actual: {}", current_version_string());
    println!("Buscando actualizaciones en origin/main...");

    match check_for_updates()? {
        UpdateStatus::UpToDate {
            local_short,
            latest_tag,
        } => {
            if let Some(tag) = latest_tag {
                println!("Ya estás actualizado ({}, tag {}).", local_short, tag);
            } else {
                println!("Ya estás actualizado ({}).", local_short);
            }
            Ok(())
        }
        UpdateStatus::Available {
            behind,
            local_short,
            remote_short,
            latest_tag,
            changelog,
        } => {
            println!(
                "Hay {} commit(s) nuevos: {} -> {}{}",
                behind,
                local_short,
                remote_short,
                latest_tag
                    .as_ref()
                    .map(|t| format!(" (tag {})", t))
                    .unwrap_or_default()
            );
            if !changelog.is_empty() {
                println!("\nCambios:\n{}\n", changelog);
            }

            let status = run_git(&["status", "--porcelain"])?;
            let mut stashed_feeds = false;
            for line in status.lines() {
                let path = line.get(3..).unwrap_or("").trim();
                if path == "feeds.txt" {
                    stashed_feeds = true;
                } else if !path.is_empty() {
                    return Err(format!(
                        "Hay cambios locales sin commitear en '{}'. Haz commit o stash antes de actualizar.",
                        path
                    ));
                }
            }

            if stashed_feeds {
                println!("Guardando temporalmente tus cambios locales en feeds.txt...");
                run_git(&["stash", "push", "-m", "rustrss-auto-update", "--", "feeds.txt"])?;
            }

            let pull_res = run_git(&["pull", "--ff-only", "origin", "main"]);
            if stashed_feeds {
                let _ = run_git(&["stash", "pop"]);
            }
            pull_res?;

            println!("Compilando nueva versión (cargo build --release)...");
            let build_status = Command::new("cargo")
                .args(["build", "--release"])
                .stdout(Stdio::inherit())
                .stderr(Stdio::inherit())
                .status()
                .map_err(|e| format!("No se pudo ejecutar cargo: {}", e))?;

            if !build_status.success() {
                return Err("Falló la compilación con cargo build --release.".to_string());
            }

            println!("\nActualización completada a {}. Reinicia rustrss para usar la nueva versión.", remote_short);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_string_contains_package_name_and_version() {
        let v = current_version_string();
        assert!(v.starts_with("rustrss "));
        assert!(v.contains(env!("CARGO_PKG_VERSION")));
    }
}
