use super::CiValidationResult;
use std::io;
use std::process::{Command, Output};

#[derive(Clone, Copy)]
pub(super) enum CargoOperation {
    Tests,
    Check,
    Clippy,
    Docs,
}

struct Specification {
    label: &'static str,
    args: &'static [&'static str],
}

fn specification(operation: CargoOperation) -> Specification {
    match operation {
        CargoOperation::Tests => Specification {
            label: "cargo test --workspace",
            args: &["test", "--workspace", "--release", "--locked"],
        },
        CargoOperation::Check => Specification {
            label: "cargo check --workspace",
            args: &["check", "--workspace", "--release", "--locked"],
        },
        CargoOperation::Clippy => Specification {
            label: "cargo clippy --workspace",
            args: &[
                "clippy",
                "--workspace",
                "--release",
                "--locked",
                "--",
                "-D",
                "warnings",
            ],
        },
        CargoOperation::Docs => Specification {
            label: "cargo doc --workspace",
            args: &["doc", "--workspace", "--no-deps", "--release", "--locked"],
        },
    }
}

pub(super) fn run(operation: CargoOperation) -> CiValidationResult {
    run_with(operation, |args| Command::new("cargo").args(args).output())
}

fn run_with(
    operation: CargoOperation,
    runner: impl FnOnce(&[&str]) -> io::Result<Output>,
) -> CiValidationResult {
    let specification = specification(operation);
    match runner(specification.args) {
        Ok(output) if output.status.success() => CiValidationResult::success(
            specification.label,
            String::from_utf8_lossy(&output.stdout).into_owned(),
        ),
        Ok(output) => CiValidationResult::failure(
            specification.label,
            String::from_utf8_lossy(&output.stderr).into_owned(),
        ),
        Err(error) => CiValidationResult::failure(specification.label, error.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::ExitStatus;

    #[cfg(unix)]
    fn status(code: i32) -> ExitStatus {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(code << 8)
    }
    #[cfg(windows)]
    fn status(code: i32) -> ExitStatus {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(code as u32)
    }

    #[test]
    fn exact_locked_release_commands_keep_workspace_and_lint_scopes() {
        for (operation, expected) in [
            (
                CargoOperation::Tests,
                vec!["test", "--workspace", "--release", "--locked"],
            ),
            (
                CargoOperation::Check,
                vec!["check", "--workspace", "--release", "--locked"],
            ),
            (
                CargoOperation::Clippy,
                vec![
                    "clippy",
                    "--workspace",
                    "--release",
                    "--locked",
                    "--",
                    "-D",
                    "warnings",
                ],
            ),
            (
                CargoOperation::Docs,
                vec!["doc", "--workspace", "--no-deps", "--release", "--locked"],
            ),
        ] {
            assert_eq!(specification(operation).args, expected);
        }
    }
    #[test]
    fn successful_command_keeps_native_stdout_and_label() {
        let result = run_with(CargoOperation::Check, |args| {
            assert_eq!(args, ["check", "--workspace", "--release", "--locked"]);
            Ok(Output {
                status: status(0),
                stdout: b"controlled success".to_vec(),
                stderr: Vec::new(),
            })
        });
        assert!(result.passed);
        assert_eq!(result.command, "cargo check --workspace");
        assert_eq!(result.output, "controlled success");
        assert!(result.error.is_none());
    }
    #[test]
    fn failed_native_status_keeps_stderr_and_cannot_pass() {
        let result = run_with(CargoOperation::Docs, |_| {
            Ok(Output {
                status: status(42),
                stdout: b"partial output".to_vec(),
                stderr: b"controlled failure".to_vec(),
            })
        });
        assert!(!result.passed);
        assert_eq!(result.error.as_deref(), Some("controlled failure"));
        assert!(result.output.is_empty());
    }
    #[test]
    fn process_creation_error_cannot_report_a_successful_check() {
        let result = run_with(CargoOperation::Tests, |_| {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "controlled missing executable",
            ))
        });
        assert!(!result.passed);
        assert!(result
            .error
            .unwrap()
            .contains("controlled missing executable"));
    }
}
