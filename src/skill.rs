//! Install the same embedded, offline Agent Skill from the app and CLI.
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const SKILL: &str = include_str!("../skills/qwave/SKILL.md");
const MARKER: &str = "\n<!-- QWave managed skill: ";

fn managed(body: &str) -> String {
    use std::fmt::Write as _;
    let mut result = format!("{body}{MARKER}");
    for byte in Sha256::digest(body.as_bytes()) {
        write!(result, "{byte:02x}").unwrap();
    }
    result.push_str(" -->\n");
    result
}

/// An edited file, even one that originally came from QWave, belongs to the user.
fn check_target(path: &Path, content: &str) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err),
        Ok(meta) if meta.is_file() => {
            let existing = fs::read_to_string(path)?;
            if existing == content || existing == SKILL {
                return Ok(true);
            }
            if let Some((body, _)) = existing.rsplit_once(MARKER)
                && managed(body) == existing
            {
                return Ok(false);
            }
        }
        _ => {}
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        format!(
            "{} is a custom skill or link. Move it before installing QWave.",
            path.display()
        ),
    ))
}

fn install_at(home: &Path) -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    let content = managed(SKILL);
    // Codex and OpenCode share .agents. Claude Code uses its own directory.
    for root in [".agents", ".claude"] {
        let config = home.join(root);
        if root == ".claude" && !config.is_dir() {
            continue;
        }
        let dir = config.join("skills/qwave");
        if dir.is_symlink() {
            return Err(io::Error::other(format!(
                "Refusing to replace linked skill {}",
                dir.display()
            )));
        }
        fs::create_dir_all(&dir)?;
        let path = dir.canonicalize()?.join("SKILL.md");
        if !paths.contains(&path) {
            check_target(&path, &content)?;
            paths.push(path);
        }
    }
    for path in &paths {
        if check_target(path, &content)? {
            continue;
        }
        let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
        file.write_all(content.as_bytes())?;
        if path.try_exists()? {
            file.persist(path)?;
        } else {
            file.persist_noclobber(path)?;
        }
    }
    Ok(paths)
}

pub fn install() -> io::Result<Vec<PathBuf>> {
    let home =
        std::env::home_dir().ok_or_else(|| io::Error::other("Home directory unavailable"))?;
    install_at(&home)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_updates_only_unmodified_skills() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        fs::create_dir(home.join(".claude")).unwrap();
        let paths = install_at(home).unwrap();
        assert_eq!(paths.len(), 2);
        fs::write(&paths[0], managed("older version")).unwrap();
        fs::write(
            &paths[1],
            managed("previous").replace("previous", "my edits"),
        )
        .unwrap();
        assert_eq!(
            install_at(home).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(
            fs::read_to_string(&paths[0]).unwrap(),
            managed("older version")
        );
        assert!(
            fs::read_to_string(&paths[1])
                .unwrap()
                .starts_with("my edits")
        );
        fs::remove_file(&paths[1]).unwrap();
        install_at(home).unwrap();
        for path in paths {
            assert_eq!(fs::read_to_string(path).unwrap(), managed(SKILL));
        }
    }
}
