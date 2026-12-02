//! What the composer's text means. The mode is explicit and chosen by the user; Foyer never
//! guesses that prose is a command, so natural-language text is never handed to a shell.
//!
//! In Instruct mode a leading `$ ` runs the rest as a command: an explicit, visible escape,
//! not a heuristic.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Text is a shell command line.
    #[default]
    Shell,
    /// Text is an instruction for a model provider.
    Instruct,
}

impl Mode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Shell => Self::Instruct,
            Self::Instruct => Self::Shell,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Shell => "Shell",
            Self::Instruct => "Instruct",
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Intent {
    Command(String),
    Instruction(String),
}

pub fn classify(mode: Mode, text: &str) -> Option<Intent> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    Some(match mode {
        Mode::Shell => Intent::Command(text.to_string()),
        Mode::Instruct => match text.strip_prefix("$ ").map(str::trim) {
            Some(line) if !line.is_empty() => Intent::Command(line.to_string()),
            _ => Intent::Instruction(text.to_string()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_mode_runs_the_trimmed_line() {
        assert_eq!(
            classify(Mode::Shell, "  ls -la \n"),
            Some(Intent::Command("ls -la".into()))
        );
    }

    #[test]
    fn instruct_mode_never_becomes_a_command_without_the_explicit_prefix() {
        for text in [
            "rm -rf build",
            "ls",
            "please run the tests",
            "$HOME is wrong",
        ] {
            assert_eq!(
                classify(Mode::Instruct, text),
                Some(Intent::Instruction(text.into()))
            );
        }
        assert_eq!(
            classify(Mode::Instruct, "$ cargo test"),
            Some(Intent::Command("cargo test".into()))
        );
        assert_eq!(
            classify(Mode::Instruct, "$ "),
            Some(Intent::Instruction("$".into()))
        );
    }

    #[test]
    fn blank_text_is_nothing() {
        assert_eq!(classify(Mode::Shell, "   "), None);
        assert_eq!(classify(Mode::Instruct, ""), None);
    }
}
