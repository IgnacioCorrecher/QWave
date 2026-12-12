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

#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum Agent {
    Codex,
    #[value(name = "opencode")]
    OpenCode,
    ClaudeCode,
}

impl Agent {
    pub const ALL: [Self; 3] = [Self::Codex, Self::OpenCode, Self::ClaudeCode];

    pub fn name(self) -> &'static str {
        match self {
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::ClaudeCode => "Claude Code",
        }
    }

    pub fn directory(self) -> &'static str {
        match self {
            Self::Codex => ".agents/skills/qwave",
            Self::OpenCode => ".config/opencode/skills/qwave",
            Self::ClaudeCode => ".claude/skills/qwave",
        }
    }
}

fn home() -> io::Result<PathBuf> {
    std::env::home_dir().ok_or_else(|| io::Error::other("Home directory unavailable"))
}

// Validate every target before the first write. The UI can show progress
// while the CLI runs the same steps synchronously.
pub struct Installation {
    paths: Vec<PathBuf>,
    content: String,
}

impl Installation {
    pub fn prepare(agents: &[Agent]) -> io::Result<Self> {
        Self::at(&home()?, agents)
    }

    fn at(home: &Path, agents: &[Agent]) -> io::Result<Self> {
        if agents.is_empty() {
            return Err(io::Error::other("Select at least one agent."));
        }
        let mut paths = Vec::new();
        let content = managed(SKILL);
        for agent in agents {
            let dir = home.join(agent.directory());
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
        Ok(Self { paths, content })
    }

    pub fn write(&self) -> io::Result<()> {
        for path in &self.paths {
            if check_target(path, &self.content)? {
                continue;
            }
            let mut file = NamedTempFile::new_in(path.parent().unwrap())?;
            file.write_all(self.content.as_bytes())?;
            if path.try_exists()? {
                file.persist(path)?;
            } else {
                file.persist_noclobber(path)?;
            }
        }
        Ok(())
    }

    pub fn verify(self) -> io::Result<Vec<PathBuf>> {
        for path in &self.paths {
            if !check_target(path, &self.content)? {
                return Err(io::Error::other(format!(
                    "Could not verify {}",
                    path.display()
                )));
            }
        }
        Ok(self.paths)
    }
}

pub fn install_for(agents: &[Agent]) -> io::Result<Vec<PathBuf>> {
    let install = Installation::prepare(agents)?;
    install.write()?;
    install.verify()
}

pub fn install() -> io::Result<Vec<PathBuf>> {
    let mut defaults = vec![Agent::Codex];
    if home()?.join(".claude").is_dir() {
        defaults.push(Agent::ClaudeCode);
    }
    install_for(&defaults)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn install_at(home: &Path) -> io::Result<Vec<PathBuf>> {
        let install = Installation::at(home, &[Agent::Codex, Agent::ClaudeCode])?;
        install.write()?;
        install.verify()
    }

    #[test]
    fn only_selected_agents_receive_files() {
        let temp = tempfile::tempdir().unwrap();
        let home = temp.path();
        assert!(Installation::at(home, &[]).is_err());
        let plan = Installation::at(home, &[Agent::OpenCode, Agent::OpenCode]).unwrap();
        plan.write().unwrap();
        assert_eq!(plan.verify().unwrap().len(), 1);
        assert!(
            home.join(".config/opencode/skills/qwave/SKILL.md")
                .is_file()
        );
        assert!(!home.join(".agents").exists());
        assert!(!home.join(".claude").exists());
    }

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
